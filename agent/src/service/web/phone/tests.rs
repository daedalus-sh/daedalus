//! The phone adapter against the app's own handlers: the fixtures in
//! `fixtures.json` are the cases `app/src/host/api/v1/phone-fixtures.test.ts`
//! drives through `handleApiV1` with the same source values; here each one
//! runs through `plan` and `answer`, and the bytes must be the same.
use super::*;
use std::sync::Mutex;

const FIXTURES: &str = include_str!("fixtures.json");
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

fn who_of(fx: &J) -> Who {
    let n = field(fx, "node");
    Who {
        id: string(field(n, "id")),
        name: string(field(n, "name")),
        os: string(field(n, "os")),
    }
}
fn call_of(case: &J) -> Call {
    let (i, params) =
        matched(&string(field(case, "method")), &string(field(case, "path"))).unwrap();
    let body = match get(case, "body") {
        Some(b) => serde_json::from_str(&reports::stringify(Some(b))).unwrap(),
        None => json!({}),
    };
    Call {
        op: selected(&ROUTES[i].ops, &body).unwrap().id,
        params,
        query: query_of(&string(field(case, "query"))).unwrap(),
        body,
    }
}

#[tokio::test]
async fn every_fixture_answers_as_the_app_does() {
    let fx = fixtures();
    let node = who_of(&fx);
    let J::Arr(cases) = field(&fx, "cases") else {
        panic!("cases")
    };
    let mut seen = std::collections::BTreeSet::new();
    for case in cases {
        let name = string(field(case, "name"));
        let call = call_of(case);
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
    // Every operation has at least one case, but for the two that read the
    // logs (`door.rs`).
    let want: std::collections::BTreeSet<_> = ROUTES
        .iter()
        .flat_map(|r| r.ops.iter().map(|a| a.id))
        .filter(|op| !matches!(*op, "logs.search" | "errors.summary"))
        .collect();
    assert_eq!(seen, want);
}

/// The installed app's Apply has no digest: it is held to the list this
/// very device was last answered, which never says it carries one.
#[tokio::test]
async fn an_apply_is_held_to_the_list_its_device_was_shown() {
    let fx = fixtures();
    let J::Arr(cases) = field(&fx, "cases") else {
        panic!("cases")
    };
    let call = |name: &str| {
        let case = cases.iter().find(|c| string(field(c, "name")) == name);
        call_of(case.unwrap())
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
        let call = call_of(case);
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
fn a_body_selects_among_a_routes_operations() {
    let ask = |path: &str, body: Value| {
        let (i, _) = matched("POST", &format!("{PREFIX}{path}")).unwrap();
        selected(&ROUTES[i].ops, &body).map(|a| a.id)
    };
    let queue = |body| ask("/updates/queue", body);
    assert_eq!(queue(json!({"add": {}})), Some("updates.queue_add"));
    assert_eq!(
        queue(json!({"remove": "gatus"})),
        Some("updates.queue_remove")
    );
    assert_eq!(queue(json!({"clear": true})), Some("updates.queue_clear"));
    let run = |body| ask("/updates/run", body);
    assert_eq!(run(json!({"targets": []})), Some("image.update"));
    assert_eq!(run(json!({})), Some("updates.queue_run"));
    assert_eq!(run(json!([])), None);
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
    // A failed controller operation is the app's `unavailable`, which the
    // phone retries; a failed reader its `internal`.
    assert_eq!(Fail::unanswered().status().as_u16(), 503);
    assert_eq!(Fail::failed().status().as_u16(), 500);
}

/// The phone API over the pages' own answers (`nodes.rs`'s paired phone):
/// `GET /machines`, then the machine's and its watch's, as `id` reads them.
pub(in crate::service::web) async fn over(
    id: &str,
    list: Value,
    report: Value,
    watch: Value,
) -> [Value; 3] {
    let fx: Value = serde_json::from_str(FIXTURES).unwrap();
    let case = fx["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "the machines, the box first and a phone's watch after it");
    let mut sources = case.unwrap()["sources"].clone();
    sources["ops"]["machine.list"] = list;
    sources["ops"]["machine.report"] = report;
    sources["ops"]["machines.accessory_system"] = watch;
    let fake = Fake::new(
        reports::parse(&sources.to_string()).unwrap(),
        J::Arr(vec![]),
    );
    let me = Who {
        id: id.to_owned(),
        ..who_of(&fixtures())
    };
    let read = |r: Result<J, Fail>| -> Value { serde_json::from_str(&body_of(&r).1).unwrap() };
    [
        read(views::machines(&fake, &me).await),
        read(views::machine_detail(&fake, id, &me).await),
        read(views::machine_detail(&fake, &format!("{id}.watch"), &me).await),
    ]
}
