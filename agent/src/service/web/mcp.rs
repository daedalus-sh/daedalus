//! The MCP door, as it moves (area 6.9, waves 6.9.2–6.9.3). Node's three
//! endpoints (`/mcp`, `/mcp/league`, `/mcp/aoe`) keep their address, their
//! token and every byte a client sees; a tool whose `mcp.<tool>` row in
//! `site/dispatch.json` is `rust` is answered here instead, and one at `both`
//! is answered by Node and run here after, with one logged verdict.
//!
//! The controller decides before Node is asked, from the request alone, and
//! answers recognized JSON-RPC calls. A batch containing a moved tool
//! is validated in full before any dispatch. It cannot fall back to the SDK.
//! The token stays Node's
//! (`host/mcp/http.ts`): a request the controller answers is first sent to
//! Node authorize-only, so the gate, the token stamp and the diagnostics
//! confirmation run as they always do, and Node answers 204 naming the
//! token's scope or refuses as it always would.
//!
//! An endpoint's own methods (`initialize`, `ping`, `tools/list`,
//! notifications) are answered here only once every one of its tools is
//! `rust`: until then the app serves the endpoint and the controller only its
//! moved tools. `/mcp` keeps its resources (the architecture document) in the
//! app until 6.9.4.
use super::reports::{self, J};
use super::{operations, Body};
use daedalus_controller_core::operations::{Catalog, Endpoint, Mode, Owner};
use hyper::{body::Bytes, header, HeaderMap, Method, Response, StatusCode};
use serde_json::value::RawValue;
use std::{collections::BTreeMap, sync::LazyLock};

mod batch;
mod deployment;
mod diagnostics;
/// The phone adapter's Overview: the daily reset its error counts leave out.
pub(super) use diagnostics::reset;
mod digest;
pub(super) mod gate;
mod league;
mod ops;
/// The phone adapter's Overview: the alert counts (`loadAlerts`).
pub(super) use ops::alert_counts;
mod pending;
/// The phone adapter's `/api/v1/updates` (`web/phone.rs`, wave 6.9.6).
pub(super) use pending::for_phone;
mod pictures;
pub(super) mod settings;
mod status;
mod tools;
mod updates;
mod writes;
/// The phone adapter's writes (`web/phone.rs`, wave 6.9.6): the flows the
/// tools run, under the actor the phone's door named, worded by the phone.
pub(super) use writes::{
    apply_flow, clear, enqueue, error_text, image_flow, phone_actor, pin_flow, run_queue, unqueue,
    Flow, PinRun,
};

/// The tool lists, as `tools/list` answers them: the catalog's copy, which 6.9.1's
/// check holds equal to Node's.
const LISTS: &str = include_str!("../../../controller-core/catalog/mcp-tools.json");
/// Each endpoint's `initialize` result but its protocol version, as Node
/// answers it (`mcp/protocol.json`, recorded from the app, holds it).
const SERVERS: &str = include_str!("mcp/servers.json");
/// The SDK's `LATEST_PROTOCOL_VERSION` and `SUPPORTED_PROTOCOL_VERSIONS`.
const LATEST: &str = "2025-11-25";
const SUPPORTED: [&str; 5] = [
    "2025-11-25",
    "2025-06-18",
    "2025-03-26",
    "2024-11-05",
    "2024-10-07",
];
pub(super) const PATHS: [&str; 3] = ["/mcp", "/mcp/league", "/mcp/aoe"];

struct Server {
    /// `capabilities`, `serverInfo` and `instructions`, as JSON text.
    rest: String,
    /// The `tools` array, as JSON text.
    tools: String,
    /// Each tool's input schema.
    schemas: BTreeMap<String, J>,
}
static DOOR: LazyLock<BTreeMap<&'static str, Server>> = LazyLock::new(|| {
    let lists: BTreeMap<String, Box<RawValue>> =
        serde_json::from_str(LISTS).expect("catalog/mcp-tools.json");
    let servers: BTreeMap<String, Box<RawValue>> =
        serde_json::from_str(SERVERS).expect("mcp/servers.json");
    PATHS
        .iter()
        .map(|path| {
            let tools = lists[*path].get().to_owned();
            let rest = servers[*path].get();
            let rest = rest
                .strip_prefix('{')
                .and_then(|r| r.strip_suffix('}'))
                .expect("an object")
                .to_owned();
            let Some(J::Arr(list)) = reports::parse(&tools) else {
                panic!("a tool list");
            };
            let schemas = list
                .iter()
                .map(|tool| {
                    let name = text(get(tool, "name")).expect("a name");
                    (name, get(tool, "inputSchema").cloned().expect("a schema"))
                })
                .collect();
            (
                *path,
                Server {
                    rest,
                    tools,
                    schemas,
                },
            )
        })
        .collect()
});

