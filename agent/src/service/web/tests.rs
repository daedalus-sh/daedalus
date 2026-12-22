use super::*;
use hyper::Method;

fn fixture() -> Arc<Web> {
    let origin = "https://controller.invalid";
    Arc::new(Web {
        handlers: operations::Context::configured(),
        metrics: daily::Inputs::default(),
        revision: "one".into(),
        assets: "/unused".into(),
        host: "controller.invalid".into(),
        csp: "default-src 'self'".into(),
        origin: origin.into(),
        access: Arc::new(access::Gate::new(None, origin)),
    })
}

#[test]
fn routes_are_closed() {
    use routes::Route::*;
    let route = |method: &Method, path: &str| match route(method, path) {
        Operation(a) => format!("write {}", a.id),
        Reader(a) => format!("read {}", a.id),
        other => format!("{other:?}"),
    };
    assert_eq!(
        route(&Method::GET, "/operations/apps.list"),
        "read apps.list"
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
        assert_eq!(route(&Method::GET, path), "Missing", "{path}");
    }
    assert_eq!(route(&Method::POST, "/operations/absent"), "Missing");
    assert_eq!(route(&Method::POST, "/api/log-viewer"), "Viewer");
    assert_eq!(route(&Method::GET, "/api/log-viewer"), "Missing");
    assert_eq!(route(&Method::POST, "/operations/apply"), "write apply");
    // The panel's legacy sign-in is gone (6.4.5): nothing under /api/auth.
    for method in [Method::GET, Method::POST] {
        assert_eq!(route(&method, "/api/auth/callback/pocket-id"), "Missing");
    }
    assert_eq!(route(&Method::GET, "/settings/network"), "Page");
}

async fn send(web: Arc<Web>, host: &str, origin: &str, revision: &str) -> Response<Incoming> {
    let (client, server) = tokio::io::duplex(65_536);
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
#[cfg(target_os = "linux")]
async fn unfinished(web: Arc<Web>, path: &str, length: usize, sent: usize) -> String {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let (client, server) = tokio::io::duplex(65_536);
    // In the caller's task: the gate's test settings are task-local.
    let serve = async move {
        let service = service_fn(move |req| {
            let web = web.clone();
            async move {
                Ok::<_, Infallible>(web.handle(req).await.unwrap_or_else(|e| refuse(failed(&e))))
            }
        });
        let _ = hyper::server::conn::http1::Builder::new()
            .serve_connection(TokioIo::new(server), service)
            .await;
        std::future::pending::<()>().await;
    };
    let mut client = BufReader::new(client);
    let head = format!(
        "POST {path} HTTP/1.1\r\nhost: controller.invalid\r\ncontent-length: {length}\r\n\r\n"
    );
    let ask = async move {
        client.write_all(head.as_bytes()).await.unwrap();
        client.write_all(&vec![b' '; sent]).await.unwrap();
        let mut line = String::new();
        client.read_line(&mut line).await.unwrap();
        line
    };
    timeout(Duration::from_secs(5), async {
        tokio::select! {
            line = ask => line,
            () = serve => unreachable!(),
        }
    })
    .await
    .expect("no answer until the whole body is in")
}

/// A stranger's body is refused before it is held: `/mcp` and the phone's
/// door ask for the token first.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_large_body_is_refused_early() {
    let web = fixture();
    for (path, sent) in [("/mcp", 70 << 10), ("/api/v1/apply", 18 << 10)] {
        let status =
            mcp::gate::tests::on_an_owned_site(unfinished(web.clone(), path, 20 << 20, sent)).await;
        assert!(status.starts_with("HTTP/1.1 401"), "{path}: {status}");
    }
}

/// The host, the origin and the page's build are checked before anyone's
/// session is.
#[tokio::test]
async fn a_request_is_checked_before_its_session() {
    let web = fixture();
    let host = "controller.invalid";
    let origin = "https://controller.invalid";
    for (h, o, revision, status) in [
        ("outside.invalid", origin, "one", 421),
        (host, "https://outside.invalid", "one", 403),
        (host, origin, "old", 412),
        (host, origin, "one", 401),
    ] {
        let res = send(web.clone(), h, o, revision).await;
        assert_eq!(res.status(), status, "{h} {o} {revision}");
    }
}
