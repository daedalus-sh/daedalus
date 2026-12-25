//! Edge's half of the GitHub webhook (app/src/routes/api.github.webhook.ts up
//! to the verified delivery): bound the request, check the signature, the
//! headers and the body's shape, and type a push. The request is untrusted
//! (D4), so it is read here and nowhere else; what crosses to core is
//! `VerifiedDelivery` (agent/deploy/src/webhook.rs), whose JSON shape is
//! pinned by agent/deploy/fixtures/delivery.json for both sides.
//!
//! The dedicated listener is opt-in and never forwards raw HTTP to core.
pub(super) mod http;

use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

pub const MAX_BODY_BYTES: usize = 5 * 1024 * 1024;

/// The request as the listener read it: the body already capped (None when
/// it ran past `MAX_BODY_BYTES`, Some(Err) when it could not be read).
pub struct Request<'a> {
    pub method: &'a str,
    pub content_length: Option<&'a str>,
    pub delivery: Option<&'a str>,
    pub event: Option<&'a str>,
    pub signature: Option<&'a str>,
    pub body: Option<Result<&'a [u8], ()>>,
}

#[derive(Debug, PartialEq)]
pub enum Verdict {
    /// Answer now; nothing crosses to core.
    Answer { status: u16, body: Value },
    /// Verified: the VerifiedDelivery JSON for core.
    Deliver(Value),
}

fn answer(status: u16, body: Value) -> Verdict {
    Verdict::Answer { status, body }
}

fn too_large() -> Verdict {
    answer(413, json!({ "error": "payload too large" }))
}

/// The secret file's text as GitHub signs with it: refused when blank or
/// carrying surrounding whitespace (a copy that kept its newline).
pub fn usable_secret(raw: &str) -> Option<&str> {
    let t = raw.trim();
    (!t.is_empty() && t == raw).then_some(raw)
}

/// `Number(header) > cap`, as far as a real header goes: a decimal or
/// exponent number; anything else is not a number and is let through to
/// the read cap.
fn declared_too_large(header: Option<&str>) -> bool {
    header
        .and_then(|h| h.trim().parse::<f64>().ok())
        .is_some_and(|n| n.is_finite() && n > MAX_BODY_BYTES as f64)
}

fn hmac_sha256(key: &[u8], message: &[u8]) -> [u8; 32] {
    let mut block = [0u8; 64];
    if key.len() > 64 {
        block[..32].copy_from_slice(&Sha256::digest(key));
    } else {
        block[..key.len()].copy_from_slice(key);
    }
    let pad = |byte: u8| block.map(|b| b ^ byte);
    let inner = Sha256::new()
        .chain_update(pad(0x36))
        .chain_update(message)
        .finalize();
    Sha256::new()
        .chain_update(pad(0x5c))
        .chain_update(inner)
        .finalize()
        .into()
}

/// GitHub's `X-Hub-Signature-256`: `sha256=` and the HMAC's hex.
pub fn signature_matches(body: &[u8], header: Option<&str>, secret: &str) -> bool {
    let Some(hex) = header.and_then(|h| h.strip_prefix("sha256=")) else {
        return false;
    };
    if hex.len() != 64 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return false;
    }
    let received: Vec<u8> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).expect("hex"))
        .collect();
    let expected = hmac_sha256(secret.as_bytes(), body);
    received.len() == expected.len() && bool::from(received.ct_eq(&expected))
}

pub fn is_delivery_id(v: &str) -> bool {
    let groups: Vec<&str> = v.split('-').collect();
    groups.len() == 5
        && groups
            .iter()
            .zip([8, 4, 4, 4, 12])
            .all(|(g, n)| g.len() == n && g.bytes().all(|b| b.is_ascii_hexdigit()))
}

pub fn is_event_word(v: &str) -> bool {
    (1..=64).contains(&v.len()) && v.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
}

