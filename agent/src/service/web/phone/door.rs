//! The phone API's own door: who presents a token, and a request's shape.
//!
//! Two credentials open it, each one machine's and never a person's:
//!
//! - `ddevice_…`, what a paired phone holds. The enrollment records decide it
//!   for this one operation (`controller/api/phone.rs` `device`); whatever is
//!   wrong with it, or with the request it came on, is the same 401.
//! - `dnode_…`, an installed phone's from before the invitations, preserved by
//!   digest while its machine is approved (`preserved`).
//!
//! What is asked is checked strictly before anything runs: an unknown query
//! key or body field is a `bad_request`, and the sentences are those the app's
//! schemas gave (`refusals.json`, written by the schemas themselves).
use super::*;
use crate::service::web::daily::diagnostics::{self, Input, Recheck};
use sha2::{Digest, Sha256};

// ── who ─────────────────────────────────────────────────────────────────────

/// `/^Bearer\s+(.+)$/i`: the presented token.
fn bearer(headers: &hyper::HeaderMap) -> Option<String> {
    let mut all = headers.get_all(header::AUTHORIZATION).iter();
    let value = all.next()?.to_str().ok()?;
    if all.next().is_some() {
        return None;
    }
    let (scheme, rest) = value.split_at_checked(6)?;
    let token = rest.trim_start_matches(super::super::machines::js_space);
    (scheme.eq_ignore_ascii_case("bearer") && token.len() < rest.len() && !token.is_empty())
        .then(|| token.to_owned())
}
fn sha(text: &str) -> String {
    hex::encode(Sha256::digest(text.as_bytes()))
}
/// A paired device's token, by its shape: `ddevice_` and 32 bytes, base64url.
fn device(token: &str) -> bool {
    token.strip_prefix("ddevice_").is_some_and(|rest| {
        rest.len() == 43
            && rest
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
    })
}

/// The credential behind a request, kept so a log read can be confirmed on
/// both sides: the same token, asked again.
#[derive(Clone)]
enum Credential {
    Device {
        digest: String,
        method: String,
        route: String,
        operation: Option<String>,
    },
    Node {
        digest: String,
    },
}
impl Credential {
    /// The machine it proves now, asked fresh; None on any doubt.
    async fn who(&self) -> Option<Who> {
        use crate::api::wire::EnrollmentDevice;
        use crate::controller::api::phone;
        let credential = self.clone();
        tokio::task::spawn_blocking(move || match credential {
            Self::Device {
                digest,
                method,
                route,
                operation,
            } => {
                let id = phone::device(&EnrollmentDevice {
                    digest,
                    method,
                    route,
                    operation,
                })
                .ok()?;
                // It has no machine row of its own: its id is its name.
                machine_id(&id).then(|| Who {
                    name: id.clone(),
                    id,
                    os: "unknown".into(),
                })
            }
            Self::Node { digest } => {
                let (id, name, os) = phone::preserved(&digest).ok()??;
                Some(Who { id, name, os })
            }
        })
        .await
        .ok()?
    }
    /// Who reads the logs, as the diagnostics record it: bound to this
    /// credential, so a device paired again is another reader.
    fn principal(&self, id: &str) -> String {
        let scope = match self {
            Self::Device { digest, .. } => format!("device:{digest}"),
            Self::Node { .. } => "approved".into(),
        };
        sha(&json!(["phone", id, scope]).to_string())
    }
    fn recheck(&self) -> Recheck {
        let credential = self.clone();
        std::sync::Arc::new(move || {
            let credential = credential.clone();
            Box::pin(async move {
                let who = credential.who().await?;
                Some(credential.principal(&who.id))
            })
        })
    }
}

fn machine_id(id: &str) -> bool {
    id.len() == 16 && id.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f'))
}

// ── the request ─────────────────────────────────────────────────────────────

/// One request under `/api/v1`, answered here whole.
pub(in crate::service::web) async fn serve(
    web: &Web,
    parts: hyper::http::request::Parts,
    body: Incoming,
) -> Response<Body> {
    let (status, body) = match asked(web, parts, body).await {
        Err(Refused::TooLarge) => (
            StatusCode::PAYLOAD_TOO_LARGE,
            body_of(&Err(Fail::new("bad_request", "the body is too large"))).1,
        ),
        Err(Refused::Fail(f)) => body_of(&Err(f)),
        Ok(value) => body_of(&Ok(value)),
    };
    respond(status, body)
}

