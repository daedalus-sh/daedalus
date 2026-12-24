use super::*;
use daedalus_controller_core::operations::Mode;
use http_body_util::BodyExt;
use serde::Deserialize;

/// `protocol.json` and `rest.json`: requests to the endpoints and the
/// replies the app's MCP SDK gave them, recorded before the app's MCP code
/// was removed (6.9.5). `rest.json` holds every request the controller used
/// to leave to the app (each error the SDK words, an unknown tool, a tool's
/// arguments its schema refuses, `/mcp`'s resources, a GET, a bad token),
/// all with a read token; the documents read as `FIXTURE <file>\n`.
#[derive(Deserialize)]
pub(crate) struct Case {
    request: Sent,
    reply: Got,
}
#[derive(Deserialize)]
struct Sent {
    path: String,
    #[serde(default = "post")]
    method: String,
    headers: BTreeMap<String, String>,
    body: String,
    #[serde(default = "yes")]
    auth: bool,
}
fn post() -> String {
    "POST".into()
}
fn yes() -> bool {
    true
}
#[derive(Deserialize)]
struct Got {
    status: u16,
    headers: BTreeMap<String, String>,
    body: String,
}

fn cases() -> Vec<Case> {
    let mut all: Vec<Case> = serde_json::from_str(include_str!("protocol.json")).unwrap();
    all.extend(serde_json::from_str::<Vec<Case>>(include_str!("rest.json")).unwrap());
    all
}
fn headers(sent: &Sent) -> HeaderMap {
    let mut map = HeaderMap::new();
    for (k, v) in &sent.headers {
        map.insert(
            header::HeaderName::from_bytes(k.as_bytes()).unwrap(),
            v.parse().unwrap(),
        );
    }
    map
}

/// What the controller sends for one recorded request: a non-POST is the
/// 405 before any token, a bad token the gate's 401, the rest the door's.
async fn reply(ctx: &operations::Context, sent: &Sent) -> Response<Body> {
    if sent.method != "POST" {
        return not_post();
    }
    if !sent.auth {
        return gate::Refusal::Unauthorized.response();
    }
    match plan(&sent.path, &headers(sent), sent.body.as_bytes()) {
        Plan::Reply(status, body) => Plan::reply(status, body),
        Plan::Rust(call) => answer(ctx, call, "read", "test").await,
    }
}

fn repeats_an_id(body: &str) -> bool {
    let Ok(serde_json::Value::Array(items)) = serde_json::from_str(body) else {
        return false;
    };
    let ids: Vec<String> = items
        .iter()
        .filter_map(|m| m.get("id").map(|id| id.to_string()))
        .collect();
    let mut unique = ids.clone();
    unique.sort();
    unique.dedup();
    unique.len() != ids.len()
}

#[tokio::test]
async fn the_door_answers_every_request_as_the_app_did() {
    let (total, differs) = answered(cases()).await;
    assert_eq!(total, 117);
    assert_eq!(differs, 1);
}

