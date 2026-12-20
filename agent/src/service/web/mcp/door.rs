//! The whole door, since Node's MCP code was removed (wave 6.9.5): every
//! request on the three endpoints is answered here, as the app's SDK
//! (`@modelcontextprotocol/sdk` 1.30 over zod 4, stateless, JSON responses)
//! answered it. `protocol.json` and `rest.json` hold the app's own replies,
//! recorded before its removal; the tests replay both, byte for byte.
//!
//! In the SDK's order: the transport refuses a request it cannot read (406,
//! 415, 400), a batch with more than an `initialize`, and a protocol version
//! it does not know; a body of notifications and responses alone is 202; then
//! each request is answered by its method, and a method's parameters that its
//! schema refuses are the SDK's `-32603` with zod's issues. A tool's arguments
//! are checked against its input schema and refused in zod's words.
use super::*;

/// The SDK's `createJsonErrorResponse`.
fn transport(status: StatusCode, code: i32, message: &str) -> Plan {
    Plan::Reply(
        status,
        Some(format!(
            "{{\"jsonrpc\":\"2.0\",\"error\":{{\"code\":{code},\"message\":{}}},\"id\":null}}",
            quote(message)
        )),
    )
}
/// A message the schema refuses, or a batch the controller will not split.
pub(super) fn invalid_message() -> Plan {
    transport(
        StatusCode::BAD_REQUEST,
        -32700,
        "Parse error: Invalid JSON-RPC message",
    )
}

/// The value of every `name` header, joined as `Headers.get` joins them.
fn joined(headers: &HeaderMap, name: header::HeaderName) -> Option<String> {
    let all: Vec<String> = headers
        .get_all(name)
        .iter()
        .map(|v| String::from_utf8_lossy(v.as_bytes()).into_owned())
        .collect();
    (!all.is_empty()).then(|| all.join(", "))
}

/// One message of the body, as `JSONRPCMessageSchema` reads it.
enum Message {
    Request {
        id: String,
        method: String,
        params: Option<J>,
    },
    Notice {
        method: String,
    },
    /// A client's result or error: accepted, never answered.
    Response,
}

fn id_of(v: &J) -> Option<String> {
    match v {
        J::Str(_) => Some(reports::stringify(Some(v))),
        // `z.number().int()`: a safe integer, written back as sent.
        J::Num(n) if n.fract() == 0.0 && n.abs() <= 9_007_199_254_740_991.0 => {
            Some(reports::number(*n))
        }
        _ => None,
    }
}

/// Strict objects: an unknown envelope key refuses the message.
fn message(doc: &J) -> Option<Message> {
    let J::Obj(fields) = doc else { return None };
    let keys: Vec<String> = fields
        .iter()
        .map(|(k, _)| String::from_utf16(k).ok())
        .collect::<Option<_>>()?;
    let only = |allowed: &[&str]| keys.iter().all(|k| allowed.contains(&k.as_str()));
    if get(doc, "jsonrpc") != Some(&J::Str(utf16("2.0"))) {
        return None;
    }
    let params = match get(doc, "params") {
        None => None,
        Some(p @ J::Obj(_)) => Some(p),
        Some(_) => return None,
    };
    if !batch::metadata_ok(params) {
        return None;
    }
    match (get(doc, "id"), get(doc, "method")) {
        (Some(id), Some(J::Str(_))) if only(&["jsonrpc", "id", "method", "params"]) => {
            Some(Message::Request {
                id: id_of(id)?,
                method: text(get(doc, "method"))?,
                params: params.cloned(),
            })
        }
        (None, Some(J::Str(_))) if only(&["jsonrpc", "method", "params"]) => {
            Some(Message::Notice {
                method: text(get(doc, "method"))?,
            })
        }
        (Some(id), None) if only(&["jsonrpc", "id", "result"]) => {
            id_of(id)?;
            matches!(get(doc, "result"), Some(J::Obj(_))).then_some(Message::Response)
        }
        (Some(id), None) if only(&["jsonrpc", "id", "error"]) => {
            id_of(id)?;
            let error = get(doc, "error")?;
            let code = matches!(get(error, "code"), Some(J::Num(n)) if n.fract() == 0.0);
            let words = matches!(get(error, "message"), Some(J::Str(_)));
            let J::Obj(members) = error else { return None };
            let known = members.iter().all(|(k, _)| {
                matches!(
                    String::from_utf16_lossy(k).as_str(),
                    "code" | "message" | "data"
                )
            });
            (code && words && known).then_some(Message::Response)
        }
        _ => None,
    }
}

