use super::*;
use crate::os::unit::Scope;
use crate::service::web::activity::About;
use crate::service::web::runs::tests::ownership;
use serde_json::json;

const NOW: i64 = 1_800_000_000;

fn run(id: &str, owner: Option<&str>, kind: RunKind, state: RunState) -> Run {
    Run {
        id: format!("podman-{id}.service"),
        server: "box".into(),
        scope: Scope::System,
        container: Some(id.into()),
        says: String::new(),
        owner: owner.and_then(|o| ownership().named(o)),
        kind,
        state,
        why: None,
        started_at: Some(NOW - 1000),
        changed_at: Some(NOW - 60),
        next_at: None,
        restarts: 0,
        logs: None,
    }
}
/// A home where all is well: a service of two parts, an own app, a module
/// that is switched off and one that runs nothing.
fn parts(runs: Vec<Run>) -> Parts {
    let always = |id, owner| run(id, Some(owner), RunKind::Always, RunState::Running);
    let mut all = vec![
        always("web", "module:web"),
        always("web-cache", "module:web"),
        always("app-notes", "app:notes"),
        run("backup", Some("os"), RunKind::Scheduled, RunState::Done),
    ];
    for new in runs {
        match all.iter_mut().find(|r| r.id == new.id) {
            Some(old) => *old = new,
            None => all.push(new),
        }
    }
    Parts {
        now: NOW,
        runs: Arc::new(runs::RunList {
            checked_at: NOW,
            runs: all,
        }),
        own: ownership(),
        switches: BTreeMap::from([
            ("web".into(), true),
            ("chat".into(), false),
            ("page".into(), true),
        ]),
        published: BTreeMap::from([
            ("site".into(), Some("web".into())),
            ("notes".into(), Some("app-notes".into())),
        ]),
        base: BTreeSet::new(),
        probes: Some(vec![("site".into(), true), ("notes".into(), true)]),
        alerts: Some(vec![]),
        rules: Some(vec![]),
        checks: Some(vec![]),
        jobs: vec![],
        facts: Some(HostFacts::default()),
        computers: Some(vec![]),
        going: Some(vec![]),
    }
}
fn service<'a>(v: &'a Verdict, id: &str) -> &'a ServiceVerdict {
    v.services.iter().find(|s| s.owner.id == id).unwrap()
}
fn concerns(v: &Verdict) -> Vec<(ConcernKind, &str, Status)> {
    v.home
        .concerns
        .iter()
        .map(|c| (c.kind, &*c.name, c.status))
        .collect()
}
fn of<T: DeserializeOwned>(v: Value) -> T {
    serde_json::from_value(v).unwrap()
}

#[test]
fn a_home_where_all_is_well_says_so() {
    let v = parts(vec![]).decide();
    assert_eq!(v.home.status, Status::Fine);
    assert_eq!(v.home.says, "Everything is fine.");
    assert_eq!((v.home.concerns.len(), v.home.unread.len()), (0, 0));
    let said: Vec<_> = v
        .services
        .iter()
        .map(|s| (&*s.owner.id, s.status, &*s.says))
        .collect();
    assert_eq!(
        said,
        [
            ("notes", Status::Fine, "Running."),
            ("chat", Status::Off, "Switched off."),
            ("page", Status::Fine, "On. It runs nothing of its own."),
            ("web", Status::Fine, "Running."),
            ("os", Status::Fine, "Ready. It runs when it is needed."),
        ]
    );
    assert_eq!(service(&v, "web").since, Some(NOW - 1000));
}

