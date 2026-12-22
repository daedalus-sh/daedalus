use super::*;
use hyper::Method;
use tokio::net::UnixStream;

fn fixture(legacy: PathBuf) -> Arc<Web> {
    Arc::new(Web {
        catalog: Arc::new(Catalog::load().unwrap()),
        handlers: operations::Context::configured(),
        legacy,
        metrics: daily::Inputs::default(),
        revision: "one".into(),
        assets: "/unused".into(),
        host: "controller.invalid".into(),
        csp: "default-src 'self'".into(),
        dispatch: dispatch::State::start("", "").unwrap(),
        site: None,
        origin: "https://controller.invalid".into(),
        access: None,
    })
}

#[test]
fn routes_are_closed() {
    use routes::Route::*;
    let c = Catalog::load().unwrap();
    assert_eq!(
        route(&c, &Method::GET, "/operations/apps.list"),
        Reader("apps.list")
    );
    for path in [
        "/operations/apps.variable_reveal",
        "/operations/identity.login",
        "/api/unknown",
        "/mcp/other",
        "/api/controller/bootstrap",
        "/api/v1/../controller",
        "/api/v1/%2e%2e/foo",
        "//elsewhere",
        "/_serverFn/abc",
        "/operations/apply",
    ] {
        assert_eq!(route(&c, &Method::GET, path), Missing, "{path}");
    }
    assert_eq!(route(&c, &Method::POST, "/operations/absent"), Missing);
    assert_eq!(route(&c, &Method::POST, "/api/log-viewer"), Viewer);
    assert_eq!(route(&c, &Method::GET, "/api/log-viewer"), Missing);
    assert_eq!(
        route(&c, &Method::POST, "/operations/apply"),
        Operation("apply")
    );
    // The panel's legacy sign-in is gone (6.4.5): nothing under /api/auth.
    for method in [Method::GET, Method::POST] {
        assert_eq!(route(&c, &method, "/api/auth/callback/pocket-id"), Missing);
    }
    assert_eq!(route(&c, &Method::GET, "/settings/network"), Page);
}

async fn send(web: Arc<Web>, host: &str, origin: &str, revision: &str) -> Response<Incoming> {
    let (client, server) = UnixStream::pair().unwrap();
    tokio::spawn(async move {
        let service = service_fn(move |req| {
            let web = web.clone();
            async move {
                Ok::<_, Infallible>(
                    web.handle(req)
                        .await
                        .unwrap_or_else(|_| refuse(StatusCode::BAD_GATEWAY)),
                )
            }
        });
        hyper::server::conn::http1::Builder::new()
            .keep_alive(false)
            .serve_connection(TokioIo::new(server), service)
            .await
            .unwrap();
    });
    let (mut tx, conn) = hyper::client::conn::http1::handshake(TokioIo::new(client))
        .await
        .unwrap();
    tokio::spawn(conn);
    let msg = serde_json::json!({"id":"apply","version":1,"revision":revision,"requestId":"d749f630-b585-4fb5-9eb7-143055341681"});
    tx.send_request(
        Request::post("/operations/apply")
            .header("host", host)
            .header("origin", origin)
            .header("content-type", "application/json")
            .header("x-forwarded-host", "attacker.invalid")
            .header("x-reader-token", "ignored")
            .header("x-controller-required", "signin")
            .body(full(msg.to_string()))
            .unwrap(),
    )
    .await
    .unwrap()
}

