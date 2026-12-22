//! The native app's API, `/api/v1/*` (wave 6.9.6): the phone adapter over
//! the shared operations, in the app's own words (`app/src/host/api/v1/
//! handle.ts` and `views.ts`; the contract is `ios/docs/api.md`).
//!
//! The paths, the payloads, the status codes and the token's scope stay as
//! they are: the app still checks the node token (or a paired device's
//! credential, which only Rust authorizes), still validates the query and
//! the body strictly, still writes the `[audit]` line of a write, and the
//! controller then answers in the same shape. Each route's operation moves
//! by its own row `phone.<operation>` in `site/dispatch.json`, apart from
//! the browser operation and the MCP tool of the same name: a phone row
//! grants nothing on another door, and no browser or MCP grant follows from
//! a phone token.
//!
//! - `rust`: the request goes to the app authorize-only (the header names
//!   the operation this side planned). Only a 204 echoing the nonce once,
//!   naming the node (and, on a write, the actor), lets the controller run
//!   the operation; any refusal is the app's, passed through as sent.
//! - `both` (reads only): the app answers as it always does and names the
//!   node in its reply; the controller computes its own reply off the
//!   request's path and logs one verdict, never a value.
//!
//! The in-app tunnel and the machine reports never cross this adapter: the
//! phone's WireGuard peer and its `machine.report` are the node link's.
use super::mcp::{Flow, PinRun};
use super::reports::{self, J};
use super::*;
use serde_json::{json, Value};
use std::{collections::HashMap, future::Future, pin::Pin};

/// The operation the controller planned, sent to the app with the request.
pub(super) const OPERATION: &str = "x-controller-phone-operation";
/// The node the app let in: `encodeURIComponent(JSON.stringify({id,name,os}))`.
pub(super) const NODE: &str = "x-controller-phone-node";
const PREFIX: &str = "/api/v1";
/// handle.ts `MAX_BODY_BYTES`: a larger body is the app's 413, never read here.
pub(super) const MAX_BODY: usize = 16 * 1024;

/// `catalog/phone.json`, as handle.ts matches it: method, route under the
/// prefix, the operations its body selects among (a test holds them equal).
const ROUTES: &[(&str, &str, &[&str])] = &[
    ("GET", "/me", &["identity.me"]),
    ("GET", "/overview", &["overview"]),
    ("GET", "/alerts", &["alerts.recent"]),
    ("GET", "/errors", &["errors.summary"]),
    ("GET", "/logs", &["logs.search"]),
    ("GET", "/updates", &["updates.pending"]),
    ("GET", "/updates/status", &["updates.status"]),
    ("GET", "/updates/changelog", &["updates.changelog"]),
    (
        "POST",
        "/updates/queue",
        &[
            "updates.queue_add",
            "updates.queue_remove",
            "updates.queue_clear",
        ],
    ),
    (
        "POST",
        "/updates/run",
        &["updates.queue_run", "image.update"],
    ),
    ("POST", "/updates/engine", &["engine.update"]),
    ("POST", "/updates/claude-code", &["claude_code.update"]),
    ("GET", "/apply", &["apply.preview"]),
    ("POST", "/apply", &["apply"]),
    ("POST", "/apply/discard", &["apply.discard"]),
    ("GET", "/machines", &["machine.list"]),
    ("GET", "/machines/:id", &["machine.detail"]),
    ("POST", "/machines/:id/command", &["machine.command"]),
    ("GET", "/claude", &["claude.state"]),
    ("POST", "/claude/restart", &["claude.restart"]),
    ("POST", "/claude/session", &["claude.session"]),
    ("GET", "/claude/action", &["claude.action"]),
    ("GET", "/apps", &["apps.list"]),
];

/// The operations this side answers (`catalog/rust-phone.json`, a test holds
/// them equal): every route but `/logs` and `/errors`, which already read
/// through the controller's private reader (`daily/diagnostics.rs`) on every
/// owner. The writes run the executors the MCP tools run (`mcp/writes.rs`),
/// under the actor the app named, in the app's words.
pub(super) const HANDLED: &[&str] = &[
    "alerts.recent",
    "apply",
    "apply.discard",
    "apply.preview",
    "apps.list",
    "claude.action",
    "claude.restart",
    "claude.session",
    "claude.state",
    "claude_code.update",
    "engine.update",
    "identity.me",
    "image.update",
    "machine.command",
    "machine.detail",
    "machine.list",
    "overview",
    "updates.changelog",
    "updates.pending",
    "updates.queue_add",
    "updates.queue_clear",
    "updates.queue_remove",
    "updates.queue_run",
    "updates.status",
];

/// Whether `phone.<operation>` has a handler here.
pub(super) fn handler(operation: &str) -> bool {
    HANDLED.contains(&operation)
}

/// A request the controller answers or compares.
pub(super) struct Call {
    pub(super) op: &'static str,
    params: Vec<(String, String)>,
    query: Vec<(String, String)>,
    body: Value,
}

pub(super) enum Plan {
    Legacy,
    Rust(Call),
    Compare(Call),
}

/// The route a method and path name, with its `:name` segments.
fn matched(method: &str, path: &str) -> Option<(usize, Vec<(String, String)>)> {
    let rest = path.strip_prefix(PREFIX).filter(|r| r.starts_with('/'))?;
    let got: Vec<&str> = rest.split('/').collect();
    ROUTES.iter().enumerate().find_map(|(i, (m, route, _))| {
        if *m != method {
            return None;
        }
        let want: Vec<&str> = route.split('/').collect();
        if want.len() != got.len() {
            return None;
        }
        let mut params = Vec::new();
        for (w, g) in want.iter().zip(&got) {
            match w.strip_prefix(':') {
                Some(name) if !g.is_empty() => params.push((name.to_owned(), (*g).to_owned())),
                Some(_) => return None,
                None if w != g => return None,
                None => {}
            }
        }
        Some((i, params))
    })
}

/// The operation a body selects on a multiplexed route, as handle.ts's
/// `operation` does; None when the body is not one the app would accept.
fn selected(ops: &'static [&'static str], body: &Value) -> Option<&'static str> {
    match ops {
        [one] => Some(one),
        ["updates.queue_add", remove, clear] => {
            let o = body.as_object()?;
            Some(if o.contains_key("add") {
                "updates.queue_add"
            } else if o.contains_key("remove") {
                remove
            } else {
                clear
            })
        }
        ["updates.queue_run", image] => {
            let o = body.as_object()?;
            Some(if o.contains_key("targets") {
                image
            } else {
                "updates.queue_run"
            })
        }
        _ => None,
    }
}