/// Every recorded request but one kind is answered here byte for byte as the app
/// answered it: status, the headers a client reads, and body.
/// How many there were, and how many of the one kind.
pub(crate) async fn answered(all: Vec<Case>) -> (usize, usize) {
    let ctx = operations::Context::configured();
    let docs = std::env::temp_dir().join(format!("mcp-docs-{}-{}", std::process::id(), all.len()));
    std::fs::create_dir_all(&docs).unwrap();
    for (_, file) in door::DOCS {
        std::fs::write(docs.join(file), format!("FIXTURE {file}\n")).unwrap();
    }
    let mut differs = 0;
    let total = all.len();
    for case in all {
        let sent = &case.request;
        let ours = door::DOCS_AT.scope(docs.clone(), reply(&ctx, sent)).await;
        let what = format!("{} {} {}", sent.method, sent.path, sent.body);
        // The one difference, on purpose: the SDK runs every request of a
        // batch whose ids repeat and answers one of them; the door refuses
        // the batch whole, so a write never runs twice for one answer.
        if repeats_an_id(&sent.body) {
            assert_eq!(ours.status(), StatusCode::BAD_REQUEST, "{what}");
            let body = ours.into_body().collect().await.unwrap().to_bytes();
            assert_eq!(
                std::str::from_utf8(&body).unwrap(),
                r#"{"jsonrpc":"2.0","error":{"code":-32700,"message":"Parse error: Invalid JSON-RPC message"},"id":null}"#
            );
            differs += 1;
            continue;
        }
        assert_eq!(ours.status().as_u16(), case.reply.status, "{what}");
        for name in [
            "content-type",
            "allow",
            "www-authenticate",
            "mcp-session-id",
        ] {
            assert_eq!(
                ours.headers().get(name).map(|v| v.to_str().unwrap()),
                case.reply.headers.get(name).map(String::as_str),
                "{name}: {what}"
            );
        }
        let body = ours.into_body().collect().await.unwrap().to_bytes();
        assert_eq!(
            std::str::from_utf8(&body).unwrap(),
            case.reply.body,
            "{what}"
        );
    }
    std::fs::remove_dir_all(docs).unwrap();
    (total, differs)
}

/// Started without its documents, `/mcp` still answers a read, saying where
/// it looked.
#[tokio::test]
async fn a_missing_document_says_where_it_was_looked_for() {
    let text = door::DOCS_AT
        .scope(
            std::path::PathBuf::from("/nonexistent"),
            door::read("daedalus://docs/builds"),
        )
        .await;
    let at = std::path::Path::new("/nonexistent").join("BUILDS.md");
    let at = serde_json::to_string(&at).unwrap();
    let at = format!("BUILDS.md is not readable at {}.", at.trim_matches('"'));
    assert!(text.contains(&at));
    assert!(text.starts_with(
        r#"{"contents":[{"uri":"daedalus://docs/builds","mimeType":"text/markdown","text":"#
    ));
}

/// The door words every schema keyword the endpoints use; one it did not
/// know would be refused or passed without the SDK's message.
#[test]
fn every_schema_is_one_the_door_words() {
    for (path, server) in DOOR.iter() {
        for (name, schema) in &server.schemas {
            assert!(door::known(schema), "{path} {name}");
        }
    }
}