/// The body as a JSON object: UTF-8 (a leading BOM dropped, as TextDecoder
/// does), JSON, and an object.
fn parse_payload(body: &[u8]) -> Option<Map<String, Value>> {
    let body = body.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(body);
    let text = std::str::from_utf8(body).ok()?;
    match serde_json::from_str(text).ok()? {
        Value::Object(m) => Some(m),
        _ => None,
    }
}

const SAFE: f64 = 9_007_199_254_740_991.0;

/// A JSON number that is a whole, safe integer.
fn safe_int(v: &Value) -> Option<i64> {
    let n = v.as_f64()?;
    (n.fract() == 0.0 && n.abs() <= SAFE).then_some(n as i64)
}

/// The push decoder's fields, each where Node's decoder reads it; extra keys
/// are dropped, as it drops them. An id must be a whole number.
fn type_push(p: &Map<String, Value>) -> Option<Value> {
    fn obj(v: Option<&Value>) -> Option<&Map<String, Value>> {
        v?.as_object()
    }
    fn s(m: &Map<String, Value>, k: &str) -> Option<Value> {
        m.get(k)?.as_str().map(|x| Value::String(x.into()))
    }
    fn b(m: &Map<String, Value>, k: &str) -> Option<Value> {
        m.get(k)?.as_bool().map(Value::Bool)
    }
    fn n(m: &Map<String, Value>, k: &str) -> Option<Value> {
        safe_int(m.get(k)?).map(Value::from)
    }
    /// optional(nullable(x), null): absent or null is null; anything else must decode.
    fn opt(
        m: &Map<String, Value>,
        k: &str,
        f: impl Fn(&Map<String, Value>) -> Option<Value>,
    ) -> Option<Value> {
        match m.get(k) {
            None | Some(Value::Null) => Some(Value::Null),
            Some(Value::Object(o)) => f(o),
            Some(_) => None,
        }
    }
    let repo = obj(p.get("repository"))?;
    let owner = obj(repo.get("owner"))?;
    Some(json!({
        "ref": s(p, "ref")?,
        "before": s(p, "before")?,
        "after": s(p, "after")?,
        "deleted": b(p, "deleted")?,
        "forced": b(p, "forced")?,
        "repository": {
            "id": n(repo, "id")?,
            "name": s(repo, "name")?,
            "full_name": s(repo, "full_name")?,
            "default_branch": s(repo, "default_branch")?,
            "fork": b(repo, "fork")?,
            "owner": { "id": n(owner, "id")?, "login": s(owner, "login")? },
        },
        "installation": opt(p, "installation", |o| Some(json!({ "id": n(o, "id")? })))?,
        "head_commit": opt(p, "head_commit", |o| {
            let author = obj(o.get("author"))?;
            Some(json!({
                "id": s(o, "id")?,
                "message": s(o, "message")?,
                "author": { "name": s(author, "name")? },
            }))
        })?,
        "sender": opt(p, "sender", |o| Some(json!({ "login": s(o, "login")? })))?,
    }))
}

/// Only the fields read by core/runners/jobs.ts. Malformed jobs are
/// recorded as ignored by core, just as in the legacy handler.
fn type_job(p: &Map<String, Value>) -> Option<Value> {
    p.get("action")?.as_str()?;
    let repo = p.get("repository")?.as_object()?;
    let j = p.get("workflow_job")?.as_object()?;
    let mut job = json!({
        "ownerId":safe_int(repo.get("owner")?.get("id")?)?,
        "owner":repo.get("owner")?.get("login")?.as_str()?,
        "repository":repo.get("name")?.as_str()?,
        "id":safe_int(j.get("id")?)?,
        "run_id":safe_int(j.get("run_id")?)?,
        "name":j.get("name")?.as_str()?,
        "status":j.get("status")?.as_str()?,
        "created_at":j.get("created_at")?.as_str()?,
        "labels":j.get("labels")?.as_array()?.iter().map(Value::as_str).collect::<Option<Vec<_>>>()?,
    });
    for key in [
        "workflow_name",
        "conclusion",
        "runner_name",
        "html_url",
        "started_at",
        "completed_at",
    ] {
        if let Some(value) = j.get(key) {
            if !value.is_null() && !value.is_string() {
                return None;
            }
            job[key] = value.clone();
        }
    }
    Some(job)
}

