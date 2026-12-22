//! The phone adapter against the app's own handlers: the fixtures in
//! `fixtures.json` are the cases `app/src/host/api/v1/phone-fixtures.test.ts`
//! drives through `handleApiV1` with the same source values; here each one
//! runs through `plan` and `answer`, and the bytes must be the same.
use super::*;
use std::sync::Mutex;

const FIXTURES: &str = include_str!("fixtures.json");
const PHONE_JSON: &str = include_str!("../../../../controller-core/catalog/phone.json");
const WRITES: &[&str] = &[
    "apply.discard",
    "machine.command",
    "claude.restart",
    "claude.session",
];

fn fixtures() -> J {
    reports::parse(FIXTURES).expect("fixtures.json is JSON")
}
fn field<'a>(v: &'a J, key: &str) -> &'a J {
    get(v, key).unwrap_or_else(|| panic!("fixture lacks {key}"))
}
fn string(v: &J) -> String {
    text(Some(v)).expect("a string")
}

/// Disposable state: the values a case's shared operations answer with, and
/// every call made to them.
struct Fake {
    sources: J,
    machines: J,
    calls: Mutex<Vec<(String, String)>>,
    /// Each device's last list; a case's `shown` is what its own was.
    shown: Mutex<HashMap<String, String>>,
}
impl Fake {
    fn new(sources: J, machines: J) -> Self {
        let node = who_of(&fixtures()).id;
        let shown = text(get(&sources, "shown")).map(|d| (node, d));
        let shown = Mutex::new(shown.into_iter().collect());
        Self {
            sources,
            machines,
            calls: Mutex::new(Vec::new()),
            shown,
        }
    }
    fn answer_of(&self, kind: &str, name: &str) -> Result<J, Fail> {
        let Some(v) = get(&self.sources, kind).and_then(|t| get(t, name)) else {
            return Err(Fail::failed());
        };
        match get(v, "$throw") {
            Some(t) => Err(Fail::new("internal", string(t))),
            None => Ok(v.clone()),
        }
    }
    /// One of the case's own sources (`alerts`, `errors`), or its failure.
    fn own(&self, name: &str) -> Result<J, Fail> {
        let v = get(&self.sources, name).ok_or_else(Fail::failed)?;
        match get(v, "$throw") {
            Some(t) => Err(Fail::new("internal", string(t))),
            None => Ok(v.clone()),
        }
    }
    fn writes(&self) -> usize {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .filter(|(name, _)| {
                name.starts_with("flow:") || WRITES.iter().any(|w| name == &format!("op:{w}"))
            })
            .count()
    }
}
impl Source for Fake {
    fn tool<'a>(&'a self, name: &'a str, args: J) -> Fut<'a, Result<J, Fail>> {
        Box::pin(async move {
            self.calls
                .lock()
                .unwrap()
                .push((format!("tool:{name}"), reports::stringify(Some(&args))));
            self.answer_of("tools", name)
        })
    }
    fn op<'a>(&'a self, id: &'a str, input: Value) -> Fut<'a, Result<J, Fail>> {
        Box::pin(async move {
            self.calls
                .lock()
                .unwrap()
                .push((format!("op:{id}"), input.to_string()));
            if id == "machine.list" && get(&self.sources, "ops").and_then(|o| get(o, id)).is_none()
            {
                return Ok(obj(vec![("machines", self.machines.clone())]));
            }
            self.answer_of("ops", id)
        })
    }
    fn pending(&self) -> Fut<'_, Pending> {
        Box::pin(async move {
            if let Some(m) = get(&self.sources, "moving") {
                return Ok(Err(string(m)));
            }
            let pending = get(&self.sources, "pending").ok_or_else(Fail::failed)?;
            let queue = get(&self.sources, "queue").ok_or_else(Fail::failed)?;
            Ok(Ok((pending.clone(), queue.clone())))
        })
    }
    fn hostname(&self) -> Fut<'_, String> {
        Box::pin(async move { text(get(&self.sources, "hostname")).unwrap_or_default() })
    }
    fn engine_rev(&self) -> Option<String> {
        text(get(&self.sources, "engineRev"))
    }
    fn api<'a>(&'a self, method: &'a str) -> Fut<'a, Result<J, Refusal>> {
        Box::pin(async move {
            self.calls
                .lock()
                .unwrap()
                .push((format!("api:{method}"), String::new()));
            let Some(v) = get(&self.sources, "api").and_then(|t| get(t, method)) else {
                return Err(Refusal::Failed);
            };
            match get(v, "$error") {
                Some(e) => Err(Refusal::Code(
                    string(field(e, "code")),
                    string(field(e, "message")),
                )),
                None => Ok(v.clone()),
            }
        })
    }
    fn vitals(&self, which: Vitals) -> Fut<'_, Result<J, Fail>> {
        Box::pin(async move {
            let name = match which {
                Vitals::Host => "host",
                Vitals::Memory => "memory",
            };
            let v = get(&self.sources, name).ok_or_else(Fail::failed)?;
            if let Some(t) = get(v, "$throw") {
                return Err(Fail::new("internal", string(t)));
            }
            Ok(match which {
                Vitals::Host => views::host_section(
                    v,
                    get(v, "failedUnitsList").cloned().unwrap_or(J::Arr(vec![])),
                ),
                Vitals::Memory => views::memory_section(v),
            })
        })
    }
    fn node_cpu<'a>(&'a self, id: &'a str) -> Fut<'a, J> {
        Box::pin(async move {
            get(&self.sources, "cpu")
                .and_then(|c| get(c, id))
                .cloned()
                .unwrap_or(J::Arr(vec![]))
        })
    }
    fn claude_gap(&self, installed: Option<String>) -> Fut<'_, J> {
        Box::pin(async move {
            // `versionGap` answers from the fixture's gaps by version; one
            // it lacks is a failed read (`.catch(() => null)`).
            let key = installed.unwrap_or_else(|| "null".into());
            let Some(g) = get(&self.sources, "gaps").and_then(|t| get(t, &key)) else {
                return J::Null;
            };
            match (get(g, "latest"), get(g, "behind")) {
                (None | Some(J::Null), _) => J::Null,
                (Some(latest), Some(J::Arr(behind))) => obj(vec![
                    ("installed", get(g, "installed").cloned().unwrap_or(J::Null)),
                    ("latest", latest.clone()),
                    ("behind", J::Num(behind.len() as f64)),
                ]),
                _ => J::Null,
            }
        })
    }
    fn now_ms(&self) -> f64 {
        match get(&self.sources, "now") {
            Some(J::Num(n)) => *n,
            _ => 0.0,
        }
    }
    fn flow<'a>(&'a self, op: &'a str, input: J) -> Fut<'a, Result<Flow, Fail>> {
        Box::pin(async move {
            let sent = reports::stringify(Some(&input));
            self.calls
                .lock()
                .unwrap()
                .push((format!("flow:{op}"), sent.clone()));
            // A flow the case does not name is the controller not answering.
            let Some(f) = get(&self.sources, "flows").and_then(|t| get(t, op)) else {
                return Err(Fail::unanswered());
            };
            assert_eq!(sent, reports::stringify(get(f, "input")), "{op}: input");
            let a = field(f, "answer");
            Ok(if let Some(r) = get(a, "$refused") {
                Flow::Refused(string(field(r, "code")), string(field(r, "reason")))
            } else if let Some(c) = get(a, "$changed") {
                Flow::Changed(string(field(c, "reason")), field(c, "now").clone())
            } else if let Some(t) = get(a, "$threw") {
                Flow::Threw(string(t))
            } else if let Some(c) = get(a, "$controller") {
                Flow::Controller(string(field(c, "code")), string(field(c, "message")))
            } else {
                Flow::Value(a.clone())
            })
        })
    }
    fn apply_bar(&self) -> Fut<'_, Result<J, Refusal>> {
        Box::pin(async move {
            self.calls
                .lock()
                .unwrap()
                .push(("applyBar".into(), String::new()));
            let Some(v) = get(&self.sources, "applyBar") else {
                return Err(Refusal::Failed);
            };
            match get(v, "$error") {
                Some(e) => Err(Refusal::Code(
                    string(field(e, "code")),
                    string(field(e, "message")),
                )),
                None => Ok(v.clone()),
            }
        })
    }
    fn shown(&self) -> &Mutex<HashMap<String, String>> {
        &self.shown
    }
    fn alert_counts(&self) -> Fut<'_, Result<J, Fail>> {
        Box::pin(async move { self.own("alerts") })
    }
    fn error_counts(&self, hours: u64) -> Fut<'_, Result<J, Fail>> {
        Box::pin(async move {
            self.calls
                .lock()
                .unwrap()
                .push(("errors".into(), hours.to_string()));
            self.own("errors")
        })
    }
}