// ── what a request asks ─────────────────────────────────────────────────────

/// One JSON-RPC request the controller can answer exactly.
#[derive(Debug, PartialEq)]
pub(super) struct Call {
    pub(super) path: &'static str,
    /// The request's `id`, as the reply writes it.
    id: String,
    pub(super) kind: Kind,
}
#[derive(Debug, PartialEq)]
pub(super) enum Kind {
    Batch(Vec<Call>),
    RefusedBatch,
    MissingArguments(String),
    Initialize(String),
    Ping,
    List,
    /// A notification: 202, no body.
    Notice,
    Tool {
        name: String,
        args: J,
    },
}
/// Who answers a request.
#[derive(Debug, PartialEq)]
pub(super) enum Plan {
    /// The app, unchanged.
    Legacy,
    /// The controller, once the app grants the token.
    Rust(Call),
    /// The app; the controller runs the tool after and compares.
    Compare(Call),
}

/// The plan for one POST to an MCP endpoint. `owner` names who serves a tool
/// of this endpoint (`None`: not one of its tools).
pub(super) fn plan(
    path: &str,
    headers: &HeaderMap,
    body: &[u8],
    owner: impl Fn(&str) -> Option<Owner>,
) -> Plan {
    let Some(path) = PATHS.iter().copied().find(|p| *p == path) else {
        return Plan::Legacy;
    };
    let server = &DOOR[path];
    let Some((doc, version)) = request(headers, body) else {
        return Plan::Legacy;
    };
    if let J::Arr(items) = doc {
        return batch::plan(path, items, version, owner);
    }
    let Some(call) = parse(path, version, doc) else {
        return Plan::Legacy;
    };
    match &call.kind {
        Kind::MissingArguments(name) => {
            if server.schemas.contains_key(name) && owner(name) == Some(Owner::Rust) {
                Plan::Rust(call)
            } else {
                Plan::Legacy
            }
        }
        Kind::Tool { name, args } => {
            let Some(schema) = server.schemas.get(name) else {
                return Plan::Legacy;
            };
            if !valid(schema, args) {
                return Plan::Legacy;
            }
            match owner(name) {
                Some(Owner::Rust) => Plan::Rust(call),
                Some(Owner::Compare) => Plan::Compare(call),
                _ => Plan::Legacy,
            }
        }
        // The endpoint's own methods, once it has moved whole.
        _ if server
            .schemas
            .keys()
            .all(|name| owner(name) == Some(Owner::Rust)) =>
        {
            Plan::Rust(call)
        }
        _ => Plan::Legacy,
    }
}

/// Who serves `tool` on `path` in the table in force.
pub(super) fn owner(catalog: &Catalog, path: &str, tool: &str) -> Option<Owner> {
    match catalog.mcp_tool(tool)? {
        (Endpoint::Mcp { path: p, .. }, adapter) if p == path => Some(adapter.owner),
        _ => None,
    }
}

/// The pinned SDK checks the media type before parsing JSON. Fetch
/// strips a UTF-8 BOM. It does not decompress a Request body based on a
/// Content-Encoding header. Non-JSON bytes remain the SDK's to refuse.
fn request<'a>(headers: &'a HeaderMap, body: &[u8]) -> Option<(J, Option<&'a str>)> {
    let one = |name| {
        let mut all = headers.get_all(name).iter();
        let first = all.next();
        if all.next().is_some() {
            return Err(());
        }
        first.map(|v| v.to_str().map_err(drop)).transpose()
    };
    let accepts = headers
        .get_all(header::ACCEPT)
        .iter()
        .map(|h| h.to_str().ok())
        .collect::<Option<Vec<_>>>()?
        .join(", ");
    if !accepts.contains("application/json")
        || !accepts.contains("text/event-stream")
        || !batch::json_type(one(header::CONTENT_TYPE).ok()??)
    {
        return None;
    }
    let version = one(header::HeaderName::from_static("mcp-protocol-version")).ok()?;
    let body = body.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(body);
    Some((reports::parse(std::str::from_utf8(body).ok()?)?, version))
}