#[test]
fn one_dead_part_is_attention_and_all_of_them_is_down() {
    use RunKind::{Always, Scheduled};
    let dead = |id, owner, state| run(id, Some(owner), Always, state);
    let v = parts(vec![
        dead("web-cache", "module:web", RunState::Restarting),
        dead("app-notes", "app:notes", RunState::Failed),
        run("backup", Some("os"), Scheduled, RunState::Failed),
        run("lost", None, RunKind::Helper, RunState::Failed),
    ])
    .decide();
    assert_eq!(service(&v, "web").status, Status::Attention);
    assert_eq!(
        service(&v, "web").says,
        "web-cache keeps stopping with an error and is started again."
    );
    assert_eq!(service(&v, "web").since, Some(NOW - 60));
    assert_eq!(service(&v, "notes").status, Status::Down);
    assert_eq!(service(&v, "os").says, "Its job backup failed.");
    assert_eq!(
        concerns(&v),
        [
            (ConcernKind::Service, "notes", Status::Down),
            (
                ConcernKind::Service,
                "The operating system",
                Status::Attention
            ),
            (ConcernKind::Service, "Web", Status::Attention),
            (ConcernKind::Unit, "lost", Status::Attention),
        ]
    );
    // An own app that is down is not the home that is down.
    assert_eq!(v.home.status, Status::Attention);
    assert_eq!(
        v.home.says,
        "4 things need you: notes, The operating system and 2 more."
    );
    assert_eq!(v.home.since, Some(NOW - 60));
}

#[test]
fn what_the_rest_needs_takes_the_home_down() {
    let mut p = parts(vec![]);
    p.probes = Some(vec![("site".into(), false)]);
    let v = p.decide();
    assert_eq!(service(&v, "web").status, Status::Down);
    assert_eq!(
        service(&v, "web").says,
        "site does not answer at its address."
    );
    assert_eq!(v.home.says, "One thing needs you: Web.");
    p.base.insert("web".into());
    let v = p.decide();
    assert_eq!(v.home.status, Status::Down);
    assert_eq!(v.home.says, "Web is down, and the rest needs it.");
}

#[test]
fn a_stopped_service_is_off_and_still_said() {
    let stopped = || {
        run(
            "app-notes",
            Some("app:notes"),
            RunKind::Always,
            RunState::Off,
        )
    };
    let v = parts(vec![stopped()]).decide();
    assert_eq!(service(&v, "notes").status, Status::Off);
    assert_eq!(concerns(&v), [(ConcernKind::Service, "notes", Status::Off)]);
}

#[test]
fn what_is_being_changed_is_working_not_broken() {
    let mut p = parts(vec![run(
        "app-notes",
        Some("app:notes"),
        RunKind::Always,
        RunState::Failed,
    )]);
    let event = |at| Happened {
        kind: HappenedKind::Deploy,
        at,
        ended_at: None,
        server: None,
        says: "Deploying notes.".into(),
        went: Went::Going,
        why: None,
        who: None,
        about: vec![About {
            name: "notes".into(),
            owner: ownership().named("app:notes"),
            from: None,
            to: None,
        }],
        id: None,
    };
    p.going = Some(vec![event(NOW - 5)]);
    let v = p.decide();
    let notes = service(&v, "notes");
    assert_eq!(
        (notes.status, &*notes.says, notes.since),
        (Status::Working, "Deploying notes.", Some(NOW - 5))
    );
    assert_eq!(v.home.status, Status::Working);
    assert_eq!(v.home.says, "Starting or changing now: notes.");
    // One nobody closed is no excuse for ever.
    p.going = Some(vec![event(NOW - GOING)]);
    assert_eq!(service(&p.decide(), "notes").status, Status::Down);
}

fn alert(labels: Value, state: &str) -> Alert {
    of(
        json!({"labels": labels, "annotations": {"summary": "It broke"},
        "status": {"state": state}, "startsAt": "2027-01-15T07:00:00.000Z"}),
    )
}