/// Whether the request is the phone API's.
pub(super) fn endpoint(method: &hyper::Method, path: &str) -> bool {
    matches!(*method, hyper::Method::GET | hyper::Method::POST) && path.starts_with("/api/v1/")
}

/// Who serves this request. Anything this side cannot read the way the app
/// does (an unknown route, a body the app will refuse) stays the app's.
pub(super) fn plan(
    catalog: &Catalog,
    method: &hyper::Method,
    path: &str,
    query: Option<&str>,
    body: &[u8],
) -> Plan {
    let Some((i, params)) = matched(method.as_str(), path) else {
        return Plan::Legacy;
    };
    let (m, route, ops) = ROUTES[i];
    let body = if m == "POST" {
        if body.len() > MAX_BODY {
            return Plan::Legacy;
        }
        if body.is_empty() {
            json!({})
        } else {
            match std::str::from_utf8(body)
                .ok()
                .and_then(|t| serde_json::from_str(t).ok())
            {
                Some(v) => v,
                None => return Plan::Legacy,
            }
        }
    } else {
        json!({})
    };
    let Some(op) = selected(ops, &body) else {
        return Plan::Legacy;
    };
    let whole = format!("{PREFIX}{route}");
    let owner = catalog.phone_owner(m, &whole, op);
    let Ok(query) = query_of(query.unwrap_or_default()) else {
        return Plan::Legacy;
    };
    let call = Call {
        op,
        params,
        query,
        body,
    };
    match owner {
        Some(Owner::Rust) if handler(op) => Plan::Rust(call),
        Some(Owner::Compare) if handler(op) && m == "GET" => Plan::Compare(call),
        _ => Plan::Legacy,
    }
}