/// `sent` of a body announced as `length` long: the status line, though the
/// rest of the body never comes.
async fn unfinished(web: Arc<Web>, path: &str, length: usize, sent: usize) -> String {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let (client, server) = UnixStream::pair().unwrap();
    tokio::spawn(async move {
        let service = service_fn(move |req| {
            let web = web.clone();
            async move {
                Ok::<_, Infallible>(web.handle(req).await.unwrap_or_else(|e| refuse(failed(&e))))
            }
        });
        let _ = hyper::server::conn::http1::Builder::new()
            .serve_connection(TokioIo::new(server), service)
            .await;
    });
    let mut client = BufReader::new(client);
    let head = format!(
        "POST {path} HTTP/1.1\r\nhost: controller.invalid\r\ncontent-length: {length}\r\n\r\n"
    );
    client.write_all(head.as_bytes()).await.unwrap();
    client.write_all(&vec![b' '; sent]).await.unwrap();
    let mut line = String::new();
    timeout(Duration::from_secs(5), client.read_line(&mut line))
        .await
        .expect("no answer until the whole body is in")
        .unwrap();
    line
}

/// A stranger's body is refused before it is held: `/mcp` asks for the token
/// first, and the phone's door reads little more than its handler accepts.
#[tokio::test]
async fn a_large_body_is_refused_early() {
    let web = fixture("/unused.sock".into());
    let status = unfinished(web.clone(), "/mcp", 20 << 20, 70 << 10).await;
    assert!(status.starts_with("HTTP/1.1 401"), "{status}");
    let status = unfinished(web.clone(), "/api/v1/apply", 20 << 20, 18 << 10).await;
    assert!(status.starts_with("HTTP/1.1 413"), "{status}");
    // Just over the handler's limit is still the app's to refuse.
    let over = phone::MAX_BODY + 1;
    let status = unfinished(web, "/api/v1/apply", over, over).await;
    assert!(status.starts_with("HTTP/1.1 502"), "{status}");
}

#[tokio::test]
async fn single_dispatch_with_a_disconnected_writer() {
    let socket = env::temp_dir().join(format!("fixture-{}.sock", std::process::id()));
    let web = fixture(socket.clone());
    let host = "controller.invalid";
    let origin = "https://controller.invalid";
    assert_eq!(
        send(web.clone(), "outside.invalid", origin, "one")
            .await
            .status(),
        421
    );
    assert_eq!(
        send(web.clone(), host, "https://outside.invalid", "one")
            .await
            .status(),
        403
    );
    assert_eq!(send(web.clone(), host, origin, "old").await.status(), 412);
    assert_eq!(send(web.clone(), host, origin, "one").await.status(), 502);
    let listener = UnixListener::bind(&socket).unwrap();
    let backend = tokio::spawn(async move {
        let (io, _) = listener.accept().await.unwrap();
        let service = service_fn(|req: Request<Incoming>| async move {
            assert_eq!(req.uri(), "/api/controller/apply");
            assert_eq!(req.headers()["x-controller-required"], "owner");
            assert_eq!(
                req.headers()
                    .get_all("x-controller-required")
                    .iter()
                    .count(),
                1
            );
            assert_eq!(req.headers()["x-forwarded-host"], "controller.invalid");
            assert!(!req.headers().contains_key("x-reader-token"));
            let _ = req.into_body().collect().await.unwrap();
            Ok::<_, Infallible>(
                Response::builder()
                    .status(307)
                    .header("location", "/login")
                    .header("set-cookie", "a=1")
                    .header("set-cookie", "b=2")
                    .body(full("redirect"))
                    .unwrap(),
            )
        });
        hyper::server::conn::http1::Builder::new()
            .keep_alive(false)
            .serve_connection(TokioIo::new(io), service)
            .await
            .unwrap();
        let (second, _) = listener.accept().await.unwrap();
        drop(second);
        assert!(timeout(Duration::from_millis(100), listener.accept())
            .await
            .is_err());
    });
    let res = send(web.clone(), host, origin, "one").await;
    assert_eq!(res.status(), 307);
    assert_eq!(res.headers()["location"], "/login");
    assert_eq!(res.headers().get_all("set-cookie").iter().count(), 2);
    assert_eq!(
        res.into_body().collect().await.unwrap().to_bytes(),
        "redirect"
    );
    assert_eq!(send(web, host, origin, "one").await.status(), 502);
    backend.await.unwrap();
    std::fs::remove_file(socket).unwrap();
}

