//! Wave 6.4.4's checks at the door: every device lost, a fresh browser, no
//! Pocket ID, no Node (its socket answers nothing here), no paired device.
//! The recovery key and then the console code each restore the owner once;
//! rotation and revocation need the owner's password; the print request
//! only touches the host's request file. The people crate holds the rules'
//! own tests.
use super::super::super::*;
use super::super::*;
use hyper::Request;
use tokio::net::UnixStream;

const HOST: &str = "controller.invalid";
const ORIGIN: &str = "https://controller.invalid";
const PW: &str = "correct horse battery";

struct Fixture {
    web: Arc<Web>,
    people: Arc<People>,
    dir: PathBuf,
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}
fn fixture(name: &str, host: &str, origin: &str, on: bool) -> Fixture {
    let dir = std::env::temp_dir().join(format!("access-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("assets")).unwrap();
    let dir = dir.canonicalize().unwrap();
    std::fs::write(dir.join("assets/index.html"), "shell").unwrap();
    let people = Arc::new(People::open(&dir.join("core.sqlite")).unwrap());
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/service/web/fixtures");
    let web = Arc::new(Web {
        catalog: Arc::new(Catalog::load().unwrap()),
        handlers: operations::Context {
            export: Some(fixtures.join("export")),
            zoneinfo: fixtures.join("absent"),
            labels: None,
            feeds: None,
            bridge_status: None,
            matrix_status: None,
        },
        legacy: dir.join("legacy.sock"),
        metrics: daily::Inputs::default(),
        revision: "one".into(),
        assets: dir.join("assets"),
        host: host.into(),
        csp: "default-src 'self'".into(),
        dispatch: dispatch::State::start(r#"{"settings.timezones":"rust"}"#, "").unwrap(),
        site: None,
        origin: origin.into(),
        access: on.then(|| Arc::new(Gate::new(Some(people.clone()), origin))),
    });
    Fixture { web, people, dir }
}

async fn send(web: Arc<Web>, req: Request<Body>) -> Response<Incoming> {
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
    tx.send_request(req).await.unwrap()
}
fn get(host: &str, path: &str, cookie: Option<&str>) -> Request<Body> {
    let mut b = Request::get(path).header("host", host);
    if let Some(c) = cookie {
        b = b.header("cookie", c);
    }
    b.body(full("")).unwrap()
}
/// A same-origin JSON POST, as the app's pages send them.
fn post(host: &str, origin: &str, path: &str, cookie: Option<&str>, body: Value) -> Request<Body> {
    let mut b = Request::post(path)
        .header("host", host)
        .header("origin", origin)
        .header("sec-fetch-site", "same-origin")
        .header("content-type", "application/json");
    if let Some(c) = cookie {
        b = b.header("cookie", c);
    }
    b.body(full(body.to_string())).unwrap()
}
async fn text(res: Response<Incoming>) -> String {
    String::from_utf8(res.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap()
}
async fn body(res: Response<Incoming>) -> Value {
    assert_eq!(res.headers()[header::CONTENT_TYPE], "application/json");
    assert_eq!(res.headers()[header::CACHE_CONTROL], "no-store");
    serde_json::from_str(&text(res).await).unwrap()
}
/// The `name=value` a Set-Cookie carries, and the whole header.
fn cookie_of(res: &Response<Incoming>) -> (String, String) {
    let set = res.headers()[header::SET_COOKIE]
        .to_str()
        .unwrap()
        .to_owned();
    (set.split(';').next().unwrap().to_owned(), set)
}
/// A POST's status and its error word (null on success).
async fn outcome(web: &Arc<Web>, cookie: Option<&str>, path: &str, b: Value) -> (u16, Value) {
    let res = send(web.clone(), post(HOST, ORIGIN, path, cookie, b)).await;
    let status = res.status().as_u16();
    (status, body(res).await["error"].clone())
}
async fn session(web: &Arc<Web>, cookie: Option<&str>) -> Value {
    let res = send(web.clone(), get(HOST, "/access/api/session", cookie)).await;
    assert_eq!(res.status(), 200);
    body(res).await
}
/// A POST that signs in: its cookie and its answer.
async fn signs_in(web: &Arc<Web>, path: &str, b: Value) -> (String, Value) {
    let res = send(web.clone(), post(HOST, ORIGIN, path, None, b)).await;
    assert_eq!(res.status(), 200, "{path}");
    let (cookie, _) = cookie_of(&res);
    (cookie, body(res).await)
}

/// The first owner's key rides the setup's answer, once; then every device
/// is lost and a fresh browser comes back with the key alone.
#[tokio::test]
async fn the_key_restores_the_owner_once() {
    let f = fixture("rec-key", HOST, ORIGIN, true);
    let web = &f.web;
    let code = f.people.mint_setup_code(now()).unwrap().unwrap();
    let (lost, me) = signs_in(
        web,
        "/access/api/setup",
        json!({"code": code, "username": "ana", "password": PW}),
    )
    .await;
    let key = me["recoveryKey"].as_str().unwrap().to_owned();
    assert_eq!(key.len(), 47);
    // Shown once: the status says only when it was made.
    let res = send(web.clone(), get(HOST, "/access/api/recovery", Some(&lost))).await;
    let status = body(res).await;
    assert!(status["keyMadeAt"].is_i64());
    assert!(!status.to_string().contains(&key));
    // Anonymous: no status, no rotation.
    let res = send(web.clone(), get(HOST, "/access/api/recovery", None)).await;
    assert_eq!(res.status(), 401);
    assert_eq!(
        outcome(
            web,
            None,
            "/access/api/recovery/rotate",
            json!({"password": PW})
        )
        .await,
        (401, json!("signed-out"))
    );

    // Every device lost. A fresh browser, no cookie.
    assert_eq!(
        outcome(
            web,
            None,
            "/access/api/recover/key",
            json!({"key": key, "password": "short"})
        )
        .await,
        (400, json!("weak-password"))
    );
    let new_pw = "the new passphrase here";
    let (fresh, back) = signs_in(
        web,
        "/access/api/recover/key",
        json!({"key": key.to_lowercase(), "password": new_pw}),
    )
    .await;
    assert_eq!(
        (&back["username"], &back["role"]),
        (&json!("ana"), &json!("owner"))
    );
    let next = back["recoveryKey"].as_str().unwrap().to_owned();
    assert_ne!(next, key);
    assert_eq!(
        session(web, Some(&lost)).await["signedIn"],
        false,
        "lost devices out"
    );
    assert_eq!(session(web, Some(&fresh)).await["signedIn"], true);
    // Once.
    assert_eq!(
        outcome(
            web,
            None,
            "/access/api/recover/key",
            json!({"key": key, "password": new_pw})
        )
        .await,
        (403, json!("recovery-key"))
    );
    // The new password signs in.
    signs_in(
        web,
        "/access/api/sign-in",
        json!({"username": "ana", "password": new_pw}),
    )
    .await;

    // Rotation and revocation ask for the password again.
    assert_eq!(
        outcome(
            web,
            Some(&fresh),
            "/access/api/recovery/rotate",
            json!({"password": PW})
        )
        .await,
        (403, json!("password"))
    );
    let res = send(
        web.clone(),
        post(
            HOST,
            ORIGIN,
            "/access/api/recovery/rotate",
            Some(&fresh),
            json!({"password": new_pw}),
        ),
    )
    .await;
    assert_eq!(res.status(), 200);
    let rotated = body(res).await["recoveryKey"].as_str().unwrap().to_owned();
    assert_eq!(
        outcome(
            web,
            None,
            "/access/api/recover/key",
            json!({"key": next, "password": new_pw})
        )
        .await,
        (403, json!("recovery-key")),
        "rotated away"
    );
    assert_eq!(
        outcome(
            web,
            Some(&fresh),
            "/access/api/recovery/revoke",
            json!({"password": new_pw})
        )
        .await,
        (200, Value::Null)
    );
    assert_eq!(
        outcome(
            web,
            None,
            "/access/api/recover/key",
            json!({"key": rotated, "password": new_pw})
        )
        .await,
        (403, json!("recovery-key")),
        "revoked"
    );
    // Same-origin JSON only, as every POST here.
    let res = send(
        web.clone(),
        post(
            HOST,
            "https://evil.invalid",
            "/access/api/recover/key",
            None,
            json!({"key": rotated, "password": new_pw}),
        ),
    )
    .await;
    assert_eq!(res.status(), 403);
}

/// The key lost too: the box's console code, its print request, and the
/// owner restored once with a key in place of the lost one.
#[tokio::test]
async fn the_console_code_restores_the_owner_once() {
    let f = fixture("rec-console", HOST, ORIGIN, true);
    let web = &f.web;
    let request = f.dir.join("console-request");
    // SAFETY of the test: the only test that reads this variable.
    std::env::set_var("DAEDALUS_CONSOLE_REQUEST", &request);
    let res = send(web.clone(), get(HOST, "/access/api/recover", None)).await;
    assert_eq!(body(res).await, json!({"consolePrint": true}));

    let code = f.people.mint_setup_code(now()).unwrap().unwrap();
    let (lost, me) = signs_in(
        web,
        "/access/api/setup",
        json!({"code": code, "username": "ana", "password": PW}),
    )
    .await;
    let old_key = me["recoveryKey"].as_str().unwrap().to_owned();

    // A fresh browser asks the box to print a code: only the file moves.
    assert_eq!(
        outcome(web, None, "/access/api/recover/console-print", json!({})).await,
        (200, Value::Null)
    );
    assert!(request.is_file());
    let first = std::fs::read_to_string(&request).unwrap();
    assert!(!first.contains('-'), "a time, never a code");
    let res = send(
        web.clone(),
        post(
            HOST,
            ORIGIN,
            "/access/api/recover/console-print",
            None,
            json!({}),
        ),
    )
    .await;
    assert_eq!(res.status(), 429);
    assert!(res.headers().contains_key(header::RETRY_AFTER));

    // What the root unit does on the host: mint, and print on the screen.
    let (code, owners) = f.people.mint_console_code(now()).unwrap().unwrap();
    assert_eq!(owners, ["ana"]);
    let new_pw = "the new passphrase here";
    assert_eq!(
        outcome(
            web,
            None,
            "/access/api/recover/console",
            json!({"code": code, "username": "eve", "password": new_pw})
        )
        .await,
        (400, json!("not-owner"))
    );
    let (fresh, back) = signs_in(
        web,
        "/access/api/recover/console",
        json!({"code": code, "username": "ana", "password": new_pw}),
    )
    .await;
    assert_eq!(back["role"], "owner");
    assert_eq!(session(web, Some(&lost)).await["signedIn"], false);
    assert_eq!(session(web, Some(&fresh)).await["signedIn"], true);
    assert_eq!(
        outcome(
            web,
            None,
            "/access/api/recover/console",
            json!({"code": code, "username": "ana", "password": new_pw})
        )
        .await,
        (403, json!("console-code")),
        "once"
    );
    // The lost key was replaced by the one this answer showed.
    assert_eq!(
        outcome(
            web,
            None,
            "/access/api/recover/key",
            json!({"key": old_key, "password": new_pw})
        )
        .await,
        (403, json!("recovery-key"))
    );
    let next = back["recoveryKey"].as_str().unwrap();
    signs_in(
        web,
        "/access/api/recover/key",
        json!({"key": next, "password": new_pw}),
    )
    .await;
    // An owner cancels an outstanding code.
    let (cancelled, _) = f.people.mint_console_code(now()).unwrap().unwrap();
    let (owner, _) = signs_in(
        web,
        "/access/api/sign-in",
        json!({"username": "ana", "password": new_pw}),
    )
    .await;
    let res = send(web.clone(), get(HOST, "/access/api/recovery", Some(&owner))).await;
    assert!(body(res).await["consoleUntil"].is_i64());
    assert_eq!(
        outcome(
            web,
            Some(&owner),
            "/access/api/recovery/console-cancel",
            json!({})
        )
        .await,
        (200, Value::Null)
    );
    assert_eq!(
        outcome(
            web,
            None,
            "/access/api/recover/console",
            json!({"code": cancelled, "username": "ana", "password": new_pw})
        )
        .await,
        (403, json!("console-code"))
    );
}

/// Switched off, none of it exists: the paths are the app's like any other.
#[tokio::test]
async fn switched_off_there_is_no_recovery() {
    let f = fixture("rec-off", HOST, ORIGIN, false);
    for path in ["/access/api/recover", "/access/api/recovery"] {
        let res = send(f.web.clone(), get(HOST, path, None)).await;
        assert_eq!(text(res).await, "shell", "{path}");
    }
    let res = send(
        f.web.clone(),
        post(
            HOST,
            ORIGIN,
            "/access/api/recover/key",
            None,
            json!({"key": "x"}),
        ),
    )
    .await;
    assert_eq!(res.status(), 404);
    assert!(
        super::owns("recover/console-print")
            && !super::owns("recovery/x")
            && !super::owns("sign-in")
    );
}
