//! Streamable HTTP in JSON response mode. `door.rs` reads every item of a
//! batch before any call runs; a batch the controller will not split (an
//! invalid item, two requests with one id, a cancellation) is refused whole.
use super::*;
use crate::service::web::machine_writes::{Grant, GRANT};

/// SDK 1.30 mediaTypeEssence accepts case and parameters, even an empty
/// parameter tail. A comma may join duplicate values. Accept it only in
/// a well-formed quoted parameter of an otherwise valid header.
pub(super) fn json_type(header: &str) -> bool {
    let (media, tail) = header.split_once(';').unwrap_or((header, ""));
    if !media.trim().eq_ignore_ascii_case("application/json") {
        return false;
    }
    if !tail.contains(',') {
        return true;
    }
    if tail.contains('\t') {
        return false;
    }
    let token = |c: char| c.is_ascii_alphanumeric() || "!#$%&'*+-.^_`|~".contains(c);
    let mut tail = tail.trim();
    loop {
        let Some((name, rest)) = tail.split_once('=') else {
            return false;
        };
        if name.trim().is_empty() || !name.trim().chars().all(token) {
            return false;
        }
        let value = rest.trim_start();
        let end = if let Some(quoted) = value.strip_prefix('"') {
            let mut escaped = false;
            let Some(end) = quoted.find(|c| {
                if escaped {
                    escaped = false;
                    false
                } else {
                    escaped = c == '\\';
                    c == '"'
                }
            }) else {
                return false;
            };
            end + 2
        } else {
            let n = value.chars().take_while(|c| token(*c)).count();
            if n == 0 {
                return false;
            }
            n
        };
        let rest = value[end..].trim_start();
        if rest.is_empty() {
            return true;
        }
        let Some(next) = rest.strip_prefix(';') else {
            return false;
        };
        tail = next.trim_start();
    }
}

/// These checks apply even to a single call. Invalid metadata fails in
/// JSONRPCMessageSchema before the SDK hands any tool to its handler.
pub(super) fn metadata_ok(params: Option<&J>) -> bool {
    let Some(meta) = params.and_then(|p| get(p, "_meta")) else {
        return true;
    };
    if !matches!(meta, J::Obj(_)) {
        return false;
    }
    if let Some(progress) = get(meta, "progressToken") {
        if !matches!(progress, J::Str(_))
            && !matches!(progress,J::Num(n) if n.fract()==0. && n.abs()<=9_007_199_254_740_991.)
        {
            return false;
        }
    }
    get(meta, "io.modelcontextprotocol/related-task")
        .is_none_or(|t| matches!(get(t, "taskId"), Some(J::Str(_))))
}

pub(super) fn refused() -> Response<Body> {
    let mut r = json(
        r#"{"jsonrpc":"2.0","error":{"code":-32700,"message":"Parse error: Invalid JSON-RPC message"},"id":null}"#,
    );
    *r.status_mut() = StatusCode::BAD_REQUEST;
    r
}

