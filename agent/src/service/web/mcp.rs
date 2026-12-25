//! The MCP door (area 6.9). The app's endpoints (`/mcp`
//! and each integration's `/mcp/<id>`) keep their address, their tokens and
//! every byte a client sees, and since wave 6.9.5 the controller alone answers
//! them: the app's MCP code is gone. The store proves the token
//! (`mcp/gate.rs`); `mcp/door.rs` answers the protocol as the app's SDK did,
//! and each tool is an operation with a Rust handler (`mcp/tools.rs`).
//!
//! A batch is validated in full before any dispatch, and a write in it runs
//! under its own key of the request's grant.
use super::reports::{self, J};
use super::{integrations, operations, Body};
use crate::controller::admission::{admits, Caller};
use daedalus_controller_core::operations as declared;
use hyper::{header, HeaderMap, Response, StatusCode};
use serde_json::value::RawValue;
use std::{collections::BTreeMap, sync::LazyLock};

mod batch;
mod deployment;
mod diagnostics;
mod digest;
mod door;
pub(in crate::service::web) use door::plan;
pub(super) mod gate;
pub(super) mod ops;
/// The Watch's overview: the alert counts.
pub(super) use ops::alert_counts;
mod pending;
pub(super) use pending::with_queue;
pub(super) use status::games;
pub(super) mod browser;
pub(crate) mod pictures;
pub(super) mod settings;
pub(super) mod status;
pub(crate) mod tools;
mod updates;
pub(super) mod writes;
pub(super) use writes::{apply_flow, Flow};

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
pub(super) const PATHS: [&str; 1] = ["/mcp"];
/// The group of tools behind an endpoint, as a record names it: `server`, or
/// the integration's id.
pub(super) fn group(path: &str) -> &str {
    path.strip_prefix("/mcp/").unwrap_or("server")
}
/// Every endpoint, each one group.
#[cfg(test)]
pub(super) fn groups() -> impl Iterator<Item = &'static str> {
    DOOR.keys().copied()
}

struct Server {
    /// `capabilities`, `serverInfo` and `instructions`, as JSON text.
    rest: String,
    /// The `tools` array, as JSON text.
    tools: String,
    /// Each tool's input schema.
    schemas: BTreeMap<String, J>,
}
static DOOR: LazyLock<BTreeMap<&'static str, Server>> = LazyLock::new(|| {
    let servers: BTreeMap<String, Box<RawValue>> =
        serde_json::from_str(SERVERS).expect("mcp/servers.json");
    PATHS
        .iter()
        .map(|path| (*path, servers[*path].get()))
        .chain(integrations::doors().map(|(_, d)| (d.path, d.server.trim())))
        .map(|(path, rest)| {
            let tools = declared::tools(path);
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
                path,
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
pub(crate) struct Outcome {
    pub(crate) content: Vec<Content>,
    pub(crate) error: bool,
}
#[derive(Debug)]
pub(crate) enum Content {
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
    pub(crate) fn value(value: &J) -> Self {
        Self {
            content: vec![Content::Text(pretty(value))],
            error: false,
        }
    }
    /// `refuse(reason)` in the app.
    pub(crate) fn refuse(reason: impl Into<String>) -> Self {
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
pub(crate) type Tool = for<'a> fn(&'a operations::Context, J, bool) -> tools::Run<'a>;
/// The handler of `tool`, when the controller has one.
pub(super) fn handler(tool: &str) -> Option<Tool> {
    tools::HANDLERS
        .iter()
        .find(|(name, _)| *name == tool)
        .map(|(_, handler)| *handler)
        .or_else(|| integrations::tool(tool))
}
/// The reply to a call, for the token `who` names, which the gate proved with
/// `scope` (`read` or `write`).
pub(super) async fn answer(
    ctx: &operations::Context,
    call: Call,
    scope: &str,
    who: &str,
) -> Response<Body> {
    match call.kind {
        Kind::Batch(calls) => batch::answer(ctx, calls, scope, who).await,
        _ => json(&one_answer(ctx, call, scope, who).await),
    }
}
async fn one_answer(ctx: &operations::Context, call: Call, scope: &str, who: &str) -> String {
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
        Kind::Tool { name, args } => {
            let began = std::time::Instant::now();
            let outcome = run(ctx, call.path, &name, args, scope)
                .await
                .unwrap_or_else(|e| Outcome::refuse(e.reason()));
            let result = outcome.result();
            if let Some(action) = declared::find(&name) {
                super::audit::asked(&super::audit::Asked {
                    who: &format!("mcp:{who}"),
                    through: group(call.path),
                    action,
                    went: !outcome.error,
                    took: began.elapsed(),
                    bytes: Some(result.len() as u64),
                });
            }
            result
        }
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
    group: &'static str,
    name: &str,
    args: J,
    scope: &str,
) -> Result<Outcome, operations::OpError> {
    let write = scope == "write";
    let action = declared::find(name).ok_or(operations::OpError::Failed)?;
    let writes = write;
    if !admits(action, Caller::Token { group, writes }) {
        if action.mode == declared::Mode::Ask {
            return Ok(Outcome::refuse(format!(
                "{name} needs a person to say yes, and an assistant cannot ask for that yet. Nothing was done: a person can do it in Daedalus."
            )));
        }
        if action.ai.as_ref().is_none_or(|t| t.path != group) {
            return Ok(Outcome::refuse(format!(
                "{name} is not one of the tools at this address, so nothing was done."
            )));
        }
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

/// Whether `path` is an endpoint (every method: a non-POST is answered 405
/// before any token). An integration's is one while its module is on.
pub(super) fn endpoint(path: &str) -> bool {
    PATHS.contains(&path) || integrations::open(path)
}

// ── JavaScript's JSON ───────────────────────────────────────────────────────

fn utf16(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}
pub(crate) fn get<'a>(v: &'a J, key: &str) -> Option<&'a J> {
    let J::Obj(fields) = v else { return None };
    let key = utf16(key);
    fields.iter().find(|(k, _)| *k == key).map(|(_, v)| v)
}
/// A string value, when it is valid UTF-16 (a lone surrogate is not text
/// this side reads).
pub(crate) fn text(v: Option<&J>) -> Option<String> {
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
pub(crate) mod tests;
#[cfg(test)]
pub(super) use tests::{list, names, refused_to_a_read_token};