fn parse(path: &'static str, version: Option<&str>, doc: J) -> Option<Call> {
    let J::Obj(fields) = doc else { return None };
    // JSON.parse and the Rust parser agree on repeated properties (last wins).
    // The SDK rejects unknown envelope keys, unlike extra tool arguments.
    let mut seen = BTreeMap::new();
    for (key, value) in &fields {
        let key = String::from_utf16(key).ok()?;
        if !matches!(key.as_str(), "jsonrpc" | "id" | "method" | "params")
            || seen.insert(key, value).is_some()
        {
            return None;
        }
    }
    if seen.get("jsonrpc") != Some(&&J::Str(utf16("2.0"))) {
        return None;
    }
    let method = text(seen.get("method").copied())?;
    let params = match seen.get("params") {
        None => None,
        Some(J::Obj(_)) => seen.get("params").copied(),
        Some(_) => return None,
    };
    if !batch::metadata_ok(params) {
        return None;
    }
    let Some(id) = seen.get("id") else {
        // A notification: the SDK answers 202 whatever it names.
        return (method.starts_with("notifications/")
            && version.is_none_or(|v| SUPPORTED.contains(&v)))
        .then_some(Call {
            path,
            id: String::new(),
            kind: Kind::Notice,
        });
    };
    let id = match id {
        J::Str(_) => reports::stringify(Some(id)),
        // An integer the SDK's schema takes and writes back as sent.
        J::Num(n) if n.fract() == 0.0 && n.abs() <= 9_007_199_254_740_991.0 => reports::number(*n),
        _ => return None,
    };
    let kind = match method.as_str() {
        "initialize" => {
            let params = params?;
            let requested = text(get(params, "protocolVersion"))?;
            let info = get(params, "clientInfo")?;
            if !matches!(get(params, "capabilities"), Some(J::Obj(_)))
                || text(get(info, "name")).is_none()
                || text(get(info, "version")).is_none()
            {
                return None;
            }
            let version = SUPPORTED
                .iter()
                .find(|v| **v == requested.as_str())
                .copied()
                .unwrap_or(LATEST);
            Kind::Initialize(version.into())
        }
        _ if version.is_some_and(|v| !SUPPORTED.contains(&v)) => return None,
        "ping" => Kind::Ping,
        "tools/list" => {
            // A cursor asks for a page the app never cut: the app answers it.
            if params.is_some_and(|p| get(p, "cursor").is_some()) {
                return None;
            }
            Kind::List
        }
        "tools/call" => {
            let params = params?;
            // The SDK does not support task creation on these tools. Never
            // turn a task request into a direct invocation.
            if get(params, "task").is_some() {
                return None;
            }
            let name = text(get(params, "name"))?;
            match get(params, "arguments") {
                Some(args @ J::Obj(_)) => Kind::Tool {
                    name,
                    args: args.clone(),
                },
                // The pinned SDK runs the object validator even for a tool
                // whose shape is empty. Never execute an omitted argument.
                None => Kind::MissingArguments(name),
                _ => return None,
            }
        }
        _ => return None,
    };
    Some(Call { path, id, kind })
}

// ── the arguments a tool takes ──────────────────────────────────────────────