#[derive(Debug)]
enum Refused {
    /// The one refusal whose status is not its code's: a 413.
    TooLarge,
    Fail(Fail),
}
impl From<Fail> for Refused {
    fn from(f: Fail) -> Self {
        Self::Fail(f)
    }
}

async fn asked(
    web: &Web,
    parts: hyper::http::request::Parts,
    body: Incoming,
) -> Result<J, Refused> {
    let denied = || Fail::new("unauthorized", "bad or missing node token");
    let token = bearer(&parts.headers).ok_or_else(denied)?;
    let route = matched(parts.method.as_str(), parts.uri.path());
    let mut body = Some(body);
    let mut early = None;
    let credential = if token.starts_with("ddevice_") {
        // Refused alike, whatever was wrong: a device learns nothing of the
        // routes or of what a body lacks before it is known.
        let (i, _) = route.as_ref().ok_or_else(denied)?;
        let (method, path, ops) = ROUTES[*i];
        if !device(&token) {
            return Err(denied().into());
        }
        let operation = if ops.len() > 1 {
            let read = read(body.take()).await.map_err(|_| denied())?;
            check_body(path, &read).map_err(|_| denied())?;
            let op = selected(ops, &read).ok_or_else(denied)?;
            early = Some(read);
            Some(op.to_owned())
        } else {
            None
        };
        Credential::Device {
            digest: sha(&token),
            method: method.into(),
            route: format!("{PREFIX}{path}"),
            operation,
        }
    } else if token.starts_with("dnode_") {
        Credential::Node {
            digest: sha(&token),
        }
    } else {
        return Err(denied().into());
    };
    let node = credential.who().await.ok_or_else(denied)?;
    let (i, params) = route.ok_or_else(|| Fail::new("not_found", "No such route."))?;
    let (method, path, ops) = ROUTES[i];
    let write = method == "POST";
    check_params(&params)?;
    let query = query_of(parts.uri.query().unwrap_or_default())
        .map_err(|k| Fail::new("bad_request", format!("query: {k} is given twice")))?;
    check_query(path, &query)?;
    let body = match early {
        Some(read) => read,
        None if write => {
            let read = read(body.take()).await?;
            check_body(path, &read)?;
            read
        }
        None => json!({}),
    };
    let op = selected(ops, &body).ok_or_else(Fail::failed)?;
    let actor = write.then(|| {
        format!(
            "node:{}",
            node.name.trim_matches(super::super::machines::js_space)
        )
    });
    if let Some(actor) = &actor {
        tracing::info!("[audit] {actor} ({}) {method} {PREFIX}{path}", node.id);
    }
    let call = Call {
        op,
        params,
        query,
        body,
    };
    if matches!(op, "logs.search" | "errors.summary") {
        return Ok(logs(web, &credential, &call).await?);
    }
    let grant = machine_writes::Grant::own(actor, &nonce());
    Ok(machine_writes::GRANT
        .scope(grant, answer(&Live(&web.handlers), &call, &node))
        .await?)
}

/// `GET /logs` and `GET /errors`: the controller's private log reader, the
/// credential confirmed on both sides of the read.
async fn logs(web: &Web, credential: &Credential, call: &Call) -> Result<J, Fail> {
    let whole = |name: &str, or: f64| match query(call, name) {
        None => Ok(or as u64),
        Some(v) => js_number(&v).map(|n| n as u64).ok_or_else(Fail::failed),
    };
    let input = if call.op == "errors.summary" {
        Input::Summary {
            hours: whole("hours", 24.0)?,
            reset: super::super::mcp::reset().unwrap_or_default(),
        }
    } else {
        let container = query(call, "container").ok_or_else(Fail::failed)?;
        if container.starts_with("matrix") || container.starts_with("proton") {
            return Err(Fail::new(
                "refused",
                format!("{container} carries private messages, so its logs are not readable here."),
            ));
        }
        Input::Search {
            container,
            text: query(call, "text").unwrap_or_default(),
            hours: whole("hours", 24.0)?,
            limit: whole("limit", 50.0)? as usize,
        }
    };
    let pending = diagnostics::own(
        credential.recheck(),
        web.metrics.search.clone(),
        web.metrics.errors.clone(),
    )
    .ok()
    .flatten();
    let value = diagnostics::MCP
        .scope(pending, diagnostics::direct(input))
        .await
        .map_err(|why| Fail::new("unavailable", why))?;
    reports::parse(&value.to_string()).ok_or_else(Fail::failed)
}

