//! Replays fixtures/offbox.json (record-offbox.mts: Node's real core/offbox
//! with the real ghApp and listInstallationRepos, on synthetic worlds)
//! through the Rust, with a host fake that answers from the same world: the
//! value, and every GitHub and Vercel GET (sorted: Node asks in parallel).
//!
//! The one explained difference: Node's GitHub Pages status lines come in
//! the order its parallel requests finished, so they are compared as a set;
//! the rest of the list, Vercel's lines included, is compared in order.
//!
//! Recorded before 6.8.6, which removed the Node code and its recorder: the
//! fixture is kept as the reference and is no longer re-recorded.
use daedalus_deploy::github_app::{Installation, Snapshot};
use daedalus_deploy::offbox::{self, Cache, Got, OffboxHost};
use daedalus_deploy::sweep::GhAnswer;
use serde_json::{json, Value};

fn exchanges() -> Vec<Value> {
    include_str!("../fixtures/offbox.json")
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

fn norm(v: &Value) -> Value {
    match v {
        Value::Number(n) => json!(n.as_f64().unwrap()),
        Value::Array(a) => Value::Array(a.iter().map(norm).collect()),
        Value::Object(o) => Value::Object(o.iter().map(|(k, v)| (k.clone(), norm(v))).collect()),
        v => v.clone(),
    }
}

/// The Pages lines of a list's status, sorted; the rest kept in order.
fn settle_order(v: &Value) -> Value {
    let mut v = v.clone();
    let list = if v.get("site").is_some() {
        None
    } else {
        Some(&mut v)
    };
    if let Some(Value::Array(st)) = list.and_then(|l| l.get_mut("status")) {
        let (mut pages, rest): (Vec<Value>, Vec<Value>) =
            st.drain(..).partition(|s| s["platform"] == offbox::PAGES);
        pages.sort_by_key(|s| s.to_string());
        st.extend(pages);
        st.extend(rest);
    }
    v
}

#[derive(Clone)]
struct Fake {
    w: Value,
    calls: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    parallel: bool,
}

fn de<T: serde::de::DeserializeOwned>(v: &Value) -> T {
    serde_json::from_value(v.clone()).unwrap_or_else(|e| panic!("{e}: {v}"))
}

impl OffboxHost for Fake {
    fn parallel_reader(&self) -> Option<Box<dyn OffboxHost + Send>> {
        self.parallel
            .then(|| Box::new(self.clone()) as Box<dyn OffboxHost + Send>)
    }
    fn now(&mut self) -> i64 {
        self.w["now"].as_i64().unwrap()
    }
    fn owner_installation(&mut self) -> Snapshot {
        de(&self.w["owner"])
    }
    fn other_installations(&mut self) -> Vec<Installation> {
        de(&self.w["others"])
    }
    fn gh(&mut self, path: &str, as_: Option<i64>) -> GhAnswer {
        let entry = match as_ {
            None => Some(self.w["owner"]["data"].clone()),
            Some(id) => self.w["others"]
                .as_array()
                .unwrap()
                .iter()
                .find(|i| i["installationId"].as_i64() == Some(id))
                .cloned(),
        };
        let none = |e: &str| GhAnswer {
            status: 0,
            body: None,
            error: Some(e.into()),
            retry_after_ms: None,
        };
        if !entry.is_some_and(|e| e["token"].is_string()) {
            return none("no-token");
        }
        let who = as_.map_or("owner".into(), |id| id.to_string());
        self.calls.lock().unwrap().push(format!("gh {who} {path}"));
        let r = self.w["gh"]
            .get(format!("{who} {path}"))
            .cloned()
            .unwrap_or(json!({ "status": 404, "body": { "message": "Not Found" } }));
        if r["timeout"] == true {
            return none("timeout");
        }
        GhAnswer {
            status: r["status"].as_u64().unwrap_or(200) as u16,
            body: Some(r.get("body").cloned().unwrap_or(Value::Null)),
            error: None,
            retry_after_ms: None,
        }
    }
    fn app_names(&mut self) -> Option<Vec<String>> {
        (self.w["appNames"] != "throw").then(|| de(&self.w["appNames"]))
    }
    fn vercel_configured(&mut self) -> bool {
        self.w["vercelToken"] != ""
    }
    fn vercel(&mut self, path_and_query: &str) -> Got {
        self.calls
            .lock()
            .unwrap()
            .push(format!("vercel {path_and_query}"));
        let r = self.w["vercel"]
            .get(path_and_query)
            .cloned()
            .unwrap_or(json!({ "ok": false, "reason": { "status": 404, "error": null } }));
        if r["ok"] == true {
            Ok(r["value"].clone())
        } else {
            Err(de(&r["reason"]))
        }
    }
}

fn ids(o: &offbox::Offbox) -> Value {
    json!(o.sites.iter().map(|s| s.id.clone()).collect::<Vec<_>>())
}

fn replay(op: &str, args: &Value, h: &mut Fake) -> Value {
    let mut cache = Cache::default();
    match op {
        "list" => serde_json::to_value(cache.read(h).0).unwrap(),
        "detail" => {
            let (found, _) = offbox::detail(&mut cache, h, args.as_str().unwrap()).unwrap();
            serde_json::to_value(found).unwrap()
        }
        "site" => {
            let (site, _) = offbox::find(&mut cache, h, args.as_str().unwrap());
            let icons = h.w["icons"].clone();
            offbox::site_with_icon(site, |s| icons[&s.id] == true)
        }
        "cache" => {
            // Node's reads: fresh, then within the TTL, then past it (served
            // stale while the refresh runs), then after the refresh.
            let mut steps = Vec::new();
            steps.push(ids(&cache.read(h).0));
            h.w["gh"]["owner /repos/octo/docs/pages"] = json!({ "status": 404 });
            h.w["now"] = json!(h.w["now"].as_i64().unwrap() + 4 * 60_000);
            let (v, stale) = cache.read(h);
            assert!(!stale);
            steps.push(ids(&v));
            h.w["now"] = json!(h.w["now"].as_i64().unwrap() + 2 * 60_000);
            let (v, stale) = cache.read(h);
            assert!(stale);
            steps.push(ids(&v));
            cache.refresh(h);
            steps.push(ids(&cache.read(h).0));
            h.calls.lock().unwrap().clear();
            Value::Array(steps)
        }
        other => panic!("no replay for {other}"),
    }
}

#[test]
fn every_recorded_offbox_exchange_replays() {
    replay_all(false);
}

#[test]
fn concurrent_offbox_reads_preserve_values_and_calls() {
    replay_all(true);
}

fn replay_all(parallel: bool) {
    let all = exchanges();
    let mut failures = Vec::new();
    for x in &all {
        let (op, case) = (x["op"].as_str().unwrap(), x["case"].as_str().unwrap());
        let mut h = Fake {
            w: x["input"]["world"].clone(),
            calls: Default::default(),
            parallel,
        };
        let got = replay(op, &x["input"]["args"], &mut h);
        let want = &x["output"]["value"];
        let (got, want) = if op == "list" {
            (settle_order(&got), settle_order(want))
        } else {
            (got, want.clone())
        };
        if norm(&got) != norm(&want) {
            failures.push(format!("{op} / {case}:\n  node {want}\n  rust {got}"));
        }
        let mut calls = h.calls.lock().unwrap();
        calls.sort();
        if json!(*calls) != x["output"]["calls"] {
            failures.push(format!(
                "{op} / {case} (calls):\n  node {}\n  rust {:?}",
                x["output"]["calls"], *calls
            ));
        }
    }
    assert!(all.len() >= 28, "only {} exchanges", all.len());
    assert!(
        failures.is_empty(),
        "{} of {} differ:\n{}",
        failures.len(),
        all.len(),
        failures.join("\n")
    );
}

#[test]
fn offbox_get_names_a_missing_site() {
    assert_eq!(
        offbox::NOT_LISTED,
        "Neither GitHub Pages nor Vercel lists a site by that id."
    );
}

#[test]
fn ids_and_names_as_node_spells_them() {
    assert_eq!(
        offbox::external_app_id(" Docs.Example.org "),
        "docs-example-org"
    );
    assert_eq!(offbox::external_app_id("-a--b-"), "a-b");
    assert_eq!(offbox::external_app_id("..."), "");
    let mut names = vec![
        "Zeta",
        "alpha",
        "beta-site",
        "beta_site",
        "Beta",
        "beta",
        "_x",
        "10x",
        "9x",
        "a.b",
    ];
    names.sort_by(|a, b| offbox::locale_compare(a, b));
    assert_eq!(
        names,
        [
            "_x",
            "10x",
            "9x",
            "a.b",
            "alpha",
            "beta",
            "Beta",
            "beta_site",
            "beta-site",
            "Zeta"
        ]
    );
}

/// A list taken before the reader was up says a platform failed: it is asked
/// again in half a minute, not after the whole TTL.
#[test]
fn a_failed_list_is_asked_again_soon() {
    let all = exchanges();
    let x = all.iter().find(|x| x["op"] == "cache").unwrap();
    let mut h = Fake {
        w: x["input"]["world"].clone(),
        calls: Default::default(),
        parallel: false,
    };
    let mut cache = Cache::default();
    let mut dead = h.clone();
    dead.w["owner"]["data"]["state"] = json!("error");
    dead.w["owner"]["data"]["token"] = json!(null);
    dead.w["others"] = json!([]);
    dead.w["vercelToken"] = json!("");
    let first = cache.read(&mut dead).0;
    assert!(first.sites.is_empty() && first.status.iter().any(|s| s.state == "error"));
    let later = |h: &mut Fake, s: i64| h.w["now"] = json!(h.w["now"].as_i64().unwrap() + s * 1000);
    later(&mut h, 20);
    assert!(!cache.read(&mut h).1);
    later(&mut h, 20);
    assert!(cache.read(&mut h).1);
    cache.refresh(&mut h);
    later(&mut h, 40);
    assert!(!cache.read(&mut h).1, "a good list keeps its TTL");
}