/// The plan for one POST to an MCP endpoint whose token the gate proved.
pub(in crate::service::web) fn plan(path: &str, headers: &HeaderMap, body: &[u8]) -> Plan {
    let Some(path) = PATHS.iter().copied().find(|p| *p == path) else {
        return Plan::Reply(StatusCode::NOT_FOUND, None);
    };
    let accept = joined(headers, header::ACCEPT).unwrap_or_default();
    if !accept.contains("application/json") || !accept.contains("text/event-stream") {
        return transport(
            StatusCode::NOT_ACCEPTABLE,
            -32000,
            "Not Acceptable: Client must accept both application/json and text/event-stream",
        );
    }
    if !joined(headers, header::CONTENT_TYPE).is_some_and(|ct| batch::json_type(&ct)) {
        return transport(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            -32000,
            "Unsupported Media Type: Content-Type must be application/json",
        );
    }
    // `Request.json()`: UTF-8 with replacement, a leading BOM dropped.
    let body = body.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(body);
    let Some(doc) = reports::parse(&String::from_utf8_lossy(body)) else {
        return transport(StatusCode::BAD_REQUEST, -32700, "Parse error: Invalid JSON");
    };
    let (items, array) = match doc {
        J::Arr(items) => (items, true),
        doc => (vec![doc], false),
    };
    let Some(messages) = items.iter().map(message).collect::<Option<Vec<_>>>() else {
        return invalid_message();
    };
    let initializing = messages
        .iter()
        .filter(|m| matches!(m, Message::Request { method, params, .. } if method == "initialize" && init_issues(params.as_ref()).is_empty()))
        .count();
    if initializing > 0 && messages.len() > 1 {
        return transport(
            StatusCode::BAD_REQUEST,
            -32600,
            "Invalid Request: Only one initialization request is allowed",
        );
    }
    let version = joined(
        headers,
        header::HeaderName::from_static("mcp-protocol-version"),
    );
    if initializing == 0 {
        if let Some(v) = version.as_deref().filter(|v| !SUPPORTED.contains(v)) {
            return transport(
                StatusCode::BAD_REQUEST,
                -32000,
                &format!(
                    "Bad Request: Unsupported protocol version: {v} (supported versions: {})",
                    SUPPORTED.join(", ")
                ),
            );
        }
    }
    let mut calls = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for m in messages {
        match m {
            Message::Request { id, method, params } => {
                // The SDK keys a batch's replies by id: two requests with one
                // id would answer one of them. The controller refuses it.
                if !seen.insert(id.clone()) {
                    return invalid_message();
                }
                calls.push(Call {
                    path,
                    kind: kind(path, &method, params.as_ref()),
                    id,
                });
            }
            // Cancellation can affect another request of the batch. Never
            // silently discard it and proceed with a write.
            Message::Notice { method } if array && method == "notifications/cancelled" => {
                return invalid_message();
            }
            Message::Notice { .. } | Message::Response => {}
        }
    }
    if calls.is_empty() {
        return Plan::Reply(StatusCode::ACCEPTED, None);
    }
    if !array {
        return Plan::Rust(calls.pop().expect("one call"));
    }
    Plan::Rust(Call {
        path,
        id: String::new(),
        kind: Kind::Batch(calls),
    })
}

// ── one request, by its method ──────────────────────────────────────────────