/// The body, at most [`MAX_BODY`], as JSON; no body at all is `{}`.
async fn read(body: Option<Incoming>) -> Result<Value, Refused> {
    let bad = |m: &str| Refused::Fail(Fail::new("bad_request", m));
    let body = body.ok_or_else(|| bad("the body could not be read"))?;
    let bytes = match Limited::new(body, MAX_BODY).collect().await {
        Ok(b) => b.to_bytes(),
        Err(e) if e.is::<http_body_util::LengthLimitError>() => return Err(Refused::TooLarge),
        Err(_) => return Err(bad("the body could not be read")),
    };
    if bytes.is_empty() {
        return Ok(json!({}));
    }
    let text = std::str::from_utf8(&bytes).map_err(|_| bad("the body is not JSON"))?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    serde_json::from_str(text).map_err(|_| bad("the body is not JSON"))
}

// ── the schemas ─────────────────────────────────────────────────────────────

/// A check's first complaint: where (`a.0.b`, or nothing for the whole) and why.
type Checked = Result<(), (String, String)>;
fn wrong<T>(at: &str, why: impl Into<String>) -> Result<T, (String, String)> {
    Err((at.into(), why.into()))
}
fn kind_of(v: Option<&Value>) -> &'static str {
    match v {
        None => "undefined",
        Some(Value::Null) => "null",
        Some(Value::Bool(_)) => "boolean",
        Some(Value::Number(_)) => "number",
        Some(Value::String(_)) => "string",
        Some(Value::Array(_)) => "array",
        Some(Value::Object(_)) => "object",
    }
}
fn expected<T>(at: &str, what: &str, v: Option<&Value>) -> Result<T, (String, String)> {
    wrong(
        at,
        format!("Invalid input: expected {what}, received {}", kind_of(v)),
    )
}
fn object_at<'a>(
    at: &str,
    v: Option<&'a Value>,
) -> Result<&'a serde_json::Map<String, Value>, (String, String)> {
    match v {
        Some(Value::Object(o)) => Ok(o),
        v => expected(at, "object", v),
    }
}
/// `strictObject`: no key but these, said after every known one is right.
fn only(at: &str, o: &serde_json::Map<String, Value>, known: &[&str]) -> Checked {
    let more: Vec<String> = o
        .keys()
        .filter(|k| !known.contains(&k.as_str()))
        .map(|k| format!("\"{k}\""))
        .collect();
    match more.len() {
        0 => Ok(()),
        1 => wrong(at, format!("Unrecognized key: {}", more[0])),
        _ => wrong(at, format!("Unrecognized keys: {}", more.join(", "))),
    }
}
/// A string of `min` to `max` characters.
fn sized(at: &str, v: Option<&Value>, min: usize, max: usize) -> Checked {
    let Some(Value::String(t)) = v else {
        return expected(at, "string", v);
    };
    let n = t.chars().count();
    if n < min {
        return wrong(
            at,
            format!("Too small: expected string to have >={min} characters"),
        );
    }
    if n > max {
        return wrong(
            at,
            format!("Too big: expected string to have <={max} characters"),
        );
    }
    Ok(())
}
/// A string of a fixed shape, or `why`.
fn shaped(at: &str, v: Option<&Value>, ok: fn(&str) -> bool, why: &str) -> Checked {
    match v {
        Some(Value::String(t)) if ok(t) => Ok(()),
        Some(Value::String(_)) => wrong(at, why),
        v => expected(at, "string", v),
    }
}
fn container_name(t: &str) -> bool {
    t.len() <= 128
        && t.bytes().next().is_some_and(|c| c.is_ascii_alphanumeric())
        && t.bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_.-".contains(&c))
}
fn container_at(at: &str, v: Option<&Value>) -> Checked {
    shaped(at, v, container_name, "not a container name")
}
/// `box` or a machine's id; null too where the body may say so.
fn machine_at(at: &str, v: Option<&Value>, null: bool) -> Checked {
    match v {
        Some(Value::Null) if null => Ok(()),
        Some(Value::String(t)) if t == "box" || machine_id(t) => Ok(()),
        Some(Value::String(_)) => wrong(at, "not a machine id"),
        _ => wrong(at, "Invalid input"),
    }
}
fn option_at(at: &str, v: Option<&Value>, options: &[&str]) -> Checked {
    if v.and_then(Value::as_str)
        .is_some_and(|t| options.contains(&t))
    {
        return Ok(());
    }
    let list: Vec<String> = options.iter().map(|o| format!("\"{o}\"")).collect();
    wrong(
        at,
        format!("Invalid option: expected one of {}", list.join("|")),
    )
}
/// An array of 0 or 1 (`min`) to 64 items.
fn array_at<'a>(at: &str, v: &'a Value, min: usize) -> Result<&'a [Value], (String, String)> {
    let Value::Array(a) = v else {
        return expected(at, "array", Some(v));
    };
    if a.len() < min {
        return wrong(
            at,
            format!("Too small: expected array to have >={min} items"),
        );
    }
    if a.len() > 64 {
        return wrong(at, "Too big: expected array to have <=64 items");
    }
    Ok(a)
}