/// Whether `args` passes the zod shape behind `schema`, for the schema words
/// the tool lists use. A word this does not know fails, and the app then
/// answers (and words the refusal). Unknown properties pass, as zod strips
/// them.
fn valid(schema: &J, args: &J) -> bool {
    let J::Obj(rules) = schema else { return false };
    let mut properties = None;
    let mut required = None;
    for (key, value) in rules {
        match String::from_utf16_lossy(key).as_str() {
            "$schema" | "description" => {}
            "type" if text(Some(value)).as_deref() == Some("object") => {}
            "properties" => properties = Some(value),
            "required" => required = Some(value),
            _ => return false,
        }
    }
    let J::Obj(given) = args else { return false };
    if let Some(J::Arr(names)) = required {
        for name in names {
            let J::Str(name) = name else { return false };
            if !given.iter().any(|(k, _)| k == name) {
                return false;
            }
        }
    } else if required.is_some() {
        return false;
    }
    let Some(J::Obj(properties)) = properties else {
        return properties.is_none();
    };
    given.iter().all(|(key, value)| {
        match properties.iter().find(|(k, _)| k == key) {
            // zod drops what its shape does not name.
            None => true,
            Some((_, rule)) => fits(rule, value),
        }
    })
}
/// One property's value against its rule.
fn fits(rule: &J, value: &J) -> bool {
    let J::Obj(words) = rule else { return false };
    // An object item (image.update's `targets`): its own shape, as zod
    // checks it.
    if get(rule, "properties").is_some() {
        return valid(rule, value);
    }
    let units = |s: &Vec<u16>| s.len() as f64;
    for (key, bound) in words {
        let bound_n = match bound {
            J::Num(n) => Some(*n),
            _ => None,
        };
        let ok = match (String::from_utf16_lossy(key).as_str(), value) {
            ("description", _) => true,
            ("type", _) => match (text(Some(bound)).as_deref(), value) {
                (Some("string"), J::Str(_)) | (Some("boolean"), J::Bool(_)) => true,
                (Some("number"), J::Num(n)) => n.is_finite(),
                (Some("integer"), J::Num(n)) => n.is_finite() && n.fract() == 0.0,
                (Some("array"), J::Arr(_)) | (Some("object"), J::Obj(_)) => true,
                _ => false,
            },
            ("enum", _) => matches!(bound, J::Arr(options) if options.contains(value)),
            ("minimum", J::Num(n)) => bound_n.is_some_and(|b| *n >= b),
            ("maximum", J::Num(n)) => bound_n.is_some_and(|b| *n <= b),
            ("minLength", J::Str(s)) => bound_n.is_some_and(|b| units(s) >= b),
            ("maxLength", J::Str(s)) => bound_n.is_some_and(|b| units(s) <= b),
            ("minItems", J::Arr(a)) => bound_n.is_some_and(|b| a.len() as f64 >= b),
            ("maxItems", J::Arr(a)) => bound_n.is_some_and(|b| a.len() as f64 <= b),
            // z.record(z.string(), z.unknown()) in app.update. JSON keys are
            // strings already. Reject any wider schema we do not understand.
            ("propertyNames", J::Obj(_)) => {
                matches!(bound, J::Obj(words) if words.len()==1 && text(get(bound,"type")).as_deref()==Some("string"))
            }
            ("additionalProperties", J::Obj(_)) => {
                matches!(bound, J::Obj(words) if words.is_empty())
            }
            ("items", J::Arr(items)) => items.iter().all(|item| fits(bound, item)),
            // A bound on another type is checked by `type`.
            (
                "minimum" | "maximum" | "minLength" | "maxLength" | "minItems" | "maxItems"
                | "items",
                _,
            ) => true,
            _ => false,
        };
        if !ok {
            return false;
        }
    }
    true
}

// ── the answers ─────────────────────────────────────────────────────────────

/// What a tool answers: its content blocks, and whether it is an error.
#[derive(Debug, Default)]
pub(super) struct Outcome {
    pub(super) content: Vec<Content>,
    pub(super) error: bool,
}
#[derive(Debug)]
pub(super) enum Content {
    Text(String),
    /// An image block (`{"type":"image","data","mimeType"}`): a game tool's
    /// picture, its bytes as base64.
    Image {
        data: String,
        mime_type: String,
    },
}
impl Outcome {
    /// `ok(value)` in the app: the value as `JSON.stringify(value, null, 2)`.
    pub(super) fn value(value: &J) -> Self {
        Self {
            content: vec![Content::Text(pretty(value))],
            error: false,
        }
    }
    /// `refuse(reason)` in the app.
    pub(super) fn refuse(reason: impl Into<String>) -> Self {
        Self {
            content: vec![Content::Text(reason.into())],
            error: true,
        }
    }
    /// The `result` member, as the SDK writes it.
    fn result(&self) -> String {
        let mut out = String::from("{\"content\":[");
        for (i, block) in self.content.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            match block {
                Content::Text(text) => {
                    out.push_str("{\"type\":\"text\",\"text\":");
                    out.push_str(&quote(text));
                }
                Content::Image { data, mime_type } => {
                    out.push_str("{\"type\":\"image\",\"data\":");
                    out.push_str(&quote(data));
                    out.push_str(",\"mimeType\":");
                    out.push_str(&quote(mime_type));
                }
            }
            out.push('}');
        }
        out.push(']');
        if self.error {
            out.push_str(",\"isError\":true");
        }
        out.push('}');
        out
    }
}

