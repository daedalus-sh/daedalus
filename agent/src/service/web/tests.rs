use super::*;
use hyper::Method;
use tokio::net::UnixStream;

fn fixture(legacy: PathBuf) -> Arc<Web> {
    Arc::new(Web {
        catalog: Arc::new(Catalog::load().unwrap()),
        legacy,
        metrics: daily::Inputs::default(),
        revision: "one".into(),
        assets: "/unused".into(),
        host: "controller.invalid".into(),
        csp: "default-src 'self'".into(),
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
    assert_eq!(
        route(&c, &Method::GET, "/api/auth/callback/pocket-id"),
        Resource
    );
    assert_eq!(
        route(&c, &Method::POST, "/api/auth/callback/pocket-id"),
        Missing
    );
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