/// The catalog with every handled phone operation at `rust`.
fn all_rust() -> Catalog {
    let rows: Vec<String> = HANDLED
        .iter()
        .map(|op| format!("\"phone.{op}\":\"rust\""))
        .collect();
    catalog(&format!("{{{}}}", rows.join(",")))
}
fn catalog(raw: &str) -> Catalog {
    let mut c = Catalog::load().unwrap();
    c.assign(&parse_dispatch(raw).unwrap(), |id| {
        id.strip_prefix("phone.").is_some_and(handler)
    })
    .unwrap();
    c
}
fn get_method(m: &str) -> hyper::Method {
    m.parse().unwrap()
}
fn who_of(fx: &J) -> Who {
    let n = field(fx, "node");
    Who {
        id: string(field(n, "id")),
        name: string(field(n, "name")),
        os: string(field(n, "os")),
    }
}
fn body_bytes(case: &J) -> Vec<u8> {
    match get(case, "body") {
        Some(b) => reports::stringify(Some(b)).into_bytes(),
        None => Vec::new(),
    }
}
fn call_of(catalog: &Catalog, case: &J) -> Plan {
    let query = string(field(case, "query"));
    plan(
        catalog,
        &get_method(&string(field(case, "method"))),
        &string(field(case, "path")),
        Some(&query).filter(|q| !q.is_empty()).map(String::as_str),
        &body_bytes(case),
    )
}