#[test]
fn an_alert_counts_once_and_goes_to_its_service() {
    let mut p = parts(vec![]);
    p.alerts = Some(vec![
        alert(json!({"alertname": "Gone", "name": "web-cache"}), "active"),
        alert(json!({"alertname": "Slow", "job": "web"}), "active"),
        alert(json!({"alertname": "Hot"}), "active"),
        alert(
            json!({"alertname": "Units", "__alert_rule_uid__": "systemd-unit-failed-1"}),
            "active",
        ),
        alert(
            json!({"alertname": "DatasourceNoData", "rulename": "Quiet"}),
            "suppressed",
        ),
    ]);
    let v = p.decide();
    // `web-cache` is nobody's container here: the alert stands alone.
    assert_eq!(
        concerns(&v),
        [
            (ConcernKind::Alert, "Gone", Status::Attention),
            (ConcernKind::Alert, "Hot", Status::Attention),
            (ConcernKind::Service, "Web", Status::Attention),
        ]
    );
    assert_eq!(service(&v, "web").says, "It broke.");
    assert_eq!(service(&v, "web").since, seconds("2027-01-15T07:00:00Z"));
    assert_eq!(v.home.muted.len(), 1);
    assert_eq!(v.home.muted[0].name, "Quiet");
    assert_eq!(v.home.muted[0].says, "Silenced now: It broke.");
}

#[test]
fn a_muted_service_keeps_its_status_and_does_not_count() {
    let mut p = parts(vec![
        run(
            "app-notes",
            Some("app:notes"),
            RunKind::Always,
            RunState::Failed,
        ),
        run("relay", None, RunKind::Always, RunState::Failed),
    ]);
    p.probes = Some(vec![("notes".into(), false)]);
    p.rules = Some(of(json!([
        {"name": "Gone", "query": "min by (name) (container_up{name!=\"app-notes\"})"},
        {"name": "Lamps", "query": "count(lamps == 0)", "isPaused": true},
    ])));
    p.jobs = of(json!([
        {"unit": "relay", "email": false, "slug": null},
        {"unit": "backup", "email": false, "slug": "backup"},
    ]));
    // Its address goes by another name than its container: muted by its own.
    let v = p.decide();
    assert!(!service(&v, "notes").muted);
    p.probes = Some(vec![]);
    let v = p.decide();
    let notes = service(&v, "notes");
    assert_eq!((notes.status, notes.muted), (Status::Down, true));
    assert_eq!(v.home.status, Status::Fine);
    let muted: Vec<_> = v.home.muted.iter().map(|m| &*m.name).collect();
    assert_eq!(muted, ["app-notes", "relay", "Lamps"]);
}

