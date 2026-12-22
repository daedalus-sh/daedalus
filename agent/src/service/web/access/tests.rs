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
/// What a browser may forge: the names Node once heard a person under.
const PERSON: &str = "x-controller-person";
const ROLE: &str = "x-controller-role";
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
                Ok::<_, Infallible>(web.handle(req).await.unwrap_or_else(|e| refuse(failed(&e))))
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
        json!({"maxSeconds": 2592000, "idleSeconds": 604800})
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
        set.ends_with("; Path=/; Max-Age=2592000; HttpOnly; Secure; SameSite=Strict"),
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
fn gate(web: &Arc<Web>) -> &Gate {
    web.access.as_ref().unwrap()
}

/// While the store does not answer, a signed-in browser hears 503, never
/// "signed out"; the first request after it is back finds it.
#[tokio::test]
async fn an_absent_store_is_503_and_is_found_again() {
    let mut f = fixture("absent", HOST, ORIGIN, true);
    let (away, late) = (f.dir.join("away"), f.dir.join("late"));
    std::fs::create_dir(&away).unwrap();
    let people = People::open(&away.join("core.sqlite")).unwrap();
    let code = people.mint_setup_code(now()).unwrap().unwrap();
    let (token, _) = people.setup(&code, "ana", PW, now()).unwrap().unwrap();
    drop(people);
    let ana = format!("{COOKIE_SECURE}={}", token.as_str());
    Arc::get_mut(&mut f.web).unwrap().access = Some(Arc::new(Gate {
        file: late.join("core.sqlite"),
        ..Gate::new(None, ORIGIN)
    }));
    let ask = || operation("settings.timezones", Some(&ana), &[]);
    let session_of = || get(HOST, "/access/api/session", Some(&ana));
    let res = send(f.web.clone(), session_of()).await;
    assert_eq!(res.status(), 503);
    assert_eq!(body(res).await["error"], "unavailable");
    assert_eq!(send(f.web.clone(), ask()).await.status(), 503);
    std::fs::rename(&away, &late).unwrap();
    assert_eq!(send(f.web.clone(), ask()).await.status(), 200);
    assert_eq!(session(&f.web, HOST, Some(&ana)).await["username"], "ana");
}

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
    // However many fail, the wait stays short: anyone can fail for an owner.
    for _ in 0..40 {
        gate(&f.web).failed("ana");
    }
    let wait = gate(&f.web).waiting("ana").unwrap();
    assert!((1..=30).contains(&wait), "{wait}");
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