#[tokio::test]
async fn every_fixture_answers_as_the_app_does() {
    let fx = fixtures();
    let catalog = all_rust();
    let node = who_of(&fx);
    let J::Arr(cases) = field(&fx, "cases") else {
        panic!("cases")
    };
    let mut seen = std::collections::BTreeSet::new();
    for case in cases {
        let name = string(field(case, "name"));
        let Plan::Rust(call) = call_of(&catalog, case) else {
            panic!("{name}: not planned for the controller")
        };
        seen.insert(call.op);
        let fake = Fake::new(
            field(case, "sources").clone(),
            field(&fx, "machines").clone(),
        );
        let outcome = answer(&fake, &call, &node).await;
        let (status, body) = body_of(&outcome);
        let expect = field(case, "expect");
        let J::Num(want) = field(expect, "status") else {
            panic!("{name}: status")
        };
        assert_eq!(status.as_u16() as f64, *want, "{name}");
        assert_eq!(
            body,
            reports::stringify(Some(field(expect, "body"))),
            "{name}"
        );
        // A write runs once on its disposable state, or not at all when it
        // is refused before the operation.
        if let Some(J::Num(n)) = get(case, "writes") {
            assert_eq!(fake.writes() as f64, *n, "{name}: writes");
        } else {
            assert_eq!(fake.writes(), 0, "{name}: a read wrote");
        }
    }
    // Every operation this side answers has at least one case.
    assert_eq!(seen.into_iter().collect::<Vec<_>>(), HANDLED.to_vec());
}

