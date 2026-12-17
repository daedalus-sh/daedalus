//! Replays fixtures/builder.json (lib/build-stats.ts `buildStats`) against
//! daedalus_deploy::builder, bytes included, and pins the Builder tab's
//! composition (lib/apps/builder.ts `loadBuilder`) in Node's words.

use daedalus_deploy::builder::{self, BuilderFacts};
use daedalus_deploy::github_app::{Installation, Snapshot};
use daedalus_deploy::ledger::{Delivery, Ledger};
use daedalus_deploy::ojson::OJson;
use daedalus_deploy::queue::BuildRow;
use serde_json::{json, Value};

fn lines() -> Vec<&'static str> {
    include_str!("../fixtures/builder.json")
        .lines()
        .filter(|l| !l.trim().is_empty())
        .collect()
}

fn bytes(o: &OJson) -> String {
    serde_json::to_string(o).unwrap()
}

fn rows(v: &Value) -> Vec<BuildRow> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|r| serde_json::from_value(r.clone()).unwrap_or_else(|e| panic!("{e}: {r}")))
        .collect()
}

#[test]
fn every_recorded_stat_replays() {
    let all = lines();
    for line in &all {
        let x: Value = serde_json::from_str(line).unwrap();
        let o: OJson = serde_json::from_str(line).unwrap();
        let args = &x["input"]["args"];
        let got = builder::build_stats(
            &rows(&args["rows"]),
            args["limit"].as_u64().unwrap() as usize,
        );
        let want = bytes(o.get("output").unwrap().get("value").unwrap());
        assert_eq!(bytes(&OJson::obj(got)), want, "{}", x["case"]);
    }
    assert_eq!(all.len(), 4);
}

#[test]
fn the_median_and_first_line_are_nodes() {
    assert_eq!(builder::median(&[]), None);
    assert_eq!(builder::median(&[3.0, 1.0, 2.0]), Some(2.0));
    assert_eq!(builder::median(&[4.0, 1.0, 2.0, 3.0]), Some(2.5));
    assert_eq!(
        builder::first_line(Some("\n \n  a b \nc")),
        Some("a b".into())
    );
    assert_eq!(builder::first_line(None), None);
    assert_eq!(bytes(&builder::num(60000.0)), "60000");
    assert_eq!(bytes(&builder::num(4501.5)), "4501.5");
}

#[test]
fn the_rate_limit_is_the_core_budget_or_null() {
    let body = json!({ "resources": { "core": { "limit": 5000, "remaining": 4990, "reset": 1_780_000_000 } } });
    assert_eq!(
        bytes(&builder::rate_limit(Some(200), Some(&body))),
        r#"{"limit":5000,"remaining":4990,"resetAt":"2026-05-28T20:26:40.000Z"}"#
    );
    let no_reset = json!({ "resources": { "core": { "limit": 5000, "remaining": 1 } } });
    assert_eq!(
        bytes(&builder::rate_limit(Some(200), Some(&no_reset))),
        r#"{"limit":5000,"remaining":1,"resetAt":""}"#
    );
    let half = json!({ "resources": { "core": { "limit": 5000 } } });
    assert_eq!(builder::rate_limit(Some(200), Some(&half)), OJson::Null);
    assert_eq!(builder::rate_limit(Some(403), Some(&body)), OJson::Null);
    assert_eq!(builder::rate_limit(None, None), OJson::Null);
}

fn installation() -> Snapshot {
    let data: Installation = serde_json::from_value(json!({
        "version": 1, "state": "ok", "reason": null, "installationId": 9,
        "account": { "login": "octo", "id": 7, "type": "User" }, "repositorySelection": "all",
        "token": "never-shown", "expiresAt": null, "missingPermissions": [], "mintedAt": "2026-12-01T00:00:00.000Z"
    }))
    .unwrap();
    Snapshot {
        available: true,
        stale: false,
        data,
    }
}

