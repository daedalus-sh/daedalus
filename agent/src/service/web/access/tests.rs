//! Wave 6.4.2's checks at the door: a fresh browser, the first owner on an
//! empty site, role reduction, logout and sign-in with no outside provider,
//! ownership refused from localhost or Node alone, Node never handed our
//! cookie, and Node's own operations left to Node. Expiry and idleness are
//! the people crate's (its own tests). The pages are the app's.
use super::super::*;
use super::*;
use hyper::Request;
use tokio::net::{UnixListener, UnixStream};

const HOST: &str = "controller.invalid";
const ORIGIN: &str = "https://controller.invalid";
const PW: &str = "correct horse battery";
const REQUEST_ID: &str = "d749f630-b585-4fb5-9eb7-143055341681";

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
fn operation(id: &str, cookie: Option<&str>, extra: &[(&str, &str)]) -> Request<Body> {
    let msg = json!({"id":id,"version":1,"revision":"one","requestId":REQUEST_ID});
    let mut b = Request::post(format!("/operations/{id}"))
        .header("host", HOST)
        .header("origin", ORIGIN)
        .header("content-type", "application/json");
    if let Some(c) = cookie {
        b = b.header("cookie", c);
    }
    for (n, v) in extra {
        b = b.header(*n, *v);
    }
    b.body(full(msg.to_string())).unwrap()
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
async fn session(web: &Arc<Web>, host: &str, cookie: Option<&str>) -> Value {
    let res = send(web.clone(), get(host, "/access/api/session", cookie)).await;
    assert_eq!(res.status(), 200);
    body(res).await
}
/// A POST's status and its error word (null on success).
async fn outcome(web: &Arc<Web>, cookie: Option<&str>, path: &str, b: Value) -> (u16, Value) {
    let res = send(web.clone(), post(HOST, ORIGIN, path, cookie, b)).await;
    let status = res.status().as_u16();
    (status, body(res).await["error"].clone())
}

#[test]
fn plain_http_is_for_loopback_only() {
    assert_eq!(scheme("box.example", None).unwrap(), "https");
    assert_eq!(scheme("box.example", Some("https")).unwrap(), "https");
    for host in ["localhost", "localhost:8443", "127.0.0.1:80", "[::1]:9"] {
        assert_eq!(scheme(host, Some("http")).unwrap(), "http", "{host}");
    }
    for host in [
        "box.example",
        "192.168.0.2",
        "localhost.example",
        "localhost:",
        "10.0.0.1:80",
    ] {
        assert!(scheme(host, Some("http")).is_err(), "{host}");
    }
    assert!(scheme("localhost", Some("ftp")).is_err());
}

#[test]
fn node_never_sees_our_cookie() {
    let v = |s: &str| HeaderValue::from_str(s).unwrap();
    let token = "a".repeat(43);
    assert_eq!(
        without_ours(&v(&format!(
            "authjs.session-token=x; {COOKIE_SECURE}={token}; theme=dark"
        ))),
        Some(v("authjs.session-token=x; theme=dark"))
    );
    assert_eq!(without_ours(&v(&format!("{COOKIE_PLAIN}={token}"))), None);
    assert_eq!(without_ours(&v("a=1")), Some(v("a=1")));
}

/// The pages are the app's whether or not the door is on; switched off the
/// endpoints do not exist either, and the store has no people tables.
#[tokio::test]
async fn switched_off_nothing_answers() {
    for on in [false, true] {
        let f = fixture(&format!("pages-{on}"), HOST, ORIGIN, on);
        for page in ["/access", "/access/sign-in", "/access/setup"] {
            let res = send(f.web.clone(), get(HOST, page, None)).await;
            assert_eq!(res.status(), 200, "{page} {on}");
            assert_eq!(text(res).await, "shell", "{page} {on}");
        }
    }
    let f = fixture("off", HOST, ORIGIN, false);
    let res = send(f.web.clone(), get(HOST, "/access/api/session", None)).await;
    assert_eq!(text(res).await, "shell");
    let res = send(
        f.web.clone(),
        post(
            HOST,
            ORIGIN,
            "/access/api/sign-in",
            None,
            json!({"username": "ana", "password": PW}),
        ),
    )
    .await;
    assert_eq!(res.status(), 404);
    // A store never switched on keeps no people tables.
    let dir = f.dir.join("never");
    std::fs::create_dir(&dir).unwrap();
    let mut store = daedalus_store::Store::open(&dir.join("core.sqlite")).unwrap();
    assert!(store.people_owner_exists().is_err());
}

/// The first owner on an empty site, from a fresh browser, then sign-out
/// and a password sign-in: no Pocket ID, no Node, no paired device.
#[tokio::test]
async fn fresh_browser_first_owner_and_sign_in() {
    let f = fixture("fresh", HOST, ORIGIN, true);
    let web = &f.web;
    let empty = session(web, HOST, None).await;
    assert_eq!(empty["signedIn"], false);
    assert_eq!(empty["ownerExists"], false);
    assert_eq!(
        empty["limits"],
        json!({"maxSeconds": 28800, "idleSeconds": 1800})
    );
    let res = send(web.clone(), get(HOST, "/access/api/people", None)).await;
    assert_eq!(res.status(), 401);

    // The host mints the code; the browser enters it.
    let code = f.people.mint_setup_code(now()).unwrap().unwrap();
    let wrong = json!({"code": "0000", "username": "ana", "password": PW});
    assert_eq!(
        outcome(web, None, "/access/api/setup", wrong).await,
        (403, json!("code"))
    );
    let weak = json!({"code": code, "username": "ana", "password": "short"});
    assert_eq!(
        outcome(web, None, "/access/api/setup", weak).await,
        (400, json!("weak-password"))
    );
    let good = json!({"code": code, "username": "ana", "password": PW});
    let res = send(
        web.clone(),
        post(HOST, ORIGIN, "/access/api/setup", None, good),
    )
    .await;
    assert_eq!(res.status(), 200);
    let (owner, set) = cookie_of(&res);
    assert!(owner.starts_with("__Host-daedalus-access="));
    assert!(
        set.ends_with("; Path=/; Max-Age=28800; HttpOnly; Secure; SameSite=Strict"),
        "{set}"
    );
    let me = body(res).await;
    assert_eq!(
        (&me["username"], &me["role"]),
        (&json!("ana"), &json!("owner"))
    );
    let me = session(web, HOST, Some(&owner)).await;
    assert_eq!(me["signedIn"], true);
    assert_eq!(me["role"], "owner");
    // Once: the spent code makes nobody, and the site now has its owner.
    let again = json!({"code": code, "username": "eve", "password": PW});
    assert_eq!(
        outcome(web, None, "/access/api/setup", again).await,
        (409, json!("owner-exists"))
    );
    assert!(f.people.sign_in("eve", PW, now()).unwrap().is_err());
    assert_eq!(session(web, HOST, None).await["ownerExists"], true);

    // Logout: the cookie is cleared and the session is over server-side,
    // even for a copy of the cookie kept elsewhere.
    let res = send(
        web.clone(),
        post(
            HOST,
            ORIGIN,
            "/access/api/sign-out",
            Some(&owner),
            json!({}),
        ),
    )
    .await;
    assert_eq!(res.status(), 200);
    assert!(cookie_of(&res)
        .1
        .starts_with("__Host-daedalus-access=; Path=/; Max-Age=0"));
    assert_eq!(session(web, HOST, Some(&owner)).await["signedIn"], false);

    // A fresh browser signs in with the password alone.
    let bad = json!({"username": "ana", "password": "not the password"});
    let res = send(
        web.clone(),
        post(HOST, ORIGIN, "/access/api/sign-in", None, bad),
    )
    .await;
    assert_eq!(res.status(), 401);
    assert!(!res.headers().contains_key(header::SET_COOKIE));
    assert_eq!(body(res).await["error"], "credentials");
    let ok = json!({"username": "ana", "password": PW});
    let res = send(
        web.clone(),
        post(HOST, ORIGIN, "/access/api/sign-in", None, ok),
    )
    .await;
    assert_eq!(res.status(), 200);
    let (fresh, _) = cookie_of(&res);
    assert_ne!(fresh, owner);
    assert_eq!(session(web, HOST, Some(&fresh)).await["role"], "owner");
}

/// Every POST is same-origin JSON; anything else is refused before a field
/// is read.
#[tokio::test]
async fn forms_are_same_origin_only() {
    let f = fixture("csrf", HOST, ORIGIN, true);
    let b = json!({"username": "ana", "password": PW}).to_string();
    for (origin, site, ctype, status) in [
        (
            "https://outside.invalid",
            "same-origin",
            "application/json",
            403,
        ),
        (
            "http://controller.invalid",
            "same-origin",
            "application/json",
            403,
        ),
        (ORIGIN, "cross-site", "application/json", 403),
        (
            ORIGIN,
            "same-origin",
            "application/x-www-form-urlencoded",
            415,
        ),
        (ORIGIN, "same-origin", "text/plain", 415),
    ] {
        let req = Request::post("/access/api/sign-in")
            .header("host", HOST)
            .header("origin", origin)
            .header("sec-fetch-site", site)
            .header("content-type", ctype)
            .body(full(b.clone()))
            .unwrap();
        assert_eq!(
            send(f.web.clone(), req).await.status(),
            status,
            "{origin} {site} {ctype}"
        );
    }
    let req = Request::post("/access/api/sign-in")
        .header("host", HOST)
        .header("content-type", "application/json")
        .body(full(b.clone()))
        .unwrap();
    assert_eq!(send(f.web.clone(), req).await.status(), 403, "no Origin");
    let big = json!({"username": "ana", "password": "x".repeat(BODY_LIMIT)});
    let res = send(
        f.web.clone(),
        post(HOST, ORIGIN, "/access/api/sign-in", None, big),
    )
    .await;
    assert_eq!(res.status(), 413);
    let res = send(
        f.web.clone(),
        post(
            HOST,
            ORIGIN,
            "/access/api/sign-in",
            None,
            json!({"username": 1}),
        ),
    )
    .await;
    assert_eq!(res.status(), 400);
    let res = send(f.web.clone(), get(HOST, "/access/api/session?x=1", None)).await;
    assert_eq!(res.status(), 400);
    let res = send(f.web.clone(), get(HOST, "/access/api/elsewhere", None)).await;
    assert_eq!(res.status(), 404);
    // The Host check still comes first.
    let res = send(
        f.web.clone(),
        get("outside.invalid", "/access/api/session", None),
    )
    .await;
    assert_eq!(res.status(), 421);
}

/// Repeated failures for one name make the next attempt wait.
#[tokio::test]
async fn failures_slow_one_name_down() {
    let f = fixture("slow", HOST, ORIGIN, true);
    let bad = json!({"username": "ana", "password": "not the password"});
    for _ in 0..FREE_FAILURES {
        assert_eq!(
            outcome(&f.web, None, "/access/api/sign-in", bad.clone())
                .await
                .0,
            401
        );
    }
    let res = send(
        f.web.clone(),
        post(HOST, ORIGIN, "/access/api/sign-in", None, bad),
    )
    .await;
    assert_eq!(res.status(), 429);
    assert!(res.headers().contains_key(header::RETRY_AFTER));
    assert_eq!(body(res).await["error"], "waiting");
    // Another name is not held up.
    let other = json!({"username": "ben", "password": "not the password"});
    assert_eq!(
        outcome(&f.web, None, "/access/api/sign-in", other).await.0,
        401
    );
}

/// Neither a loopback address nor Node's identity nor a forged requirement
/// makes an owner, or a session of ours. On a loopback site served over
/// plain HTTP (no domain) the ceremony is the same, with the plain cookie.
#[tokio::test]
async fn ownership_never_from_localhost_or_node() {
    let host = "localhost:8443";
    let origin = "http://localhost:8443";
    let f = fixture("local", host, origin, true);
    let web = &f.web;
    let node = "__Secure-authjs.session-token=sealed; daedalus_local=sealed";
    let forged = [
        ("cookie", node),
        ("x-forwarded-for", "127.0.0.1"),
        ("x-real-ip", "127.0.0.1"),
        ("x-controller-required", "owner"),
        ("x-proxy-proof", "anything"),
    ];
    for code in ["", "localhost", "127.0.0.1"] {
        let mut b = Request::post("/access/api/setup")
            .header("host", host)
            .header("origin", origin)
            .header("content-type", "application/json");
        for (n, v) in forged {
            b = b.header(n, v);
        }
        let req = json!({"code": code, "username": "eve", "password": PW});
        let res = send(web.clone(), b.body(full(req.to_string())).unwrap()).await;
        assert_eq!(res.status(), 403, "{code:?}");
    }
    assert!(!f.people.owner_exists().unwrap());
    assert_eq!(session(web, host, Some(node)).await["signedIn"], false);
    // Node's cookie lists nobody either.
    let res = send(web.clone(), get(host, "/access/api/people", Some(node))).await;
    assert_eq!(res.status(), 401);
    // The ceremony works here too, and the cookie fits plain HTTP.
    let code = f.people.mint_setup_code(now()).unwrap().unwrap();
    let good = json!({"code": code, "username": "ana", "password": PW});
    let res = send(
        web.clone(),
        post(host, origin, "/access/api/setup", None, good),
    )
    .await;
    assert_eq!(res.status(), 200);
    let (cookie, set) = cookie_of(&res);
    assert!(cookie.starts_with("daedalus-access="));
    assert!(!set.contains("Secure"), "{set}");
    assert_eq!(session(web, host, Some(&cookie)).await["role"], "owner");
    // The HTTPS name is not ours on a plain site, nor the plain one on HTTPS.
    let token = cookie.split_once('=').unwrap().1;
    let tossed = format!("{COOKIE_SECURE}={token}");
    assert_eq!(session(web, host, Some(&tossed)).await["signedIn"], false);
    // Two cookies of our name (one tossed in beside ours) are none.
    let two = format!("{cookie}; {cookie}");
    assert_eq!(session(web, host, Some(&two)).await["signedIn"], false);
}

/// An owner's people endpoints: list, add, a role changed at once, sessions
/// ended, the last owner kept, and nothing for anyone but an owner.
#[tokio::test]
async fn owners_manage_people() {
    let f = fixture("people", HOST, ORIGIN, true);
    let web = &f.web;
    let code = f.people.mint_setup_code(now()).unwrap().unwrap();
    let (token, _) = f.people.setup(&code, "ana", PW, now()).unwrap().unwrap();
    let ana = format!("{COOKIE_SECURE}={}", token.as_str());
    let add = |role: &str| json!({"username": "ben", "password": PW, "role": role});
    assert_eq!(
        outcome(web, Some(&ana), "/access/api/people/add", add("boss")).await,
        (400, json!("role"))
    );
    assert_eq!(
        outcome(web, Some(&ana), "/access/api/people/add", add("member")).await,
        (200, Value::Null)
    );
    assert_eq!(
        outcome(web, Some(&ana), "/access/api/people/add", add("guest")).await,
        (409, json!("username-taken"))
    );
    let res = send(web.clone(), get(HOST, "/access/api/people", Some(&ana))).await;
    assert_eq!(
        body(res).await["people"],
        json!([
            {"username": "ana", "role": "owner", "disabled": false, "sessions": 1, "pocketId": null},
            {"username": "ben", "role": "member", "disabled": false, "sessions": 0, "pocketId": null},
        ])
    );
    let (ben_token, _) = f.people.sign_in("ben", PW, now()).unwrap().unwrap();
    let ben = format!("{COOKIE_SECURE}={}", ben_token.as_str());
    // A Pocket ID account is linked by an owner, by its id alone, and shown.
    let link = |user: &str, subject: &str| json!({"username": user, "subject": subject});
    assert_eq!(
        outcome(
            web,
            Some(&ben),
            "/access/api/people/pocket-id",
            link("ben", "b-1")
        )
        .await,
        (403, json!("forbidden"))
    );
    assert_eq!(
        outcome(
            web,
            Some(&ana),
            "/access/api/people/pocket-id",
            link("ben", "no spaces")
        )
        .await,
        (400, json!("invalid-subject"))
    );
    assert_eq!(
        outcome(
            web,
            Some(&ana),
            "/access/api/people/pocket-id",
            link("zed", "z-1")
        )
        .await,
        (404, json!("not-found"))
    );
    assert_eq!(
        outcome(
            web,
            Some(&ana),
            "/access/api/people/pocket-id",
            link("ben", " b-1 ")
        )
        .await,
        (200, Value::Null)
    );
    assert_eq!(
        outcome(
            web,
            Some(&ana),
            "/access/api/people/pocket-id",
            link("ana", "b-1")
        )
        .await,
        (409, json!("subject-taken"))
    );
    let res = send(web.clone(), get(HOST, "/access/api/people", Some(&ana))).await;
    let listed = body(res).await["people"].clone();
    assert_eq!(listed[0]["pocketId"], Value::Null);
    assert_eq!(listed[1]["pocketId"]["subject"], "b-1");
    assert_eq!(listed[1]["pocketId"]["linkedBy"], "ana");
    // The person removes their own link; nobody else's.
    let unlink = |user: &str| json!({"username": user});
    assert_eq!(
        outcome(
            web,
            Some(&ben),
            "/access/api/people/pocket-id/unlink",
            unlink("ana")
        )
        .await,
        (403, json!("forbidden"))
    );
    assert_eq!(
        outcome(
            web,
            Some(&ben),
            "/access/api/people/pocket-id/unlink",
            unlink("ben")
        )
        .await,
        (200, Value::Null)
    );
    let res = send(web.clone(), get(HOST, "/access/api/people", Some(&ana))).await;
    assert_eq!(body(res).await["people"][1]["pocketId"], Value::Null);
    // A member sees and changes nobody.
    let res = send(web.clone(), get(HOST, "/access/api/people", Some(&ben))).await;
    assert_eq!(res.status(), 403);
    let promote = json!({"username": "ben", "role": "owner"});
    assert_eq!(
        outcome(web, Some(&ben), "/access/api/people/role", promote).await,
        (403, json!("forbidden"))
    );
    // A role change reaches ben's open session at once.
    let guest = json!({"username": "ben", "role": "guest"});
    assert_eq!(
        outcome(web, Some(&ana), "/access/api/people/role", guest)
            .await
            .0,
        200
    );
    assert_eq!(session(web, HOST, Some(&ben)).await["role"], "guest");
    // The last owner stays an owner.
    let demote = json!({"username": "ana", "role": "member"});
    assert_eq!(
        outcome(web, Some(&ana), "/access/api/people/role", demote).await,
        (409, json!("last-owner"))
    );
    let nobody = json!({"username": "zed"});
    assert_eq!(
        outcome(web, Some(&ana), "/access/api/people/revoke", nobody).await,
        (404, json!("not-found"))
    );
    let end = json!({"username": "ben"});
    assert_eq!(
        outcome(web, Some(&ana), "/access/api/people/revoke", end)
            .await
            .0,
        200
    );
    assert_eq!(session(web, HOST, Some(&ben)).await["signedIn"], false);
}

/// A stand-in for Node: answers 401 to everything and reports each
/// request's Cookie header.
fn fake_node(socket: &Path) -> tokio::task::JoinHandle<Vec<Option<String>>> {
    let _ = std::fs::remove_file(socket);
    let listener = UnixListener::bind(socket).unwrap();
    tokio::spawn(async move {
        let mut seen = Vec::new();
        while let Ok(Ok((io, _))) =
            tokio::time::timeout(Duration::from_millis(500), listener.accept()).await
        {
            let cookie = Arc::new(Mutex::new(None));
            let c = cookie.clone();
            let service = service_fn(move |req: Request<Incoming>| {
                *c.lock().unwrap() = req
                    .headers()
                    .get(header::COOKIE)
                    .map(|v| v.to_str().unwrap().to_owned());
                async { Ok::<_, Infallible>(refuse(StatusCode::UNAUTHORIZED)) }
            });
            let _ = hyper::server::conn::http1::Builder::new()
                .keep_alive(false)
                .serve_connection(TokioIo::new(io), service)
                .await;
            seen.push(cookie.lock().unwrap().take());
        }
        seen
    })
}

/// A Rust-owned operation is decided by our session alone, against the
/// person's role at that moment; without our session Node decides, as
/// before. Operations Node serves go to Node unchanged whatever our session
/// says (a Pocket ID session keeps working there), without our cookie.
#[tokio::test]
async fn operations_follow_the_role_now() {
    let mut f = fixture("roles", HOST, ORIGIN, true);
    // The same open page asks again after the owner reduces its reader's role.
    let live = Arc::get_mut(&mut f.web).unwrap();
    let export = f.dir.join("export");
    std::fs::create_dir(&export).unwrap();
    std::fs::copy(
        live.handlers.export.as_ref().unwrap().join("zone.tab"),
        export.join("zone.tab"),
    )
    .unwrap();
    std::fs::write(
        export.join("faces.json"),
        json!({"domain":"faces","schemaVersion":1,"data":{"modules":{
            "demo":{"kind":"app","enabled":true,"pages":{"tools":{
                "category":"home","view":"generic","order":1,"subject":{"name":"Demo"}
            }}}
        }}})
        .to_string(),
    )
    .unwrap();
    live.handlers.export = Some(export);
    live.dispatch = dispatch::State::start(
        r#"{"settings.timezones":"rust","modules.tabs":"rust","modules.page":"rust"}"#,
        "",
    )
    .unwrap();
    let web = &f.web;
    let code = f.people.mint_setup_code(now()).unwrap().unwrap();
    let (ana_token, ana) = f.people.setup(&code, "ana", PW, now()).unwrap().unwrap();
    let ana_cookie = format!("{COOKIE_SECURE}={}", ana_token.as_str());
    f.people
        .add(&ana, "ben", Role::Owner, PW, now())
        .unwrap()
        .unwrap();
    let (ben_token, _) = f.people.sign_in("ben", PW, now()).unwrap().unwrap();
    let ben_cookie = format!("{COOKIE_SECURE}={}", ben_token.as_str());

    // Node is down: only a request we authorize ourselves gets an answer.
    let res = send(
        web.clone(),
        operation("settings.timezones", Some(&ana_cookie), &[]),
    )
    .await;
    assert_eq!(res.status(), 200);
    assert_eq!(res.headers()[header::CONTENT_TYPE], "application/json");
    let res = send(
        web.clone(),
        operation("settings.timezones", Some(&ben_cookie), &[]),
    )
    .await;
    assert_eq!(res.status(), 200);
    // Without our session (Node's cookie, a loopback address, a forged
    // requirement) the legacy authority is asked, and it is down.
    let forged = [
        ("x-forwarded-for", "127.0.0.1"),
        ("x-controller-required", "signin"),
    ];
    let res = send(
        web.clone(),
        operation(
            "settings.timezones",
            Some("__Secure-authjs.session-token=x"),
            &forged,
        ),
    )
    .await;
    assert_eq!(res.status(), 502);

    let page = || {
        let mut request = operation("modules.page", Some(&ben_cookie), &[]);
        *request.body_mut() = full(
            json!({
                "id":"modules.page","version":1,"revision":"one","requestId":REQUEST_ID,
                "input":{"category":"home","page":"tools"}
            })
            .to_string(),
        );
        request
    };
    let rail = || operation("modules.tabs", Some(&ben_cookie), &[]);
    assert_eq!(send(web.clone(), rail()).await.status(), 200);
    let open = send(web.clone(), page()).await;
    assert_eq!(open.status(), 200);
    assert_eq!(body(open).await["value"]["module"], "demo");

    // Role reduction reaches ben's open session at once.
    f.people
        .set_role(&ana, "ben", Role::Member, now())
        .unwrap()
        .unwrap();
    assert_eq!(send(web.clone(), rail()).await.status(), 403);
    assert_eq!(send(web.clone(), page()).await.status(), 403);
    let res = send(
        web.clone(),
        operation("settings.timezones", Some(&ben_cookie), &[]),
    )
    .await;
    assert_eq!(res.status(), 403);
    f.people
        .set_role(&ana, "ben", Role::Guest, now())
        .unwrap()
        .unwrap();
    let res = send(
        web.clone(),
        operation("settings.timezones", Some(&ben_cookie), &[]),
    )
    .await;
    assert_eq!(res.status(), 403);
    // Revoked: no longer ours at all, so Node decides (and is down).
    f.people
        .revoke_sessions(&ana, "ben", now())
        .unwrap()
        .unwrap();
    let res = send(
        web.clone(),
        operation("settings.timezones", Some(&ben_cookie), &[]),
    )
    .await;
    assert_eq!(res.status(), 502);

    // An operation Node serves goes to Node, which never sees our cookie:
    // an owner's session of ours, and a guest's, reach it the same way, and
    // Node's own cookie rides along to decide.
    let node = fake_node(&f.web.legacy);
    let (guest_token, _) = f.people.sign_in("ben", PW, now()).unwrap().unwrap();
    let guest_cookie = format!("{COOKIE_SECURE}={}", guest_token.as_str());
    let both = format!("authjs.session-token=x; {ana_cookie}");
    let res = send(web.clone(), operation("roles.list", Some(&both), &[])).await;
    assert_eq!(res.status(), 401);
    let res = send(web.clone(), operation("roles.list", Some(&ana_cookie), &[])).await;
    assert_eq!(res.status(), 401);
    let guest_both = format!("authjs.session-token=y; {guest_cookie}");
    let res = send(web.clone(), operation("roles.list", Some(&guest_both), &[])).await;
    assert_eq!(
        res.status(),
        401,
        "a guest of ours is not refused on Node's behalf"
    );
    let seen = node.await.unwrap();
    assert_eq!(
        seen,
        [
            Some("authjs.session-token=x".to_owned()),
            None,
            Some("authjs.session-token=y".to_owned())
        ]
    );
}