fn rust_fixture(legacy: PathBuf, table: &str) -> Arc<Web> {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/service/web/fixtures");
    Arc::new(Web {
        catalog: Arc::new(Catalog::load().unwrap()),
        handlers: operations::Context {
            export: Some(fixtures.join("export")),
            zoneinfo: fixtures.join("absent"),
            labels: None,
            feeds: None,
            bridge_status: None,
            matrix_status: None,
        },
        legacy,
        metrics: daily::Inputs::default(),
        revision: "one".into(),
        assets: "/unused".into(),
        host: "controller.invalid".into(),
        csp: "default-src 'self'".into(),
        dispatch: dispatch::State::start(table, "").unwrap(),
        site: None,
        origin: "https://controller.invalid".into(),
        access: None,
    })
}

#[test]
fn dispatch_refuses_to_start() {
    for (raw, error) in [
        (
            r#"{"tab.read":"node"}"#,
            "tab.read: the app no longer serves",
        ),
        (
            r#"{"tab.read.system.nothing":"rust"}"#,
            "no Rust handler for tab.read.system.nothing",
        ),
        (
            r#"{"system.memory.metrics":"both"}"#,
            "no comparison path for input system.memory.metrics",
        ),
        (
            r#"{"settings.timezones":"rust","settings.timezones":"node"}"#,
            "duplicate",
        ),
        (r#"{"settings.timezones":"later"}"#, "unknown variant"),
        ("settings.timezones", "expected"),
    ] {
        let mut catalog = Catalog::load().unwrap();
        let e = assign_dispatch(&mut catalog, raw).unwrap_err().to_string();
        assert!(
            e.starts_with("DAEDALUS_DISPATCH: ") && e.contains(error),
            "{e}"
        );
    }
    let mut catalog = Catalog::load().unwrap();
    assert!(assign_dispatch(&mut catalog, "").unwrap().is_empty());
    // An input is the query socket's business, not a route's.
    assign_dispatch(&mut catalog, r#"{"system.memory.metrics":"rust"}"#).unwrap();
    // Both browser channels stay routed after the move, either way.
    assign_dispatch(&mut catalog, r#"{"machines.box_head":"both"}"#).unwrap();
    assign_dispatch(&mut catalog, r#"{"machines.box_head":"rust"}"#).unwrap();
    for (method, route) in [
        (Method::POST, Route::Operation("machines.box_head")),
        (Method::GET, Route::Reader("machines.box_head")),
    ] {
        assert_eq!(
            routes::route(&catalog, &method, "/operations/machines.box_head"),
            route
        );
    }
}

const REQUEST_ID: &str = "d749f630-b585-4fb5-9eb7-143055341681";

/// The reply the controller's handler gives `machines.box_head` in the
/// fixture, enveloped as the browser receives it. The read moves between
/// owners in these tests: its app handler still exists, unlike those listed
/// in `rust-browser.json`.
async fn box_head_reply(web: &Web) -> String {
    let handler = operations::handler("machines.box_head").unwrap();
    let value = handler(&web.handlers, serde_json::Value::Null)
        .await
        .unwrap();
    String::from_utf8(operations::envelope(REQUEST_ID, &value).unwrap()).unwrap()
}

/// One request through `Web::handle`, as the browser (POST) or the reader
/// (GET with the reader token).
async fn call(web: Arc<Web>, id: &str, reader: bool, extra: &[(&str, &str)]) -> Response<Incoming> {
    use base64::{engine::general_purpose::STANDARD, Engine};
    let (client, server) = UnixStream::pair().unwrap();
    tokio::spawn(async move {
        let service = service_fn(move |req| {
            let web = web.clone();
            async move {
                Ok::<_, Infallible>(
                    web.handle(req)
                        .await
                        .unwrap_or_else(|_| refuse(StatusCode::BAD_GATEWAY)),
                )
            }
        });
        let _ = hyper::server::conn::http1::Builder::new()
            .keep_alive(false)
            .serve_connection(TokioIo::new(server), service)
            .await;
    });
    let (mut tx, conn) = hyper::client::conn::http1::handshake(TokioIo::new(client))
        .await
        .unwrap();
    tokio::spawn(conn);
    let msg = serde_json::json!({"id":id,"version":1,"revision":"one","requestId":REQUEST_ID})
        .to_string();
    let mut builder = Request::builder()
        .uri(format!("/operations/{id}"))
        .header("host", "controller.invalid");
    builder = if reader {
        builder
            .method(Method::GET)
            .header("x-reader-token", "reader")
            .header("x-controller-read", STANDARD.encode(&msg))
    } else {
        builder
            .method(Method::POST)
            .header("origin", "https://controller.invalid")
            .header("content-type", "application/json")
    };
    for (name, value) in extra {
        builder = builder.header(*name, *value);
    }
    let body = if reader { String::new() } else { msg };
    tx.send_request(builder.body(full(body)).unwrap())
        .await
        .unwrap()
}

/// What the stand-in saw: path, authorize-only nonce, required role.
type Seen = (String, Option<String>, Option<String>);
/// A stand-in for Node's socket: answers each connection with `answer`,
/// given the request's authorize-only nonce, and reports what it saw.
fn fake_node(
    socket: &Path,
    answer: fn(Option<String>) -> Response<Body>,
) -> tokio::task::JoinHandle<Vec<Seen>> {
    let _ = std::fs::remove_file(socket);
    let listener = UnixListener::bind(socket).unwrap();
    tokio::spawn(async move {
        let mut seen = Vec::new();
        while let Ok(Ok((io, _))) = timeout(Duration::from_millis(500), listener.accept()).await {
            let (tx, rx) = oneshot::channel();
            let tx = std::sync::Mutex::new(Some(tx));
            let service = service_fn(move |req: Request<Incoming>| {
                let header = |n: &str| req.headers().get(n).map(|v| v.to_str().unwrap().to_owned());
                let nonce = header(AUTHORIZE_ONLY);
                let required = header("x-controller-required");
                if let Some(tx) = tx.lock().unwrap().take() {
                    let _ = tx.send((req.uri().path().to_owned(), nonce.clone(), required));
                }
                async move { Ok::<_, Infallible>(answer(nonce)) }
            });
            let _ = hyper::server::conn::http1::Builder::new()
                .keep_alive(false)
                .serve_connection(TokioIo::new(io), service)
                .await;
            seen.push(rx.await.unwrap());
        }
        seen
    })
}
fn grant(nonce: Option<String>) -> Response<Body> {
    Response::builder()
        .status(204)
        .header(AUTHORIZE_ONLY, nonce.unwrap_or_default())
        .body(full(""))
        .unwrap()
}

#[tokio::test]
async fn authorize_only_round_trip() {
    let socket = env::temp_dir().join(format!("authorize-{}.sock", std::process::id()));
    let web = rust_fixture(socket.clone(), r#"{"machines.box_head":"rust"}"#);
    let expected = box_head_reply(&web).await;

    // Node down: nothing ran, the browser sees the adapter's 502.
    let _ = std::fs::remove_file(&socket);
    assert_eq!(
        call(web.clone(), "machines.box_head", false, &[])
            .await
            .status(),
        502
    );

    // Granted, on both channels: the handler's reply, byte for byte Node's.
    let node = fake_node(&socket, grant);
    for reader in [false, true] {
        let res = call(web.clone(), "machines.box_head", reader, &[]).await;
        assert_eq!(res.status(), 200);
        assert_eq!(res.headers()[header::CONTENT_TYPE], "application/json");
        assert_eq!(res.headers()[header::CACHE_CONTROL], "no-store");
        assert!(!res.headers().contains_key(AUTHORIZE_ONLY));
        let body = res.into_body().collect().await.unwrap().to_bytes();
        assert_eq!(body, expected.as_bytes());
    }
    let seen = node.await.unwrap();
    assert_eq!(seen.len(), 2);
    for (i, (path, nonce, required)) in seen.iter().enumerate() {
        assert_eq!(path, "/api/controller/machines.box_head");
        let nonce = nonce.as_deref().unwrap();
        assert!(nonce.len() == 32 && nonce.bytes().all(|c| c.is_ascii_hexdigit()));
        // The operation channel names the role; the reader channel has none.
        assert_eq!(required.as_deref(), (i == 0).then_some("owner"));
    }
    assert_ne!(seen[0].1, seen[1].1, "a fresh nonce per request");

    // Node refuses: its answer, as it sent it, and the handler never runs.
    for (status, answer) in [
        (401, (|_| refuse(StatusCode::UNAUTHORIZED)) as fn(_) -> _),
        (403, |_| refuse(StatusCode::FORBIDDEN)),
        (412, |_| refuse(StatusCode::PRECONDITION_FAILED)),
        (500, |_| refuse(StatusCode::INTERNAL_SERVER_ERROR)),
    ] {
        let node = fake_node(&socket, answer);
        let res = call(web.clone(), "machines.box_head", false, &[]).await;
        assert_eq!(res.status(), status);
        assert!(res
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .is_empty());
        node.await.unwrap();
    }

    // No grant for this request: a wrong or missing echo, a second echo, a
    // 204 Node answered for some other reason, or a 200 (Node ran it).
    for answer in [
        (|_| grant(Some("0".repeat(32)))) as fn(_) -> _,
        |_| refuse(StatusCode::NO_CONTENT),
        |n: Option<String>| {
            Response::builder()
                .status(204)
                .header(AUTHORIZE_ONLY, n.clone().unwrap())
                .header(AUTHORIZE_ONLY, n.unwrap())
                .body(full(""))
                .unwrap()
        },
        |n: Option<String>| {
            Response::builder()
                .status(200)
                .header(AUTHORIZE_ONLY, n.unwrap())
                .header(header::CONTENT_TYPE, "application/json")
                .body(full(r#"{"version":1,"requestId":"x","value":[]}"#))
                .unwrap()
        },
    ] {
        let node = fake_node(&socket, answer);
        let res = call(web.clone(), "machines.box_head", false, &[]).await;
        assert_eq!(res.status(), 502);
        node.await.unwrap();
    }

    // A legacy operation is forwarded as before, and the browser cannot
    // send the authorize-only header (or a grant) through.
    let node = fake_node(&socket, |n| {
        assert!(n.is_none());
        Response::builder()
            .status(200)
            .header(header::CONTENT_TYPE, "application/json")
            .body(full("legacy"))
            .unwrap()
    });
    let res = call(
        web.clone(),
        "roles.list",
        false,
        &[(AUTHORIZE_ONLY, &"a".repeat(32))],
    )
    .await;
    assert_eq!(res.status(), 200);
    assert_eq!(
        res.into_body().collect().await.unwrap().to_bytes(),
        "legacy"
    );
    let seen = node.await.unwrap();
    assert_eq!(seen[0].1, None);
    std::fs::remove_file(socket).unwrap();
}

/// `both`: Node serves, as it always did; the browser gets Node's bytes and
/// no grant is asked for. The verdict itself is `operations::verdict`'s test.
#[tokio::test]
async fn both_serves_node_and_compares_after() {
    let socket = env::temp_dir().join(format!("compare-{}.sock", std::process::id()));
    let web = rust_fixture(socket.clone(), r#"{"machines.box_head":"both"}"#);
    static REPLY: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    let _ = REPLY.set(box_head_reply(&web).await);
    fn reply() -> String {
        REPLY.get().unwrap().clone()
    }
    let node = fake_node(&socket, |nonce| {
        assert!(nonce.is_none(), "a compared operation asks for no grant");
        Response::builder()
            .status(200)
            .header(header::CONTENT_TYPE, "application/json")
            .body(full(reply()))
            .unwrap()
    });
    for reader in [false, true] {
        let res = call(web.clone(), "machines.box_head", reader, &[]).await;
        assert_eq!(res.status(), 200);
        let body = res.into_body().collect().await.unwrap().to_bytes();
        assert_eq!(body, reply().as_bytes());
    }
    assert_eq!(node.await.unwrap().len(), 2);
    // A refusal is Node's, as sent.
    let node = fake_node(&socket, |_| refuse(StatusCode::FORBIDDEN));
    assert_eq!(
        call(web.clone(), "machines.box_head", false, &[])
            .await
            .status(),
        403
    );
    node.await.unwrap();
    std::fs::remove_file(socket).unwrap();
}

#[tokio::test]
async fn dispatch_view_shows_owner_reason_and_pending() {
    use routes::Route;
    let catalog = Catalog::load().unwrap();
    assert_eq!(
        route(&catalog, &Method::GET, "/api/dispatch"),
        Route::Dispatch
    );
    assert_eq!(
        route(&catalog, &Method::POST, "/api/dispatch"),
        Route::Missing
    );
    let web = rust_fixture(
        env::temp_dir().join("absent-node.sock"),
        r#"{"machines.box_head":"both","system.memory.metrics":"rust"}"#,
    );
    let file = |ops: &str| {
        Some(format!(r#"{{"managedBy":"daedalus","version":1,"operations":{ops}}}"#).into_bytes())
    };
    let owner = |web: &Web, id: &str| web.owner(id);
    // Not read yet: the generation's table, said why there is no request.
    let view = serde_json::to_value(dispatch::view(&web)).unwrap();
    assert_eq!(view["requestedError"], "no site directory");
    assert_eq!(view["operations"][0]["requested"], serde_json::Value::Null);

    // A browser operation moves live; an input waits for the Apply.
    web.dispatch
        .reload(
            file(r#"{"machines.box_head":"rust","system.memory.metrics":"node","roles.list":"node"}"#),
            |_| true,
        )
        .unwrap();
    assert_eq!(owner(&web, "machines.box_head"), Owner::Rust);
    let view = serde_json::to_value(dispatch::view(&web)).unwrap();
    assert_eq!(view["version"], 1);
    assert_eq!(view["requestedError"], serde_json::Value::Null);
    assert_eq!(view["reloadError"], serde_json::Value::Null);
    // Every operation whose app handler is gone is listed, rust though the
    // file leaves it out.
    let all = view["operations"].as_array().unwrap();
    let apply = all.iter().find(|r| r["id"] == "apply").unwrap();
    assert_eq!(apply["effective"], "rust");
    assert_eq!(apply["requested"], "rust");
    assert_eq!(apply["pending"], false);
    assert!(apply["reason"]
        .as_str()
        .unwrap()
        .contains("the app's handler is gone"));
    let rows: Vec<_> = all
        .iter()
        .filter(|r| !daedalus_controller_core::operations::rust_only(r["id"].as_str().unwrap()))
        .collect();
    let ids: Vec<_> = rows.iter().map(|r| r["id"].as_str().unwrap()).collect();
    assert_eq!(
        ids,
        ["machines.box_head", "roles.list", "system.memory.metrics"]
    );
    assert_eq!(rows[1]["effective"], "node");
    assert_eq!(rows[1]["pending"], false);
    assert_eq!(rows[1]["reason"], "The app serves it.");
    assert_eq!(rows[0]["effective"], "rust");
    assert_eq!(rows[0]["requested"], "rust");
    assert_eq!(rows[0]["pending"], false);
    assert_eq!(rows[2]["effective"], "rust");
    assert_eq!(rows[2]["requested"], "node");
    assert_eq!(rows[2]["pending"], true);
    assert!(rows[2]["reason"]
        .as_str()
        .unwrap()
        .starts_with("The controller fills this input inside the app's reply."));
    assert!(rows[2]["reason"]
        .as_str()
        .unwrap()
        .ends_with("pending until the next one."));

    // A handler whose part the generation lacks waits too.
    web.dispatch
        .reload(file(r#"{"machines.box_head":"node"}"#), |_| true)
        .unwrap();
    assert_eq!(owner(&web, "machines.box_head"), Owner::Legacy);
    web.dispatch
        .reload(file(r#"{"machines.box_head":"both"}"#), |_| false)
        .unwrap();
    assert_eq!(owner(&web, "machines.box_head"), Owner::Legacy);
    let view = serde_json::to_value(dispatch::view(&web)).unwrap();
    let row = view["operations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == "machines.box_head")
        .unwrap();
    assert_eq!(row["pending"], true);
    assert!(row["reason"]
        .as_str()
        .unwrap()
        .ends_with("it needs a part the next Apply starts: pending until then."));

    // A refused table or an unreadable file keeps the table in force, and says so.
    for (bytes, error) in [
        (
            file(r#"{"tab.read":"node"}"#),
            "tab.read: the app no longer serves",
        ),
        (
            file(r#"{"shell.login_shell":"rust"}"#),
            "no Rust handler for shell.login_shell",
        ),
        (Some(b"{".to_vec()), "site/dispatch.json is invalid"),
        (
            Some(br#"{"managedBy":"daedalus","version":2,"operations":{}}"#.to_vec()),
            "unknown version",
        ),
    ] {
        let e = web.dispatch.reload(bytes, |_| true).unwrap_err();
        assert!(e.contains(error), "{e}");
        assert_eq!(owner(&web, "machines.box_head"), Owner::Legacy);
        let view = serde_json::to_value(dispatch::view(&web)).unwrap();
        assert!(view["reloadError"].as_str().unwrap().contains(error));
    }
    // No file is the empty table: every operation back with the app.
    web.dispatch.reload(None, |_| true).unwrap();
    assert_eq!(owner(&web, "machines.box_head"), Owner::Legacy);
    let view = serde_json::to_value(dispatch::view(&web)).unwrap();
    assert_eq!(view["reloadError"], serde_json::Value::Null);

    // An inactive id is listed, flagged and never applied.
    let inactive = Arc::new(Web {
        dispatch: dispatch::State::start(
            r#"{"gaming.factorio.metrics":"rust"}"#,
            r#"["gaming.factorio.metrics"]"#,
        )
        .unwrap(),
        ..Arc::into_inner(fixture(env::temp_dir().join("absent-node.sock"))).unwrap()
    });
    let view = serde_json::to_value(dispatch::view(&inactive)).unwrap();
    assert_eq!(view_row(&view, "gaming.factorio.metrics")["inactive"], true);
    assert_eq!(view_row(&view, "gaming.factorio.metrics")["pending"], false);

    // The file's form, as the watcher parses it.
    assert!(dispatch::requested(None).unwrap().is_empty());
    assert_eq!(
        dispatch::requested(Some(
            b"{\"managedBy\":\"daedalus\",\"version\":1,\n  \"operations\": {\n    \"machines.box_head\": \"rust\"\n  }\n}\n"
        ))
        .unwrap(),
        parse_dispatch(r#"{"machines.box_head":"rust"}"#).unwrap()
    );
    for bad in [
        r#"{"managedBy":"daedalus","version":2,"operations":{}}"#,
        r#"{"managedBy":"daedalus","version":1,"operations":{},"extra":1}"#,
        r#"{"managedBy":"daedalus","version":1,"operations":{"a.b":"x"}}"#,
    ] {
        assert!(dispatch::requested(Some(bad.as_bytes())).is_err(), "{bad}");
    }

    // Only an administrator's browser reads it: no cookie, or Node not
    // answering the check, is a 403.
    for headers in [&[][..], &[("cookie", "a=1"), ("x-proxy-proof", "p")][..]] {
        let (client, server) = UnixStream::pair().unwrap();
        let w = web.clone();
        tokio::spawn(async move {
            let service = service_fn(move |req| {
                let w = w.clone();
                async move {
                    Ok::<_, Infallible>(
                        w.handle(req)
                            .await
                            .unwrap_or_else(|_| refuse(StatusCode::BAD_GATEWAY)),
                    )
                }
            });
            let _ = hyper::server::conn::http1::Builder::new()
                .keep_alive(false)
                .serve_connection(TokioIo::new(server), service)
                .await;
        });
        let (mut tx, conn) = hyper::client::conn::http1::handshake(TokioIo::new(client))
            .await
            .unwrap();
        tokio::spawn(conn);
        let mut req = Request::get("/api/dispatch").header("host", "controller.invalid");
        for (name, value) in headers {
            req = req.header(*name, *value);
        }
        let res = tx.send_request(req.body(full("")).unwrap()).await.unwrap();
        assert_eq!(res.status(), 403);
    }
}

/// The watcher follows the checkout's HEAD, never its working file: an
/// uncommitted edit does not go live, a commit does at the next poll.
#[tokio::test]
async fn dispatch_follows_the_commit_not_the_working_file() {
    let git = Path::new("git");
    let repo = env::temp_dir().join(format!("dispatch-git-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&repo);
    let site = repo.join("site");
    std::fs::create_dir_all(&site).unwrap();
    let run = |args: &[&str]| {
        let status = std::process::Command::new(git)
            .args(["-c", "user.name=t", "-c", "user.email=t@t.invalid"])
            .args(args)
            .current_dir(&repo)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .status()
            .unwrap();
        assert!(status.success(), "{args:?}");
    };
    let write = |owner: &str| {
        std::fs::write(
            site.join("dispatch.json"),
            format!(
                "{{\"managedBy\":\"daedalus\",\"version\":1,\n  \"operations\": {{\n    \"machines.box_head\": \"{owner}\"\n  }}\n}}\n"
            ),
        )
        .unwrap()
    };
    run(&["init", "-q", "-b", "main"]);
    std::fs::write(repo.join("README"), "x").unwrap();
    run(&["add", "README"]);
    run(&["commit", "-q", "-m", "one"]);
    // No file at HEAD is the empty table, even with one in the working tree.
    write("rust");
    assert_eq!(dispatch::committed(git, &site), Some(None));

    let web = Arc::new(Web {
        site: Some(site.clone()),
        ..Arc::into_inner(fixture(env::temp_dir().join("absent-node.sock"))).unwrap()
    });
    dispatch::poll(&web, git).await;
    assert_eq!(web.owner("machines.box_head"), Owner::Legacy);

    // Committed: live at the next poll.
    run(&["add", "site/dispatch.json"]);
    run(&["commit", "-q", "-m", "two"]);
    dispatch::poll(&web, git).await;
    assert_eq!(web.owner("machines.box_head"), Owner::Rust);

    // Edited, not committed: the committed table stays.
    write("node");
    dispatch::poll(&web, git).await;
    assert_eq!(web.owner("machines.box_head"), Owner::Rust);
    let view = serde_json::to_value(dispatch::view(&web)).unwrap();
    assert_eq!(view_row(&view, "machines.box_head")["requested"], "rust");

    // Committed: back with the app.
    run(&["commit", "-q", "-am", "three"]);
    dispatch::poll(&web, git).await;
    assert_eq!(web.owner("machines.box_head"), Owner::Legacy);

    // No git answer (not a repository): nothing changes, nothing is guessed.
    assert_eq!(dispatch::committed(git, &env::temp_dir()), None);
    std::fs::remove_dir_all(repo).unwrap();
}

/// The dispatch view's row for `id`.
fn view_row<'a>(view: &'a serde_json::Value, id: &str) -> &'a serde_json::Value {
    view["operations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == id)
        .unwrap()
}