#[test]
fn the_tab_places_every_section_as_node_does() {
    let mut ledger = Ledger::in_memory().unwrap();
    let base: Value =
        serde_json::from_str::<Value>(lines()[1]).unwrap()["input"]["args"]["rows"][0].clone();
    let mut r = base.clone();
    r["id"] = json!("b-1");
    r["checkRunId"] = json!(11);
    r["reported"] = json!(true);
    let row: BuildRow = serde_json::from_value(r).unwrap();
    ledger.import_row(&row).unwrap();
    let mut q = base;
    q["id"] = json!("b-2");
    q["state"] = json!("queued");
    q["createdAt"] = json!(1_780_000_100_000_i64);
    ledger
        .import_row(&serde_json::from_value(q).unwrap())
        .unwrap();

    let history = ledger
        .builds_since(1_779_000_000_000, builder::HISTORY_ROWS)
        .unwrap();
    assert_eq!(
        history.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
        ["b-2", "b-1"]
    );
    let reported = ledger.reported_builds(10).unwrap();
    assert_eq!(reported.len(), 1);
    let live = ledger.live_builds().unwrap();
    let manual: Vec<OJson> = vec![
        serde_json::from_str(r#"{"container":"railpack","tag":"0.9"}"#).unwrap(),
        serde_json::from_str(r#"{"container":"pg","tag":"18"}"#).unwrap(),
    ];
    let deliveries = vec![Delivery {
        id: "d-1".into(),
        event: "push".into(),
        action: None,
        outcome: "queued:b-1".into(),
        received_at: 1_780_000_000_000,
    }];
    let snapshot = installation();
    let limits = json!({ "resources": { "core": { "limit": 5000, "remaining": 4990 } } });
    let facts = |rejected| BuilderFacts {
        apps: vec!["iris".into()],
        live: &live,
        history: &history,
        manual_rows: &manual,
        image_status: OJson::str("idle"),
        machinery: OJson::Null,
        rejected_24h: rejected,
        deliveries: &deliveries,
        installation: &snapshot,
        rate_limit: (Some(200), Some(&limits)),
        reported: &reported,
    };

    let tab = builder::builder_tab(facts(Some(Some(2.0))));
    let keys = |o: &OJson| match o {
        OJson::Object(p) => p.iter().map(|(k, _)| k.clone()).collect::<Vec<_>>(),
        _ => panic!(),
    };
    assert_eq!(
        keys(&tab),
        ["now", "history", "toolchain", "machinery", "github"]
    );
    let toolchain = bytes(tab.get("toolchain").unwrap());
    assert_eq!(
        toolchain,
        r#"{"rows":[{"container":"railpack","tag":"0.9"}],"status":"idle","apps":["iris"]}"#
    );
    let history_keys = keys(tab.get("history").unwrap());
    assert_eq!(history_keys.last().unwrap(), "days");
    let github = tab.get("github").unwrap();
    assert_eq!(
        keys(github),
        [
            "deliveries",
            "rejected24h",
            "installation",
            "rateLimit",
            "reported"
        ]
    );
    assert_eq!(
        bytes(github.get("deliveries").unwrap()),
        r#"[{"id":"d-1","event":"push","action":null,"outcome":"queued:b-1","receivedAt":"2026-05-28T20:26:40.000Z"}]"#
    );
    assert_eq!(bytes(github.get("rejected24h").unwrap()), "2");
    let inst = bytes(github.get("installation").unwrap());
    assert!(!inst.contains("never-shown"), "{inst}");
    assert!(
        inst.ends_with(r#""hasToken":true,"stale":false}"#),
        "{inst}"
    );
    assert_eq!(
        bytes(github.get("reported").unwrap()),
        r#"[{"id":"b-1","app":"iris","sha":"0123456789abcdef0123456789abcdef01234567","state":"succeeded","checkRunId":11,"deploymentId":null,"reported":true,"createdAt":"2026-05-28T20:26:40.000Z"}]"#
    );
    assert_eq!(
        bytes(tab.get("now").unwrap())
            .matches(r#""id":"b-2""#)
            .count(),
        1
    );

    // The controller owns the count: the page waits for it.
    let pending = builder::builder_tab(facts(None));
    assert_eq!(keys(&pending)[0], "logState");
    assert_eq!(bytes(pending.get("logState").unwrap()), r#""pending""#);
    assert_eq!(
        pending.get("github").unwrap().get("rejected24h"),
        Some(&OJson::Null)
    );
}
