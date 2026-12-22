//! Replays every exchange (fixtures/exchanges.json) recorded from Node's real
//! TypeScript against the Rust, and compares. Numbers are compared as f64
//! (JSON has one number type) and object keys without order.
//!
//! Recorded before 6.8.6, which removed the Node code and its recorder: the
//! fixture is kept as the reference and is no longer re-recorded.
use daedalus_deploy::builds::{
    decode_build_request, decode_build_status, serialize_build_request, tail_from_bytes,
};
use daedalus_deploy::dispatch::{plan_dispatch, AppBuildFacts};
use daedalus_deploy::ledger::Ledger;
use daedalus_deploy::push::{
    already_handled, classify_push, event_kind, repo_move, repo_move_note, route_push, ActiveBuild,
    BuildIntent, PushApp, PushContext, PushEvent,
};
use daedalus_deploy::queue::{enqueue, next_to_run, reconcile, BuildRow, EnqueueRequest};
use daedalus_deploy::registry::{
    normalize_auth_health_path, secret_key_error, validate_app_patch, validate_build_settings,
    validate_new_app, Ordered,
};
use daedalus_deploy::report::{bytes, check_run_output, ms_text};
use daedalus_deploy::webhook::{handle, PushReads, VerifiedDelivery};
use serde_json::{json, Map, Value};
use sha2::Digest;
use std::collections::BTreeMap;

fn exchanges() -> Vec<Value> {
    serde_json::from_str(include_str!("../fixtures/exchanges.json")).unwrap()
}

/// Every number as f64, so 1 and 1.0 are one value.
fn norm(v: &Value) -> Value {
    match v {
        Value::Number(n) => json!(n.as_f64().unwrap()),
        Value::Array(a) => Value::Array(a.iter().map(norm).collect()),
        Value::Object(o) => Value::Object(o.iter().map(|(k, v)| (k.clone(), norm(v))).collect()),
        v => v.clone(),
    }
}

fn ok<T: serde::Serialize>(v: T) -> Value {
    json!({ "ok": serde_json::to_value(v).unwrap() })
}
fn result<T: serde::Serialize, E: ToString>(r: Result<T, E>) -> Value {
    match r {
        Ok(v) => ok(v),
        Err(e) => json!({ "error": e.to_string() }),
    }
}
fn de<T: serde::de::DeserializeOwned>(v: &Value) -> T {
    serde_json::from_value(v.clone()).unwrap_or_else(|e| panic!("{e}: {v}"))
}

/// The recorder writes a long text as {repeat, times}.
fn grow(v: &Value) -> String {
    match v.as_str() {
        Some(s) => s.to_owned(),
        None => v["repeat"]
            .as_str()
            .unwrap()
            .repeat(v["times"].as_u64().unwrap() as usize),
    }
}