/// The SDK uses request order and omits notifications. With just one
/// response it emits an object even for an array request. Derive each
/// admission key from the grant's nonce and stable ordinal, never user IDs.
pub(super) async fn answer(
    ctx: &operations::Context,
    catalog: &Catalog,
    calls: Vec<Call>,
    scope: &str,
) -> Response<Body> {
    let grant = GRANT.try_with(Clone::clone).ok();
    if scope == "write"
        && grant.as_ref().is_none_or(|g| {
            g.request.is_empty()
                || g.actor
                    .as_ref()
                    .and_then(|a| a.strip_prefix("mcp:"))
                    .is_none_or(|label| label.trim().is_empty())
        })
    {
        return refused();
    }
    let mut replies = Vec::with_capacity(calls.len());
    for (index, call) in calls.into_iter().enumerate() {
        let answer = one_answer(ctx, catalog, call, scope);
        replies.push(if let Some(g) = &grant {
            GRANT
                .scope(
                    Grant::own(g.actor.clone(), &format!("{}:{index}", g.request)),
                    answer,
                )
                .await
        } else {
            answer.await
        });
    }
    if replies.len() == 1 {
        json(&replies[0])
    } else {
        json(&format!("[{}]", replies.join(",")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use http_body_util::BodyExt;
    use serde_json::{json, Value};
    fn tool(id: u32) -> Value {
        json!({"method":"tools/call","jsonrpc":"2.0","id":id,"params":{"name":"deploy.trigger","arguments":{"app":"demo"}}})
    }
    fn plan_for(body: Value) -> Plan {
        let mut h = HeaderMap::new();
        h.append(header::ACCEPT, "application/json".parse().unwrap());
        h.append(header::ACCEPT, "text/event-stream".parse().unwrap());
        h.insert(
            header::CONTENT_TYPE,
            "Application/Json; charset=utf-8".parse().unwrap(),
        );
        h.insert(header::CONTENT_ENCODING, "identity".parse().unwrap());
        let payload = format!("\u{feff}{body}");
        super::super::plan("/mcp", &h, payload.as_bytes())
    }
    #[test]
    fn sdk_content_type_and_metadata() {
        for header in [
            "application/json",
            "APPLICATION/JSON; charset=utf-8",
            "application/json;",
            "application/json; charset=",
            r#"application/json;x="a,b""#,
        ] {
            assert!(json_type(header))
        }
        for header in [
            "text/plain; a=application/json",
            "application/json, text/plain",
            "application/json; charset=utf-8, text/plain",
            r#"application/json;x="a,b", text/plain"#,
        ] {
            assert!(!json_type(header))
        }
        for meta in [
            json!({"progressToken":0,"client":"test"}),
            json!({"io.modelcontextprotocol/related-task":{"taskId":"t"}}),
        ] {
            let mut v = tool(12);
            v["params"]["_meta"] = meta;
            assert!(matches!(
                plan_for(v),
                Plan::Rust(Call {
                    kind: Kind::Tool { .. },
                    ..
                })
            ));
        }
        for meta in [
            json!(1),
            json!({"progressToken":2.5}),
            json!({"io.modelcontextprotocol/related-task":{"taskId":1}}),
        ] {
            let mut v = tool(12);
            v["params"]["_meta"] = meta;
            assert_eq!(plan_for(v), super::super::door::invalid_message());
        }
        // A task is never turned into a direct invocation.
        let mut v = tool(12);
        v["params"]["task"] = json!({"ttl":100});
        assert!(matches!(
            plan_for(v),
            Plan::Rust(Call {
                kind: Kind::Error(-32603, _),
                ..
            })
        ));
    }
    #[test]
    fn refuse_ambiguous_batches_before_any_call() {
        for other in [
            tool(12),
            json!({"method":"ping","jsonrpc":"2.0","id":1.5}),
            json!({"method":"notifications/cancelled","jsonrpc":"2.0","params":{"requestId":12}}),
        ] {
            assert_eq!(
                plan_for(json!([tool(12), other])),
                super::super::door::invalid_message()
            );
        }
        // Every other item is answered, each by its own method.
        let Plan::Rust(Call {
            kind: Kind::Batch(calls),
            ..
        }) = plan_for(json!([
            tool(12),
            {"method":"tools/call","jsonrpc":"2.0","id":13,"params":{"name":"apps.list","arguments":{}}},
            {"method":"no/such","jsonrpc":"2.0","id":14},
        ]))
        else {
            panic!("a batch")
        };
        assert!(matches!(calls[1].kind, Kind::Tool { .. }));
        assert!(matches!(calls[2].kind, Kind::Error(-32601, _)));
    }
    #[tokio::test]
    async fn scope_gate_per_item_and_response_shape() {
        let error = |id: u32| json!({"jsonrpc":"2.0","id":id,"result":{"content":[{"type":"text","text":"deploy.trigger needs a write token; this token is read-only, so nothing was done."}],"isError":true}});
        let ping = json!({"method":"ping","jsonrpc":"2.0","id":14});
        let notice = json!({"method":"notifications/initialized","jsonrpc":"2.0"});
        for (batch, want) in [
            (json!([tool(12)]), error(12)),
            (json!([notice, tool(12)]), error(12)),
            (
                json!([tool(12), ping, tool(13)]),
                json!([error(12),{"result":{},"jsonrpc":"2.0","id":14},error(13)]),
            ),
        ] {
            let Plan::Rust(call) = plan_for(batch) else {
                panic!("batch not owned")
            };
            let reply = super::super::answer(
                &operations::Context::configured(),
                &Catalog::load().unwrap(),
                call,
                "read",
            )
            .await;
            let bytes = reply.into_body().collect().await.unwrap().to_bytes();
            assert_eq!(serde_json::from_slice::<Value>(&bytes).unwrap(), want);
        }
    }
}

#[cfg(test)]
mod reads {
    use super::*;
    use crate::service::web::daily::diagnostics;
    use daedalus_queries::loki::diagnostics::{Reply, Request as Query, INPUT};
    use http_body_util::BodyExt;
    use serde_json::{json, Value};
    use std::{os::unix::fs::DirBuilderExt, time::Duration};
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::UnixListener,
    };

    fn read(id: u8) -> Value {
        json!({"jsonrpc":"2.0","method":"tools/call","id":id,"params":{"name":"logs.search","arguments":{"container":"demo"}}})
    }
    fn plan_for(body: Value) -> Plan {
        let mut h = HeaderMap::new();
        h.insert(
            header::ACCEPT,
            "application/json, text/event-stream".parse().unwrap(),
        );
        h.insert(header::CONTENT_TYPE, "application/json".parse().unwrap());
        super::super::plan("/mcp", &h, body.to_string().as_bytes())
    }
    async fn answer(body: Value) -> Value {
        let Plan::Rust(call) = plan_for(body) else {
            panic!("read escaped Rust")
        };
        let response = super::super::answer(
            &operations::Context::configured(),
            &Catalog::load().unwrap(),
            call,
            "read",
        )
        .await;
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        serde_json::from_slice(&bytes).unwrap()
    }
    #[tokio::test]
    async fn missing_arguments_are_never_an_empty_action() {
        let bare =
            json!({"jsonrpc":"2.0","id":12,"method":"tools/call","params":{"name":"apps.list"}});
        let expected = json!({"result":{"content":[{"type":"text","text":"MCP error -32602: Input validation error: Invalid arguments for tool apps.list: Invalid input: expected object, received undefined"}],"isError":true},"jsonrpc":"2.0","id":12});
        assert_eq!(answer(bare.clone()).await, expected);
        assert_eq!(answer(json!([bare])).await, expected);
    }
    #[test]
    fn invalid_read_batches_are_refused_whole() {
        let mut bad = read(2);
        bad["id"] = json!(null);
        for item in [bad, read(1)] {
            assert_eq!(
                plan_for(json!([item, read(1)])),
                super::super::door::invalid_message()
            );
        }
    }
    #[tokio::test]
    async fn log_grant_is_checked_before_and_after_each_query() -> anyhow::Result<()> {
        let denied = "Diagnostic authorization unavailable.";
        let batch = json!([read(1), read(2)]);
        let absent = answer(batch.clone()).await;
        for item in absent.as_array().unwrap() {
            assert_eq!(item["result"]["content"][0]["text"], denied);
        }
        let dir = std::env::temp_dir().join(format!("mcp-batch-{}", std::process::id()));
        std::fs::DirBuilder::new().mode(0o700).create(&dir)?;
        let query = dir.join("query");
        let reader = UnixListener::bind(&query)?;
        // The store's fourth confirmation sees a changed principal. Only
        // the first result can be released, even though both readers
        // answered.
        let a = || Some("a".repeat(64));
        let recheck = diagnostics::answering(vec![a(), a(), a(), Some("b".repeat(64))]);
        let serve = async {
            for _ in 0..2 {
                let (mut conn, _) = reader.accept().await?;
                let mut header = [0; 16];
                let mut payload = [0; INPUT];
                conn.read_exact(&mut header).await?;
                conn.read_exact(&mut payload).await?;
                let (time, nonce, q) =
                    Query::decode(header, &payload, chrono::Utc::now().timestamp() as u64).unwrap();
                assert!(matches!(q,Query::Search{container,..} if container=="demo"));
                conn.write_all(&serde_json::to_vec(&(
                    time.as_of(),
                    nonce,
                    Reply::Search(vec![]),
                ))?)
                .await?;
            }
            Ok::<_, anyhow::Error>(())
        };
        let pending = diagnostics::own(recheck, Some(query.clone()), None)?.unwrap();
        let run = diagnostics::MCP.scope(Some(pending), answer(batch));
        let result =
            tokio::time::timeout(Duration::from_secs(5), async { tokio::join!(run, serve) }).await;
        std::fs::remove_file(query)?;
        std::fs::remove_dir(dir)?;
        let (reply, queried) = result?;
        queried?;
        let first: Value =
            serde_json::from_str(reply[0]["result"]["content"][0]["text"].as_str().unwrap())?;
        assert!(first["notice"].is_string());
        assert_eq!(first["content"], json!([]));
        assert_eq!(reply[1]["result"]["content"][0]["text"], denied);
        Ok(())
    }
}