/// One request, in Node's order. `secret` is the secret file's raw text
/// (None when it could not be read).
pub fn verify(req: &Request, secret: Option<&str>) -> Verdict {
    if req.method != "POST" {
        return answer(405, json!({ "error": "method not allowed" }));
    }
    if declared_too_large(req.content_length) {
        return too_large();
    }
    let Some(secret) = secret.and_then(usable_secret) else {
        return answer(503, json!({ "error": "github app not configured" }));
    };
    let body = match req.body {
        None => return too_large(),
        Some(Err(())) => return answer(400, json!({ "error": "body could not be read" })),
        Some(Ok(b)) if b.len() > MAX_BODY_BYTES => return too_large(),
        Some(Ok(b)) => b,
    };
    if !signature_matches(body, req.signature, secret) {
        return answer(401, json!({ "error": "bad signature" }));
    }
    let Some(payload) = parse_payload(body) else {
        return answer(400, json!({ "error": "body is not a JSON object" }));
    };
    let (Some(id), Some(event)) = (
        req.delivery.filter(|d| is_delivery_id(d)),
        req.event.filter(|e| is_event_word(e)),
    ) else {
        return answer(
            400,
            json!({ "error": "missing or malformed X-GitHub-Delivery or X-GitHub-Event" }),
        );
    };
    let push = if event == "push" {
        match type_push(&payload) {
            Some(p) => p,
            None => return answer(400, json!({ "error": "not a push payload" })),
        }
    } else {
        Value::Null
    };
    let action = payload
        .get("action")
        .and_then(Value::as_str)
        .filter(|a| is_event_word(a));
    let repository_id = payload
        .get("repository")
        .and_then(Value::as_object)
        .and_then(|r| r.get("id"))
        .and_then(|v| v.is_number().then(|| safe_int(v)).flatten());
    let mut delivery = json!({
        "version": 1,
        "id": id,
        "event": event,
        "action": action,
        "repositoryId": repository_id,
        "push": push,
    });
    if event == "workflow_job" {
        delivery["job"] = type_job(&payload).unwrap_or(Value::Null);
    }
    Verdict::Deliver(delivery)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECRET: &str = "synthetic-webhook-secret";

    fn sign(body: &[u8]) -> String {
        let hex: String = hmac_sha256(SECRET.as_bytes(), body)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        format!("sha256={hex}")
    }

    fn post<'a>(body: &'a [u8], sig: &'a str, event: &'a str) -> Request<'a> {
        Request {
            method: "POST",
            content_length: None,
            delivery: Some("72d3162e-cc78-11e3-81ab-4c9367dc0958"),
            event: Some(event),
            signature: Some(sig),
            body: Some(Ok(body)),
        }
    }

    #[test]
    fn hmac_matches_rfc_4231_case_2() {
        let mac = hmac_sha256(b"Jefe", b"what do ya want for nothing?");
        let hex: String = mac.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(
            hex,
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
    }

    #[test]
    fn the_order_of_refusals() {
        let body = br#"{"zen":"hi"}"#;
        let sig = sign(body);
        let mut r = post(body, &sig, "ping");
        r.method = "GET";
        assert!(matches!(
            verify(&r, Some(SECRET)),
            Verdict::Answer { status: 405, .. }
        ));
        let mut r = post(body, &sig, "ping");
        r.content_length = Some("6000000");
        assert!(matches!(
            verify(&r, None),
            Verdict::Answer { status: 413, .. }
        ));
        let r = post(body, &sig, "ping");
        assert!(matches!(
            verify(&r, Some("x\n")),
            Verdict::Answer { status: 503, .. }
        ));
        assert!(matches!(
            verify(&r, Some("x")),
            Verdict::Answer { status: 401, .. }
        ));
        let mut upper = sig.to_uppercase();
        upper.replace_range(..7, "sha256=");
        let r = post(body, &upper, "ping");
        assert!(matches!(verify(&r, Some(SECRET)), Verdict::Deliver(_)));
        let mut r = post(body, &sig, "ping");
        r.delivery = Some("not-a-guid");
        assert!(matches!(
            verify(&r, Some(SECRET)),
            Verdict::Answer { status: 400, .. }
        ));
        let arr = b"[1]";
        let s = sign(arr);
        assert_eq!(
            verify(&post(arr, &s, "ping"), Some(SECRET)),
            answer(400, json!({ "error": "body is not a JSON object" }))
        );
        let bad = br#"{"ref":"refs/heads/main"}"#;
        let s = sign(bad);
        assert_eq!(
            verify(&post(bad, &s, "push"), Some(SECRET)),
            answer(400, json!({ "error": "not a push payload" }))
        );
    }

    /// The shape core decodes: the same file deploy's test reads.
    #[test]
    fn a_push_becomes_the_shared_fixture() {
        let fixture: Value =
            serde_json::from_str(include_str!("../../deploy/fixtures/delivery.json")).unwrap();
        let raw = serde_json::to_vec(&fixture["raw"]).unwrap();
        let sig = sign(&raw);
        let mut r = post(&raw, &sig, "push");
        r.delivery = fixture["headers"]["delivery"].as_str();
        assert_eq!(
            verify(&r, Some(SECRET)),
            Verdict::Deliver(fixture["verified"].clone())
        );
    }

    /// Node's own answers before the delivery reaches its plan, recorded from
    /// the route (deploy/fixtures/exchanges.json): edge gives each of them, and
    /// lets through exactly the requests Node went on to plan.
    #[test]
    fn the_recorded_refusals_replay() {
        let all: Vec<Value> =
            serde_json::from_str(include_str!("../../deploy/fixtures/exchanges.json")).unwrap();
        let mut seen = 0;
        for x in all.iter().filter(|x| x["op"] == "webhook") {
            let requests = x["input"]["requests"].as_array().unwrap();
            let answers = x["output"]["answers"].as_array().unwrap();
            for (r, a) in requests.iter().zip(answers) {
                let raw = match r["raw"].as_str() {
                    Some(s) => s.as_bytes().to_vec(),
                    None => serde_json::to_vec(&r["body"]).unwrap(),
                };
                let sig = r["signature"]
                    .as_str()
                    .map_or_else(|| sign(&raw), str::to_owned);
                let req = Request {
                    method: r["method"].as_str().unwrap_or("POST"),
                    content_length: None,
                    delivery: Some(
                        r["delivery"]
                            .as_str()
                            .unwrap_or("0b7e5c3a-1d2f-4e6a-9b8c-000000000001"),
                    ),
                    event: Some(r["event"].as_str().unwrap_or("ping")),
                    signature: Some(&sig),
                    body: Some(Ok(&raw)),
                };
                match verify(&req, Some(SECRET)) {
                    Verdict::Answer { status, body } => {
                        assert_eq!(
                            u64::from(status),
                            a["status"].as_u64().unwrap(),
                            "{}",
                            x["case"]
                        );
                        assert_eq!(body, a["body"], "{}", x["case"]);
                        seen += 1;
                    }
                    Verdict::Deliver(_) => assert!(
                        a["body"].get("error").is_none(),
                        "{}: Node refused what edge passed",
                        x["case"]
                    ),
                }
            }
        }
        assert!(seen >= 7, "only {seen} refusals replayed");
    }
}