/// A tool's handler: the request's arguments, as the schema let them in, and
/// whether the token may write.
pub(super) type Tool = for<'a> fn(&'a operations::Context, J, bool) -> tools::Run<'a>;
/// The handler of `tool`, when the controller has one.
pub(super) fn handler(tool: &str) -> Option<Tool> {
    tools::HANDLERS
        .iter()
        .find(|(name, _)| *name == tool)
        .map(|(_, handler)| *handler)
}
/// The `mcp.<tool>` dispatch ids with a handler, for the evaluation's check
/// (`catalog/rust-mcp-tools.json`, which a test holds equal to this).
#[cfg(test)]
pub(super) fn handled() -> Vec<String> {
    tools::HANDLERS
        .iter()
        .map(|(name, _)| format!("mcp.{name}"))
        .collect()
}

/// The reply to a call the controller answers, after the app granted it with
/// `scope` (`read` or `write`).
pub(super) async fn answer(
    ctx: &operations::Context,
    catalog: &Catalog,
    call: Call,
    scope: &str,
) -> Response<Body> {
    match call.kind {
        Kind::Batch(calls) => batch::answer(ctx, catalog, calls, scope).await,
        Kind::RefusedBatch => batch::refused(),
        Kind::Notice => notice(),
        _ => json(&one_answer(ctx, catalog, call, scope).await),
    }
}
fn notice() -> Response<Body> {
    Response::builder()
        .status(StatusCode::ACCEPTED)
        .body(super::full(""))
        .unwrap()
}
async fn one_answer(
    ctx: &operations::Context,
    catalog: &Catalog,
    call: Call,
    scope: &str,
) -> String {
    let server = &DOOR[call.path];
    let result = match call.kind {
        Kind::Batch(_) | Kind::RefusedBatch | Kind::Notice => {
            unreachable!("only individual requests have a reply")
        }
        Kind::Initialize(version) => format!(
            "{{\"protocolVersion\":{},{}}}",
            quote(&version),
            server.rest
        ),
        Kind::MissingArguments(name) => Outcome::refuse(format!("MCP error -32602: Input validation error: Invalid arguments for tool {name}: Invalid input: expected object, received undefined")).result(),
        Kind::Ping => "{}".into(),
        Kind::List => format!("{{\"tools\":{}}}", server.tools),
        Kind::Tool { name, args } => run(ctx, catalog, &name, args, scope)
            .await
            // The app words a tool that threw as its message; this one has none.
            .unwrap_or_else(|_| Outcome::refuse("The controller could not answer this tool."))
            .result(),
    };
    format!(
        "{{\"result\":{result},\"jsonrpc\":\"2.0\",\"id\":{}}}",
        call.id
    )
}
/// One tool, as the app's `write()` wraps it: a write tool refuses a read
/// token before any work, in the app's words (`lib/mcp.ts` `scopeRefusal`).
async fn run(
    ctx: &operations::Context,
    catalog: &Catalog,
    name: &str,
    args: J,
    scope: &str,
) -> Result<Outcome, operations::OpError> {
    let write = scope == "write";
    let writes = catalog
        .mcp_tool(name)
        .ok_or(operations::OpError::Failed)?
        .1
        .mode
        == Mode::Write;
    if writes && !write {
        return Ok(Outcome::refuse(format!(
            "{name} needs a write token; this token is read-only, so nothing was done."
        )));
    }
    let tool = handler(name).ok_or(operations::OpError::Failed)?;
    tool(ctx, args, write).await
}

