//! Replays fixtures/verbs.json: what Node asked of the root helper for the
//! deploy platform's verbs, and what it refused first, against
//! daedalus_deploy::verbs. The variable reveal differs by design (spec 4's
//! operation map); its differences are listed here, case by case.

use daedalus_deploy::apps::App;
use daedalus_deploy::verbs::{self, RootAnswer, RootCall};
use serde_json::{json, Value};

fn exchanges() -> Vec<Value> {
    include_str!("../fixtures/verbs.json")
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

fn s(v: &Value) -> &str {
    v.as_str().unwrap()
}

struct Run {
    world: Value,
    calls: Vec<Value>,
    log: Vec<String>,
}

impl Run {
    fn apps(&self) -> Vec<App> {
        serde_json::from_value(self.world["apps"].clone()).unwrap()
    }
    fn app(&self, name: &str) -> Option<App> {
        self.apps().into_iter().find(|a| a.name == name)
    }
    /// The controller's door: record the call, answer as the world says.
    fn root(&mut self, call: &RootCall) -> RootAnswer {
        self.calls.push(
            json!({ "call": ["root.run", call.params().value(), { "waitMs": call.wait_ms }] }),
        );
        let a = &self.world["answer"];
        verbs::root_answer(match a["throw"].as_str() {
            Some(e) => Err(e.to_owned()),
            None => Ok(a),
        })
    }
    fn seal(&mut self, app: &str, value: &str) -> Result<String, String> {
        self.calls.push(json!({ "seal": [app, value] }));
        let seal = &self.world["seal"];
        if seal["ok"] == true {
            Ok(s(&seal["value"]).to_owned())
        } else {
            Err(s(&seal["reason"]).to_owned())
        }
    }
    fn applied(&self) -> Vec<String> {
        serde_json::from_value(self.world["applied"].clone()).unwrap()
    }
}

fn answer(a: RootAnswer) -> Value {
    serde_json::to_value(a).unwrap()
}

fn threw(e: String) -> Value {
    json!({ "threw": e })
}

fn replay(op: &str, args: &Value, r: &mut Run) -> Value {
    match op {
        "reveal" => {
            let (name, key) = (s(&args["name"]), s(&args["key"]));
            let snapshot: Vec<(String, String)> = r.world["snapshot"]["vars"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| (s(&v["key"]).to_owned(), s(&v["value"]).to_owned()))
                .collect();
            match verbs::reveal(true, r.app(name).as_ref(), name, key, Some(&snapshot)) {
                Ok(value) => json!({ "value": value }),
                Err(e) => threw(e),
            }
        }
        "secret_set" => {
            let (name, key, value, actor) = (
                s(&args["name"]),
                s(&args["key"]),
                s(&args["value"]),
                s(&args["actor"]),
            );
            if let Some(bad) = verbs::secret_request_error(name, key, &r.applied()) {
                return answer(RootAnswer::refused(bad));
            }
            let sealed = match r.seal(name, value) {
                Ok(c) => c,
                Err(reason) => return answer(RootAnswer::refused(reason)),
            };
            match verbs::secret_set(name, key, &sealed, actor) {
                Ok(call) => answer(r.root(&call)),
                Err(refused) => answer(refused),
            }
        }
        "secret_remove" => {
            let (name, key, actor) = (s(&args["name"]), s(&args["key"]), s(&args["actor"]));
            match verbs::secret_request_error(name, key, &r.applied()) {
                Some(bad) => answer(RootAnswer::refused(bad)),
                None => answer(r.root(&verbs::secret_remove(name, key, actor))),
            }
        }
        "task_run" => {
            let (name, task, actor) = (s(&args["name"]), s(&args["task"]), s(&args["actor"]));
            match verbs::task_run(r.app(name).as_ref(), name, task, actor) {
                Ok((call, line)) => {
                    r.log.push(line);
                    answer(r.root(&call))
                }
                Err(e) => threw(e),
            }
        }
        "clone" => {
            let repos: Vec<Option<String>> = r.world["sites"]
                .as_array()
                .unwrap()
                .iter()
                .map(|x| x["repo"].as_str().map(str::to_owned))
                .collect();
            let apps = r.apps();
            match verbs::workspace_clone("octo", &apps, &repos, s(&args["repo"]), s(&args["actor"]))
            {
                Ok(call) => answer(r.root(&call)),
                Err(refused) => answer(refused),
            }
        }
        "token" => {
            match verbs::token_refresh(r.world["now"].as_i64().unwrap(), args["last"].as_i64()) {
                Some(call) => {
                    let a = r.root(&call);
                    r.log.extend(verbs::token_refresh_log(&a));
                    json!(true)
                }
                None => json!(false),
            }
        }
        "actor" => json!(verbs::root_actor(s(&args["label"]))),
        other => panic!("no replay for {other}"),
    }
}

/// The reveal cases where Rust answers otherwise, and what it answers.
fn explained(case: &str) -> Option<Value> {
    Some(match case {
        // Node reveals a masked value; spec 4 never does.
        "a masked variable" => threw("DATABASE_URL is a secret and is never revealed".into()),
        // Node refuses a regular one; spec 4 reveals it to the owner.
        "a declared regular variable" => json!({ "value": "placeholder-mode" }),
        // Not declared by the registry: provenance unknown, denied.
        "an image variable" => {
            threw("PATH is not a variable iris declares, so where it comes from is unknown".into())
        }
        "not in the snapshot" => {
            threw("NOPE is not a variable iris declares, so where it comes from is unknown".into())
        }
        _ => return None,
    })
}

#[test]
fn every_recorded_verb_exchange_replays() {
    let all = exchanges();
    let mut failures = Vec::new();
    let mut differences = 0;
    for x in &all {
        let (op, case) = (s(&x["op"]), s(&x["case"]));
        let mut r = Run {
            world: x["input"]["world"].clone(),
            calls: Vec::new(),
            log: Vec::new(),
        };
        let value = replay(op, &x["input"]["args"], &mut r);
        let node = &x["output"];
        let want = match (op, explained(case)) {
            ("reveal", Some(rust)) => {
                differences += 1;
                assert_ne!(node["value"], rust, "{case}: no longer a difference");
                rust
            }
            _ => node["value"].clone(),
        };
        if value != want {
            failures.push(format!(
                "{op} / {case} (value):\n  want: {want}\n  rust: {value}"
            ));
        }
        if Value::Array(r.calls.clone()) != node["calls"] {
            failures.push(format!(
                "{op} / {case} (calls):\n  node: {}\n  rust: {:?}",
                node["calls"], r.calls
            ));
        }
        if json!(r.log) != node["log"] {
            failures.push(format!("{op} / {case} (log): rust {:?}", r.log));
        }
    }
    assert_eq!(differences, 4);
    assert!(all.len() >= 40, "only {} exchanges", all.len());
    assert!(
        failures.is_empty(),
        "{} of {} differ:\n{}",
        failures.len(),
        all.len(),
        failures.join("\n")
    );
}

/// Only the owner reads a variable, even a regular one.
#[test]
fn a_reveal_is_the_owners_alone() {
    let x = exchanges()
        .into_iter()
        .find(|x| x["op"] == "reveal")
        .unwrap();
    let apps: Vec<App> = serde_json::from_value(x["input"]["world"]["apps"].clone()).unwrap();
    let iris = apps.iter().find(|a| a.name == "iris");
    let snapshot = [("MODE".to_owned(), "placeholder-mode".to_owned())];
    assert_eq!(
        verbs::reveal(false, iris, "iris", "MODE", Some(&snapshot)),
        Err("only the owner can reveal a variable".into())
    );
    assert_eq!(
        verbs::reveal(true, iris, "iris", "MODE", None),
        Err("no variable MODE in iris".into())
    );
    for k in [
        "api_key",
        "X_PASS",
        "KEY",
        "SIGNING_KEY",
        "dsn",
        "MY_TOKEN_V2",
        "Pepper",
    ] {
        assert!(verbs::is_secret_name(k), "{k}");
    }
    for k in ["MODE", "KEYBOARD", "PASSAGE", "PORT"] {
        assert!(!verbs::is_secret_name(k), "{k}");
    }
}
