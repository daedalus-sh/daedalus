//! Replays fixtures/app-tab.json (lib/apps/tabs.ts `loadAppTab` with
//! lib/apps/deployments.ts's journal ingest) against
//! daedalus_deploy::app_tab, bytes included: each case's world goes through
//! the host fake below, the builds and the deploy table through the ledger.

use daedalus_deploy::app_tab::{self, AppTabHost, EnvSnapshot, EnvVar};
use daedalus_deploy::apps::{App, Site};
use daedalus_deploy::deployments::{self, Deployment, DeploymentsHost, ImageInfo};
use daedalus_deploy::ledger::Ledger;
use daedalus_deploy::ojson::OJson;
use daedalus_deploy::queue::BuildRow;
use serde_json::{json, Value};

struct World {
    w: Value,
    minted: u64,
    calls: Vec<Value>,
}

fn ms(v: &Value) -> Option<i64> {
    v.as_str().and_then(deployments::parse_time)
}

impl DeploymentsHost for World {
    fn journal(&mut self, app: &str) -> Option<String> {
        self.w["journal"][app].as_str().map(str::to_owned)
    }
    fn image_info(&mut self, app: &str, digest: &str) -> ImageInfo {
        self.calls.push(json!({ "imageInfo": [app, digest] }));
        let i = &self.w["images"][digest];
        let s = |k: &str| i[k].as_str().filter(|s| !s.is_empty()).map(str::to_owned);
        ImageInfo {
            revision: i["revision"].as_str().map(str::to_owned),
            source_url: s("sourceUrl"),
            created_at: ms(&i["createdAt"]),
        }
    }
    fn mint_id(&mut self) -> String {
        self.minted += 1;
        format!("dep-{}", self.minted)
    }
}

impl AppTabHost for World {
    fn site(&mut self) -> Site {
        serde_json::from_value(
            json!({ "baseDomain": "example.test", "owner": "octo", "registryHost": "r.example.test" }),
        )
        .unwrap()
    }
    fn app(&mut self, name: &str) -> Option<App> {
        self.w["apps"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["name"] == name)
            .map(|a| serde_json::from_value(a.clone()).unwrap())
    }
    fn no_resources(&mut self) -> OJson {
        OJson::obj(vec![("none", OJson::str("resources"))])
    }
    fn last_deploy_digest(&mut self, name: &str) -> Option<String> {
        self.w["lastDeploy"][name].as_str().map(str::to_owned)
    }
    fn no_access(&mut self, window: &Value) -> OJson {
        OJson::obj(vec![("none", OJson::from(window))])
    }
    fn app_secrets(&mut self, name: &str) -> OJson {
        OJson::Array(vec![OJson::obj(vec![(
            "key",
            OJson::str(format!("S_{name}")),
        )])])
    }
    fn operator_secret_apps(&mut self) -> Vec<String> {
        serde_json::from_value(self.w["operatorSecretApps"].clone()).unwrap()
    }
    fn env_snapshot(
        &mut self,
        name: &str,
        declared: &[(String, Option<String>)],
        op: bool,
    ) -> EnvSnapshot {
        self.calls.push(json!({ "env": [name, declared, op] }));
        let e = &self.w["env"];
        EnvSnapshot {
            available: e["available"].as_bool().unwrap(),
            taken_at: e["takenAt"].as_str().map(str::to_owned),
            vars: e["vars"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| EnvVar {
                    key: v["key"].as_str().unwrap().to_owned(),
                    origin: OJson::from(&v["origin"]),
                    group: OJson::from(&v["group"]),
                    secret: v["secret"].as_bool().unwrap(),
                    note: v["note"].as_str().map(str::to_owned),
                    value: v["value"].as_str().unwrap().to_owned(),
                })
                .collect(),
        }
    }
    fn no_database(&mut self) -> OJson {
        OJson::obj(vec![("none", OJson::str("database"))])
    }
    fn tasks(&mut self, name: &str) -> OJson {
        OJson::obj(vec![("tasks", OJson::str(name))])
    }
    fn no_vpn(&mut self) -> OJson {
        OJson::obj(vec![("none", OJson::str("vpn"))])
    }
}

