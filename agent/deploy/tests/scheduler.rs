//! One turn of the scheduler for each state of the queue, against Node's
//! (fixtures/record-scheduler.mts → scheduler.json). Each recorded world is
//! seeded into the real ledger and run through `run_tick` with a host that
//! performs nothing and records what it was asked. Compared: what the tick
//! returns, every row after it, the builds it started (the request's exact
//! bytes), the rows it reported in order, the icons it dropped, the branch
//! tips it queued, and the scheduler's memory of the dispatched build.
//!
//! Explained differences, left out of the comparison:
//! - The Rust reporter runs its own rounds (`reportTick`).
//! - The log lines: Rust's host decides the wording and the once-an-hour rule.
//! - `seenStatus` and `detectedSeen` hold each side's own key and hash.
//!
//! Recorded before 6.8.6, which removed the Node code and its recorder: the
//! fixture is kept as the reference and is no longer re-recorded.
use daedalus_deploy::builds::{decode_build_status, serialize_build_request, BuildRequest};
use daedalus_deploy::builds::{BuildState, BuildStatus};
use daedalus_deploy::dispatch::{buildable_names, AppBuildFacts};
use daedalus_deploy::ledger::Ledger;
use daedalus_deploy::queue::BuildRow;
use daedalus_deploy::scheduler::{
    run_tick, BuildHost, Dispatched, Follow, HostStatus, SchedulerState, Start,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

const T0: i64 = 1_780_000_000_000;

fn norm(v: &Value) -> Value {
    match v {
        Value::Number(n) => json!(n.as_f64().unwrap()),
        Value::Array(a) => Value::Array(a.iter().map(norm).collect()),
        Value::Object(o) => Value::Object(o.iter().map(|(k, v)| (k.clone(), norm(v))).collect()),
        v => v.clone(),
    }
}

struct World {
    w: Value,
    calls: Vec<Value>,
}

impl BuildHost for World {
    fn setup_host(
        &mut self,
    ) -> Result<
        &mut dyn daedalus_deploy::apps::SettleHost,
        daedalus_deploy::scheduler::SetupUnavailable,
    > {
        self.calls.push(json!({ "settleNewApps": true }));
        // Exercise the unavailable-input path on every queue shape. The
        // complete setup adapter runs all recorded worlds in tests/apps.rs.
        Err(daedalus_deploy::scheduler::SetupUnavailable)
    }
    fn read_status(&mut self) -> HostStatus {
        let s = &self.w["status"];
        HostStatus {
            status: (s["available"] == true)
                .then(|| decode_build_status(&s["data"]).expect("a recorded status decodes")),
            stale: s["stale"] == true,
            error: s["error"].as_str().map(str::to_owned),
        }
    }
    fn follow(&mut self, run: &str) -> Follow {
        self.calls.push(json!({ "follow": run }));
        match &self.w["follow"] {
            Value::String(s) if s == "not_found" => Follow::Forgotten,
            Value::String(_) => Follow::Unanswered,
            f => match f["outcome"].as_str() {
                None => Follow::Running,
                Some(o) => Follow::Ended {
                    outcome: o.into(),
                    detail: f["detail"].as_str().unwrap_or_default().into(),
                },
            },
        }
    }
    fn start_build(&mut self, request: &BuildRequest) -> Start {
        self.calls
            .push(json!({ "start": serialize_build_request(request) }));
        let s = &self.w["start"];
        if s["started"] == true {
            Start::Started {
                run: s["run"].as_str().unwrap().into(),
            }
        } else {
            Start::NotStarted {
                detail: s["detail"].as_str().unwrap().into(),
            }
        }
    }
    fn installed(&mut self) -> bool {
        self.w["installation"] != "not-installed"
    }
    fn apps(&mut self) -> BTreeMap<String, AppBuildFacts> {
        let apps: Vec<AppBuildFacts> = serde_json::from_value(self.w["apps"].clone()).unwrap();
        apps.into_iter().map(|a| (a.name.clone(), a)).collect()
    }
    fn buildable_names(&mut self) -> Vec<String> {
        let committed = self.w["committed"].as_object().cloned().unwrap_or_default();
        buildable_names(&committed, self.w["registerRunning"] == true)
    }
    fn warnings(&mut self, app: &str, _status: &BuildStatus) -> Option<Value> {
        Some(json!([{ "marker": app }]))
    }
    fn report(&mut self, row: &BuildRow) {
        self.calls.push(json!({ "report": {
            "id": row.id, "state": row.state, "phase": row.phase, "error": row.error,
        }}));
    }
    fn forget_icon(&mut self, app: &str) {
        self.calls.push(json!({ "forgetIcon": app }));
    }
    fn log(&mut self, _key: &str, _message: &str) {}
}

fn status_key(s: &BuildStatus) -> String {
    format!("{} {} {} {}", s.id, s.state.word(), s.phase, s.updated_at)
}

/// The state a case starts from; 'CURRENT' and 'SAME' stand for this side's
/// own key and hash of the case's status.
fn start_state(input: &Value, status: Option<&BuildStatus>) -> SchedulerState {
    let mut state = SchedulerState::fresh(T0);
    let s = &input["state"];
    if let Some(d) = s.get("dispatched").filter(|d| !d.is_null()) {
        state.dispatched = Some(Dispatched {
            id: d["id"].as_str().unwrap().into(),
            run: d["run"].as_str().unwrap().into(),
            at: d["at"].as_i64().unwrap(),
        });
    }
    if s["seenStatus"] == "CURRENT" {
        state.seen_status = status.map(status_key);
    }
    if s["detectedSeen"]["hash"] == "SAME" {
        let st = status.expect("a status with its detection");
        let hash =
            Sha256::digest(serde_json::to_string(&json!([st.detected, st.repo])).expect("json"));
        let hex = hash.iter().map(|b| format!("{b:02x}")).collect();
        state.detected_seen = Some((st.id.clone(), hex));
    }
    state
}

#[test]
fn one_turn_per_queue_state_equals_node() {
    let recorded: Vec<Value> =
        serde_json::from_str(include_str!("../fixtures/scheduler.json")).unwrap();
    assert!(recorded.len() >= 30, "every state of the queue is recorded");
    let mut failures = Vec::new();
    for x in &recorded {
        let case = x["case"].as_str().unwrap();
        let input = &x["input"];
        let want = &x["output"]["ok"];
        assert!(!want.is_null(), "{case}: Node threw: {}", x["output"]);

        let mut ledger = Ledger::in_memory().unwrap();
        let rows: Vec<BuildRow> = serde_json::from_value(input["rows"].clone()).unwrap();
        for r in &rows {
            ledger.import_row(r).unwrap();
        }
        let mut host = World {
            w: input.clone(),
            calls: Vec::new(),
        };
        let status = host.read_status().status;
        let mut state = start_state(input, status.as_ref());
        let mut minted = 0;
        let mut mint = || {
            minted += 1;
            format!("c0000000-0000-4000-8000-{minted:012}")
        };
        let now = input["now"].as_i64().unwrap();
        let in_flight = run_tick(&mut host, &mut ledger, &mut state, now, &mut mint).unwrap();

        // A branch tip the tick queued is a new row on both sides: its insert
        // is compared there, not as a call.
        let ids = rows
            .iter()
            .map(|r| r.id.clone())
            .chain((1..=minted).map(|n| format!("c0000000-0000-4000-8000-{n:012}")));
        // An id minted for a tip the queue then skipped has no row.
        let got_rows: Vec<Value> = ids
            .filter_map(|id| ledger.get_build(&id).unwrap())
            .map(|r| serde_json::to_value(r).unwrap())
            .collect();
        let got = json!({
            "inFlight": in_flight,
            "rows": got_rows,
            "calls": host.calls,
            "dispatched": state.dispatched.as_ref().map(|d| json!({ "id": d.id, "run": d.run, "at": d.at })),
            "detectedSeen": state.detected_seen.as_ref().map(|(id, _)| id.clone()),
            "seenStatus": state.seen_status.is_some(),
        });
        let node_calls: Vec<Value> = want["calls"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|c| c.get("reportTick").is_none())
            .filter(|c| {
                ["update", "claim", "insert"]
                    .iter()
                    .all(|k| c.get(k).is_none())
            })
            .cloned()
            .collect();
        let expected = json!({
            "inFlight": want["inFlight"],
            "rows": want["rows"],
            "calls": node_calls,
            "dispatched": want["state"]["dispatched"],
            "detectedSeen": want["state"]["detectedSeen"],
            "seenStatus": !want["state"]["seenStatus"].is_null(),
        });
        if norm(&got) != norm(&expected) {
            failures.push(format!("{case}:\n  rust: {got}\n  node: {expected}"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn the_cases_cover_every_state_a_row_can_be_in_at_a_tick() {
    let recorded: Vec<Value> =
        serde_json::from_str(include_str!("../fixtures/scheduler.json")).unwrap();
    let mut seen = std::collections::BTreeSet::new();
    for x in &recorded {
        for r in x["input"]["rows"].as_array().unwrap() {
            seen.insert(r["state"].as_str().unwrap().to_owned());
        }
    }
    for s in [
        BuildState::Queued,
        BuildState::Cloning,
        BuildState::Detecting,
        BuildState::Checking,
        BuildState::Building,
        BuildState::Publishing,
        BuildState::Failed,
    ] {
        assert!(
            seen.contains(s.word()),
            "no case starts from a {} row",
            s.word()
        );
    }
}