fn kind(path: &'static str, method: &str, params: Option<&J>) -> Kind {
    let server = &DOOR[path];
    let refused = |issues: Vec<J>| Kind::Error(-32603, pretty(&J::Arr(issues)));
    let resources = path == "/mcp";
    match method {
        "initialize" => {
            let issues = init_issues(params);
            if !issues.is_empty() {
                return refused(issues);
            }
            let requested = params
                .and_then(|p| text(get(p, "protocolVersion")))
                .unwrap_or_default();
            let version = SUPPORTED
                .iter()
                .find(|v| **v == requested.as_str())
                .copied()
                .unwrap_or(LATEST);
            Kind::Initialize(version.into())
        }
        "ping" => Kind::Ping,
        "tools/list" | "resources/list" if method == "tools/list" || resources => {
            if let Some(cursor) = params.and_then(|p| get(p, "cursor")) {
                if !matches!(cursor, J::Str(_)) {
                    return refused(vec![issue(&["params", "cursor"], "string", Some(cursor))]);
                }
            }
            // A cursor asks for a page the server never cut: the whole list.
            if method == "tools/list" {
                Kind::List
            } else {
                Kind::Resources
            }
        }
        "resources/templates/list" if resources => Kind::Templates,
        "resources/read" if resources => {
            let Some(params) = params else {
                return refused(vec![issue(&["params"], "object", None)]);
            };
            match get(params, "uri") {
                Some(J::Str(_)) => {
                    let uri = text(get(params, "uri")).unwrap_or_default();
                    if DOCS.iter().any(|(u, _)| *u == uri) {
                        Kind::Read(uri)
                    } else {
                        Kind::Error(
                            -32602,
                            format!("MCP error -32602: Resource {uri} not found"),
                        )
                    }
                }
                other => refused(vec![issue(&["params", "uri"], "string", other)]),
            }
        }
        "tools/call" => {
            let Some(params) = params else {
                return refused(vec![issue(&["params"], "object", None)]);
            };
            // TaskAugmentedRequestParams, extended: `task`, then `name` and
            // `arguments`, in zod's order.
            let mut issues = Vec::new();
            let task = get(params, "task");
            if task.is_some_and(|t| !matches!(t, J::Obj(_))) {
                issues.push(issue(&["params", "task"], "object", task));
            }
            let name = get(params, "name");
            if !matches!(name, Some(J::Str(_))) {
                issues.push(issue(&["params", "name"], "string", name));
            }
            let args = get(params, "arguments");
            if args.is_some_and(|a| !matches!(a, J::Obj(_))) {
                issues.push(issue(&["params", "arguments"], "record", args));
            }
            if !issues.is_empty() {
                return refused(issues);
            }
            if task.is_some() {
                return Kind::Error(
                    -32603,
                    "Server does not support task creation (required for tools/call)".into(),
                );
            }
            let name = text(name).unwrap_or_default();
            let Some(schema) = server.schemas.get(&name) else {
                return Kind::UnknownTool(name);
            };
            // The pinned SDK runs the object validator even for a tool whose
            // shape is empty. Never execute an omitted argument.
            let Some(args) = args else {
                return Kind::Invalid(
                    name,
                    "Invalid input: expected object, received undefined".into(),
                );
            };
            let lines = arguments(schema, args);
            if lines.is_empty() {
                Kind::Tool {
                    name,
                    args: args.clone(),
                }
            } else {
                Kind::Invalid(name, lines.join("\n"))
            }
        }
        _ => Kind::Error(-32601, "Method not found".into()),
    }
}

/// `InitializeRequestSchema`'s required members, in its order. The optional
/// members of `capabilities` and `clientInfo` are not checked here.
fn init_issues(params: Option<&J>) -> Vec<J> {
    let Some(params) = params else {
        return vec![issue(&["params"], "object", None)];
    };
    let mut issues = Vec::new();
    let version = get(params, "protocolVersion");
    if !matches!(version, Some(J::Str(_))) {
        issues.push(issue(&["params", "protocolVersion"], "string", version));
    }
    let capabilities = get(params, "capabilities");
    if !matches!(capabilities, Some(J::Obj(_))) {
        issues.push(issue(&["params", "capabilities"], "object", capabilities));
    }
    match get(params, "clientInfo") {
        Some(info @ J::Obj(_)) => {
            for member in ["name", "version"] {
                let v = get(info, member);
                if !matches!(v, Some(J::Str(_))) {
                    issues.push(issue(&["params", "clientInfo", member], "string", v));
                }
            }
        }
        other => issues.push(issue(&["params", "clientInfo"], "object", other)),
    }
    issues
}

/// What zod names a received value.
fn received(v: Option<&J>) -> &'static str {
    match v {
        None => "undefined",
        Some(J::Null) => "null",
        Some(J::Bool(_)) => "boolean",
        Some(J::Num(_)) => "number",
        Some(J::Str(_)) => "string",
        Some(J::Arr(_)) => "array",
        Some(J::Obj(_)) => "object",
    }
}
/// One `invalid_type` issue, as `ZodError.message` lists it.
fn issue(path: &[&str], expected: &str, value: Option<&J>) -> J {
    let s = |t: &str| J::Str(utf16(t));
    J::Obj(vec![
        (utf16("expected"), s(expected)),
        (utf16("code"), s("invalid_type")),
        (utf16("path"), J::Arr(path.iter().map(|p| s(p)).collect())),
        (
            utf16("message"),
            s(&format!(
                "Invalid input: expected {expected}, received {}",
                received(value)
            )),
        ),
    ])
}

// ── a tool's arguments, in zod's words ──────────────────────────────────────

/// One step of an issue's path: a member, or an array index.
enum Step {
    Key(String),
    Index(usize),
}
/// `targets[0].container`, as the SDK prints a path.
fn at(path: &[Step]) -> String {
    let mut out = String::new();
    for step in path {
        match step {
            Step::Key(k) if out.is_empty() => out.push_str(k),
            Step::Key(k) => {
                out.push('.');
                out.push_str(k);
            }
            Step::Index(i) => out.push_str(&format!("[{i}]")),
        }
    }
    out
}