/// `URLSearchParams`: `+` is a space, `%XX` an octet; a malformed escape
/// stays as written. The name when one repeats (a `bad_request`).
fn query_of(raw: &str) -> Result<Vec<(String, String)>, String> {
    let mut out: Vec<(String, String)> = Vec::new();
    for pair in raw.split('&').filter(|p| !p.is_empty()) {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        let (k, v) = (form_decoded(k), form_decoded(v));
        if out.iter().any(|(n, _)| *n == k) {
            return Err(k);
        }
        out.push((k, v));
    }
    Ok(out)
}
fn form_decoded(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < b.len() && hex(b[i + 1]).is_some() && hex(b[i + 2]).is_some() => {
                out.push(hex(b[i + 1]).unwrap() * 16 + hex(b[i + 2]).unwrap());
                i += 3;
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}
fn hex(c: u8) -> Option<u8> {
    (c as char).to_digit(16).map(|d| d as u8)
}
/// `decodeURIComponent`, exactly; None if malformed.
fn uri_decoded(text: &str) -> Option<String> {
    let b = text.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let (h, l) = (hex(*b.get(i + 1)?)?, hex(*b.get(i + 2)?)?);
            out.push(h * 16 + l);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// The node the app let in, as its route sees it (`NodeIdentity`).
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct Who {
    id: String,
    name: String,
    os: String,
}
fn who(headers: &hyper::HeaderMap) -> Option<Who> {
    if headers.get_all(NODE).iter().count() != 1 {
        return None;
    }
    let raw = uri_decoded(headers.get(NODE)?.to_str().ok()?)?;
    serde_json::from_str(&raw).ok()
}

// ── the envelope ────────────────────────────────────────────────────────────

/// A refusal in the app's envelope (`ApiFail`).
#[derive(Debug, PartialEq)]
pub(super) struct Fail {
    code: &'static str,
    message: String,
}
impl Fail {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
    fn status(&self) -> StatusCode {
        match self.code {
            "unauthorized" => StatusCode::UNAUTHORIZED,
            "not_found" => StatusCode::NOT_FOUND,
            "bad_request" => StatusCode::BAD_REQUEST,
            "refused" => StatusCode::CONFLICT,
            "unavailable" => StatusCode::SERVICE_UNAVAILABLE,
            _ => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }
    /// A shared operation that could not produce its value. The app answers
    /// a thrown error as `internal` with its message; the controller's
    /// handlers keep theirs to the log, so the sentence is this one.
    fn failed() -> Self {
        Self::new("internal", "the controller could not answer this request")
    }
    /// A controller operation that failed. The app answers the controller's
    /// own failures as `unavailable` (503, which the phone retries), or
    /// `refused` for the codes that are an answer; the handlers keep their
    /// code to the log, so this side answers `unavailable` with this sentence.
    fn unanswered() -> Self {
        Self::new(
            "unavailable",
            "the controller could not answer this request",
        )
    }
    /// A `ControllerError` as the app's catch words it: `not_found` and
    /// `bad_request` as they are, the codes that are an answer as `refused`,
    /// the rest `unavailable`, the message prefixed.
    fn controller(code: &str, message: &str) -> Self {
        let code = match code {
            "not_found" => "not_found",
            "bad_request" => "bad_request",
            "unsupported" | "busy" | "forbidden" | "revoked" | "santree_off" | "refused"
            | "too_large" => "refused",
            _ => "unavailable",
        };
        Self::new(code, format!("the controller: {message}"))
    }
}

/// How a route answers what a flow threw: `orRefuse`'s `refused`, or the
/// catch-all's `internal`; both with `errorText`'s line.
#[derive(Clone, Copy)]
enum Thrown {
    Refused,
    Internal,
}
/// A write's flow in the app's words (`started`, `orRefuse` and the
/// catch): its value, its own refusal (`unavailable` stays so, the rest is
/// `refused`), a throw, or the controller's error.
fn worded(flow: Flow, thrown: Thrown) -> Result<J, Fail> {
    match flow {
        Flow::Value(v) => Ok(v),
        Flow::Refused(code, reason) if code == "unavailable" => {
            Err(Fail::new("unavailable", reason))
        }
        Flow::Refused(_, reason) | Flow::Changed(reason, _) => Err(Fail::new("refused", reason)),
        Flow::Threw(message) => Err(Fail::new(
            match thrown {
                Thrown::Refused => "refused",
                Thrown::Internal => "internal",
            },
            super::mcp::error_text(&message),
        )),
        Flow::Controller(code, message) => Err(Fail::controller(&code, &message)),
    }
}
fn s(text: &str) -> J {
    J::Str(text.encode_utf16().collect())
}
fn obj(fields: Vec<(&str, J)>) -> J {
    J::Obj(
        fields
            .into_iter()
            .map(|(k, v)| (k.encode_utf16().collect(), v))
            .collect(),
    )
}
fn get<'a>(v: &'a J, key: &str) -> Option<&'a J> {
    let J::Obj(fields) = v else { return None };
    let key: Vec<u16> = key.encode_utf16().collect();
    fields.iter().find(|(k, _)| *k == key).map(|(_, v)| v)
}
fn text(v: Option<&J>) -> Option<String> {
    match v {
        Some(J::Str(u)) => String::from_utf16(u).ok(),
        _ => None,
    }
}
/// `{ a: v.a, … }` in this order; a member `v` lacks is `undefined`, which
/// `JSON.stringify` leaves out.
fn pick(v: &J, keys: &[(&str, &str)]) -> Vec<(String, J)> {
    keys.iter()
        .filter_map(|(to, from)| get(v, from).map(|x| ((*to).to_owned(), x.clone())))
        .collect()
}
fn object(fields: Vec<(String, J)>) -> J {
    J::Obj(
        fields
            .into_iter()
            .map(|(k, v)| (k.encode_utf16().collect(), v))
            .collect(),
    )
}

/// The app's `HEADERS`.
fn respond(status: StatusCode, body: String) -> Response<Body> {
    let mut b = Response::builder()
        .status(status)
        .header(header::CACHE_CONTROL, "no-store")
        .header(header::CONTENT_TYPE, "application/json; charset=utf-8")
        .header(header::CONTENT_LENGTH, body.len());
    if status == StatusCode::UNAUTHORIZED {
        b = b.header(header::WWW_AUTHENTICATE, "Bearer realm=\"daedalus\"");
    }
    b.body(full(body))
        .unwrap_or_else(|_| refuse(StatusCode::INTERNAL_SERVER_ERROR))
}
/// The body the app sends for this outcome: `JSON.stringify(value)`, or
/// `{"error":{"code","message"}}`.
fn body_of(outcome: &Result<J, Fail>) -> (StatusCode, String) {
    match outcome {
        Ok(v) => (StatusCode::OK, reports::stringify(Some(v))),
        Err(f) => (
            f.status(),
            reports::stringify(Some(&obj(vec![(
                "error",
                obj(vec![("code", s(f.code)), ("message", s(&f.message))]),
            )]))),
        ),
    }
}

// ── serving and comparing ───────────────────────────────────────────────────

/// After an authorize-only request: the app's refusal passes through as
/// sent; only a 204 echoing this nonce once and naming the node runs the
/// operation, under the actor the app named for a write.
pub(super) async fn serve<S: Source>(
    src: &S,
    nonce: &str,
    call: Call,
    mut response: Response<Body>,
) -> Result<Response<Body>> {
    let unique = response.headers().get_all(AUTHORIZE_ONLY).iter().count() == 1;
    let echo = response.headers_mut().remove(AUTHORIZE_ONLY);
    let node = who(response.headers());
    response.headers_mut().remove(NODE);
    let status = response.status();
    if !status.is_success() && !status.is_informational() {
        return Ok(response);
    }
    let (Some(node), true, true) = (
        node,
        status == StatusCode::NO_CONTENT && unique,
        echo.is_some_and(|v| v == nonce),
    ) else {
        tracing::warn!(operation = call.op, %status, "phone authorize-only answer without its grant");
        return Ok(refuse(StatusCode::BAD_GATEWAY));
    };
    let grant = machine_writes::Grant::of(response.headers(), nonce);
    drop(response);
    let outcome = machine_writes::GRANT
        .scope(grant, answer(src, &call, &node))
        .await;
    let (status, body) = body_of(&outcome);
    Ok(respond(status, body))
}

/// At `both`: the app's 200 goes to the phone unchanged (less the node it
/// named for this side); the controller's own reply is computed after and
/// compared byte for byte, one verdict logged.
pub(super) async fn compare(
    ctx: operations::Context,
    call: Call,
    mut response: Response<Body>,
) -> Result<Response<Body>> {
    let node = who(response.headers());
    response.headers_mut().remove(NODE);
    if response.status() != StatusCode::OK
        || response.headers().contains_key(header::CONTENT_ENCODING)
    {
        return Ok(response);
    }
    let Some(node) = node else {
        return Ok(response);
    };
    let (parts, body) = response.into_parts();
    let Ok(Some(legacy)) = timeout(Duration::from_secs(20), read_reply(body)).await else {
        return Ok(refuse(StatusCode::BAD_GATEWAY));
    };
    tokio::spawn(judge(ctx, call, node, legacy.clone()));
    Ok(Response::from_parts(parts, full(legacy)))
}
/// The comparison itself, off the request, on the reply the app sent.
fn judge(
    ctx: operations::Context,
    call: Call,
    node: Who,
    legacy: Bytes,
) -> Pin<Box<dyn Future<Output = ()> + Send>> {
    Box::pin(async move {
        let id = format!("phone.{}", call.op);
        let live = Live(&ctx);
        let rust = timeout(Duration::from_secs(10), answer(&live, &call, &node)).await;
        let verdict = match &rust {
            Ok(outcome) => verdict(call.op, outcome, &legacy),
            Err(_) => "rust-failed",
        };
        crate::service::comparisons::record(&id, verdict);
        match (verdict, &rust) {
            ("match", _) => tracing::info!(operation = %id, verdict, "dispatch comparison"),
            ("mismatch", Ok(outcome)) => {
                let (_, body) = body_of(outcome);
                let at = operations::differences(body.as_bytes(), &legacy);
                tracing::warn!(operation = %id, verdict, at = %at, "dispatch comparison");
            }
            _ => tracing::warn!(operation = %id, verdict, "dispatch comparison"),
        }
    })
}
/// A comparison's verdict: the controller's reply against the app's 200.
fn verdict(op: &str, outcome: &Result<J, Fail>, legacy: &[u8]) -> &'static str {
    let (status, body) = body_of(outcome);
    let same = body.as_bytes() == legacy
        || (!clocked(op).is_empty() && unclocked(op, body.as_bytes()) == unclocked(op, legacy));
    if status == StatusCode::OK && same {
        "match"
    } else {
        "mismatch"
    }
}