/// No row decides a plan: a known tool is a call, a list is the list, an
/// argument its schema refuses is the SDK's error, another endpoint's tool
/// is unknown here.
#[test]
fn a_plan_needs_no_rows() {
    let mut h = HeaderMap::new();
    h.insert(
        header::ACCEPT,
        "application/json, text/event-stream".parse().unwrap(),
    );
    h.insert(header::CONTENT_TYPE, "application/json".parse().unwrap());
    let kind = |body: &str| match plan("/mcp", &h, body.as_bytes()) {
        Plan::Rust(call) => call.kind,
        Plan::Reply(status, _) => panic!("{status}: {body}"),
    };
    let call = |args: &str| {
        format!(
            r#"{{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{{"name":"logs.search","arguments":{{"container":"x",{args}}}}}}}"#
        )
    };
    assert!(matches!(kind(&call(r#""limit":3"#)), Kind::Tool { .. }));
    // Unknown properties pass, as zod strips them.
    assert!(matches!(kind(&call(r#""other":1"#)), Kind::Tool { .. }));
    assert!(matches!(
        kind(r#"{"jsonrpc":"2.0","id":3,"method":"tools/list"}"#),
        Kind::List
    ));
    for bad in [
        r#""limit":0"#,
        r#""limit":201"#,
        r#""limit":2.5"#,
        r#""limit":"3""#,
    ] {
        assert!(matches!(kind(&call(bad)), Kind::Invalid(..)), "{bad}");
    }
    let other = r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"sample.now","arguments":{}}}"#;
    assert!(matches!(kind(other), Kind::UnknownTool(_)));
}

/// A write tool refuses a read token in the app's words, before its
/// handler; the result is the SDK's shape.
#[tokio::test]
async fn a_read_token_cannot_write() {
    let ctx = operations::Context::configured();
    let outcome = run(&ctx, "/mcp", "build.now", J::Obj(vec![]), "read")
        .await
        .unwrap();
    assert_eq!(
        outcome.result(),
        r#"{"content":[{"type":"text","text":"build.now needs a write token; this token is read-only, so nothing was done."}],"isError":true}"#
    );
}

/// What asks first is refused to an assistant whatever its token may do, and
/// so is another group's tool, before any handler.
#[tokio::test]
async fn an_assistant_is_refused_what_asks_first_and_another_groups_tools() {
    let ctx = operations::Context::configured();
    for action in declared::all() {
        for group in groups() {
            let own = action.ai.as_ref().is_some_and(|t| t.path == group);
            if own && action.mode != Mode::Ask {
                continue;
            }
            for scope in ["read", "write"] {
                let out = run(&ctx, group, action.id, J::Obj(vec![]), scope)
                    .await
                    .unwrap();
                assert!(out.error, "{} at {group}", action.id);
                let said = out.result();
                assert_eq!(
                    said.contains("needs a person to say yes"),
                    action.mode == Mode::Ask,
                    "{said}"
                );
            }
        }
    }
}

#[test]
fn pretty_is_json_stringify_with_two_spaces() {
    let v = reports::parse(r#"{"b":[1,{"2":null,"1":"x"}],"a":{},"c":[],"d":1e21}"#).unwrap();
    assert_eq!(
        pretty(&v),
        "{\n  \"b\": [\n    1,\n    {\n      \"1\": \"x\",\n      \"2\": null\n    }\n  ],\n  \"a\": {},\n  \"c\": [],\n  \"d\": 1e+21\n}"
    );
}

/// Every tool of the catalog has a handler, and no handler is for another.
#[test]
fn every_catalog_tool_has_a_handler() {
    for (name, _) in tools::HANDLERS {
        assert!(
            declared::find(name).is_some_and(|a| a.ai.is_some()),
            "{name}"
        );
    }
    for door in DOOR.values() {
        for name in door.schemas.keys() {
            assert!(handler(name).is_some(), "{name}");
        }
    }
}

#[tokio::test]
async fn site_tools_keep_the_existing_endpoint_and_write_scope() {
    let ctx = operations::Context::configured();
    for (name, mode) in [
        ("site.get", Mode::Read),
        ("apply.preview", Mode::Read),
        ("apply.discard", Mode::Write),
    ] {
        assert_eq!(declared::find(name).unwrap().mode, mode);
        assert!(DOOR["/mcp"].schemas.contains_key(name));
        assert!(handler(name).is_some());
    }
    let refused = run(&ctx, "/mcp", "apply.discard", J::Obj(vec![]), "read")
        .await
        .unwrap();
    assert!(refused
        .result()
        .contains("apply.discard needs a write token"));
    // Scope by itself cannot bypass the request-scoped actor and nonce.
    assert!(run(&ctx, "/mcp", "apply.discard", J::Obj(vec![]), "write")
        .await
        .is_err());
}

/// What the endpoint `path` lists, for the actions' snapshot.
pub(in crate::service::web) fn list(path: &str) -> &'static str {
    &DOOR[path].tools
}
pub(in crate::service::web) fn names(path: &str) -> Vec<String> {
    DOOR[path].schemas.keys().cloned().collect()
}
pub(in crate::service::web) async fn refused_to_a_read_token(
    ctx: &operations::Context,
    tool: &str,
) -> String {
    let group = declared::find(tool).unwrap().ai.as_ref().unwrap().path;
    let out = run(ctx, group, tool, J::Obj(vec![]), "read").await.unwrap();
    assert!(out.error);
    match out.content.as_slice() {
        [Content::Text(text)] => text.clone(),
        _ => panic!("{tool}"),
    }
}
