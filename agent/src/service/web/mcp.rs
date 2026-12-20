//! The MCP door (area 6.9). The app's three endpoints (`/mcp`,
//! `/mcp/league`, `/mcp/aoe`) keep their address, their tokens and every
//! byte a client sees, and since wave 6.9.5 the controller alone answers
//! them: the app's MCP code is gone. The store proves the token
//! (`mcp/gate.rs`); `mcp/door.rs` answers the protocol as the app's SDK did,
//! and each tool is an operation with a Rust handler (`mcp/tools.rs`).
//!
//! A batch is validated in full before any dispatch, and a write in it runs
//! under its own key of the request's grant.
use super::reports::{self, J};
use super::{operations, Body};
use daedalus_controller_core::operations::{Catalog, Mode};
use hyper::{header, HeaderMap, Response, StatusCode};
use serde_json::value::RawValue;
use std::{collections::BTreeMap, sync::LazyLock};

mod batch;
mod deployment;
mod diagnostics;
/// The phone adapter's Overview: the daily reset its error counts leave out.
pub(super) use diagnostics::reset;
mod digest;
mod door;
pub(in crate::service::web) use door::plan;
pub(super) mod gate;
mod league;
mod ops;
/// The phone adapter's Overview: the alert counts (`loadAlerts`).
pub(super) use ops::alert_counts;
mod pending;
/// The phone adapter's `/api/v1/updates` (`web/phone.rs`, wave 6.9.6).
pub(super) use pending::for_phone;
pub(super) mod browser;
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

/// One JSON-RPC request the controller answers.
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
    Initialize(String),
    Ping,
    List,
    /// `/mcp`'s `resources/list` and `resources/templates/list`.
    Resources,
    Templates,
    /// `resources/read` of one of `/mcp`'s documents.
    Read(String),
    /// A JSON-RPC error reply: its code and message.
    Error(i32, String),
    /// `tools/call` of a tool this endpoint does not have.
    UnknownTool(String),
    /// `tools/call` whose arguments the schema refuses, in zod's words.
    Invalid(String, String),
    Tool {
        name: String,
        args: J,
    },
}
/// What the door does with a request.
#[derive(Debug, PartialEq)]
pub(super) enum Plan {
    /// Answer its requests.
    Rust(Call),
    /// The transport's own answer: a status, and a JSON body or none.
    Reply(StatusCode, Option<String>),
}
impl Plan {
    /// The transport's answer, as sent.
    pub(super) fn reply(status: StatusCode, body: Option<String>) -> Response<Body> {
        match body {
            Some(body) => {
                let mut r = json(&body);
                *r.status_mut() = status;
                r
            }
            None => Response::builder()
                .status(status)
                .body(super::full(""))
                .unwrap(),
        }
    }
}

/// Node's answer to anything but a POST, before any token.
pub(super) fn not_post() -> Response<Body> {
    let mut r = json(
        r#"{"jsonrpc":"2.0","id":null,"error":{"code":-32000,"message":"this MCP server is stateless: POST only"}}"#,
    );
    *r.status_mut() = StatusCode::METHOD_NOT_ALLOWED;
    r.headers_mut()
        .insert(header::ALLOW, header::HeaderValue::from_static("POST"));
    r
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

/// The reply to a call, for a token the gate proved with `scope` (`read` or
/// `write`).
pub(super) async fn answer(
    ctx: &operations::Context,
    catalog: &Catalog,
    call: Call,
    scope: &str,
) -> Response<Body> {
    match call.kind {
        Kind::Batch(calls) => batch::answer(ctx, catalog, calls, scope).await,
        _ => json(&one_answer(ctx, catalog, call, scope).await),
    }
}
async fn one_answer(
    ctx: &operations::Context,
    catalog: &Catalog,
    call: Call,
    scope: &str,
) -> String {
    let server = &DOOR[call.path];
    let result = match call.kind {
        Kind::Batch(_) => unreachable!("only individual requests have a reply"),
        Kind::Error(code, message) => {
            return format!(
                "{{\"jsonrpc\":\"2.0\",\"id\":{},\"error\":{{\"code\":{code},\"message\":{}}}}}",
                call.id,
                quote(&message)
            )
        }
        Kind::Initialize(version) => format!(
            "{{\"protocolVersion\":{},{}}}",
            quote(&version),
            server.rest
        ),
        Kind::Ping => "{}".into(),
        Kind::List => format!("{{\"tools\":{}}}", server.tools),
        Kind::Resources => door::RESOURCES.into(),
        Kind::Templates => "{\"resourceTemplates\":[]}".into(),
        Kind::Read(uri) => door::read(&uri).await,
        Kind::UnknownTool(name) => {
            Outcome::refuse(format!("MCP error -32602: Tool {name} not found")).result()
        }
        Kind::Invalid(name, issues) => Outcome::refuse(format!(
            "MCP error -32602: Input validation error: Invalid arguments for tool {name}: {issues}"
        ))
        .result(),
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

fn json(body: &str) -> Response<Body> {
    Response::builder()
        .header(header::CONTENT_TYPE, "application/json")
        .body(super::full(body.to_owned()))
        .unwrap()
}

/// Whether `path` is one of the three endpoints (every method: a non-POST
/// is answered 405 before any token).
pub(super) fn endpoint(path: &str) -> bool {
    PATHS.contains(&path)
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