/// The fields of a composed view the two sides read moments apart: a
/// clock (`Date.now()`, a release list's `checkedAt`, a watch's sample time)
/// or a live metric the app reads from Prometheus and the controller from
/// its own reader. Blanked on both before the bytes are compared, as
/// `nodes.rs` `masked_fields` does for the pages' reads; `[]` is every item.
fn clocked(op: &str) -> &'static [&'static [&'static str]] {
    match op {
        "machine.list" => &[
            &["machines", "[]", "lastSeenAgo"],
            &["machines", "[]", "lastSeenAt"],
        ],
        "machine.detail" => &[
            &["machine", "lastSeenAgo"],
            &["machine", "lastSeenAt"],
            &["cpuSpark"],
            &["host", "cpuPct"],
            &["host", "cpuSpark"],
            &["host", "load"],
            &["host", "uptimeSeconds"],
            &["host", "temps"],
            &["host", "pressure"],
            &["memory", "usedBytes"],
            &["memory", "availableBytes"],
            &["memory", "arcBytes"],
            &["memory", "swapUsedBytes"],
            &["osReleases", "checkedAt"],
            &["device", "accessories", "[]", "at"],
            &["device", "accessories", "[]", "osReleases", "checkedAt"],
            &["accessory", "at"],
            &["accessory", "osReleases", "checkedAt"],
        ],
        "overview" => &[
            &["at"],
            &["host", "cpuPct"],
            &["host", "cpuSpark"],
            &["host", "load"],
            &["host", "uptimeSeconds"],
            &["host", "temps"],
            &["host", "pressure"],
            &["memory", "usedBytes"],
            &["memory", "availableBytes"],
            &["memory", "arcBytes"],
            &["memory", "swapUsedBytes"],
        ],
        _ => &[],
    }
}
fn unclocked(op: &str, body: &[u8]) -> Option<String> {
    let mut v = reports::parse(std::str::from_utf8(body).ok()?)?;
    for path in clocked(op) {
        blank(&mut v, path);
    }
    Some(reports::stringify(Some(&v)))
}
fn blank(v: &mut J, path: &[&str]) {
    let Some((head, rest)) = path.split_first() else {
        *v = J::Null;
        return;
    };
    match v {
        J::Arr(items) if *head == "[]" => items.iter_mut().for_each(|x| blank(x, rest)),
        J::Obj(fields) => {
            let key: Vec<u16> = head.encode_utf16().collect();
            if let Some((_, x)) = fields.iter_mut().find(|(k, _)| *k == key) {
                blank(x, rest);
            }
        }
        _ => {}
    }
}

// ── the sources ─────────────────────────────────────────────────────────────

type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;
/// `pendingUpdates` and the queue, or the sentence a moving queue answers.
type Pending = Result<Result<(J, J), String>, Fail>;

/// What a route reads: the shared operations, as the browser handler and
/// the MCP tool of the same name answer them. The fixture tests feed the
/// same values to the app's handler and to this one.
pub(super) trait Source: Sync {
    /// An MCP tool's value (the same reader the tool answers from). A tool's
    /// refusal is the app's thrown error: `internal`, in its words.
    fn tool<'a>(&'a self, name: &'a str, args: J) -> Fut<'a, Result<J, Fail>>;
    /// A browser operation's value (its Rust handler, as the page reads it).
    fn op<'a>(&'a self, id: &'a str, input: Value) -> Fut<'a, Result<J, Fail>>;
    /// `pendingUpdates` and the queue, keeping no observation; `Err` is the
    /// sentence a moving queue answers with.
    fn pending(&self) -> Fut<'_, Pending>;
    /// `export/site.json`'s hostname, empty without one.
    fn hostname(&self) -> Fut<'_, String>;
    /// `repoFacts()`'s engine rev.
    fn engine_rev(&self) -> Option<String>;
    /// The controller's own API (`ctx.controller.call`): its value, or the
    /// code and sentence it refused with.
    fn api<'a>(&'a self, method: &'a str) -> Fut<'a, Result<J, Refusal>>;
    /// The box's vitals, as System › Host and Memory fill them.
    fn vitals(&self, which: Vitals) -> Fut<'_, Result<J, Fail>>;
    /// An approved node's processor over six hours (`machine.cpu.history`).
    fn node_cpu<'a>(&'a self, id: &'a str) -> Fut<'a, J>;
    /// Claude Code's gap at this version (`claudeGap`), `null` without one.
    fn claude_gap(&self, installed: Option<String>) -> Fut<'_, J>;
    /// `Date.now()`.
    fn now_ms(&self) -> f64;
    /// A write's flow (`mcp/writes.rs`, the executor its MCP tool runs),
    /// under the actor the app named: `apply` (`digest`), `image.update` (`targets`,
    /// `confirm`), `updates.queue_add` (`container`, `toTag`, `typed`),
    /// `updates.queue_remove` (`container`), `updates.queue_clear`,
    /// `updates.queue_run`, `engine.update`, `claude_code.update`.
    fn flow<'a>(&'a self, op: &'a str, input: J) -> Fut<'a, Result<Flow, Fail>>;
    /// `pendingApply` with the controller as the planner: `{changed,
    /// digest, status}`, or the controller's refusal.
    fn apply_bar(&self) -> Fut<'_, Result<J, Refusal>>;
    /// The digest of the plan each device was last shown, by node id.
    fn shown(&self) -> &std::sync::Mutex<HashMap<String, String>>;
    /// `loadAlerts`' three counts: `{firing, pending, active}`.
    fn alert_counts(&self) -> Fut<'_, Result<J, Fail>>;
    /// `errorSummary(ctx, hours, { samples: false }).content`.
    fn error_counts(&self, hours: u64) -> Fut<'_, Result<J, Fail>>;
}

/// How a controller call failed: its code (snake_case) and sentence, or no
/// answer at all.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Refusal {
    Code(String, String),
    Failed,
}

/// Which of the box's vitals a page reads.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Vitals {
    Host,
    Memory,
}

/// The controller's own readers.
pub(super) struct Live<'a>(pub(super) &'a operations::Context);

