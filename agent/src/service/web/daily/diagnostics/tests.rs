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
        let (answer, ()) = tokio::join!(compose(Some(p), response, legacy.clone()), async {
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
