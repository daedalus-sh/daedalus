use super::*;
fn pending(path: &str, socket: PathBuf) -> Pending {
    let mut req = Request::builder()
        .method(if path == "/mcp" { "POST" } else { "GET" })
        .uri(path)
        .header("authorization", "Bearer synthetic")
        .body(full(""))
        .unwrap();
    attach(&mut req, Some(socket), None).unwrap().unwrap()
}
fn grant(p: &Pending) -> header::HeaderValue {
    B64.encode(serde_json::to_vec(&json!({"actor":"a".repeat(64),"nonce":p.nonce,"input":{"op":"logs.search","container":"test","text":"","hours":1,"limit":3}})).unwrap()).parse().unwrap()
}
#[test]
fn checks_scope_nonce_and_envelope() {
    let p = pending(SEARCH, "private".into());
    let header = grant(&p);
    assert!(p.authorize(&header).is_ok());
    assert!(pending(SEARCH, "private".into())
        .authorize(&header)
        .is_err());
    let mut wrong = p;
    wrong.search = None;
    assert!(wrong.authorize(&header).is_err());
    assert!(placeholder(true, br#"{"id":1,"jsonrpc":"2.0","result":{"content":[]}}"#).is_err());
    for (method, path) in [
        ("GET", ERRORS),
        ("POST", "/mcp/aoe"),
        ("POST", SEARCH),
        ("GET", "/mcp"),
    ] {
        let mut req = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", "Bearer synthetic")
            .body(full(""))
            .unwrap();
        assert!(attach(&mut req, Some("x".into()), None).unwrap().is_none());
    }
}
#[test]
fn summary_keeps_ties_and_only_removes_whole_reset_windows() {
    let now = chrono::Utc.with_ymd_and_hms(2026, 12, 16, 4, 6, 0).unwrap();
    assert_eq!(offsets(now, "04:00", 24).unwrap(), vec![0]);
    assert_eq!(offsets(now, "04:00", 25).unwrap(), vec![0, 86400]);
    assert!(offsets(now, "23:60", 1).is_none());
    assert_eq!(
        top(vec![
            (3, "a".into()),
            (2, "2026-12-16T04:00Z b deadbeef1234".into()),
            (1, "b 0123456789ab".into())
        ]),
        vec!["b <id>", "a"]
    );
}
#[tokio::test]
async fn checks_actor_again_after_read_and_strips_private_headers() {
    use daedalus_queries::loki::diagnostics::INPUT;
    for (door, revoked, disabled) in [
        (SEARCH, false, false),
        ("/mcp", false, false),
        (SEARCH, true, false),
        ("/mcp", true, false),
        (SEARCH, false, true),
        ("/mcp", false, true),
    ] {
        let socket = env::temp_dir().join(format!("diag-{}", fresh()));
        let legacy = socket.with_extension("auth");
        let reader = UnixListener::bind(&socket).unwrap();
        let auth = UnixListener::bind(&legacy).unwrap();
        let p = pending(
            door,
            if disabled {
                PathBuf::from("disabled")
            } else {
                socket.clone()
            },
        );
        let empty = json!({"notice":NOTICE,"content":null});
        let body = if door == SEARCH {
            empty
        } else {
            json!({"jsonrpc":"2.0","id":7,"result":{"content":[{"type":"text","text":empty.to_string()}]}})
        };
        let response = Response::builder()
            .header(GRANT, grant(&p))
            .body(full(body.to_string()))
            .unwrap();
        let finish = async {
            if door == SEARCH {
                return compose(Some(p), response, legacy.clone()).await;
            }
            let (response, scope) = compose_compare(Some(p), response, legacy.clone()).await?;
            let (bound, path) = scope.unwrap();
            assert_eq!(legacy, path);
            let Some(Comparison::Claimed(actor, input)) = bound.comparison else {
                panic!()
            };
            assert_eq!(actor, "a".repeat(64));
            assert!(matches!(
                input,
                Input::Search {
                    hours: 1,
                    limit: 3,
                    ..
                }
            ));
            Ok(response)
        };
        let (answer, ()) = tokio::join!(finish, async {
            if !disabled {
                let (mut s, _) = timeout(Duration::from_secs(2), reader.accept())
                    .await
                    .unwrap()
                    .unwrap();
                let mut header = [0; 16];
                let mut payload = [0; INPUT];
                s.read_exact(&mut header).await.unwrap();
                s.read_exact(&mut payload).await.unwrap();
                let (t, id, _) =
                    Query::decode(header, &payload, Local::now().timestamp() as u64).unwrap();
                s.write_all(
                    &serde_json::to_vec(&(
                        t.as_of(),
                        id,
                        Reply::Search(vec![(t.as_of() * 1000, "sample".into())]),
                    ))
                    .unwrap(),
                )
                .await
                .unwrap();
                drop(s);
            }
            let (mut stream, _) = timeout(Duration::from_secs(3), auth.accept())
                .await
                .unwrap()
                .unwrap();
            let mut bytes = vec![];
            while !bytes.ends_with(b"\r\n\r\n") {
                bytes.push(stream.read_u8().await.unwrap());
            }
            let request = String::from_utf8(bytes).unwrap();
            assert!(request.contains("authorization: Bearer synthetic"));
            assert!(!request.contains(CHALLENGE));
            let nonce = request
                .lines()
                .find_map(|l| l.strip_prefix("x-controller-log-confirm: "))
                .unwrap();
            let actor = if revoked { "b" } else { "a" }.repeat(64);
            stream
                .write_all(
                    format!("HTTP/1.1 204 No Content\r\n{GRANT}: {nonce}.{actor}\r\n\r\n")
                        .as_bytes(),
                )
                .await
                .unwrap();
        });
        std::fs::remove_file(socket).unwrap();
        std::fs::remove_file(legacy).unwrap();
        if revoked {
            assert!(answer.is_err());
            continue;
        }
        let r = answer.unwrap();
        assert!(!r.headers().contains_key(GRANT));
        let status = r.status();
        let bytes = r.into_body().collect().await.unwrap().to_bytes();
        let json: Value = serde_json::from_slice(&bytes).unwrap();
        if disabled {
            if door == SEARCH {
                assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
                assert_eq!(json["error"]["code"], "unavailable");
            } else {
                assert_eq!(json["result"]["isError"], true);
            }
            assert!(json.to_string().contains("Logging is disabled"));
            continue;
        }
        let content = if door == SEARCH {
            json
        } else {
            assert_eq!(json["id"], 7);
            serde_json::from_str(json["result"]["content"][0]["text"].as_str().unwrap()).unwrap()
        };
        assert_eq!(content["notice"], NOTICE);
        assert_eq!(content["content"][0]["line"], "sample");
    }
}

#[tokio::test]
async fn direct_tool_needs_same_principal_before_and_after_query() {
    use daedalus_queries::loki::diagnostics::INPUT;
    let input = || Input::Search {
        container: "app".into(),
        text: "".into(),
        hours: 24,
        limit: 50,
    };
    assert!(direct(input()).await.is_err());
    for (compare, change, mismatch) in [
        (false, false, false),
        (false, true, false),
        (true, false, false),
        (true, true, false),
        (true, false, true),
    ] {
        let socket = env::temp_dir().join(format!("native-log-{}", fresh()));
        let legacy = socket.with_extension("gate");
        let reader = UnixListener::bind(&socket).unwrap();
        let gate = UnixListener::bind(&legacy).unwrap();
        let mut p = pending("/mcp", socket.clone());
        if compare {
            p.comparison = Some(Comparison::Claimed(
                if mismatch { "b" } else { "a" }.repeat(64),
                input(),
            ));
        }
        let local = tokio::spawn(MCP.scope(Some((p, legacy.clone())), direct(input())));
        let authorize = async {
            for who in ["a", if change { "b" } else { "a" }] {
                let (mut stream, _) = gate.accept().await.unwrap();
                let mut bytes = Vec::new();
                while !bytes.ends_with(b"\r\n\r\n") {
                    bytes.push(stream.read_u8().await.unwrap());
                }
                let req = String::from_utf8(bytes).unwrap();
                assert!(req.contains("authorization: Bearer synthetic"));
                let nonce = req
                    .lines()
                    .find_map(|l| l.strip_prefix("x-controller-log-confirm: "))
                    .unwrap();
                let answer = format!(
                    "HTTP/1.1 204 No Content\r\n{GRANT}: {nonce}.{}\r\n\r\n",
                    who.repeat(64)
                );
                stream.write_all(answer.as_bytes()).await.unwrap();
                if mismatch {
                    break;
                }
            }
        };
        let read = async {
            if mismatch {
                return;
            }
            let (mut stream, _) = reader.accept().await.unwrap();
            let mut header = [0; 16];
            let mut payload = [0; INPUT];
            stream.read_exact(&mut header).await.unwrap();
            stream.read_exact(&mut payload).await.unwrap();
            let (time, id, _) =
                Query::decode(header, &payload, Local::now().timestamp() as u64).unwrap();
            let reply = Reply::Search(vec![(time.as_of() * 1000, "sample".into())]);
            stream
                .write_all(&serde_json::to_vec(&(time.as_of(), id, reply)).unwrap())
                .await
                .unwrap();
        };
        let (answer, (), ()) = timeout(Duration::from_secs(4), async {
            tokio::join!(local, authorize, read)
        })
        .await
        .unwrap();
        std::fs::remove_file(socket).unwrap();
        std::fs::remove_file(legacy).unwrap();
        let answer = answer.unwrap();
        if change || mismatch {
            assert!(answer.is_err());
        } else {
            let value = answer.unwrap();
            assert_eq!(value["notice"], NOTICE);
            assert_eq!(value["content"][0]["line"], "sample");
        }
    }
}

#[tokio::test]
async fn compare_never_authorizes_an_unclaimed_or_replayed_reply() {
    let p = pending("/mcp", "private".into());
    let response = Response::builder()
        .status(StatusCode::FORBIDDEN)
        .body(full(""))
        .unwrap();
    let (reply, scope) = compose_compare(Some(p.clone()), response, "gate".into())
        .await
        .unwrap();
    assert_eq!(reply.status(), StatusCode::FORBIDDEN);
    assert!(scope.is_none());
    let replay = Response::builder()
        .header(GRANT, grant(&pending("/mcp", "private".into())))
        .body(full(""))
        .unwrap();
    assert!(compose_compare(Some(p), replay, "gate".into())
        .await
        .is_err());
}

#[tokio::test]
async fn daily_comparison_only_reads_the_requested_summary_with_current_authority() {
    use crate::service::web::{mcp, operations::Context};
    use daedalus_controller_core::operations::{Catalog, Owner};
    use daedalus_queries::loki::diagnostics::INPUT;
    let endpoint = "/mcp";
    let catalog = Catalog::load().unwrap();
    for revoke in [false, true] {
        let socket = env::temp_dir().join(format!("daily-log-{}", fresh()));
        let legacy = socket.with_extension("auth");
        let reader = UnixListener::bind(&socket).unwrap();
        let gate = UnixListener::bind(&legacy).unwrap();
        let mut req = Request::builder()
            .method("POST")
            .uri(endpoint)
            .header("authorization", "Bearer synthetic")
            .header("accept", "application/json, text/event-stream")
            .header("content-type", "application/json")
            .body(full(""))
            .unwrap();
        let p = attach(&mut req, Some(socket.clone()), Some(socket.clone()))
            .unwrap()
            .unwrap();
        let body = br#"{"id":"daily","jsonrpc":"2.0","method":"tools/call","params":{"name":"report.daily","arguments":{"hours":3}}}"#;
        let mcp::Plan::Compare(call) =
            mcp::plan(endpoint, req.headers(), body, |_| Some(Owner::Compare))
        else {
            panic!()
        };
        let reply = |id: &str, failed: bool| {
            serde_json::to_vec(&json!({"jsonrpc":"2.0","id":id,"result":{"isError":failed,"content":[{"type":"text","text":"{}"}]}})).unwrap()
        };
        assert!(call.daily_hours(&reply("other", false)).is_none());
        assert!(call.daily_hours(&reply("daily", true)).is_none());
        let hours = call.daily_hours(&reply("daily", false)).unwrap();
        assert_eq!(hours, 3);
        let p = p.daily(hours);
        assert!(p.search.is_none());
        let ctx = Context {
            export: None,
            zoneinfo: PathBuf::new(),
            labels: None,
            feeds: None,
            bridge_status: None,
            matrix_status: None,
        };
        let scope = Some((p, legacy.clone()));
        let run = MCP.scope(scope, mcp::answer(&ctx, &catalog, call, "read"));
        let auth = async {
            for actor in ["a", if revoke { "b" } else { "a" }] {
                let (mut stream, _) = gate.accept().await.unwrap();
                let mut bytes = Vec::new();
                while !bytes.ends_with(b"\r\n\r\n") {
                    bytes.push(stream.read_u8().await.unwrap());
                }
                let request = String::from_utf8(bytes).unwrap();
                assert!(request.starts_with("POST /mcp "));
                assert!(request.contains("authorization: Bearer synthetic"));
                let nonce = request
                    .lines()
                    .find_map(|l| l.strip_prefix("x-controller-log-confirm: "))
                    .unwrap();
                let answer = format!(
                    "HTTP/1.1 204 No Content\r\n{GRANT}: {nonce}.{}\r\n\r\n",
                    actor.repeat(64)
                );
                stream.write_all(answer.as_bytes()).await.unwrap();
            }
        };
        let read = async {
            let (mut stream, _) = reader.accept().await.unwrap();
            let mut frame = [0; 16];
            let mut payload = [0; INPUT];
            stream.read_exact(&mut frame).await.unwrap();
            stream.read_exact(&mut payload).await.unwrap();
            let (time, id, query) =
                Query::decode(frame, &payload, Local::now().timestamp() as u64).unwrap();
            assert!(matches!(
                query,
                Query::Summary {
                    hours: 3,
                    samples: true,
                    ..
                }
            ));
            let reply = Reply::Summary {
                excluded: 2,
                containers: vec![],
                more: 0,
                samples: vec![],
            };
            stream
                .write_all(&serde_json::to_vec(&(time.as_of(), id, reply)).unwrap())
                .await
                .unwrap();
        };
        let (result, (), ()) = timeout(Duration::from_secs(5), async {
            tokio::join!(run, auth, read)
        })
        .await
        .unwrap();
        std::fs::remove_file(socket).unwrap();
        std::fs::remove_file(legacy).unwrap();
        let bytes = result.into_body().collect().await.unwrap().to_bytes();
        let envelope: Value = serde_json::from_slice(&bytes).unwrap();
        let report: Value =
            serde_json::from_str(envelope["result"]["content"][0]["text"].as_str().unwrap())
                .unwrap();
        assert_eq!(report["hours"], 3);
        for field in [
            "at", "health", "alerts", "errors", "jobs", "storage", "updates", "running",
        ] {
            assert!(report.get(field).is_some());
        }
        if revoke {
            assert!(report["errors"].get("unavailable").is_some());
            assert!(report["errors"].get("content").is_none());
        } else {
            assert_eq!(report["errors"]["notice"], NOTICE);
            assert_eq!(
                report["errors"]["content"]["excludedDailyReset"]["lines"],
                2
            );
        }
    }
}