#[test]
fn the_names_a_rule_leaves_out_are_read_from_it() {
    let names = |query: &str| {
        let rules: Vec<Rule> = of(json!([{"name": "r", "query": query}]));
        left_out(&rules).into_iter().collect::<Vec<_>>()
    };
    assert_eq!(names(r#"min(container_up{name!="lab"})"#), ["lab"]);
    assert_eq!(
        names(r#"min(container_up{name!~"lab|test"})"#),
        ["lab", "test"]
    );
    assert_eq!(names(r#"min(container_up{name="lab"})"#), [""; 0]);
    assert_eq!(names(r#"up{job!~"lab"}"#), [""; 0]);
}

#[test]
fn a_late_job_is_its_owners() {
    let mut p = parts(vec![]);
    p.jobs = of(json!([
        {"unit": "backup", "email": true, "slug": "nightly"},
    ]));
    p.checks = Some(of(json!([
        {"slug": "nightly", "status": "down", "last_ping": "2027-01-15T07:00:00+00:00"},
        {"slug": "elsewhere", "status": "down"},
        {"slug": "resting", "status": "paused"},
        {"slug": "soon", "status": "grace"},
    ])));
    let v = p.decide();
    assert_eq!(service(&v, "os").says, "Its job backup failed or is late.");
    assert_eq!(
        concerns(&v),
        [
            (
                ConcernKind::Service,
                "The operating system",
                Status::Attention
            ),
            (ConcernKind::Job, "elsewhere", Status::Attention),
        ]
    );
    assert_eq!(v.home.muted[0].name, "resting");
}

#[test]
fn disks_pools_and_second_copies_are_judged() {
    let disk = |name: &str, more: Value| {
        let mut d = json!({"device": name, "passed": true, "pending": null,
            "uncorrectable": null, "criticalWarning": 0});
        d.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        d
    };
    let pool = |name: &str, health: &str, pct: u8, errors: u8| {
        json!({"name": name, "health": health, "capacityPct": pct,
            "scrub": {"state": "FINISHED", "errors": errors, "endedAt": NOW - 9}})
    };
    let facts: HostFacts = of(json!({
        "disks": [disk("sda", json!({})), disk("sdb", json!({"passed": false})),
                  disk("sdc", json!({"pending": 8}))],
        "pools": [pool("tank", "ONLINE", 40, 0), pool("full", "ONLINE", 91, 0),
                  pool("worn", "DEGRADED", 40, 0), pool("dirty", "ONLINE", 40, 2),
                  {"name": "new", "health": "ONLINE", "capacityPct": 1, "scrub": null}],
        "replication": [
            {"source": "tank/a", "target": "pond/a", "targetAt": NOW - 3600},
            {"source": "tank/b", "target": "pond/b", "targetAt": NOW - 2 * 86400},
            {"source": "tank/c", "target": "pond/c", "targetAt": null},
        ],
    }));
    let names: Vec<_> = storage(&facts, NOW).into_iter().map(|c| c.name).collect();
    assert_eq!(
        names,
        ["sdb", "sdc", "full", "worn", "dirty", "tank/b", "tank/c"]
    );

    let mut p = parts(vec![]);
    p.facts = Some(of(json!({"pools": [pool("tank", "SUSPENDED", 4, 0)]})));
    let v = p.decide();
    assert_eq!(v.home.says, "tank is down, and the rest needs it.");
}

#[test]
fn a_computer_that_may_sleep_is_fine_and_says_so() {
    let row = |id: &str, connected: Value, policy: Value, light: bool| {
        json!({"id": id, "name": id, "state": "approved", "light": light,
            "connected": connected, "lastSeenAt": "2027-01-15T07:00:00.000Z", "policy": policy})
    };
    let mut p = parts(vec![]);
    p.computers = Some(of(json!([
        row(
            "laptop",
            json!(false),
            json!({"alertLinkDown": false}),
            false
        ),
        row("desk", json!(false), json!({}), false),
        row("shelf", json!(true), json!({}), false),
        row("phone", json!(false), json!({}), true),
    ])));
    let v = p.decide();
    let said: Vec<_> = v
        .computers
        .iter()
        .map(|c| (&*c.name, c.status, &*c.says))
        .collect();
    assert_eq!(
        said,
        [
            (
                "laptop",
                Status::Fine,
                "Asleep or away, which it is allowed to be."
            ),
            (
                "desk",
                Status::Attention,
                "It should be connected, and is not."
            ),
            ("shelf", Status::Fine, "Connected."),
        ]
    );
    assert_eq!(
        concerns(&v),
        [(ConcernKind::Computer, "desk", Status::Attention)]
    );
}

#[test]
fn what_was_not_read_is_never_fine_in_silence() {
    let mut p = parts(vec![]);
    p.alerts = None;
    p.facts = None;
    p.computers = Some(of(json!([
        {"id": "a", "name": "a", "state": "approved", "light": false, "connected": null,
         "lastSeenAt": "2027-01-15T07:00:00.000Z", "policy": {}},
    ])));
    let v = p.decide();
    use VerdictPart as P;
    assert_eq!(v.home.unread, [P::Alerts, P::Disks, P::Computers]);
    assert_eq!(
        v.home.says,
        "Nothing that could be read needs you. Not read: the alerts, the disks and second copies \
         and the computers."
    );
}