impl Source for Live<'_> {
    fn tool<'a>(&'a self, name: &'a str, args: J) -> Fut<'a, Result<J, Fail>> {
        Box::pin(async move {
            let run = super::mcp::handler(name).ok_or_else(Fail::failed)?;
            let out = run(self.0, args, false).await.map_err(|_| Fail::failed())?;
            let text = out
                .content
                .iter()
                .find_map(|c| match c {
                    super::mcp::Content::Text(t) => Some(t.clone()),
                    _ => None,
                })
                .ok_or_else(Fail::failed)?;
            if out.error {
                return Err(Fail::new("internal", text));
            }
            reports::parse(&text).ok_or_else(Fail::failed)
        })
    }
    fn op<'a>(&'a self, id: &'a str, input: Value) -> Fut<'a, Result<J, Fail>> {
        Box::pin(async move {
            let handler = operations::handler(id).ok_or_else(Fail::failed)?;
            let raw = handler(self.0, input)
                .await
                .map_err(|_| Fail::unanswered())?;
            reports::parse(raw.get()).ok_or_else(Fail::failed)
        })
    }
    fn pending(&self) -> Fut<'_, Pending> {
        Box::pin(async move {
            super::mcp::for_phone(self.0)
                .await
                .map_err(|_| Fail::failed())
        })
    }
    fn hostname(&self) -> Fut<'_, String> {
        Box::pin(async move {
            match &self.0.export {
                Some(dir) => super::feeds::snapshot(&dir.join("site.json"), Some(&[1.0]), |v| {
                    Some(v?.get("hostname")?.as_str()?.to_owned())
                })
                .await
                .unwrap_or_default(),
                None => String::new(),
            }
        })
    }
    fn engine_rev(&self) -> Option<String> {
        std::env::var_os("DAEDALUS_DEPLOY_REPO_FACTS")
            .and_then(|p| engine_rev(std::path::Path::new(&p), chrono::Utc::now()))
    }
    fn api<'a>(&'a self, method: &'a str) -> Fut<'a, Result<J, Refusal>> {
        Box::pin(async move {
            use crate::api::wire::ApiRequest;
            let request = match method {
                "system.info" => ApiRequest::SystemInfo,
                "claude.status" => ApiRequest::ClaudeStatus,
                "claude.roster" => ApiRequest::ClaudeRoster,
                _ => return Err(Refusal::Failed),
            };
            match super::machines::call(request).await {
                Ok(Ok(raw)) => reports::parse(raw.get()).ok_or(Refusal::Failed),
                Ok(Err(e)) => {
                    let code = serde_json::to_value(e.code)
                        .ok()
                        .and_then(|c| c.as_str().map(str::to_owned))
                        .ok_or(Refusal::Failed)?;
                    Err(Refusal::Code(code, e.msg))
                }
                Err(_) => Err(Refusal::Failed),
            }
        })
    }
    fn vitals(&self, which: Vitals) -> Fut<'_, Result<J, Fail>> {
        Box::pin(async move {
            let time = daedalus_queries::Daily::now(chrono::Utc::now().timestamp() as u64)
                .ok_or_else(Fail::failed)?;
            let data = match which {
                Vitals::Host => super::daily::host_vitals(time).await,
                Vitals::Memory => super::daily::memory_vitals(time).await,
            }
            .map_err(|_| Fail::failed())?;
            let data = reports::parse(&data.to_string()).ok_or_else(Fail::failed)?;
            Ok(match which {
                Vitals::Host => {
                    let facts = self.failed_units().await;
                    views::host_section(&data, facts)
                }
                Vitals::Memory => views::memory_section(&data),
            })
        })
    }
    fn node_cpu<'a>(&'a self, id: &'a str) -> Fut<'a, J> {
        Box::pin(async move {
            let Some(time) = daedalus_queries::Daily::now(chrono::Utc::now().timestamp() as u64)
            else {
                return J::Arr(vec![]);
            };
            let spark = super::daily::node_cpu(id, time).await;
            reports::parse(&spark.to_string()).unwrap_or(J::Arr(vec![]))
        })
    }
    fn claude_gap(&self, installed: Option<String>) -> Fut<'_, J> {
        Box::pin(async move {
            let Ok(gap) = super::daily::inputs::release_gap("claude-code", installed).await else {
                return J::Null;
            };
            if gap["latest"].is_null() {
                return J::Null;
            }
            let Some(behind) = gap["behind"].as_array() else {
                return J::Null;
            };
            let view = json!({"installed": gap["installed"], "latest": gap["latest"], "behind": behind.len()});
            reports::parse(&view.to_string()).unwrap_or(J::Null)
        })
    }
    fn now_ms(&self) -> f64 {
        chrono::Utc::now().timestamp_millis() as f64
    }
    fn flow<'a>(&'a self, op: &'a str, input: J) -> Fut<'a, Result<Flow, Fail>> {
        Box::pin(async move {
            use super::mcp as w;
            // Every phone write names its node; no flow runs without one.
            let actor = w::phone_actor().map_err(|_| Fail::unanswered())?;
            let ctx = self.0;
            let field = |k: &str| text(get(&input, k));
            let ran = match op {
                "apply" => {
                    let digest = field("digest").ok_or_else(Fail::failed)?;
                    w::apply_flow(ctx, actor, digest).await
                }
                "image.update" => {
                    let targets = match get(&input, "targets") {
                        Some(J::Arr(t)) => t
                            .iter()
                            .map(|t| Some((text(get(t, "container"))?, text(get(t, "toTag")))))
                            .collect::<Option<Vec<_>>>()
                            .ok_or_else(Fail::failed)?,
                        _ => return Err(Fail::failed()),
                    };
                    let confirm = match get(&input, "confirm") {
                        Some(J::Arr(c)) => c.iter().filter_map(|t| text(Some(t))).collect(),
                        _ => vec![],
                    };
                    w::image_flow(ctx, targets, confirm, actor).await
                }
                "updates.queue_add" => {
                    let container = field("container").ok_or_else(Fail::failed)?;
                    let typed = field("typed").unwrap_or_default();
                    w::enqueue(ctx, container, field("toTag"), typed).await
                }
                "updates.queue_remove" => {
                    let container = field("container").ok_or_else(Fail::failed)?;
                    w::unqueue(ctx, container).await
                }
                "updates.queue_clear" => w::clear(ctx).await,
                "updates.queue_run" => w::run_queue(ctx, actor).await,
                "engine.update" => w::pin_flow(PinRun::Engine, actor).await,
                "claude_code.update" => w::pin_flow(PinRun::ClaudeCode, actor).await,
                _ => return Err(Fail::failed()),
            };
            ran.map_err(|_| Fail::unanswered())
        })
    }
    fn apply_bar(&self) -> Fut<'_, Result<J, Refusal>> {
        Box::pin(async move {
            use crate::api::wire::ApiRequest;
            // `applyByController()`: the legacy planner's changes are the
            // app's own (`currentChanges`), never read here.
            let owner = match &self.0.export {
                Some(dir) => super::feeds::snapshot(&dir.join("apply.json"), Some(&[1.0]), |v| {
                    Some(v?.get("owner")?.as_str()? == "rust")
                })
                .await
                .unwrap_or(false),
                None => false,
            };
            if !owner {
                return Err(Refusal::Failed);
            }
            let (preview, status) = tokio::join!(
                super::machines::call(ApiRequest::ApplyPreview),
                super::deploy::reads::apply_status(),
            );
            let preview = match preview {
                Ok(Ok(raw)) => reports::parse(raw.get()).ok_or(Refusal::Failed)?,
                Ok(Err(e)) => {
                    let code = serde_json::to_value(e.code)
                        .ok()
                        .and_then(|c| c.as_str().map(str::to_owned))
                        .ok_or(Refusal::Failed)?;
                    return Err(Refusal::Code(code, e.msg));
                }
                Err(_) => return Err(Refusal::Failed),
            };
            let status = reports::parse(&status.compact()).ok_or(Refusal::Failed)?;
            Ok(obj(vec![
                (
                    "changed",
                    get(&preview, "changed").cloned().ok_or(Refusal::Failed)?,
                ),
                (
                    "digest",
                    get(&preview, "digest").cloned().ok_or(Refusal::Failed)?,
                ),
                ("status", status),
            ]))
        })
    }
    fn shown(&self) -> &std::sync::Mutex<HashMap<String, String>> {
        static SHOWN: std::sync::LazyLock<std::sync::Mutex<HashMap<String, String>>> =
            std::sync::LazyLock::new(Default::default);
        &SHOWN
    }
    fn alert_counts(&self) -> Fut<'_, Result<J, Fail>> {
        Box::pin(async move { Ok(super::mcp::alert_counts().await) })
    }
    fn error_counts(&self, hours: u64) -> Fut<'_, Result<J, Fail>> {
        Box::pin(async move {
            let reset = super::mcp::reset().unwrap_or_default();
            let view = super::daily::diagnostics::error_counts(hours, &reset)
                .await
                .ok_or_else(Fail::failed)?;
            reports::parse(&view["content"].to_string()).ok_or_else(Fail::failed)
        })
    }
}