/// And a long answer as its UTF-16 length and SHA-256.
fn fit(s: &str) -> Value {
    let n = daedalus_deploy::decode::js_len(s);
    if n <= 200 {
        return json!(s);
    }
    let hash: String = sha2::Sha256::digest(s.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    json!({ "length": n, "sha256": hash })
}

fn replay(op: &str, input: &Value) -> Option<Value> {
    Some(match op {
        "push.classify" | "push.route" => {
            let event: PushEvent = de(&input["event"]);
            let ctx: PushContext = de(&input["ctx"]);
            if op == "push.classify" {
                ok(classify_push(&event, &ctx))
            } else {
                ok(route_push(&event, &ctx))
            }
        }
        "push.already_handled" => {
            let i = &input["intent"];
            let intent = BuildIntent {
                app_id: de(&i["appId"]),
                lane: de(&i["lane"]),
                sha: de(&i["sha"]),
                strategy: de(&json!("auto")),
                publish: de(&json!("live")),
                requested_by: de(&json!("webhook")),
                actor: None,
            };
            let active: Vec<ActiveBuild> = de(&input["lane"]["active"]);
            let last: Option<String> = de(&input["lane"]["lastSucceededSha"]);
            ok(already_handled(&intent, &active, last.as_deref()).map(|r| r.word()))
        }
        "push.event_kind" => ok(event_kind(input.as_str().unwrap())),
        "push.repo_move" => {
            let m = repo_move(input["event"].as_str().unwrap(), input["action"].as_str());
            let pinned = vec!["widget".to_owned(), "gadget".to_owned()];
            ok(json!({ "move": m, "note": m.map(|m| repo_move_note(m, &pinned)) }))
        }
        "queue.enqueue" => {
            let rows: Vec<BuildRow> = de(&input["rows"]);
            let req: EnqueueRequest = de(&input["req"]);
            let (rows, result) = enqueue(&rows, &req);
            ok(json!({ "rows": rows, "result": result }))
        }
        "queue.next_to_run" => {
            let rows: Vec<BuildRow> = de(&input["rows"]);
            let names: Vec<String> = de(&input["inManifest"]);
            ok(next_to_run(
                &rows,
                &names,
                input["inFlight"].as_bool().unwrap(),
            ))
        }
        "queue.reconcile" => {
            let rows: Vec<BuildRow> = de(&input["rows"]);
            let status = match &input["status"] {
                Value::Null => None,
                s => Some(decode_build_status(s).unwrap()),
            };
            ok(reconcile(
                &rows,
                status.as_ref(),
                input["now"].as_i64().unwrap(),
            ))
        }
        "dispatch.plan" => {
            let queued: Vec<BuildRow> = de(&input["queued"]);
            let apps: BTreeMap<String, AppBuildFacts> = de(&input["apps"]);
            let names: Option<Vec<String>> = de(&input["inManifest"]);
            ok(plan_dispatch(
                &queued,
                &apps,
                names.as_deref(),
                input["installed"].as_bool().unwrap(),
            ))
        }
        "builds.request" => {
            result(decode_build_request(input).map(|r| serialize_build_request(&r)))
        }
        "builds.status" => result(decode_build_status(input)),
        "builds.tail" => ok(tail_from_bytes(
            input["text"].as_str().unwrap().as_bytes(),
            input["cut"].as_bool().unwrap(),
        )),
        "registry.validate_app_patch" => {
            let patch: Ordered = de(input);
            result(validate_app_patch(&patch).map(|p| {
                let mut flat = p.columns.clone();
                if let Some(t) = p.tasks {
                    flat.insert("tasks".into(), serde_json::to_value(t).unwrap());
                }
                if let Some(e) = p.env {
                    flat.insert("env".into(), serde_json::to_value(e).unwrap());
                }
                Value::Object(flat)
            }))
        }
        "registry.validate_new_app" => {
            let m: Map<String, Value> = de(input);
            result(validate_new_app(&m))
        }
        "registry.secret_key_error" => ok(secret_key_error(Some(input))),
        "registry.auth_health_path" => result(normalize_auth_health_path(input.as_str().unwrap())),
        "registry.validate_build_settings" => result(
            validate_build_settings(input)
                .map(|(app, patch)| json!({ "app": app, "patch": patch })),
        ),
        "report.check_run_output" => {
            let o = check_run_output(
                &grow(&input["title"]),
                &grow(&input["summary"]),
                &grow(&input["logTail"]),
            );
            ok(json!({ "title": fit(&o.title), "summary": fit(&o.summary), "text": fit(&o.text) }))
        }
        "report.bytes" => ok(bytes(input.as_f64().unwrap())),
        "report.ms" => ok(ms_text(input.as_f64().unwrap())),
        _ => return None,
    })
}

#[test]
fn every_recorded_exchange_replays() {
    let mut failures = Vec::new();
    let mut ran = 0;
    for x in exchanges() {
        let op = x["op"].as_str().unwrap();
        let Some(got) = replay(op, &x["input"]) else {
            assert_eq!(op, "webhook", "no replay for {op}");
            continue;
        };
        ran += 1;
        if norm(&got) != norm(&x["output"]) {
            failures.push(format!(
                "{op} / {}:\n  node: {}\n  rust: {}",
                x["case"], x["output"], got
            ));
        }
    }
    assert!(ran > 150, "only {ran} exchanges replayed");
    assert!(
        failures.is_empty(),
        "{} of {ran} differ:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

// ── the webhook, whole ──────────────────────────────────────────────────────

struct World<'a>(&'a Value);

impl PushReads for World<'_> {
    fn owner_id(&mut self) -> Option<i64> {
        self.0["identity"]["ownerId"].as_i64()
    }
    fn installation_id(&mut self) -> Option<i64> {
        self.0["installationId"].as_i64()
    }
    fn app_for_repository(&mut self, id: i64, name: &str) -> Option<(String, PushApp)> {
        let apps = self.0["apps"].as_array().unwrap();
        let app = |a: &Value| (a["name"].as_str().unwrap().to_owned(), de(&a["app"]));
        let mut pinned: Vec<&Value> = apps
            .iter()
            .filter(|a| a["app"]["githubRepoId"].as_i64() == Some(id))
            .collect();
        pinned.sort_by_key(|a| a["name"].as_str().unwrap().to_owned());
        if let Some(a) = pinned.first() {
            return Some(app(a));
        }
        apps.iter()
            .find(|a| a["name"].as_str() == Some(&name.to_lowercase()))
            .map(app)
    }
    fn link_app_repo(&mut self, app: &str) -> Option<i64> {
        self.0["link"][app].as_i64()
    }
}

/// What edge would hand core for this request, or None where edge answers
/// itself (edge/src/webhook.rs replays those).
fn verified(r: &Value) -> Option<VerifiedDelivery> {
    if r.get("method").is_some() || r.get("signature").is_some() || r.get("raw").is_some() {
        return None;
    }
    let id = r["delivery"]
        .as_str()
        .unwrap_or("0b7e5c3a-1d2f-4e6a-9b8c-000000000001");
    let event = r["event"].as_str().unwrap_or("ping");
    if !daedalus_deploy::push::is_delivery_id(id) || !daedalus_deploy::push::is_event_word(event) {
        return None;
    }
    let body = &r["body"];
    let push = if event == "push" {
        Some(serde_json::from_value::<PushEvent>(body.clone()).ok()?)
    } else {
        None
    };
    Some(VerifiedDelivery {
        version: 1,
        id: id.into(),
        event: event.into(),
        action: body["action"]
            .as_str()
            .filter(|a| daedalus_deploy::push::is_event_word(a))
            .map(str::to_owned),
        repository_id: body["repository"]["id"].as_i64(),
        push,
    })
}

/// The recorded deliveries Rust answers differently, on purpose: what Node
/// recorded is checked to be what the difference says it is, then what Rust
/// answers instead.
fn explained_difference(x: &Value) -> bool {
    let case = x["case"].as_str().unwrap();
    if case != "delayed older push in a chain" {
        return false;
    }
    // main moved 1 → 2 → 3 and the second push was delivered first. Node
    // queues the late 2 over 3, deploying older code; Rust, by the branch
    // moves it recorded, ignores it (main agent's decision on stream E's
    // finding 1; Ledger::older_than, tests/ledger.rs).
    let node = &x["output"];
    assert_eq!(node["answers"][1]["body"]["status"], "queued");
    assert_eq!(node["answers"][1]["body"]["superseded"], 1);
    let fake = &x["input"]["fake"];
    let mut ledger = Ledger::in_memory().unwrap();
    let mut world = World(fake);
    let mut minted = 0;
    let mut mint = || {
        minted += 1;
        format!("00000000-0000-4000-8000-{minted:012}")
    };
    let requests = x["input"]["requests"].as_array().unwrap();
    let first = verified(&requests[0]).unwrap();
    let a = handle(
        &first,
        &mut world,
        &mut ledger,
        &mut mint,
        1_780_000_000_000,
    )
    .unwrap();
    assert_eq!(
        norm(&a.body),
        norm(&node["answers"][0]["body"]),
        "{case} #0"
    );
    let late = verified(&requests[1]).unwrap();
    let a = handle(&late, &mut world, &mut ledger, &mut mint, 1_780_000_000_001).unwrap();
    assert_eq!(
        a.body,
        json!({ "status": "ignored", "reason": "older-commit" }),
        "{case} #1"
    );
    assert_eq!(a.outcome, "ignored:older-commit");
    assert!(!a.wake);
    let queued = ledger.queued_builds().unwrap();
    assert_eq!(queued.len(), 1);
    assert_eq!(queued[0].sha, "3".repeat(40));
    true
}

#[test]
fn every_recorded_delivery_replays() {
    let mut ran = 0;
    let mut explained = 0;
    for x in exchanges().iter().filter(|x| x["op"] == "webhook") {
        if explained_difference(x) {
            explained += 1;
            continue;
        }
        let case = x["case"].as_str().unwrap();
        let fake = &x["input"]["fake"];
        let mut ledger = Ledger::in_memory().unwrap();
        for b in fake["builds"].as_array().unwrap() {
            ledger.import_row(&de(b)).unwrap();
        }
        let mut world = World(fake);
        let mut minted = 0;
        let mut mint = || {
            minted += 1;
            format!("00000000-0000-4000-8000-{minted:012}")
        };
        let (mut woke, mut refreshed) = (0, 0);
        let answers = x["output"]["answers"].as_array().unwrap();
        let outcomes = x["output"]["outcomes"].as_array().unwrap();
        let mut logged = 0;
        for (i, r) in x["input"]["requests"]
            .as_array()
            .unwrap()
            .iter()
            .enumerate()
        {
            let Some(d) = verified(r) else {
                assert!(
                    [400, 401, 405].contains(&answers[i]["status"].as_u64().unwrap()),
                    "{case}: edge would have passed request {i}"
                );
                // Node logs edge's 400s (bad-json, bad-headers, bad-payload) too.
                if answers[i]["status"] == 400 {
                    logged += 1;
                }
                continue;
            };
            ran += 1;
            let a = handle(&d, &mut world, &mut ledger, &mut mint, 1_780_000_000_000).unwrap();
            assert_eq!(
                a.status as u64,
                answers[i]["status"].as_u64().unwrap(),
                "{case} #{i}"
            );
            assert_eq!(norm(&a.body), norm(&answers[i]["body"]), "{case} #{i}");
            // Node logs "duplicate" for a repeat; Rust answers with the
            // outcome first recorded (what the card asks a repeat to return).
            if outcomes[logged] != "duplicate" {
                assert_eq!(a.outcome, outcomes[logged], "{case} #{i}");
            }
            logged += 1;
            woke += a.wake as u64;
            refreshed += a.installation_changed as u64;
        }
        assert_eq!(woke, x["output"]["woke"].as_u64().unwrap(), "{case}: wakes");
        assert_eq!(
            refreshed,
            x["output"]["refreshed"].as_u64().unwrap(),
            "{case}: refreshes"
        );
        for (id, d) in x["output"]["deliveries"].as_object().unwrap() {
            assert_eq!(
                ledger.delivery_outcome(id).unwrap().as_deref(),
                d["outcome"].as_str(),
                "{case}: delivery {id}"
            );
        }
        for b in x["output"]["builds"].as_array().unwrap() {
            let row = ledger
                .get_build(b["id"].as_str().unwrap())
                .unwrap()
                .unwrap();
            assert_eq!(row.sha, b["sha"].as_str().unwrap(), "{case}");
            assert_eq!(json!(row.state), b["state"], "{case}: {}", row.id);
            assert_eq!(
                row.phase,
                b["phase"].as_str().unwrap(),
                "{case}: {}",
                row.id
            );
        }
    }
    assert!(ran >= 20, "only {ran} deliveries replayed");
    assert_eq!(explained, 1, "the explained difference was not recorded");
}

/// The shape edge encodes (edge/src/webhook.rs reads the same file).
#[test]
fn the_shared_delivery_decodes_and_round_trips() {
    let fixture: Value = serde_json::from_str(include_str!("../fixtures/delivery.json")).unwrap();
    let d: VerifiedDelivery = de(&fixture["verified"]);
    assert_eq!(d.push.as_ref().unwrap().repository.id, 4242);
    assert_eq!(serde_json::to_value(&d).unwrap(), fixture["verified"]);
    // An extra key is refused, not ignored: the boundary carries nothing else.
    let mut extra = fixture["verified"].clone();
    extra["payload"] = json!({});
    assert!(serde_json::from_value::<VerifiedDelivery>(extra).is_err());
}