/// `Number(text)`: what a query's number is read as; None for `NaN`.
fn js_number(text: &str) -> Option<f64> {
    match text.trim_matches(super::super::machines::js_space) {
        "" => Some(0.0),
        "Infinity" | "+Infinity" => Some(f64::INFINITY),
        "-Infinity" => Some(f64::NEG_INFINITY),
        t => number(t),
    }
}
/// `z.coerce.number().int().min(1).max(max)`, absent for its default.
fn whole_at(at: &str, v: Option<&Value>, max: f64) -> Checked {
    const SAFE: f64 = 9_007_199_254_740_991.0;
    let Some(text) = v.and_then(Value::as_str) else {
        return Ok(());
    };
    match js_number(text) {
        None => wrong(at, "Invalid input: expected number, received NaN"),
        Some(n) if n.is_infinite() => wrong(
            at,
            format!(
                "Invalid input: expected number, received {}Infinity",
                if n < 0.0 { "-" } else { "" }
            ),
        ),
        Some(n) if n.fract() != 0.0 => wrong(at, "Invalid input: expected int, received number"),
        Some(n) if n > SAFE => wrong(at, "Too big: expected int to be <=9007199254740991"),
        Some(n) if n < -SAFE => wrong(at, "Too small: expected int to be >=-9007199254740991"),
        Some(n) if n < 1.0 => wrong(at, "Too small: expected number to be >=1"),
        Some(n) if n > max => wrong(at, format!("Too big: expected number to be <={max}")),
        Some(_) => Ok(()),
    }
}

fn said(what: &str, checked: Checked) -> Result<(), Fail> {
    checked.map_err(|(at, why)| {
        let why = if at.is_empty() {
            why
        } else {
            format!("{at}: {why}")
        };
        Fail::new("bad_request", format!("{what}: {why}"))
    })
}

fn check_params(params: &[(String, String)]) -> Result<(), Fail> {
    said("path", params_shape(params))
}
fn params_shape(params: &[(String, String)]) -> Checked {
    // `:id` is the one segment a route names: the box, a machine or a watch.
    match params.iter().find(|(k, _)| k == "id") {
        Some((_, id)) if id != "box" && !machine_id(id) && !accessory(id) => {
            wrong("id", "Invalid input")
        }
        _ => Ok(()),
    }
}