impl Live<'_> {
    /// The host snapshot's failed units (`hostFacts().failedUnits`), none
    /// without a snapshot (`NO_FACTS`).
    async fn failed_units(&self) -> J {
        let Some(path) = std::env::var_os("DAEDALUS_CONTROLLER_HOST_FACTS") else {
            return J::Arr(vec![]);
        };
        let facts = super::feeds::snapshot(
            std::path::Path::new(&path),
            None,
            super::nodes::head::facts_of,
        )
        .await;
        match facts.as_ref().and_then(|f| get(f, "failedUnits")) {
            Some(units @ J::Arr(_)) => units.clone(),
            _ => J::Arr(vec![]),
        }
    }
}

// ── the routes ──────────────────────────────────────────────────────────────

/// The reply the app's route gives for this request, from the operation the
/// page and the MCP tool share.
pub(super) fn answer<'a>(
    src: &'a dyn Source,
    call: &'a Call,
    node: &'a Who,
) -> Fut<'a, Result<J, Fail>> {
    Box::pin(async move { routed(src, call, node).await })
}
async fn routed(src: &dyn Source, call: &Call, node: &Who) -> Result<J, Fail> {
    match call.op {
        "identity.me" => Ok(me(src, node).await),
        "alerts.recent" => alerts(src, call).await,
        "updates.status" => Ok(status_of(&src.tool("updates.status", obj(vec![])).await?)),
        "updates.pending" => updates(src).await,
        "updates.changelog" => {
            let container = query(call, "container").ok_or_else(Fail::failed)?;
            src.tool("updates.changelog", obj(vec![("container", s(&container))]))
                .await
        }
        "apps.list" => Ok(apps_of(&src.tool("apps.list", obj(vec![])).await?)),
        "claude.action" => {
            let machine = query(call, "machine").unwrap_or_else(|| "box".into());
            let request = query(call, "request").ok_or_else(Fail::failed)?;
            let node = if machine == "box" {
                Value::Null
            } else {
                json!(machine)
            };
            let outcome = src
                .op("claude.action", json!({"node": node, "request": request}))
                .await?;
            Ok(obj(vec![("outcome", outcome)]))
        }
        "apply.discard" => discard_of(src.op("apply.discard", Value::Null).await?),
        "machine.command" => command(src, call).await,
        "claude.restart" => restart(src, call).await,
        "claude.session" => session(src, call).await,
        "machine.list" => views::machines(src, node).await,
        "machine.detail" => {
            let id = param(call, "id").unwrap_or_default();
            views::machine_detail(src, &id, node).await
        }
        "claude.state" => views::claude(src).await,
        "overview" => views::overview(src, hours(call)?).await,
        // The installed app sends no digest with its Apply (ios/docs/api.md),
        // so what this device was last shown is kept here and stands for it.
        // Lost with the process: the Apply is then refused until the app has
        // read the list again, which it does right after any refusal.
        "apply.preview" => {
            let bar = src.apply_bar().await.map_err(|r| match r {
                Refusal::Code(code, message) => Fail::controller(&code, &message),
                Refusal::Failed => Fail::failed(),
            })?;
            let digest = text(get(&bar, "digest")).unwrap_or_default();
            shown(src).insert(node.id.clone(), digest);
            reply(&bar, &[("changed", "changed"), ("status", "status")])
        }
        "apply" => {
            let digest = shown(src).get(&node.id).cloned();
            let digest = digest.ok_or_else(|| Fail::new("refused", NOT_SHOWN))?;
            let input = obj(vec![("digest", s(&digest))]);
            let v = worded(src.flow("apply", input).await?, Thrown::Internal)?;
            reply(&v, &[("id", "id"), ("changed", "changed")])
        }
        "image.update" => {
            let targets = call.body["targets"]
                .as_array()
                .ok_or_else(Fail::failed)?
                .iter()
                .map(|t| {
                    let mut f = vec![("container", s(t["container"].as_str()?))];
                    if let Some(tag) = t["toTag"].as_str() {
                        f.push(("toTag", s(tag)));
                    }
                    Some(obj(f))
                })
                .collect::<Option<Vec<_>>>()
                .ok_or_else(Fail::failed)?;
            let confirm = call.body["confirm"]
                .as_array()
                .map(|c| c.iter().filter_map(|t| t.as_str().map(s)).collect())
                .unwrap_or_default();
            let input = obj(vec![
                ("targets", J::Arr(targets)),
                ("confirm", J::Arr(confirm)),
            ]);
            let v = worded(src.flow("image.update", input).await?, Thrown::Internal)?;
            reply(&v, &[("id", "id"), ("targets", "targets")])
        }
        "updates.queue_run" => {
            let v = worded(src.flow(call.op, obj(vec![])).await?, Thrown::Refused)?;
            reply(&v, &[("id", "id"), ("targets", "targets")])
        }
        "engine.update" | "claude_code.update" => {
            let v = worded(src.flow(call.op, obj(vec![])).await?, Thrown::Internal)?;
            reply(&v, &[("id", "id")])
        }
        "updates.queue_add" => {
            let add = &call.body["add"];
            let container = add["container"].as_str().ok_or_else(Fail::failed)?;
            let input = obj(vec![
                ("container", s(container)),
                ("toTag", add["toTag"].as_str().map_or(J::Null, s)),
                ("typed", s(add["confirm"].as_str().unwrap_or_default())),
            ]);
            let queue = worded(src.flow(call.op, input).await?, Thrown::Refused)?;
            Ok(obj(vec![("queue", queue)]))
        }
        "updates.queue_remove" => {
            let container = call.body["remove"].as_str().ok_or_else(Fail::failed)?;
            let input = obj(vec![("container", s(container))]);
            let queue = worded(src.flow(call.op, input).await?, Thrown::Internal)?;
            Ok(obj(vec![("queue", queue)]))
        }
        "updates.queue_clear" => {
            let queue = worded(src.flow(call.op, obj(vec![])).await?, Thrown::Internal)?;
            Ok(obj(vec![("queue", queue)]))
        }
        _ => Err(Fail::failed()),
    }
}