/// `both`: the app answered `legacy` (its whole body); the tool runs here on
/// the same arguments, with the scope the app's reply implies (a read tool
/// needs none), and the verdict is counted. Only the `result` is compared,
/// byte for byte; never logged.
pub(super) async fn compare(
    ctx: operations::Context,
    catalog: std::sync::Arc<super::dispatch::Live>,
    call: Call,
    legacy: Bytes,
) {
    let Kind::Tool { name, args } = call.kind else {
        return;
    };
    let id = format!("mcp.{name}");
    #[derive(serde::Deserialize)]
    struct Reply<'a> {
        #[serde(borrow)]
        result: Option<&'a RawValue>,
    }
    let Some(theirs) = serde_json::from_slice::<Reply>(&legacy)
        .ok()
        .and_then(|r| r.result)
    else {
        return;
    };
    let ours = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        run(&ctx, &catalog.catalog, &name, args, "read"),
    )
    .await;
    let mut at = Vec::new();
    let verdict = match ours {
        Ok(Ok(outcome)) if outcome.result() == theirs.get() => "match",
        Ok(Ok(outcome)) => match same(&name, &outcome, theirs.get(), &mut at) {
            true => "match",
            false => "mismatch",
        },
        Ok(Err(operations::OpError::Invalid)) => "rust-refused-input",
        Ok(Err(operations::OpError::Failed)) | Err(_) => "rust-failed",
    };
    crate::service::comparisons::record(&id, verdict);
    if verdict == "match" {
        tracing::info!(operation = %id, verdict, "dispatch comparison");
    } else if at.is_empty() {
        tracing::warn!(operation = %id, verdict, "dispatch comparison");
    } else {
        // Where the two differ, never what either said.
        tracing::warn!(operation = %id, verdict, at = %at.join(","), "dispatch comparison");
    }
}

/// Members that move between two reads a moment apart, by tool, each with
/// its allowance: the app reads first and the controller after it, so at
/// `both` a number within the allowance of the app's is the same. Ages in
/// seconds; for `dns.records`, Pi-hole's live counters too (the tab inputs'
/// own allowances, `daily/inputs.rs`).
const MOVES: &[(&str, &[(&str, f64)])] = &[
    ("alerts.recent", &[("agoSeconds", 60.0)]),
    ("report.daily", &[]),
    ("apply.preview", &[]),
    ("site.get", &[]),
    (
        "jobs.status",
        &[
            ("lastPingAgo", 60.0),
            ("lastRunAgo", 60.0),
            ("nextIn", 60.0),
        ],
    ),
    (
        "dns.records",
        &[
            ("changedAgo", 60.0),
            ("createdAgo", 60.0),
            ("registeredAgo", 60.0),
            ("expiresIn", 60.0),
            ("sinceSeconds", 60.0),
            ("local", 500.0),
            ("cached", 500.0),
            ("forwarded", 500.0),
            ("blocked", 500.0),
            ("total", 500.0),
            ("value", 500.0),
            ("count", 500.0),
            ("inserted", 500.0),
            ("evicted", 500.0),
            ("expired", 500.0),
            ("queries", 500.0),
            ("perSecond", 5.0),
            ("active", 5.0),
            ("blockedPct", 1.0),
            ("replyMs", 5.0),
            ("bytes", 1_048_576.0),
        ],
    ),
];

/// Whether `ours` is the app's `theirs` but for the tool's `MOVES`: one text
/// block each, the same error flag, and the two values alike member by
/// member, in the same order. `at` collects the JSON pointers that differ.
fn same(tool: &str, ours: &Outcome, theirs: &str, at: &mut Vec<String>) -> bool {
    let Some(&(_, keys)) = MOVES.iter().find(|(t, _)| *t == tool) else {
        return false;
    };
    // A picture is one text block and one image: the image's bytes are a
    // second encoder's and are not compared, only that each side sent one.
    #[derive(serde::Deserialize)]
    struct Block {
        #[serde(rename = "type")]
        kind: String,
        #[serde(default)]
        text: Option<String>,
    }
    #[derive(serde::Deserialize)]
    struct Reply {
        content: Vec<Block>,
        #[serde(default, rename = "isError")]
        error: bool,
    }
    let (Ok(theirs), Some(Content::Text(text))) =
        (serde_json::from_str::<Reply>(theirs), ours.content.first())
    else {
        return false;
    };
    let our_images = ours.content[1..]
        .iter()
        .filter(|c| matches!(c, Content::Image { .. }))
        .count();
    let (Some(a), [b, rest @ ..], true) = (
        reports::parse(text),
        theirs.content.as_slice(),
        theirs.error == ours.error,
    ) else {
        return false;
    };
    if our_images != ours.content.len() - 1
        || rest.len() != our_images
        || rest.iter().any(|r| r.kind != "image")
        || b.kind != "text"
    {
        return false;
    }
    let Some(b) = b.text.as_deref().and_then(reports::parse) else {
        return false;
    };
    if tool == "report.daily" {
        // A report carries untrusted diagnostics. Never log its member paths.
        return digest::same_report(&a, &b);
    }
    alike(&a, &b, "", None, keys, at);
    at.is_empty()
}
fn alike(a: &J, b: &J, path: &str, key: Option<&str>, keys: &[(&str, f64)], at: &mut Vec<String>) {
    let by = key.and_then(|k| keys.iter().find(|(m, _)| *m == k).map(|(_, by)| *by));
    match (a, b) {
        (J::Num(x), J::Num(y)) if by.is_some_and(|by| (x - y).abs() > by) => {
            at.push(path.to_owned());
        }
        (J::Num(_), J::Num(_)) if by.is_some() => {}
        (J::Arr(x), J::Arr(y)) if x.len() == y.len() => {
            for (i, (x, y)) in x.iter().zip(y).enumerate() {
                alike(x, y, &format!("{path}/{i}"), None, keys, at);
            }
        }
        (J::Obj(x), J::Obj(y))
            if x.len() == y.len() && x.iter().zip(y).all(|((k, _), (l, _))| k == l) =>
        {
            for ((k, x), (_, y)) in x.iter().zip(y) {
                let k = String::from_utf16_lossy(k);
                let p = format!("{path}/{}", k.replace('~', "~0").replace('/', "~1"));
                alike(x, y, &p, Some(&k), keys, at);
            }
        }
        _ if a != b => at.push(path.to_owned()),
        _ => {}
    }
}