/// Switching a person off and on is an owner's; a password is everyone's own.
#[tokio::test]
async fn switched_off_and_on_and_ones_own_password() {
    let f = fixture("disable", HOST, ORIGIN, true);
    let web = &f.web;
    let code = f.people.mint_setup_code(now()).unwrap().unwrap();
    let (token, ana_is) = f.people.setup(&code, "ana", PW, now()).unwrap().unwrap();
    let ana = format!("{COOKIE_SECURE}={}", token.as_str());
    f.people
        .add(&ana_is, "ben", Role::Member, PW, now())
        .unwrap()
        .unwrap();
    let sign_in = || {
        let (token, _) = f.people.sign_in("ben", PW, now()).unwrap().unwrap();
        format!("{COOKIE_SECURE}={}", token.as_str())
    };
    let ben = sign_in();
    let who = |user: &str| json!({"username": user});
    let (off, on) = ("/access/api/people/disable", "/access/api/people/enable");
    for path in [off, on] {
        assert_eq!(outcome(web, None, path, who("ana")).await.0, 401);
        assert_eq!(
            outcome(web, Some(&ben), path, who("ana")).await,
            (403, json!("forbidden"))
        );
        assert_eq!(
            outcome(web, Some(&ana), path, who("zed")).await,
            (404, json!("not-found"))
        );
    }
    assert_eq!(
        outcome(web, Some(&ana), off, who("ana")).await,
        (409, json!("last-owner"))
    );
    assert_eq!(outcome(web, Some(&ana), off, who("ben")).await.0, 200);
    assert_eq!(session(web, HOST, Some(&ben)).await["signedIn"], false);
    let creds = |pass: &str| json!({"username": "ben", "password": pass});
    let door = "/access/api/sign-in";
    assert_eq!(outcome(web, None, door, creds(PW)).await.0, 401);
    assert_eq!(outcome(web, Some(&ana), on, who("ben")).await.0, 200);
    let (ben, other) = (sign_in(), sign_in());

    let own = "/access/api/password";
    let change = |old: &str, new: &str| json!({"password": old, "newPassword": new});
    const NEXT: &str = "another long password";
    assert_eq!(outcome(web, None, own, change(PW, NEXT)).await.0, 401);
    assert_eq!(
        outcome(web, Some(&ben), own, change(NEXT, NEXT)).await,
        (403, json!("password"))
    );
    assert_eq!(
        outcome(web, Some(&ben), own, change(PW, "short")).await,
        (400, json!("weak-password"))
    );
    assert_eq!(outcome(web, Some(&ben), own, change(PW, NEXT)).await.0, 200);
    assert_eq!(session(web, HOST, Some(&ben)).await["signedIn"], true);
    assert_eq!(session(web, HOST, Some(&other)).await["signedIn"], false);
    assert_eq!(outcome(web, None, door, creds(PW)).await.0, 401);
    assert_eq!(outcome(web, None, door, creds(NEXT)).await.0, 200);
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

/// What a stand-in Node heard on each request: the path, the Cookie, and
/// who the controller said was signed in. It answers 401 to everything.
type Heard = (String, Option<String>, Option<String>, Option<String>);
fn hearing_node(socket: &Path) -> tokio::task::JoinHandle<Vec<Heard>> {
    let _ = std::fs::remove_file(socket);
    let listener = UnixListener::bind(socket).unwrap();
    tokio::spawn(async move {
        let mut heard = Vec::new();
        while let Ok(Ok((io, _))) =
            tokio::time::timeout(Duration::from_millis(500), listener.accept()).await
        {
            let seen = Arc::new(Mutex::new(None));
            let s = seen.clone();
            let service = service_fn(move |req: Request<Incoming>| {
                let h = |name: &str| {
                    req.headers()
                        .get(name)
                        .map(|v| v.to_str().unwrap().to_owned())
                };
                *s.lock().unwrap() =
                    Some((req.uri().path().to_owned(), h("cookie"), h(PERSON), h(ROLE)));
                async { Ok::<_, Infallible>(refuse(StatusCode::UNAUTHORIZED)) }
            });
            let _ = hyper::server::conn::http1::Builder::new()
                .keep_alive(false)
                .serve_connection(TokioIo::new(io), service)
                .await;
            heard.extend(seen.lock().unwrap().take());
        }
        heard
    })
}

/// Wave 6.4.5's switch: with the legacy panel sign-in off (`only`) nothing
/// reaches Node, whatever is asked: every operation is decided by our session
/// whatever the browser forged, one with no handler does not exist, and the
/// bootstrap, the reader channel, the phone API, the retired joins and the
/// dispatch page are answered here. Back to `alongside`, its doors open again.
#[tokio::test]
async fn legacy_sign_in_off_decides_everything() {
    let mut f = fixture("only", HOST, ORIGIN, true);
    let live = Arc::get_mut(&mut f.web).unwrap();
    let gate = Arc::try_unwrap(live.access.take().unwrap()).ok().unwrap();
    live.access = Some(Arc::new(gate.only()));
    let web = &f.web;
    let code = f.people.mint_setup_code(now()).unwrap().unwrap();
    let (ana_token, ana) = f.people.setup(&code, "ana", PW, now()).unwrap().unwrap();
    let ana_cookie = format!("{COOKIE_SECURE}={}", ana_token.as_str());
    f.people
        .add(&ana, "ben", Role::Member, PW, now())
        .unwrap()
        .unwrap();
    f.people
        .add(&ana, "cy", Role::Guest, PW, now())
        .unwrap()
        .unwrap();
    let (ben_token, _) = f.people.sign_in("ben", PW, now()).unwrap().unwrap();
    let ben_cookie = format!("{COOKIE_SECURE}={}", ben_token.as_str());
    let (cy_token, _) = f.people.sign_in("cy", PW, now()).unwrap().unwrap();
    let cy_cookie = format!("{COOKIE_SECURE}={}", cy_token.as_str());

    // Node is down. A Rust operation: ours decides, and nobody without it
    // (a Pocket ID cookie, a forged requirement or person) is asked about.
    let res = send(
        web.clone(),
        operation("settings.timezones", Some(&ana_cookie), &[]),
    )
    .await;
    assert_eq!(res.status(), 200);
    let forged = [
        ("x-forwarded-for", "127.0.0.1"),
        ("x-controller-required", "signin"),
        (PERSON, "ana"),
        (ROLE, "owner"),
    ];
    for cookie in [
        None,
        Some("__Secure-authjs.session-token=x; daedalus_local=y"),
    ] {
        let res = send(
            web.clone(),
            operation("settings.timezones", cookie, &forged),
        )
        .await;
        assert_eq!(res.status(), 401, "{cookie:?}");
    }
    // Its doors: /login is ours, Auth.js's endpoints are not served.
    let res = send(web.clone(), get(HOST, "/login", None)).await;
    assert_eq!(res.status(), 302);
    assert_eq!(res.headers()[header::LOCATION], "/access/sign-in");
    for path in ["/api/auth/start", "/api/auth/callback/pocket-id"] {
        let res = send(web.clone(), get(HOST, path, None)).await;
        assert_eq!(res.status(), 404, "{path}");
    }
    // The dispatch page asks our session for its owner, not Node.
    let dispatch_page = |cookie: &str| {
        Request::get("/api/dispatch")
            .header("host", HOST)
            .header("x-proxy-proof", "p")
            .header("cookie", cookie)
            .body(full(""))
            .unwrap()
    };
    let res = send(web.clone(), dispatch_page(&ana_cookie)).await;
    assert_eq!(res.status(), 200);
    let res = send(web.clone(), dispatch_page(&ben_cookie)).await;
    assert_eq!(res.status(), 403);

    // Node is up again from here on, and must hear nothing at all.
    let node = hearing_node(&f.web.legacy);

    // An operation this table still gives Node (`roles.list`, an owner's):
    // the refusals are ours, and an owner is told it does not exist.
    let ask = |cookie: Option<&str>, extra: &[(&str, &str)]| {
        send(web.clone(), operation("roles.list", cookie, extra))
    };
    assert_eq!(ask(Some(&cy_cookie), &forged).await.status(), 403);
    assert_eq!(ask(None, &forged).await.status(), 401);
    assert_eq!(ask(Some(&ben_cookie), &forged).await.status(), 403);
    let theirs = format!("authjs.session-token=x; {ana_cookie}");
    assert_eq!(ask(Some(&theirs), &forged).await.status(), 404);

    // The bootstrap is ours: an owner may call what has a handler, a member
    // their own profile, a guest or a visitor the login page's read.
    let boot = |cookie: Option<&str>| send(web.clone(), get(HOST, "/operations/bootstrap", cookie));
    let owner = body(boot(Some(&ana_cookie)).await).await;
    assert_eq!(owner["version"], 1);
    assert_eq!(owner["revision"], "one");
    assert_eq!(owner["signedIn"], true);
    let may = |v: &Value, id: &str| v["allowed"].as_array().unwrap().iter().any(|x| x == id);
    assert!(may(&owner, "settings.timezones") && may(&owner, "apply"));
    assert!(!may(&owner, "identity.session"), "it has no handler");
    let guest = body(boot(Some(&cy_cookie)).await).await;
    assert_eq!(guest["signedIn"], true);
    assert_eq!(guest["allowed"], json!(["shell.login_shell"]));
    let member = body(boot(Some(&ben_cookie)).await).await;
    assert!(may(&member, "profile.account") && !may(&member, "settings.timezones"));
    let nobody = body(boot(None).await).await;
    assert_eq!(nobody["signedIn"], false);
    assert_eq!(nobody["allowed"], json!(["shell.login_shell"]));
    let res = send(web.clone(), get(HOST, "/operations/bootstrap?x=1", None)).await;
    assert_eq!(res.status(), 400);

    // The reader channel: its token is a file's, asked on each request, and
    // it reads what a session may and nothing an administrator's read shows.
    let reads = |token: &str, id: Option<&str>| {
        let path = id.map_or("/operations/bootstrap".to_owned(), |id| {
            format!("/operations/{id}")
        });
        let mut b = Request::get(path)
            .header("host", HOST)
            .header("x-reader-token", token);
        if let Some(id) = id {
            use base64::{engine::general_purpose::STANDARD, Engine};
            let msg = json!({"id":id,"version":1,"revision":"one","requestId":REQUEST_ID});
            b = b.header("x-controller-read", STANDARD.encode(msg.to_string()));
        }
        send(web.clone(), b.body(full("")).unwrap())
    };
    assert_eq!(reads("t0", None).await.status(), 403, "no file, no reader");
    let file = f.dir.join("reader.env");
    std::fs::write(&file, "READER_TOKEN=t0\n").unwrap();
    std::env::set_var("DAEDALUS_READER_TOKEN_FILE", &file);
    assert_eq!(reads("t1", None).await.status(), 403);
    let all = body(reads("t0", None).await).await;
    assert!(all.get("signedIn").is_none());
    assert!(may(&all, "settings.timezones") && !may(&all, "apply"));
    assert!(
        !may(&all, "apps.variable_reveal"),
        "an administrator's read"
    );
    assert_eq!(reads("t1", Some("settings.timezones")).await.status(), 403);
    assert_eq!(reads("t0", Some("settings.timezones")).await.status(), 200);
    assert_eq!(reads("t0", Some("roles.list")).await.status(), 404);
    assert_ne!(
        reads("t0", Some("apps.variable_reveal")).await.status(),
        200
    );

    // Every other door the app had: the phone API is ours and proves its own
    // token, the retired joins say so, and the rest is nobody's.
    let plain = |method: &str, path: &str, b: &str, token: Option<&str>| {
        let mut r = Request::builder()
            .method(method)
            .uri(path)
            .header("host", HOST);
        if let Some(t) = token {
            r = r.header("authorization", format!("Bearer {t}"));
        }
        send(web.clone(), r.body(full(b.to_owned())).unwrap())
    };
    for token in [None, Some("dnode_x"), Some("ddevice_x"), Some("other")] {
        let res = plain("GET", "/api/v1/me", "", token).await;
        assert_eq!(res.status(), 401, "{token:?}");
        let answer: Value = serde_json::from_str(&text(res).await).unwrap();
        assert_eq!(answer["error"]["code"], "unauthorized", "{answer}");
    }
    for path in ["/api/node/pair", "/api/agent/enroll"] {
        let big = "x".repeat(4097);
        for (b, status, why) in [
            (r#"{"code":"x"}"#, 503, "Enrollment is paused"),
            ("{", 400, "the body is not JSON"),
            (big.as_str(), 413, "the body is too large"),
        ] {
            let res = plain("POST", path, b, None).await;
            assert_eq!(res.status(), status, "{path}");
            assert_eq!(body(res).await, json!({ "error": why }));
        }
    }
    for path in [
        "/api/controller/preferences",
        "/api/controller/roles.list",
        "/settings/github/callback",
    ] {
        assert_eq!(plain("GET", path, "", None).await.status(), 404, "{path}");
    }
    assert!(node.await.unwrap().is_empty(), "Node heard something");
    // The panel's Sign out link (`GET /api/auth/end`) is ours: it ends our
    // session, clears the cookie and goes to our sign-in page; Node is not
    // asked (it is down). Signed out, the same link only goes there.
    assert_eq!(
        session(web, HOST, Some(&ben_cookie)).await["signedIn"],
        true
    );
    let res = send(web.clone(), get(HOST, "/api/auth/end", Some(&ben_cookie))).await;
    assert_eq!(res.status(), 302);
    assert_eq!(res.headers()[header::LOCATION], "/access/sign-in");
    assert_eq!(res.headers()[header::CACHE_CONTROL], "no-store");
    let (cleared, _) = cookie_of(&res);
    assert_eq!(cleared, format!("{COOKIE_SECURE}="));
    assert_eq!(
        session(web, HOST, Some(&ben_cookie)).await["signedIn"],
        false
    );
    let res = send(web.clone(), get(HOST, "/api/auth/end", None)).await;
    assert_eq!(res.status(), 302);
    assert_eq!(res.headers()[header::LOCATION], "/access/sign-in");

    // `alongside`, which nix refuses since the legacy sign-in went (6.4.5):
    // Node decides without our session and hears no person from us, and
    // Auth.js's endpoints are no route at all.
    let mut back = fixture("only-back", HOST, ORIGIN, true);
    let live = Arc::get_mut(&mut back.web).unwrap();
    live.dispatch = dispatch::State::start(r#"{"settings.timezones":"rust"}"#, "").unwrap();
    let web = &back.web;
    let node = hearing_node(&back.web.legacy);
    let res = send(web.clone(), get(HOST, "/login", None)).await;
    assert_eq!(text(res).await, "shell");
    let res = send(web.clone(), get(HOST, "/api/auth/start", None)).await;
    assert_eq!(res.status(), 404, "no route");
    let res = send(web.clone(), operation("roles.list", None, &forged)).await;
    assert_eq!(res.status(), 401, "Node's");
    let heard = node.await.unwrap();
    assert_eq!(heard.len(), 1);
    assert!(heard
        .iter()
        .all(|(_, _, person, role)| person.is_none() && role.is_none()));
}

/// The login page's read (6.4.5): with the legacy sign-in on, no table can
/// give it to the controller; with it off, the controller answers it to
/// anyone, signed in or not, and Node is never asked (it is down here). The
/// other sign-in doors stay refused to nobody.
#[tokio::test]
async fn the_login_page_read_is_ours_with_the_legacy_sign_in_off() {
    let table = r#"{"shell.login_shell":"rust"}"#;
    let refused = dispatch::State::start(table, "").err().unwrap();
    assert!(
        format!("{refused:#}").contains("no Rust handler for shell.login_shell"),
        "{refused:#}"
    );
    let mut f = fixture("login-shell", HOST, ORIGIN, true);
    let live = Arc::get_mut(&mut f.web).unwrap();
    let gate = Arc::try_unwrap(live.access.take().unwrap()).ok().unwrap();
    live.access = Some(Arc::new(gate.only()));
    SIGN_IN_ONLY.set(true);
    let started = dispatch::State::start(table, "");
    SIGN_IN_ONLY.set(false);
    live.dispatch = started.unwrap();
    let web = &f.web;
    let code = f.people.mint_setup_code(now()).unwrap().unwrap();
    let (ana_token, _) = f.people.setup(&code, "ana", PW, now()).unwrap().unwrap();
    let ana_cookie = format!("{COOKIE_SECURE}={}", ana_token.as_str());
    let forged = [(PERSON, "ana"), (ROLE, "owner")];
    for cookie in [
        None,
        Some(ana_cookie.as_str()),
        Some("authjs.session-token=x"),
    ] {
        let res = send(web.clone(), operation("shell.login_shell", cookie, &forged)).await;
        assert_eq!(res.status(), 200, "{cookie:?}");
        let answer = text(res).await;
        assert!(answer.contains(r#""theme":{"presetId":"#), "{answer}");
    }
    // The legacy sign-in's own read is no operation at all since 6.4.5.
    let res = send(web.clone(), operation("identity.session", None, &[])).await;
    assert_eq!(res.status(), 404);
}

#[test]
fn the_app_s_sign_in_doors_are_retired() {
    assert!(retired("/access/sign-in").is_none());
    assert!(retired("/api/authx").is_none());
    assert!(retired("/api/auth").is_some());
}