/// The installed app's Apply has no digest: it is held to the list this
/// very device was last answered, which never says it carries one.
#[tokio::test]
async fn an_apply_is_held_to_the_list_its_device_was_shown() {
    let fx = fixtures();
    let catalog = all_rust();
    let J::Arr(cases) = field(&fx, "cases") else {
        panic!("cases")
    };
    let call = |name: &str| {
        let case = cases.iter().find(|c| string(field(c, "name")) == name);
        let Plan::Rust(call) = call_of(&catalog, case.unwrap()) else {
            panic!("{name}")
        };
        call
    };
    let (read, write) = (call("the Apply bar"), call("apply, started"));
    let sources = r#"{"applyBar":{"changed":[],"digest":"cd34","status":{"state":"idle"}},
        "flows":{"apply":{"input":{"digest":"cd34"},"answer":{"id":"r","changed":[]}}}}"#;
    let fake = Fake::new(reports::parse(sources).unwrap(), J::Arr(vec![]));
    let node = who_of(&fx);
    let other = Who {
        id: "1111111111111111".into(),
        ..node.clone()
    };
    let refused = answer(&fake, &write, &node).await;
    assert_eq!(body_of(&refused).0.as_u16(), 409);
    let shown = answer(&fake, &read, &node).await;
    assert_eq!(
        body_of(&shown).1,
        r#"{"changed":[],"status":{"state":"idle"}}"#
    );
    // Another device has not seen it.
    let refused = answer(&fake, &write, &other).await;
    assert_eq!(body_of(&refused).0.as_u16(), 409);
    assert_eq!(fake.writes(), 0);
    let ran = answer(&fake, &write, &node).await;
    assert_eq!(body_of(&ran).0.as_u16(), 200);
    assert_eq!(fake.writes(), 1);
}