fn json(body: &str) -> Response<Body> {
    Response::builder()
        .header(header::CONTENT_TYPE, "application/json")
        .body(super::full(body.to_owned()))
        .unwrap()
}

/// Whether a POST to `path` is one the door may plan: the method and path
/// alone (Node answers every other method itself).
pub(super) fn endpoint(method: &Method, path: &str) -> bool {
    method == Method::POST && PATHS.contains(&path)
}

// ── JavaScript's JSON ───────────────────────────────────────────────────────

fn utf16(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}
pub(super) fn get<'a>(v: &'a J, key: &str) -> Option<&'a J> {
    let J::Obj(fields) = v else { return None };
    let key = utf16(key);
    fields.iter().find(|(k, _)| *k == key).map(|(_, v)| v)
}
/// A string value, when it is valid UTF-16 (a lone surrogate is not text
/// this side reads).
pub(super) fn text(v: Option<&J>) -> Option<String> {
    match v {
        Some(J::Str(s)) => String::from_utf16(s).ok(),
        _ => None,
    }
}
/// `JSON.stringify(s)` for a Rust string.
pub(super) fn quote(s: &str) -> String {
    reports::stringify(Some(&J::Str(utf16(s))))
}
/// `JSON.stringify(v, null, 2)`.
pub(super) fn pretty(v: &J) -> String {
    let mut out = String::new();
    indent(&mut out, v, 0);
    out
}
fn indent(out: &mut String, v: &J, depth: usize) {
    let pad = |out: &mut String, depth: usize| {
        out.push('\n');
        out.push_str(&"  ".repeat(depth));
    };
    match v {
        J::Arr(items) if !items.is_empty() => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                pad(out, depth + 1);
                indent(out, item, depth + 1);
            }
            pad(out, depth);
            out.push(']');
        }
        J::Obj(fields) if !fields.is_empty() => {
            // JavaScript's own order: array-index keys first, ascending.
            let mut indices: Vec<_> = fields
                .iter()
                .filter_map(|f| reports::index_key(&f.0).map(|n| (n, f)))
                .collect();
            indices.sort_by_key(|(n, _)| *n);
            let rest = fields.iter().filter(|f| reports::index_key(&f.0).is_none());
            out.push('{');
            for (i, (key, value)) in indices.into_iter().map(|(_, f)| f).chain(rest).enumerate() {
                if i > 0 {
                    out.push(',');
                }
                pad(out, depth + 1);
                out.push_str(&reports::stringify(Some(&J::Str(key.clone()))));
                out.push_str(": ");
                indent(out, value, depth + 1);
            }
            pad(out, depth);
            out.push('}');
        }
        _ => out.push_str(&reports::stringify(Some(v))),
    }
}

#[cfg(test)]
mod tests;