fn check_query(path: &str, query: &[(String, String)]) -> Result<(), Fail> {
    let fields = query
        .iter()
        .map(|(k, v)| (k.clone(), Value::from(v.as_str())))
        .collect();
    said("query", query_shape(path, &fields))
}
fn query_shape(path: &str, q: &serde_json::Map<String, Value>) -> Checked {
    match path {
        "/overview" | "/alerts" | "/errors" => {
            whole_at("hours", q.get("hours"), 168.0)?;
            only("", q, &["hours"])
        }
        "/logs" => {
            container_at("container", q.get("container"))?;
            if let Some(t) = q.get("text") {
                sized("text", Some(t), 0, 200)?;
                if t.as_str().is_some_and(|t| t.contains('\0')) {
                    return wrong("text", "Search text must contain no NUL.");
                }
            }
            whole_at("hours", q.get("hours"), 168.0)?;
            whole_at("limit", q.get("limit"), 200.0)?;
            only("", q, &["container", "text", "hours", "limit"])
        }
        "/updates/changelog" => {
            container_at("container", q.get("container"))?;
            only("", q, &["container"])
        }
        "/claude/action" => {
            if let Some(m) = q.get("machine") {
                machine_at("machine", Some(m), false)?;
            }
            let request = |t: &str| {
                (1..=64).contains(&t.len())
                    && t.bytes()
                        .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
            };
            shaped("request", q.get("request"), request, "not a request id")?;
            only("", q, &["machine", "request"])
        }
        _ => only("", q, &[]),
    }
}

fn check_body(path: &str, body: &Value) -> Result<(), Fail> {
    said("body", body_shape(path, body))
}
fn body_shape(path: &str, body: &Value) -> Checked {
    let b = object_at("", Some(body))?;
    match path {
        "/updates/queue" => {
            if let Some(add) = b.get("add") {
                let add = object_at("add", Some(add))?;
                container_at("add.container", add.get("container"))?;
                if let Some(t) = add.get("toTag") {
                    sized("add.toTag", Some(t), 1, 128)?;
                }
                if let Some(t) = add.get("confirm") {
                    sized("add.confirm", Some(t), 0, 128)?;
                }
                only("add", add, &["container", "toTag", "confirm"])?;
            }
            if let Some(name) = b.get("remove") {
                container_at("remove", Some(name))?;
            }
            if b.get("clear").is_some_and(|c| *c != Value::Bool(true)) {
                return wrong("clear", "Invalid input: expected true");
            }
            only("", b, &["add", "remove", "clear"])?;
            if b.len() != 1 {
                return wrong("", "exactly one of add, remove and clear");
            }
            Ok(())
        }
        "/updates/run" => {
            if let Some(targets) = b.get("targets") {
                for (i, t) in array_at("targets", targets, 1)?.iter().enumerate() {
                    let at = format!("targets.{i}");
                    let t = object_at(&at, Some(t))?;
                    container_at(&format!("{at}.container"), t.get("container"))?;
                    if let Some(tag) = t.get("toTag") {
                        sized(&format!("{at}.toTag"), Some(tag), 1, 128)?;
                    }
                    only(&at, t, &["container", "toTag"])?;
                }
            }
            if let Some(confirm) = b.get("confirm") {
                for (i, t) in array_at("confirm", confirm, 0)?.iter().enumerate() {
                    sized(&format!("confirm.{i}"), Some(t), 0, 128)?;
                }
            }
            only("", b, &["targets", "confirm"])?;
            if b.contains_key("confirm") && !b.contains_key("targets") {
                return wrong(
                    "",
                    "confirm goes with targets; a queued pin carries its own",
                );
            }
            Ok(())
        }
        "/machines/:id/command" => {
            let commands = ["check_update", "claude_update", "claude_restart"];
            option_at("command", b.get("command"), &commands)?;
            only("", b, &["command"])
        }
        "/claude/restart" => {
            machine_at("machine", b.get("machine"), true)?;
            only("", b, &["machine"])
        }
        "/claude/session" => {
            machine_at("machine", b.get("machine"), true)?;
            option_at("action", b.get("action"), &["resume", "stop", "remove"])?;
            let session = |t: &str| {
                (8..=36).contains(&t.len())
                    && t.bytes()
                        .all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f' | b'-'))
            };
            let why = "not a session or agent id";
            shaped("session", b.get("session"), session, why)?;
            only("", b, &["machine", "action", "session"])
        }
        _ => only("", b, &[]),
    }
}

#[cfg(test)]
mod tests;
