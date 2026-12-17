//! Replays fixtures/views.json (lib/build-display.ts's `summarizeBuild` and
//! `deployOutcome`) against daedalus_deploy::views, bytes included, and pins
//! the builds pages' glue (server/builds.ts) in Node's words.

use daedalus_deploy::apps::{App, Site};
use daedalus_deploy::builds::{BuildState, Publish};
use daedalus_deploy::ojson::OJson;
use daedalus_deploy::queue::BuildRow;
use daedalus_deploy::views::{self, BuildPageFacts, Deployment};
use serde_json::{json, Value};

fn exchanges() -> Vec<Value> {
    include_str!("../fixtures/views.json")
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

fn row(v: &Value) -> BuildRow {
    serde_json::from_value(v.clone()).unwrap_or_else(|e| panic!("{e}: {v}"))
}

/// Node's answer as recorded, key order kept.
fn node_bytes(case: &str, op: &str) -> String {
    let line = include_str!("../fixtures/views.json")
        .lines()
        .find(|l| l.contains(&format!(r#""op":"{op}","case":"{case}""#)))
        .unwrap();
    let x: OJson = serde_json::from_str(line).unwrap();
    bytes(x.get("output").unwrap().get("value").unwrap())
}

fn bytes(o: &OJson) -> String {
    serde_json::to_string(o).unwrap()
}

#[test]
fn every_recorded_view_replays() {
    let all = exchanges();
    for x in &all {
        let (op, case, args) = (
            x["op"].as_str().unwrap(),
            x["case"].as_str().unwrap(),
            &x["input"]["args"],
        );
        let got = match op {
            "summary" => OJson::obj(views::summarize(&row(args))),
            "outcome" => {
                let d: Option<Deployment> =
                    serde_json::from_value(args["deployment"].clone()).unwrap();
                views::deploy_outcome(
                    BuildState::parse(args["state"].as_str().unwrap()).unwrap(),
                    Publish::parse(args["publish"].as_str().unwrap()).unwrap(),
                    args["deployEnable"] == true,
                    args["imageOverride"].as_str(),
                    d.as_ref(),
                )
            }
            other => panic!("{other}"),
        };
        assert_eq!(bytes(&got), node_bytes(case, op), "{op} / {case}");
    }
    assert_eq!(all.len(), 11);
}

fn app(over: Value) -> App {
    let mut a = json!({
        "id": "id-iris", "name": "iris", "stage": "live", "awaitingImage": false, "managedInNix": false,
        "sourceMode": "registry", "deployEnable": true, "image": null, "hostname": null, "postgres": true,
        "objectStorage": false, "litellm": false, "prometheus": false, "mail": false, "authMode": "none",
        "authHealthPath": null, "authIsolated": false, "authAllowedGroups": null, "authBypassRule": null,
        "egressContainer": null, "egressHostPort": null, "limitCpus": null, "limitMemoryMb": null,
        "limitPids": null, "description": "", "notes": {}, "githubRepoId": 7, "buildStrategy": "auto",
        "buildPublish": "live", "railpackEnv": {}, "buildOnBox": true, "updatedAt": "2026-12-01T10:00:00.000Z",
        "envVars": [], "tasks": []
    });
    for (k, v) in over.as_object().unwrap() {
        a[k] = v.clone();
    }
    serde_json::from_value(a).unwrap()
}

#[test]
fn the_builds_pages_glue_reads_as_node_writes_it() {
    let site: Site = serde_json::from_value(
        json!({ "baseDomain": "example.test", "owner": "octo", "registryHost": "r.example.test" }),
    )
    .unwrap();
    let iris = app(json!({ "egressContainer": "gluetun" }));
    assert_eq!(views::build_app(&site, None), OJson::Null);
    assert_eq!(
        bytes(&views::build_app(&site, Some(&iris))),
        r#"{"name":"iris","stage":"live","effectiveHostname":"iris.example.test","postgres":true,"egressContainer":"gluetun","buildOnBox":true}"#
    );
    let queued = row(&exchanges()[0]["input"]["args"]);
    assert_eq!(
        views::recent(None, std::slice::from_ref(&queued)),
        OJson::Null
    );
    let now = bytes(&views::builder_now(std::slice::from_ref(&queued)));
    assert!(
        now.ends_with(r#""updatedAt":"2026-05-28T20:26:40.500Z","app":"iris","timings":{}}]"#),
        "{now}"
    );

    // Another app's build under this app's URL is no build.
    let facts = || BuildPageFacts {
        app: Some(&iris),
        log: OJson::str("tail"),
        deployment: None,
        report_failure: OJson::Null,
    };
    assert_eq!(
        views::build_page("hermes", Some(&queued), facts()),
        OJson::Null
    );
    let page = bytes(&views::build_page("iris", Some(&queued), facts()));
    assert!(
        page.contains(r#""app":"iris","reportFailure":null,"detection":null,"warnings":null"#),
        "{page}"
    );
    assert!(
        page.ends_with(r#""deploy":{"kind":"none"},"log":"tail"}"#),
        "{page}"
    );

    // GitHub's commit, as fetchBuildCommit reads it.
    assert_eq!(
        views::build_commit(Some(404), Some(&json!({}))),
        OJson::Null
    );
    assert_eq!(views::build_commit(Some(200), None), OJson::Null);
    let c = views::build_commit(
        Some(200),
        Some(&json!({
            "html_url": "https://github.com/octo/iris/commit/x",
            "commit": { "message": "Fix", "author": { "name": "Al", "date": "2026-12-01T00:00:00Z" } },
            "author": null
        })),
    );
    assert_eq!(
        bytes(&c),
        r#"{"message":"Fix","author":"Al","authoredAt":"2026-12-01T00:00:00Z","htmlUrl":"https://github.com/octo/iris/commit/x"}"#
    );
    let c = views::build_commit(
        Some(200),
        Some(&json!({ "commit": { "message": "" }, "author": { "login": "al" } })),
    );
    assert_eq!(
        bytes(&c),
        r#"{"message":"","author":"al","authoredAt":null,"htmlUrl":null}"#
    );
}

#[test]
fn jsonb_columns_read_back_in_postgres_order() {
    // jsonb keeps an object's keys shortest first, then bytewise, and Node
    // hands them on in that order: so do timings, facts, warnings, checks.
    let mut r = exchanges()[0]["input"]["args"].clone();
    r["timings"] = json!({ "publishing": 3, "clone": 1, "build": 2, "zz": 0 });
    r["facts"] = json!({ "railpackVersion": "1", "nested": { "bb": 1, "a": 2 }, "x": [ { "long": 1, "s": 2 } ] });
    r["warnings"] = json!([{ "message": "m", "code": "c" }]);
    let row = row(&r);
    let page = bytes(&views::build_page(
        &row.app.clone(),
        Some(&row),
        BuildPageFacts {
            app: None,
            log: OJson::Null,
            deployment: None,
            report_failure: OJson::Null,
        },
    ));
    assert!(
        page.contains(r#""timings":{"zz":0,"build":2,"clone":1,"publishing":3}"#),
        "{page}"
    );
    assert!(
        page.contains(
            r#""facts":{"x":[{"s":2,"long":1}],"nested":{"a":2,"bb":1},"railpackVersion":"1"}"#
        ),
        "{page}"
    );
    assert!(
        page.contains(r#""warnings":[{"code":"c","message":"m"}]"#),
        "{page}"
    );
    let now = bytes(&views::builder_now(std::slice::from_ref(&row)));
    assert!(
        now.contains(r#""timings":{"zz":0,"build":2,"clone":1,"publishing":3}"#),
        "{now}"
    );
}
