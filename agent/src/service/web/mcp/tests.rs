use super::*;
use daedalus_controller_core::operations::Catalog;
use http_body_util::BodyExt;
use serde::Deserialize;

/// `protocol.json`: requests to the app's three endpoints and its replies,
/// recorded from the app's own MCP SDK (`app/src/host/mcp/protocol.test.ts`).
#[derive(Deserialize)]
struct Case {
    request: Sent,
    reply: Got,
}
#[derive(Deserialize)]
struct Sent {
    path: String,
    headers: BTreeMap<String, String>,
    body: String,
}
#[derive(Deserialize)]
struct Got {
    status: u16,
    headers: BTreeMap<String, String>,
    body: String,
}

fn cases() -> Vec<Case> {
    serde_json::from_str(include_str!("protocol.json")).unwrap()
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

/// With every tool of an endpoint moved, each request the controller takes
/// is answered byte for byte as the app answers it, and each one it leaves
/// (every error the SDK words, an unknown tool, `/mcp`'s resources) is one
/// the app answers. The SDK's successes for the endpoint's own methods are
/// all taken.
#[tokio::test]
async fn the_door_answers_as_the_app_does() {
    let ctx = operations::Context::configured();
    let catalog = Catalog::load().unwrap();
    let mut served = 0;
    for case in cases() {
        let plan = plan(
            &case.request.path,
            &headers(&case.request),
            case.request.body.as_bytes(),
            |_| Some(Owner::Rust),
        );
        let method = reports::parse(&case.request.body)
            .and_then(|m| text(get(&m, "method")))
            .unwrap_or_default();
        let ours = matches!(
            method.as_str(),
            "initialize" | "ping" | "tools/list" | "notifications/initialized"
        ) && !case.reply.body.contains("\"error\"");
        let Plan::Rust(call) = plan else {
            assert!(
                !ours,
                "{} {}: left to the app",
                case.request.path, case.request.body
            );
            continue;
        };
        assert!(ours, "{} {}: taken", case.request.path, case.request.body);
        let reply = answer(&ctx, &catalog, call, "read").await;
        assert_eq!(reply.status().as_u16(), case.reply.status);
        assert_eq!(
            reply
                .headers()
                .get(header::CONTENT_TYPE)
                .map(|v| v.to_str().unwrap()),
            case.reply.headers.get("content-type").map(String::as_str)
        );
        let body = reply.into_body().collect().await.unwrap().to_bytes();
        assert_eq!(
            std::str::from_utf8(&body).unwrap(),
            case.reply.body,
            "{} {}",
            case.request.path,
            case.request.body
        );
        served += 1;
    }
    // Four initializes, the notification, ping and two lists, per endpoint.
    assert_eq!(served, 24);
}

/// A tool is taken only when its row says so; the endpoint's own methods
/// only when every tool of it has moved.
#[test]
fn a_plan_follows_the_rows() {
    let mut h = HeaderMap::new();
    h.insert(
        header::ACCEPT,
        "application/json, text/event-stream".parse().unwrap(),
    );
    h.insert(header::CONTENT_TYPE, "application/json".parse().unwrap());
    let call = br#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"aoe.history","arguments":{"limit":3}}}"#;
    let list = br#"{"jsonrpc":"2.0","id":3,"method":"tools/list"}"#;
    let only = |owner: Owner| {
        move |tool: &str| {
            Some(if tool == "aoe.history" {
                owner
            } else {
                Owner::Legacy
            })
        }
    };
    assert!(matches!(
        plan("/mcp/aoe", &h, call, only(Owner::Rust)),
        Plan::Rust(_)
    ));
    assert!(matches!(
        plan("/mcp/aoe", &h, call, only(Owner::Compare)),
        Plan::Compare(_)
    ));
    assert_eq!(
        plan("/mcp/aoe", &h, call, only(Owner::Legacy)),
        Plan::Legacy
    );
    assert_eq!(plan("/mcp/aoe", &h, list, only(Owner::Rust)), Plan::Legacy);
    // Arguments the schema refuses are the app's to word.
    for bad in [
        r#"{"limit":0}"#,
        r#"{"limit":51}"#,
        r#"{"limit":2.5}"#,
        r#"{"limit":"3"}"#,
    ] {
        let body = format!(
            r#"{{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{{"name":"aoe.history","arguments":{bad}}}}}"#
        );
        assert_eq!(
            plan("/mcp/aoe", &h, body.as_bytes(), only(Owner::Rust)),
            Plan::Legacy,
            "{bad}"
        );
    }
    // Unknown properties pass, as zod strips them; missing arguments do not.
    let extra = br#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"aoe.history","arguments":{"other":1}}}"#;
    assert!(matches!(
        plan("/mcp/aoe", &h, extra, only(Owner::Rust)),
        Plan::Rust(_)
    ));
    let bare = br#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"aoe.history"}}"#;
    assert!(matches!(
        plan("/mcp/aoe", &h, bare, only(Owner::Rust)),
        Plan::Rust(Call {
            kind: Kind::MissingArguments(_),
            ..
        })
    ));
    // A tool of another endpoint is not this one's.
    let other = br#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"league.history","arguments":{}}}"#;
    assert_eq!(
        plan("/mcp/aoe", &h, other, |_| Some(Owner::Rust)),
        Plan::Legacy
    );
}

/// A write tool refuses a read token in the app's words, before its
/// handler; the result is the SDK's shape.
#[tokio::test]
async fn a_read_token_cannot_write() {
    let ctx = operations::Context::configured();
    let catalog = Catalog::load().unwrap();
    let outcome = run(&ctx, &catalog, "aoe.name", J::Obj(vec![]), "read")
        .await
        .unwrap();
    assert_eq!(
        outcome.result(),
        r#"{"content":[{"type":"text","text":"aoe.name needs a write token; this token is read-only, so nothing was done."}],"isError":true}"#
    );
}

#[test]
fn pretty_is_json_stringify_with_two_spaces() {
    let v = reports::parse(r#"{"b":[1,{"2":null,"1":"x"}],"a":{},"c":[],"d":1e21}"#).unwrap();
    assert_eq!(
        pretty(&v),
        "{\n  \"b\": [\n    1,\n    {\n      \"1\": \"x\",\n      \"2\": null\n    }\n  ],\n  \"a\": {},\n  \"c\": [],\n  \"d\": 1e+21\n}"
    );
}

/// The evaluation's list of tools with a handler is the registry's.
#[test]
fn the_catalog_names_every_tool_handler() {
    let listed: Vec<String> = serde_json::from_str(include_str!(
        "../../../../controller-core/catalog/rust-mcp-tools.json"
    ))
    .unwrap();
    assert_eq!(listed, handled());
}

/// At `both`, an age read a moment later is the same answer; anything else
/// that differs, a reordered member or a count, is not, and says where.
#[test]
fn ages_move_and_nothing_else_does() {
    let ours = Outcome::value(
        &reports::parse(r#"{"mail":{"lastSend":{"agoSeconds":100.5,"unit":"u"}},"firing":0}"#)
            .unwrap(),
    );
    let theirs = |body: &str| {
        format!(
            "{{\"content\":[{{\"type\":\"text\",\"text\":{}}}]}}",
            quote(&pretty(&reports::parse(body).unwrap()))
        )
    };
    let mut at = Vec::new();
    assert!(same(
        "alerts.recent",
        &ours,
        &theirs(r#"{"mail":{"lastSend":{"agoSeconds":99.25,"unit":"u"}},"firing":0}"#),
        &mut at
    ));
    assert!(!same(
        "alerts.recent",
        &ours,
        &theirs(r#"{"mail":{"lastSend":{"agoSeconds":9,"unit":"u"}},"firing":1}"#),
        &mut at
    ));
    assert_eq!(at, ["/mail/lastSend/agoSeconds", "/firing"]);
    at.clear();
    assert!(!same(
        "alerts.recent",
        &ours,
        &theirs(r#"{"firing":0,"mail":{"lastSend":{"agoSeconds":100.5,"unit":"u"}}}"#),
        &mut at
    ));
    assert!(!same(
        "health",
        &ours,
        &theirs(r#"{"mail":{"lastSend":{"agoSeconds":100,"unit":"u"}},"firing":0}"#),
        &mut at
    ));
}

/// `dns.records` allows each counter its own move: bytes by a mebibyte, a
/// count by 500, an age by a minute.
#[test]
fn each_member_moves_by_its_own_allowance() {
    let ours = Outcome::value(
        &reports::parse(r#"{"store":{"bytes":1000000,"sinceSeconds":10},"tally":{"total":48}}"#)
            .unwrap(),
    );
    let theirs = |body: &str| {
        format!(
            "{{\"content\":[{{\"type\":\"text\",\"text\":{}}}]}}",
            quote(&pretty(&reports::parse(body).unwrap()))
        )
    };
    let mut at = Vec::new();
    assert!(same(
        "dns.records",
        &ours,
        &theirs(r#"{"store":{"bytes":1500000,"sinceSeconds":40},"tally":{"total":50}}"#),
        &mut at
    ));
    assert!(!same(
        "dns.records",
        &ours,
        &theirs(r#"{"store":{"bytes":1000000,"sinceSeconds":100},"tally":{"total":48}}"#),
        &mut at
    ));
    assert_eq!(at, ["/store/sinceSeconds"]);
}

#[tokio::test]
async fn site_tools_keep_the_existing_endpoint_and_write_scope() {
    let ctx = operations::Context::configured();
    let catalog = Catalog::load().unwrap();
    for (name, mode) in [
        ("site.get", Mode::Read),
        ("apply.preview", Mode::Read),
        ("apply.discard", Mode::Write),
    ] {
        assert_eq!(catalog.mcp_tool(name).unwrap().1.mode, mode);
        assert!(owner(&catalog, "/mcp", name).is_some());
        assert!(owner(&catalog, "/mcp/aoe", name).is_none());
        assert!(handler(name).is_some());
    }
    let refused = run(&ctx, &catalog, "apply.discard", J::Obj(vec![]), "read")
        .await
        .unwrap();
    assert!(refused
        .result()
        .contains("apply.discard needs a write token"));
    // Scope by itself cannot bypass the request-scoped actor and nonce.
    assert!(
        run(&ctx, &catalog, "apply.discard", J::Obj(vec![]), "write")
            .await
            .is_err()
    );
}