fn ledger_of(w: &Value) -> Ledger {
    let mut l = Ledger::in_memory().unwrap();
    for b in w["builds"].as_array().unwrap() {
        let row: BuildRow =
            serde_json::from_value(b.clone()).unwrap_or_else(|e| panic!("{e}: {b}"));
        l.import_row(&row).unwrap();
    }
    let held: Vec<Deployment> = w["table"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| Deployment {
            id: r["id"].as_str().unwrap().into(),
            app_id: r["appId"].as_str().unwrap().into(),
            digest: r["digest"].as_str().unwrap().into(),
            previous_digest: r["previousDigest"].as_str().map(Into::into),
            result: r["result"].as_str().unwrap().into(),
            http_code: r["httpCode"].as_str().map(Into::into),
            started_at: r["startedAt"].as_i64().unwrap(),
            finished_at: r["finishedAt"].as_i64().unwrap(),
            duration_ms: r["durationMs"].as_i64().unwrap(),
            revision: r["revision"].as_str().map(Into::into),
            source_url: r["sourceUrl"].as_str().map(Into::into),
            image_created_at: r["imageCreatedAt"].as_i64(),
        })
        .collect();
    l.insert_deployments(&held).unwrap();
    l
}

#[test]
fn every_recorded_tab_replays() {
    let lines: Vec<&str> = include_str!("../fixtures/app-tab.json")
        .lines()
        .filter(|l| !l.trim().is_empty())
        .collect();
    for line in &lines {
        let x: Value = serde_json::from_str(line).unwrap();
        let o: OJson = serde_json::from_str(line).unwrap();
        let (case, args, w) = (&x["case"], &x["input"]["args"], &x["input"]["world"]);
        let mut ledger = ledger_of(w);
        let mut host = World {
            w: w.clone(),
            minted: 0,
            calls: Vec::new(),
        };
        let got = app_tab::app_tab(
            &mut ledger,
            &mut host,
            args["name"].as_str().unwrap(),
            args["tab"].as_str().unwrap(),
            &args["accessWindow"],
        )
        .unwrap();
        let want = o.get("output").unwrap().get("value").unwrap();
        assert_eq!(
            serde_json::to_string(&got).unwrap(),
            serde_json::to_string(want).unwrap(),
            "{case}"
        );
        // The same reads, with the same arguments (the build reads are the
        // ledger's here, so Node's recentBuilds call is not one of them).
        let node_calls: Vec<&Value> = x["output"]["calls"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|c| c.get("recentBuilds").is_none())
            .collect();
        assert_eq!(host.calls.iter().collect::<Vec<_>>(), node_calls, "{case}");
        // The deploy table holds what Node's does.
        let mut ids: Vec<String> = ["id-iris", "id-loc"]
            .iter()
            .flat_map(|a| ledger.list_deployments(a, 100).unwrap())
            .map(|d| d.id)
            .collect();
        ids.sort();
        assert_eq!(json!(ids), x["output"]["table"], "{case}");
    }
    assert_eq!(lines.len(), 25);
}

#[test]
fn the_sweep_keeps_a_year_of_deploys() {
    let mut l = Ledger::in_memory().unwrap();
    let now = deployments::parse_time("2026-12-01T00:00:00Z").unwrap();
    let year = daedalus_deploy::scheduler::DEPLOYMENT_RETENTION_MS;
    let d = |id: &str, at: i64| Deployment {
        id: id.into(),
        app_id: "id-iris".into(),
        digest: "sha256:aa".into(),
        previous_digest: None,
        result: "ok".into(),
        http_code: None,
        started_at: at,
        finished_at: at,
        duration_ms: 0,
        revision: None,
        source_url: None,
        image_created_at: None,
    };
    l.insert_deployments(&[d("old", now - year - 1), d("kept", now - year)])
        .unwrap();
    let (deliveries, rest) = daedalus_deploy::scheduler::retention(&mut l, now);
    assert_eq!((deliveries.unwrap(), rest.unwrap()), (0, (0, 1)));
    let left: Vec<String> = l
        .list_deployments("id-iris", 10)
        .unwrap()
        .into_iter()
        .map(|d| d.id)
        .collect();
    assert_eq!(left, ["kept"]);
    assert_eq!(daedalus_deploy::scheduler::pruned_deliveries_log(0), None);
}