const NOT_SHOWN: &str =
    "This device has not loaded what an Apply would change. Nothing was applied: reload, then apply again.";
fn shown(src: &dyn Source) -> std::sync::MutexGuard<'_, HashMap<String, String>> {
    src.shown().lock().unwrap_or_else(|e| e.into_inner())
}

fn query(call: &Call, name: &str) -> Option<String> {
    call.query
        .iter()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v.clone())
}
fn param(call: &Call, name: &str) -> Option<String> {
    call.params
        .iter()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v.clone())
}

/// A started flow's reply: these members of its value, every one of them
/// present (`{ id: o.id, … }`).
fn reply(v: &J, keys: &[(&str, &str)]) -> Result<J, Fail> {
    let fields = pick(v, keys);
    if fields.len() != keys.len() {
        return Err(Fail::failed());
    }
    Ok(object(fields))
}

/// `GET /me`: who the app let in, the box's name and its engine.
async fn me(src: &dyn Source, node: &Who) -> J {
    let hostname = src.hostname().await;
    let rev = src.engine_rev();
    obj(vec![
        (
            "node",
            obj(vec![
                ("id", s(&node.id)),
                ("name", s(&node.name)),
                ("os", s(&node.os)),
            ]),
        ),
        (
            "box",
            obj(vec![
                ("hostname", s(&hostname)),
                ("engineRev", rev.as_deref().map_or(J::Null, s)),
            ]),
        ),
        ("api", J::Num(1.0)),
    ])
}
/// `repoFacts()`'s engine rev when the facts are available and not stale
/// (`maxAgeMs` 15 minutes; schema 7 or 8; the envelope's `generatedAt`, the
/// file's mtime without one).
fn engine_rev(path: &std::path::Path, now: chrono::DateTime<chrono::Utc>) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    if meta.len() > 8 << 20 {
        return None;
    }
    let doc: Value = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    let (data, at) = if doc.get("daedalusExport").is_some() {
        let v = doc.get("schemaVersion")?.as_f64()?;
        if v != 7.0 && v != 8.0 {
            return None;
        }
        let at = match doc.get("generatedAt") {
            Some(Value::String(g)) => chrono::DateTime::parse_from_rfc3339(g)
                .ok()?
                .with_timezone(&chrono::Utc),
            None => meta.modified().ok()?.into(),
            Some(_) => return None,
        };
        (doc.get("data")?.clone(), at)
    } else {
        (doc, meta.modified().ok()?.into())
    };
    if (now - at).num_milliseconds() > 15 * 60_000 {
        return None;
    }
    data.get("engine")?.get("rev")?.as_str().map(str::to_owned)
}

/// `GET /alerts`: `recentAlerts` less the relay's mail.
async fn alerts(src: &dyn Source, call: &Call) -> Result<J, Fail> {
    let hours = hours(call)?;
    let a = src
        .tool("alerts.recent", obj(vec![("hours", J::Num(hours))]))
        .await?;
    let mut fields = vec![("hours".to_owned(), J::Num(hours))];
    fields.extend(pick(
        &a,
        &[
            ("firing", "firing"),
            ("pending", "pending"),
            ("active", "active"),
            ("firedRecently", "firedRecently"),
        ],
    ));
    Ok(object(fields))
}
/// handle.ts `hours`: an integer 1–168, 24 by default (the app checked it).
fn hours(call: &Call) -> Result<f64, Fail> {
    match query(call, "hours") {
        None => Ok(24.0),
        Some(h) => number(&h)
            .filter(|n| n.fract() == 0.0 && (1.0..=168.0).contains(n))
            .ok_or_else(Fail::failed),
    }
}
/// `Number(text)` for the forms a query can carry: decimal, or `0x`/`0o`/`0b`.
fn number(text: &str) -> Option<f64> {
    let t = text.trim();
    for (prefix, radix) in [
        ("0x", 16),
        ("0X", 16),
        ("0o", 8),
        ("0O", 8),
        ("0b", 2),
        ("0B", 2),
    ] {
        if let Some(digits) = t.strip_prefix(prefix) {
            return u64::from_str_radix(digits, radix).ok().map(|n| n as f64);
        }
    }
    if t.is_empty() || t.contains(|c: char| c.is_ascii_alphabetic() && c != 'e' && c != 'E') {
        return None;
    }
    t.parse::<f64>().ok()
}

/// `updatesStatus`: the update status less the versions and the runs.
fn status_of(v: &J) -> J {
    object(pick(
        v,
        &[
            ("images", "images"),
            ("engine", "engine"),
            ("claudeCode", "claudeCode"),
        ],
    ))
}