/// Every issue the tool's input schema finds in `args`, one line each, in
/// zod's order: the shape's members in order, an array's items before its
/// length, a type issue alone.
pub(super) fn arguments(schema: &J, args: &J) -> Vec<String> {
    let mut out = Vec::new();
    let mut path = Vec::new();
    object(schema, args, &mut path, &mut out);
    out
}
fn push(out: &mut Vec<String>, path: &[Step], message: String) {
    if path.is_empty() {
        out.push(message);
    } else {
        out.push(format!("{message} at {}", at(path)));
    }
}
fn object(schema: &J, value: &J, path: &mut Vec<Step>, out: &mut Vec<String>) {
    let required: Vec<String> = match get(schema, "required") {
        Some(J::Arr(names)) => names.iter().filter_map(|n| text(Some(n))).collect(),
        _ => Vec::new(),
    };
    let Some(J::Obj(properties)) = get(schema, "properties") else {
        return;
    };
    for (key, rule_of) in properties {
        let key = String::from_utf16_lossy(key);
        let given = get(value, &key);
        if given.is_none() && !required.contains(&key) {
            continue;
        }
        path.push(Step::Key(key));
        rule(rule_of, given, path, out);
        path.pop();
    }
}
const SAFE: f64 = 9_007_199_254_740_991.0;
fn rule(rule: &J, value: Option<&J>, path: &mut Vec<Step>, out: &mut Vec<String>) {
    let bound = |word: &str| match get(rule, word) {
        Some(J::Num(n)) => Some(*n),
        _ => None,
    };
    if let Some(J::Arr(options)) = get(rule, "enum") {
        if !value.is_some_and(|v| options.contains(v)) {
            let names: Vec<String> = options
                .iter()
                .map(|o| reports::stringify(Some(o)))
                .collect();
            push(
                out,
                path,
                format!("Invalid option: expected one of {}", names.join("|")),
            );
        }
        return;
    }
    let kind = text(get(rule, "type")).unwrap_or_default();
    let record =
        get(rule, "propertyNames").is_some() || get(rule, "additionalProperties").is_some();
    let expected = match kind.as_str() {
        "integer" => "number",
        "object" if record => "record",
        other => other,
    };
    let fits = match (kind.as_str(), value) {
        ("string", Some(J::Str(_)))
        | ("boolean", Some(J::Bool(_)))
        | ("array", Some(J::Arr(_)))
        | ("object", Some(J::Obj(_))) => true,
        ("number" | "integer", Some(J::Num(n))) => n.is_finite(),
        _ => false,
    };
    if !fits {
        push(
            out,
            path,
            format!(
                "Invalid input: expected {expected}, received {}",
                received(value)
            ),
        );
        return;
    }
    match value {
        Some(J::Num(n)) => {
            let int = kind == "integer";
            if int && n.fract() != 0.0 {
                push(
                    out,
                    path,
                    "Invalid input: expected int, received number".into(),
                );
                return;
            }
            let word = |b: f64| {
                if int && b.abs() == SAFE {
                    "int"
                } else {
                    "number"
                }
            };
            if let Some(b) = bound("minimum").filter(|b| n < b) {
                push(
                    out,
                    path,
                    format!(
                        "Too small: expected {} to be >={}",
                        word(b),
                        reports::number(b)
                    ),
                );
            }
            if let Some(b) = bound("maximum").filter(|b| n > b) {
                push(
                    out,
                    path,
                    format!(
                        "Too big: expected {} to be <={}",
                        word(b),
                        reports::number(b)
                    ),
                );
            }
        }
        Some(J::Str(s)) => {
            let len = s.len() as f64;
            if let Some(b) = bound("minLength").filter(|b| len < *b) {
                push(
                    out,
                    path,
                    format!(
                        "Too small: expected string to have >={} characters",
                        reports::number(b)
                    ),
                );
            }
            if let Some(b) = bound("maxLength").filter(|b| len > *b) {
                push(
                    out,
                    path,
                    format!(
                        "Too big: expected string to have <={} characters",
                        reports::number(b)
                    ),
                );
            }
        }
        Some(J::Arr(items)) => {
            if let Some(each) = get(rule, "items") {
                for (i, item) in items.iter().enumerate() {
                    path.push(Step::Index(i));
                    self::rule(each, Some(item), path, out);
                    path.pop();
                }
            }
            let len = items.len() as f64;
            let (min, max) = (bound("minItems"), bound("maxItems"));
            match (min, max) {
                (Some(a), Some(b)) if a == b && len != a => {
                    let (word, sign) = if len < a {
                        ("Too small", "")
                    } else {
                        ("Too big", "")
                    };
                    push(
                        out,
                        path,
                        format!(
                            "{word}: expected array to have {sign}exactly {} items",
                            reports::number(a)
                        ),
                    );
                }
                _ => {
                    if let Some(b) = min.filter(|b| len < *b) {
                        push(
                            out,
                            path,
                            format!(
                                "Too small: expected array to have >={} items",
                                reports::number(b)
                            ),
                        );
                    }
                    if let Some(b) = max.filter(|b| len > *b) {
                        push(
                            out,
                            path,
                            format!(
                                "Too big: expected array to have <={} items",
                                reports::number(b)
                            ),
                        );
                    }
                }
            }
        }
        Some(v @ J::Obj(_)) if !record && get(rule, "properties").is_some() => {
            object(rule, v, path, out);
        }
        _ => {}
    }
}