#[tokio::test]
async fn the_writes_name_their_targets_to_the_shared_operation() {
    let fx = fixtures();
    let catalog = all_rust();
    let node = who_of(&fx);
    let J::Arr(cases) = field(&fx, "cases") else {
        panic!("cases")
    };
    let want: &[(&str, &[(&str, &str)])] = &[
        ("discard, done", &[("op:apply.discard", "null")]),
        (
            "a command to a Mac",
            &[
                ("op:machine.list", "null"),
                (
                    "op:machine.command",
                    r#"{"command":"check_update","id":"1111111111111111"}"#,
                ),
            ],
        ),
        ("restart the box's Claude", &[("op:claude.restart", "null")]),
        (
            "restart Claude on a Mac",
            &[
                ("op:machine.list", "null"),
                ("op:machine.list", "null"),
                (
                    "op:machine.command",
                    r#"{"command":"claude_restart","id":"1111111111111111"}"#,
                ),
            ],
        ),
        (
            "a session verb on the box",
            &[(
                "op:claude.session",
                r#"{"action":"stop","node":null,"session":"0a1b2c3d-4e5f"}"#,
            )],
        ),
        (
            "a session verb on a Mac",
            &[
                ("op:machine.list", "null"),
                (
                    "op:claude.session",
                    r#"{"action":"resume","node":"1111111111111111","session":"0a1b2c3d"}"#,
                ),
            ],
        ),
        (
            "a Claude action on a machine",
            &[(
                "op:claude.action",
                r#"{"node":"1111111111111111","request":"r-43"}"#,
            )],
        ),
        (
            "alerts, six hours, nothing firing",
            &[("tool:alerts.recent", r#"{"hours":6}"#)],
        ),
        (
            "a changelog, verbatim",
            &[("tool:updates.changelog", r#"{"container":"gatus"}"#)],
        ),
        (
            "a Mac's page",
            &[(
                "op:machine.report",
                r#"{"id":"1111111111111111","ios":true,"watch":true}"#,
            )],
        ),
        (
            "a watch's page",
            &[(
                "op:machines.accessory_system",
                r#"{"id":"0123456789abcdef.watch","releases":true}"#,
            )],
        ),
        (
            "Claude on the box and a Mac",
            &[
                ("op:machines.box_head", "null"),
                ("api:claude.status", ""),
                ("api:claude.roster", ""),
                ("op:machines.machine_nodes", "null"),
                ("op:claude.node_claude", r#"{"id":"1111111111111111"}"#),
            ],
        ),
    ];
    for (name, calls) in want {
        let case = cases
            .iter()
            .find(|c| string(field(c, "name")) == *name)
            .unwrap();
        let Plan::Rust(call) = call_of(&catalog, case) else {
            panic!("{name}")
        };
        let fake = Fake::new(
            field(case, "sources").clone(),
            field(&fx, "machines").clone(),
        );
        answer(&fake, &call, &node).await.unwrap();
        let got = fake.calls.lock().unwrap().clone();
        let want: Vec<(String, String)> = calls
            .iter()
            .map(|(a, b)| ((*a).to_owned(), (*b).to_owned()))
            .collect();
        assert_eq!(got, want, "{name}");
    }
}

#[test]
fn the_routes_are_the_catalog_s() {
    let rows: Vec<(String, String, String, String)> = serde_json::from_str(PHONE_JSON).unwrap();
    assert_eq!(rows.len(), ROUTES.len());
    for ((m, path, ops, _), (method, route, these)) in rows.iter().zip(ROUTES) {
        assert_eq!(m, method);
        assert_eq!(path, &format!("{PREFIX}{route}"));
        assert_eq!(ops, &these.join(" / "));
    }
    let handled: Vec<String> =
        serde_json::from_str(daedalus_controller_core::operations::RUST_PHONE).unwrap();
    let ours: Vec<String> = HANDLED.iter().map(|op| format!("phone.{op}")).collect();
    assert_eq!(handled, ours);
    for op in HANDLED {
        assert!(
            ROUTES.iter().any(|(_, _, ops)| ops.contains(op)),
            "{op} names no route"
        );
    }
}

#[test]
fn a_route_is_planned_by_its_own_row() {
    let body = br#"{"command":"check_update"}"#;
    let get = hyper::Method::GET;
    let post = hyper::Method::POST;
    // No row: the app's.
    let none = catalog("{}");
    assert!(matches!(
        plan(&none, &get, "/api/v1/alerts", None, b""),
        Plan::Legacy
    ));
    // A read at both is compared; a write at rust is served.
    let c = catalog(r#"{"phone.alerts.recent":"both","phone.machine.command":"rust"}"#);
    assert!(matches!(
        plan(&c, &get, "/api/v1/alerts", Some("hours=6"), b""),
        Plan::Compare(_)
    ));
    let Plan::Rust(call) = plan(
        &c,
        &post,
        "/api/v1/machines/1111111111111111/command",
        None,
        body,
    ) else {
        panic!("not served")
    };
    assert_eq!(call.op, "machine.command");
    assert_eq!(param(&call, "id").as_deref(), Some("1111111111111111"));
    // Another operation's row moves nothing here.
    assert!(matches!(
        plan(&c, &get, "/api/v1/apps", None, b""),
        Plan::Legacy
    ));
    // What the app will refuse stays the app's: a body that is not JSON, a
    // repeated query name, an empty `:id`, a path or a method not in the table.
    for (m, path, query, body) in [
        (
            &post,
            "/api/v1/machines/1111111111111111/command",
            None,
            &b"{"[..],
        ),
        (&post, "/api/v1/machines//command", None, &body[..]),
        (&get, "/api/v1/alerts", Some("hours=1&hours=2"), &b""[..]),
        (&get, "/api/v1/alerts/", None, &b""[..]),
        (
            &get,
            "/api/v1/machines/1111111111111111/command",
            None,
            &b""[..],
        ),
        (&get, "/api/v2/alerts", None, &b""[..]),
    ] {
        assert!(
            matches!(plan(&c, m, path, query, body), Plan::Legacy),
            "{path}"
        );
    }
    let big = vec![b' '; MAX_BODY + 1];
    assert!(matches!(
        plan(
            &c,
            &post,
            "/api/v1/machines/1111111111111111/command",
            None,
            &big
        ),
        Plan::Legacy
    ));
    // The multiplexed routes select by body, each operation by its own row.
    let all = all_rust();
    let Plan::Rust(call) = plan(
        &all,
        &post,
        "/api/v1/updates/queue",
        None,
        br#"{"clear":true}"#,
    ) else {
        panic!("not served")
    };
    assert_eq!(call.op, "updates.queue_clear");
    let add = catalog(r#"{"phone.updates.queue_add":"rust"}"#);
    assert!(matches!(
        plan(
            &add,
            &post,
            "/api/v1/updates/queue",
            None,
            br#"{"remove":"gatus"}"#
        ),
        Plan::Legacy
    ));
    assert_eq!(
        selected(ROUTES[8].2, &json!({"remove": "gatus"})),
        Some("updates.queue_remove")
    );
    assert_eq!(
        selected(ROUTES[9].2, &json!({"targets": []})),
        Some("image.update")
    );
    assert_eq!(selected(ROUTES[9].2, &json!({})), Some("updates.queue_run"));
    assert_eq!(selected(ROUTES[9].2, &json!([])), None);
    // A write is never compared, whatever the plan is handed.
    let both = Catalog::load().unwrap();
    assert!(matches!(
        plan(&both, &post, "/api/v1/apply/discard", None, b""),
        Plan::Legacy
    ));
}

#[test]
fn a_query_decodes_as_url_search_params_does() {
    assert_eq!(
        query_of("a=1&b=x+y%20z&c=%zz&d&&e=%E2%82%AC").unwrap(),
        vec![
            ("a".into(), "1".into()),
            ("b".into(), "x y z".into()),
            ("c".into(), "%zz".into()),
            ("d".into(), String::new()),
            ("e".into(), "€".into()),
        ]
    );
    assert_eq!(query_of("a=1&a=2"), Err("a".to_owned()));
    assert_eq!(query_of("a%3D=1&a==2").unwrap()[1].1, "=2");
    assert_eq!(
        uri_decoded("%7B%22a%22%3A1%7D").as_deref(),
        Some("{\"a\":1}")
    );
    assert_eq!(uri_decoded("%7"), None);
    assert_eq!(uri_decoded("%FF"), None);
}

#[test]
fn hours_are_number_s_integers_in_range() {
    let call = |q: &str| Call {
        op: "alerts.recent",
        params: vec![],
        query: query_of(q).unwrap(),
        body: json!({}),
    };
    for (q, want) in [
        ("", Some(24.0)),
        ("hours=6", Some(6.0)),
        ("hours=%206%20", Some(6.0)),
        ("hours=0x10", Some(16.0)),
        ("hours=1e2", Some(100.0)),
        ("hours=6.0", Some(6.0)),
        ("hours=6.5", None),
        ("hours=0", None),
        ("hours=169", None),
        ("hours=Infinity", None),
    ] {
        assert_eq!(hours(&call(q)).ok(), want, "{q}");
    }
}

#[test]
fn a_watch_id_is_an_accessory() {
    assert!(accessory("0123456789abcdef.watch"));
    assert!(!accessory("0123456789ABCDEF.watch"));
    assert!(!accessory("0123456789abcdef"));
    assert!(!accessory("0123456789abcde.watch"));
}

#[test]
fn the_engine_rev_follows_repo_facts() {
    let dir = std::env::temp_dir().join(format!("phone-facts-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("repo.json");
    let now = chrono::Utc::now();
    let write = |doc: Value| std::fs::write(&path, doc.to_string()).unwrap();
    write(
        json!({"daedalusExport": 1, "schemaVersion": 8, "generatedAt": now.to_rfc3339(),
        "data": {"engine": {"rev": "abc"}}}),
    );
    assert_eq!(engine_rev(&path, now).as_deref(), Some("abc"));
    // Stale past fifteen minutes.
    let later = now + chrono::Duration::minutes(16);
    assert_eq!(engine_rev(&path, later), None);
    // Another schema, a bad stamp: unavailable.
    write(json!({"daedalusExport": 1, "schemaVersion": 6, "data": {"engine": {"rev": "abc"}}}));
    assert_eq!(engine_rev(&path, now), None);
    write(
        json!({"daedalusExport": 1, "schemaVersion": 7, "generatedAt": 3,
        "data": {"engine": {"rev": "abc"}}}),
    );
    assert_eq!(engine_rev(&path, now), None);
    // A bare document is its own data, dated by the file.
    write(json!({"engine": {"rev": "def"}}));
    assert_eq!(
        engine_rev(&path, chrono::Utc::now()).as_deref(),
        Some("def")
    );
    write(json!({"engine": {}}));
    assert_eq!(engine_rev(&path, chrono::Utc::now()), None);
    std::fs::remove_dir_all(&dir).unwrap();
}

fn grant(status: u16, headers: &[(&str, &str)]) -> Response<Body> {
    let mut b = Response::builder().status(status);
    for (k, v) in headers {
        b = b.header(*k, *v);
    }
    b.body(full("")).unwrap()
}
async fn bytes(r: Response<Body>) -> (StatusCode, hyper::HeaderMap, Vec<u8>) {
    let (parts, body) = r.into_parts();
    let b = body.collect().await.unwrap().to_bytes().to_vec();
    (parts.status, parts.headers, b)
}
const NONCE: &str = "0123456789abcdef0123456789abcdef";
fn encoded_node() -> String {
    // encodeURIComponent(JSON.stringify({id,name,os})) for the fixture's node.
    "%7B%22id%22%3A%220123456789abcdef%22%2C%22name%22%3A%22Test%20phone%22%2C%22os%22%3A%22ios%22%7D"
        .into()
}
fn me_call() -> Call {
    Call {
        op: "identity.me",
        params: vec![],
        query: vec![],
        body: json!({}),
    }
}

#[tokio::test]
async fn only_the_app_s_grant_runs_the_operation() {
    let fake = Fake::new(
        reports::parse(r#"{"hostname":"box-a","engineRev":null}"#).unwrap(),
        J::Arr(vec![]),
    );
    let node = encoded_node();
    // The grant: the controller's reply, in the app's headers.
    let (status, headers, body) = bytes(
        serve(
            &fake,
            NONCE,
            me_call(),
            grant(204, &[(AUTHORIZE_ONLY, NONCE), (NODE, &node)]),
        )
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[header::CACHE_CONTROL], "no-store");
    assert_eq!(
        headers[header::CONTENT_TYPE],
        "application/json; charset=utf-8"
    );
    assert!(!headers.contains_key(NODE));
    assert_eq!(
        String::from_utf8(body).unwrap(),
        r#"{"node":{"id":"0123456789abcdef","name":"Test phone","os":"ios"},"box":{"hostname":"box-a","engineRev":null},"api":1}"#
    );
    // Anything else is no grant: nothing runs.
    for response in [
        grant(204, &[(NODE, &node)]),
        grant(
            204,
            &[
                (AUTHORIZE_ONLY, "ffffffffffffffffffffffffffffffff"),
                (NODE, &node),
            ],
        ),
        grant(
            204,
            &[
                (AUTHORIZE_ONLY, NONCE),
                (AUTHORIZE_ONLY, NONCE),
                (NODE, &node),
            ],
        ),
        grant(204, &[(AUTHORIZE_ONLY, NONCE)]),
        grant(
            204,
            &[(AUTHORIZE_ONLY, NONCE), (NODE, &node), (NODE, &node)],
        ),
        grant(
            204,
            &[(AUTHORIZE_ONLY, NONCE), (NODE, "%7B%22id%22%3A1%7D")],
        ),
        grant(200, &[(AUTHORIZE_ONLY, NONCE), (NODE, &node)]),
    ] {
        let calls_before = fake.calls.lock().unwrap().len();
        let (status, _, _) = bytes(serve(&fake, NONCE, me_call(), response).await.unwrap()).await;
        assert_eq!(status, StatusCode::BAD_GATEWAY);
        assert_eq!(fake.calls.lock().unwrap().len(), calls_before);
    }
}

#[tokio::test]
async fn the_app_s_refusal_passes_through_as_sent() {
    let fake = Fake::new(J::Obj(vec![]), J::Arr(vec![]));
    // A revoked token: the app's 401, its challenge and its envelope.
    let refused = r#"{"error":{"code":"unauthorized","message":"bad or missing node token"}}"#;
    for (status, body, extra) in [
        (
            401,
            refused,
            Some((
                header::WWW_AUTHENTICATE.as_str(),
                "Bearer realm=\"daedalus\"",
            )),
        ),
        (
            400,
            r#"{"error":{"code":"bad_request","message":"query: hours: Too big"}}"#,
            None,
        ),
        (
            404,
            r#"{"error":{"code":"not_found","message":"No such route."}}"#,
            None,
        ),
        (
            413,
            r#"{"error":{"code":"bad_request","message":"the body is too large"}}"#,
            None,
        ),
    ] {
        let mut b = Response::builder()
            .status(status)
            .header(header::CONTENT_TYPE, "application/json; charset=utf-8")
            .header(NODE, encoded_node());
        if let Some((k, v)) = extra {
            b = b.header(k, v);
        }
        let response = b.body(full(body)).unwrap();
        let (got, headers, bytes) =
            bytes(serve(&fake, NONCE, me_call(), response).await.unwrap()).await;
        assert_eq!(got.as_u16(), status);
        assert_eq!(String::from_utf8(bytes).unwrap(), body);
        assert!(!headers.contains_key(NODE));
        if let Some((k, v)) = extra {
            assert_eq!(headers[k], v);
        }
    }
    assert!(fake.calls.lock().unwrap().is_empty());
}

#[test]
fn the_envelope_is_the_app_s() {
    let (status, body) = body_of(&Err(Fail::new("refused", "No.")));
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body, r#"{"error":{"code":"refused","message":"No."}}"#);
    let r = respond(StatusCode::UNAUTHORIZED, body);
    assert_eq!(
        r.headers()[header::WWW_AUTHENTICATE],
        "Bearer realm=\"daedalus\""
    );
    for (code, want) in [
        ("not_found", 404),
        ("bad_request", 400),
        ("unavailable", 503),
        ("internal", 500),
        ("unauthorized", 401),
    ] {
        assert_eq!(Fail::new(code, "").status().as_u16(), want);
    }
    assert_eq!(verdict("identity.me", &Ok(J::Num(1.0)), b"1"), "match");
    assert_eq!(verdict("identity.me", &Ok(J::Num(1.0)), b"1.0"), "mismatch");
    assert_eq!(
        verdict("identity.me", &Err(Fail::failed()), b"1"),
        "mismatch"
    );
    // A composed view's clocks and live metrics are read moments apart on
    // each side: only those differ and it still matches; nothing else may.
    let ours = reports::parse(
        r#"{"machines":[{"id":"box","lastSeenAgo":0,"lastSeenAt":"2026-12-19T09:00:00.100Z","name":"box-a"}]}"#,
    )
    .unwrap();
    let theirs = br#"{"machines":[{"id":"box","lastSeenAgo":1,"lastSeenAt":"2026-12-19T09:00:00.000Z","name":"box-a"}]}"#;
    assert_eq!(verdict("machine.list", &Ok(ours.clone()), theirs), "match");
    assert_eq!(
        verdict("claude.state", &Ok(ours.clone()), theirs),
        "mismatch"
    );
    let renamed = br#"{"machines":[{"id":"box","lastSeenAgo":1,"lastSeenAt":"2026-12-19T09:00:00.000Z","name":"box-b"}]}"#;
    assert_eq!(verdict("machine.list", &Ok(ours), renamed), "mismatch");
    let page = reports::parse(
        r#"{"machine":{"lastSeenAgo":0},"kind":"box","host":{"cpuPct":7,"cores":16}}"#,
    )
    .unwrap();
    let later = br#"{"machine":{"lastSeenAgo":2},"kind":"box","host":{"cpuPct":9,"cores":16}}"#;
    assert_eq!(verdict("machine.detail", &Ok(page.clone()), later), "match");
    let fewer = br#"{"machine":{"lastSeenAgo":2},"kind":"box","host":{"cpuPct":9,"cores":8}}"#;
    assert_eq!(verdict("machine.detail", &Ok(page), fewer), "mismatch");
    // A failed controller operation is the app's `unavailable`, which the
    // phone retries; a failed reader its `internal`.
    assert_eq!(Fail::unanswered().status().as_u16(), 503);
    assert_eq!(Fail::failed().status().as_u16(), 500);
}