/// `GET /updates`: what is behind, the queue and how the runs stand.
async fn updates(src: &dyn Source) -> Result<J, Fail> {
    let (pending, status) = tokio::join!(src.pending(), src.tool("updates.status", obj(vec![])));
    let (p, queue) = pending?.map_err(|why| Fail::new("internal", why))?;
    let mut fields = pick(
        &p,
        &[
            ("checkedAt", "checkedAt"),
            ("probeMissing", "probeMissing"),
            ("behind", "behind"),
            ("images", "images"),
            ("engine", "engine"),
            ("claudeCode", "claudeCode"),
        ],
    );
    fields.push(("queue".into(), queue));
    fields.push(("status".into(), status_of(&status?)));
    Ok(object(fields))
}

/// views.ts `apps`: each app as the phone's list shows it.
fn apps_of(list: &J) -> J {
    let rows = match get(list, "apps") {
        Some(J::Arr(rows)) => rows.clone(),
        _ => vec![],
    };
    let none = J::Null;
    let rows = rows
        .iter()
        .map(|a| {
            let status = get(a, "status").unwrap_or(&none);
            let mut f = pick(
                a,
                &[
                    ("name", "name"),
                    ("stage", "stage"),
                    ("hostname", "hostname"),
                ],
            );
            f.push((
                "description".into(),
                get(a, "description").cloned().unwrap_or(J::Null),
            ));
            f.extend(pick(
                status,
                &[
                    ("state", "state"),
                    ("containerUp", "containerUp"),
                    ("healthy", "healthy"),
                ],
            ));
            f.extend(pick(
                a,
                &[
                    ("isNew", "isNew"),
                    ("drift", "drift"),
                    ("lastDeploy", "deployed"),
                ],
            ));
            object(f)
        })
        .collect();
    obj(vec![("apps", J::Arr(rows))])
}

/// `discardChanges`'s outcome: its value, or its sentence as `refused`.
fn discard_of(o: J) -> Result<J, Fail> {
    match get(&o, "ok") {
        Some(J::Bool(true)) => get(&o, "value").cloned().ok_or_else(Fail::failed),
        Some(J::Bool(false)) => Err(Fail::new(
            "refused",
            text(get(&o, "reason")).unwrap_or_default(),
        )),
        _ => Err(Fail::failed()),
    }
}

/// `nodeById`: the machine row an id names, in any state.
async fn machine(src: &dyn Source, id: &str) -> Result<Option<J>, Fail> {
    let list = src.op("machine.list", Value::Null).await?;
    let Some(J::Arr(rows)) = get(&list, "machines") else {
        return Err(Fail::failed());
    };
    Ok(rows.iter().find_map(|m| {
        let node = get(m, "node")?;
        (text(get(node, "id")).as_deref() == Some(id)).then(|| node.clone())
    }))
}
fn light(os: &str) -> bool {
    os == "ios" || os == "ipados"
}
fn kind(os: &str) -> &'static str {
    if os == "ipados" {
        "iPad"
    } else {
        "iPhone"
    }
}
fn accessory(id: &str) -> bool {
    id.strip_suffix(".watch")
        .is_some_and(|p| p.len() == 16 && p.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f')))
}

/// `sendNodeCommand`: no such machine, a phone, or the controller's answer.
async fn send(src: &dyn Source, id: &str, command: &str) -> Result<J, Fail> {
    let Some(row) = machine(src, id).await? else {
        return Err(Fail::new("not_found", "No such machine."));
    };
    let os = text(get(&row, "os")).unwrap_or_default();
    if light(&os) {
        return Err(Fail::new(
            "refused",
            format!("An {} takes no commands from the box.", kind(&os)),
        ));
    }
    src.op("machine.command", json!({"id": id, "command": command}))
        .await
}

/// `POST /machines/:id/command`.
async fn command(src: &dyn Source, call: &Call) -> Result<J, Fail> {
    let id = param(call, "id").unwrap_or_default();
    if id == "box" {
        return Err(Fail::new(
            "refused",
            "The box takes no machine commands: its updates are under /updates.",
        ));
    }
    if accessory(&id) {
        return Err(Fail::new(
            "refused",
            "A watch takes no commands from the box: its iPhone reports it.",
        ));
    }
    let command = call.body["command"].as_str().ok_or_else(Fail::failed)?;
    send(src, &id, command).await
}

/// handle.ts `actionable`: an approved machine that is not a phone.
async fn actionable(src: &dyn Source, id: &str) -> Result<(), Fail> {
    let Some(row) = machine(src, id).await? else {
        return Err(Fail::new("not_found", "No such machine."));
    };
    if text(get(&row, "state")).as_deref() != Some("approved") {
        return Err(Fail::new("refused", "This machine is not approved."));
    }
    if light(&text(get(&row, "os")).unwrap_or_default()) {
        return Err(Fail::new("refused", "A phone or tablet runs no Claude."));
    }
    Ok(())
}
/// The body's `machine`: None for the box (`null` or `box`).
fn target(call: &Call) -> Option<String> {
    call.body["machine"]
        .as_str()
        .filter(|m| *m != "box")
        .map(str::to_owned)
}

/// `POST /claude/restart`.
async fn restart(src: &dyn Source, call: &Call) -> Result<J, Fail> {
    match target(call) {
        None => {
            let q = src.op("claude.restart", Value::Null).await?;
            Ok(obj(vec![
                (
                    "queued",
                    get(&q, "queued").cloned().ok_or_else(Fail::failed)?,
                ),
                ("delivered", J::Bool(false)),
            ]))
        }
        Some(id) => {
            actionable(src, &id).await?;
            // The app answers every refusal of the send itself as `refused`.
            send(src, &id, "claude_restart")
                .await
                .map_err(|f| match f.code {
                    "not_found" => Fail::new("refused", f.message),
                    _ => f,
                })
        }
    }
}

/// `POST /claude/session`.
async fn session(src: &dyn Source, call: &Call) -> Result<J, Fail> {
    let node = target(call);
    if let Some(id) = &node {
        actionable(src, id).await?;
    }
    let q = src
        .op(
            "claude.session",
            json!({
                "node": node,
                "action": call.body["action"],
                "session": call.body["session"],
            }),
        )
        .await?;
    Ok(obj(vec![(
        "request",
        get(&q, "request").cloned().ok_or_else(Fail::failed)?,
    )]))
}

pub(super) mod door;
mod views;

#[cfg(test)]
mod tests;