/// Whether every word of every tool's input schema is one `arguments` reads
/// (a test holds this for the catalog's 49 tools).
#[cfg(test)]
pub(super) fn known(rule: &J) -> bool {
    let J::Obj(words) = rule else { return false };
    words.iter().all(|(k, v)| match String::from_utf16_lossy(k).as_str() {
        "$schema" | "description" | "type" | "enum" | "minimum" | "maximum" | "minLength"
        | "maxLength" | "minItems" | "maxItems" | "required" => true,
        // Only the record the SDK words: any value under a string key.
        "additionalProperties" => matches!(v, J::Obj(w) if w.is_empty()),
        "propertyNames" => matches!(v, J::Obj(w) if w.len() == 1 && text(get(v, "type")).as_deref() == Some("string")),
        "items" => known(v),
        "properties" => matches!(v, J::Obj(members) if members.iter().all(|(_, r)| known(r))),
        _ => false,
    })
}

// ── `/mcp`'s two documents ──────────────────────────────────────────────────

/// The resources `/mcp` offers, by URI and file.
pub(super) const DOCS: [(&str, &str); 2] = [
    ("daedalus://docs/architecture", "ARCHITECTURE.md"),
    ("daedalus://docs/builds", "BUILDS.md"),
];
/// `resources/list`, as the app listed them.
pub(super) const RESOURCES: &str = r#"{"resources":[{"uri":"daedalus://docs/architecture","name":"ARCHITECTURE.md","title":"Daedalus architecture","description":"The engine as built: the root helper, the apply flow, the server-function seam, and what writes where.","mimeType":"text/markdown"},{"uri":"daedalus://docs/builds","name":"BUILDS.md","title":"How the box builds an app","description":"The push → GitHub App webhook → Railpack build → zot → deploy loop the write tools drive.","mimeType":"text/markdown"}]}"#;
/// The directory the host gives the controller with both documents, from
/// the engine revision it was built from (`stacks/daedalus/mcp-tokens.nix`).
pub(super) const DOCS_DIR: &str = "DAEDALUS_MCP_DOCS";

#[cfg(test)]
tokio::task_local! {
    pub(super) static DOCS_AT: std::path::PathBuf;
}
fn docs_dir() -> Option<std::path::PathBuf> {
    #[cfg(test)]
    if let Ok(dir) = DOCS_AT.try_with(Clone::clone) {
        return Some(dir);
    }
    std::env::var_os(DOCS_DIR)
        .map(std::path::PathBuf::from)
        .filter(|p| p.is_absolute())
}

/// `resources/read`'s result: the document's text, or why it is not here.
pub(super) async fn read(uri: &str) -> String {
    let file = DOCS.iter().find(|(u, _)| *u == uri).map_or("", |(_, f)| *f);
    let path = docs_dir().map(|d| d.join(file));
    let text = match &path {
        Some(p) => tokio::fs::read_to_string(p).await.ok(),
        None => None,
    };
    let text = text.unwrap_or_else(|| {
        let shown = path.map_or_else(|| format!("${DOCS_DIR}/{file}"), |p| p.display().to_string());
        format!(
            "{file} is not readable at {shown}.\n\nThe controller reads both design documents from the engine revision it was built from; one started without them looks exactly like this. Read the file from the engine repository instead."
        )
    });
    format!(
        "{{\"contents\":[{{\"uri\":{},\"mimeType\":\"text/markdown\",\"text\":{}}}]}}",
        quote(uri),
        quote(&text)
    )
}
