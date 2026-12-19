//! The decoders against Node's own validators: `recorded.json` holds what
//! `record.sh` got from Node for each input (`ok` false: Node refused it),
//! and each case here must decode to the same value or be refused too.
use super::*;
use serde_json::{json, Value};

fn recorded() -> Value {
    serde_json::from_str(include_str!("recorded.json")).expect("recorded.json parses")
}

/// A decoded input in the shape `record.sh` writes Node's.
fn shape(op: &str, input: &Value, d: &Decoded) -> Value {
    match d {
        Decoded::Approve { id } | Decoded::Revoke { id } | Decoded::Forget { id } => {
            json!({ "id": id })
        }
        Decoded::Policy { id, set, unset } => {
            let mut unset = unset.clone();
            unset.sort();
            json!({ "id": id, "set": set, "unset": unset })
        }
        Decoded::WatchName { phone, name } => {
            json!({ "id": format!("{phone}.watch"), "phone": phone, "name": name })
        }
        Decoded::GrantSantree { id, fingerprint } => {
            json!({ "id": id, "fingerprint": fingerprint })
        }
        Decoded::Answer(reply) => json!({ "reply": reply }),
        Decoded::BoxProviders { offer, alias } => {
            json!({ "subgen": { "offer": offer, "alias": alias } })
        }
        Decoded::AoeName { kind, id, name } => json!({ "kind": kind, "id": id, "name": name }),
        Decoded::RestartSessionHost | Decoded::GatewaySync => {
            panic!("{op} {input} records nothing")
        }
    }
}

fn sorted_unset(mut v: Value) -> Value {
    if let Some(Value::Array(unset)) = v.get_mut("unset") {
        unset.sort_by(|a, b| a.as_str().cmp(&b.as_str()));
    }
    v
}

#[test]
fn every_recorded_input_decodes_as_node_does() {
    let rec = recorded();
    let cases = rec["cases"].as_array().expect("cases");
    assert!(cases.len() > 100, "the recording is whole");
    let mut failures = vec![];
    for case in cases {
        let op = case["op"].as_str().expect("op");
        let text = case["text"].as_str().expect("text");
        let Ok(input) = serde_json::from_str::<Value>(text) else {
            panic!("{text} is not JSON serde reads");
        };
        let got = decode(op, &input);
        match (case["ok"].as_bool().expect("ok"), got) {
            (false, Err(_)) => {}
            (false, Ok(d)) => failures.push(format!("{op} {text}: Node refuses, here {d:?}")),
            (true, Err(e)) => failures.push(format!("{op} {text}: Node takes it, here {e}")),
            (true, Ok(d)) => {
                let want = sorted_unset(case["value"].clone());
                let got = shape(op, &input, &d);
                if got != want {
                    failures.push(format!("{op} {text}: Node {want}, here {got}"));
                }
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn the_catalog_is_nodes() {
    let rec = recorded();
    let catalog = &rec["catalog"];
    for (kind, parts) in HARDWARE {
        assert_eq!(catalog[*kind], json!(parts), "{kind}");
    }
    assert_eq!(catalog["finish"], json!(FINISHES));
}

#[test]
fn the_unread_inputs_take_anything() {
    for input in [Value::Null, json!(5), json!({"x": 1}), json!([])] {
        assert_eq!(
            decode("nodes.restart_session_host", &input),
            Ok(Decoded::RestartSessionHost)
        );
        assert_eq!(
            decode("nodes.run_gateway_sync", &input),
            Ok(Decoded::GatewaySync)
        );
    }
    assert!(decode("nodes.no_such", &Value::Null).is_err());
    for op in OPERATIONS {
        assert!(
            !matches!(decode(op, &json!({})), Err(e) if e == "not an operation of this planner"),
            "{op}"
        );
    }
}

fn row() -> Row {
    Row {
        approved: true,
        light: false,
        fingerprint: "SHA256:abc".into(),
        public_key: "key".into(),
        santree: false,
        providers: None,
        watch: false,
        agent_version: Some("0.40.0".into()),
    }
}
const ID: &str = "0123456789abcdef";

#[test]
fn approving_enrolls_a_machine_with_no_row() {
    let id = || ID.to_owned();
    let new = plan(Decoded::Approve { id: id() }, &View::default()).unwrap();
    assert_eq!(
        new.steps,
        vec![
            Step::SetApproved { id: id() },
            Step::AfterDecision,
            Step::Enroll { id: id() },
            Step::AfterDecision
        ]
    );
    assert_eq!(new.reply, Reply::OkOf(2));
    let known = View {
        row: Some(row()),
        ..View::default()
    };
    let again = plan(Decoded::Approve { id: id() }, &known).unwrap();
    assert_eq!(
        again.steps,
        vec![Step::SetApproved { id: id() }, Step::AfterDecision]
    );
    let phone = View {
        row: Some(Row {
            light: true,
            ..row()
        }),
        ..View::default()
    };
    assert!(plan(Decoded::Approve { id: id() }, &phone).is_err());
}

#[test]
fn a_revoke_tells_the_machine_before_its_tunnel_goes() {
    let id = || ID.to_owned();
    let view = View {
        row: Some(row()),
        tunnel: true,
        ..View::default()
    };
    let p = plan(Decoded::Revoke { id: id() }, &view).unwrap();
    assert_eq!(
        p.steps,
        vec![
            Step::DropToken { id: id() },
            Step::SetRevoked { id: id() },
            Step::AfterDecision,
            Step::SyncNow,
            Step::ReleaseTunnel { id: id() }
        ]
    );
    assert_eq!(p.reply, Reply::Is(json!({"ok": true})));
    let gone = plan(Decoded::Revoke { id: id() }, &View::default()).unwrap();
    assert_eq!(gone.steps.len(), 3);
    assert_eq!(gone.reply, Reply::Is(json!({"ok": false})));
}

#[test]
fn forgetting_releases_the_tunnel_even_without_a_row() {
    let id = || ID.to_owned();
    let p = plan(
        Decoded::Forget { id: id() },
        &View {
            tunnel: true,
            ..View::default()
        },
    )
    .unwrap();
    assert_eq!(
        p.steps,
        vec![
            Step::DropToken { id: id() },
            Step::ReleaseTunnel { id: id() },
            Step::DeleteNode { id: id() },
            Step::AfterDecision
        ]
    );
    assert_eq!(p.reply, Reply::Is(json!({"ok": false})));
    let view = View {
        row: Some(row()),
        tunnel: true,
        ..View::default()
    };
    let p = plan(Decoded::Forget { id: id() }, &view).unwrap();
    assert_eq!(
        p.steps[1..3],
        [Step::SetRevoked { id: id() }, Step::SyncNow]
    );
}

#[test]
fn a_policy_keeps_the_lifecycle_and_refuses_a_taken_name() {
    let stored = json!({"lemonade": {"port": 8000, "offer": true, "wanted": "start",
        "pin": {"version": "v2026.40.0"}}});
    let view = View {
        row: Some(Row {
            providers: Some(stored),
            ..row()
        }),
        ..View::default()
    };
    let d = decode(
        "machine.policy",
        &json!({"id": ID, "set": {"providers": {"lemonade": {"port": 8001, "offer": false,
            "wanted": "stop"}}, "runners": true}}),
    )
    .unwrap();
    let p = plan(d.clone(), &view).unwrap();
    let Step::WritePolicy { set, .. } = &p.steps[0] else {
        panic!("{p:?}")
    };
    assert_eq!(
        set["providers"],
        json!({"lemonade": {"port": 8001, "offer": false, "wanted": "stop",
            "pin": {"version": "v2026.40.0"}}})
    );
    assert_eq!(p.steps[1..], [Step::RefreshRunnerPins, Step::AfterDecision]);
    let named = decode(
        "machine.policy",
        &json!({"id": ID, "set": {"name": "tower"}}),
    )
    .unwrap();
    let taken = View {
        name_taken_by: Some("gaming-pc".into()),
        ..view
    };
    assert_eq!(
        plan(named, &taken),
        Err("\"tower\" is already gaming-pc's name on the network".into())
    );
}

#[test]
fn a_watch_is_named_only_while_its_phone_reports_it() {
    let d = || Decoded::WatchName {
        phone: ID.into(),
        name: String::new(),
    };
    let none = plan(
        d(),
        &View {
            row: Some(Row {
                light: true,
                ..row()
            }),
            ..View::default()
        },
    );
    assert_eq!(
        none.unwrap().reply,
        Reply::Is(json!({"ok": false, "reason": "No such watch: its iPhone reports none."}))
    );
    let phone = View {
        row: Some(Row {
            light: true,
            watch: true,
            ..row()
        }),
        ..View::default()
    };
    let p = plan(d(), &phone).unwrap();
    assert_eq!(
        p.steps,
        vec![Step::WritePolicy {
            id: ID.into(),
            set: Map::new(),
            unset: vec!["watchName".into()]
        }]
    );
    assert_eq!(p.reply, Reply::Is(json!({"ok": true, "value": true})));
}

#[test]
fn santree_is_granted_to_the_key_the_page_saw() {
    let d = |f: &str| Decoded::GrantSantree {
        id: ID.into(),
        fingerprint: f.into(),
    };
    let reason = |p: Plan| match p.reply {
        Reply::Is(v) => v["reason"].clone(),
        other => panic!("{other:?}"),
    };
    let with = |r: Row, host: bool| View {
        row: Some(r),
        session_host: host,
        ..View::default()
    };
    assert_eq!(
        reason(plan(d("SHA256:abc"), &View::default()).unwrap()),
        "This machine is not approved."
    );
    assert_eq!(
        reason(plan(d("SHA256:other"), &with(row(), true)).unwrap()),
        "This machine has another key now; reload the page."
    );
    assert_eq!(
        reason(plan(d("SHA256:abc"), &with(row(), false)).unwrap()),
        "This box runs no session host, so santree has nowhere to go."
    );
    let on = plan(
        d("SHA256:abc"),
        &with(
            Row {
                santree: true,
                ..row()
            },
            false,
        ),
    )
    .unwrap();
    assert_eq!(on.reply, Reply::Is(json!({"ok": true, "already": true})));
    let p = plan(d("SHA256:abc"), &with(row(), true)).unwrap();
    assert_eq!(
        p.steps,
        vec![
            Step::SantreeOn {
                id: ID.into(),
                public_key: "key".into()
            },
            Step::SyncNow
        ]
    );
    assert_eq!(p.reply, Reply::Is(json!({"ok": true, "already": false})));
}

#[test]
fn the_box_provider_row_is_written_whole() {
    let d = decode(
        "nodes.save_box_providers",
        &json!({"subgen": {"offer": true, "alias": ""}}),
    );
    let p = plan(d.unwrap(), &View::default()).unwrap();
    assert_eq!(
        p.steps,
        vec![
            Step::WriteSetting {
                key: BOX_PROVIDERS_KEY,
                value: json!({"subgen": {"offer": true, "models": {}}})
            },
            Step::RequestGatewaySync
        ]
    );
}

/// A step in the shape check-write-turns.sh's recorder writes Node's.
fn step_json(s: &Step) -> Value {
    let unsorted = |unset: &[String]| {
        let mut u = unset.to_vec();
        u.sort();
        u
    };
    match s {
        Step::DropToken { id } => json!({"step": "DropToken", "id": id}),
        Step::SetApproved { id } => json!({"step": "SetApproved", "id": id}),
        Step::Enroll { id } => json!({"step": "Enroll", "id": id}),
        Step::SetRevoked { id } => json!({"step": "SetRevoked", "id": id}),
        Step::SyncNow => json!({"step": "SyncNow"}),
        Step::ReleaseTunnel { id } => json!({"step": "ReleaseTunnel", "id": id}),
        Step::DeleteNode { id } => json!({"step": "DeleteNode", "id": id}),
        Step::WritePolicy { id, set, unset } => {
            json!({"step": "WritePolicy", "id": id, "set": set, "unset": unsorted(unset)})
        }
        Step::SantreeOn { id, public_key } => {
            json!({"step": "SantreeOn", "id": id, "public_key": public_key})
        }
        Step::RefreshRunnerPins => json!({"step": "RefreshRunnerPins"}),
        Step::AfterDecision => json!({"step": "AfterDecision"}),
        Step::RestartSessionHost => json!({"step": "RestartSessionHost"}),
        Step::GatewaySync => json!({"step": "GatewaySync"}),
        Step::WriteSetting { key, value } => {
            json!({"step": "WriteSetting", "key": key, "value": value})
        }
        Step::RequestGatewaySync => json!({"step": "RequestGatewaySync"}),
        Step::TeachAoeName { kind, id, name } => {
            json!({"step": "TeachAoeName", "kind": kind, "id": id, "name": name})
        }
        Step::Forward { method, params } => {
            json!({"step": "Forward", "method": method, "params": params})
        }
    }
}

/// The request id the recorder's controller mints for every verb.
const TURN: &str = "feedfacefeedface";

/// What the recorder's controller answers a verb (write-turns.mts `ANSWERS`).
fn answer_of(method: &str) -> Value {
    match method {
        "controller.rotate" => json!({"fingerprint": "turn", "rotation": {"retires_at": "turn"}}),
        "nodes.provider_model" | "nodes.provider_install" | "nodes.provider_power" => {
            json!({"delivered": true, "request": TURN})
        }
        m => json!({"turn": m}),
    }
}

/// Whether Node's only step is a session verb the controller's API refuses
/// on its parameters (`check_selector`): Node's reply is then the throw.
fn controller_refuses(steps: &Value) -> bool {
    let [Value::Object(s)] = steps.as_array().map(Vec::as_slice).unwrap_or_default() else {
        return false;
    };
    let p = &s["params"];
    let (session, action) = match s["method"].as_str() {
        Some("nodes.claude_session") => (&p["session"], &p["action"]),
        Some("claude.session") => (&p["id"], &p["action"]),
        _ => return false,
    };
    let action: Result<crate::claude::SessionAction, _> = serde_json::from_value(action.clone());
    match (action, session.as_str()) {
        (Ok(a), Some(id)) => crate::claude::sessions::check_selector(a, id).is_err(),
        _ => false,
    }
}

/// A forwarded verb's turn (machines.rs, providers.rs) on the recorded
/// view: its steps and Node's reply, or None for an operation of this file.
fn forwarded(op: &str, input: &Value, view: &Value, releases: &Value) -> Option<(Value, Value)> {
    use crate::controller::{machines, providers};
    let refused = || Some((json!([]), json!({"refused": true})));
    let row = view["row"].as_object();
    if machines::OPERATIONS.contains(&op) {
        let Ok(d) = machines::Operation::decode(op, input) else {
            return refused();
        };
        let id = input["id"].as_str().unwrap_or_default();
        let target = row.map(|r| machines::Target {
            id,
            light: r["light"].as_bool().expect("light"),
        });
        let Ok(req) = d.plan(target.as_ref()) else {
            return refused();
        };
        let Step::Forward { method, .. } = machines::step(&req) else {
            unreachable!()
        };
        let reply = machines::answer(&req, answer_of(method));
        return Some((
            json!([step_json(&machines::step(&req))]),
            json!({"value": reply}),
        ));
    }
    if !providers::OPERATIONS.contains(&op) {
        return None;
    }
    let Ok(d) = providers::Operation::decode(op, input) else {
        return refused();
    };
    let machine = input["machine"].as_str().unwrap_or_default();
    let hello: Option<crate::link::wire::Hello> =
        serde_json::from_value(view["hello"].clone()).expect("a hello");
    let approved = row.is_some_and(|r| r["approved"] == true);
    let m = row.map(|r| providers::Machine {
        id: machine,
        approved,
        listed: approved && r["light"] == false,
        revision: 0,
        hello: hello.as_ref(),
    });
    let assets: Vec<Vec<providers::Asset<'_>>> = releases
        .as_array()
        .expect("releases")
        .iter()
        .map(|r| {
            r["assets"]
                .as_array()
                .expect("assets")
                .iter()
                .map(|a| providers::Asset {
                    name: a["name"].as_str().expect("name"),
                    url: a["browser_download_url"].as_str().expect("url"),
                    size: a["size"].as_u64().expect("size"),
                    digest: a["digest"].as_str(),
                })
                .collect()
        })
        .collect();
    let listed: Vec<providers::Listed<'_>> = releases
        .as_array()
        .expect("releases")
        .iter()
        .zip(&assets)
        .map(|(r, a)| providers::Listed {
            tag: r["tag_name"].as_str().expect("tag"),
            draft: r["draft"] == true,
            prerelease: r["prerelease"] == true,
            assets: a.clone(),
        })
        .collect();
    let release = (op == "provider.install")
        .then(|| providers::choose(Some(&listed), input["version"].as_str(), true));
    Some(match providers::plan(d, m.as_ref(), TURN.into(), release) {
        Err(reason) => (json!([]), json!({"value": providers::refused(&reason)})),
        Ok(providers::Plan::Change {
            machine, effect, ..
        }) => {
            let stored = row.map(|r| &r["providers"]).filter(|p| !p.is_null());
            (
                Value::Array(
                    effect
                        .steps(&machine, stored)
                        .iter()
                        .map(step_json)
                        .collect(),
                ),
                json!({"value": effect.reply()}),
            )
        }
        Ok(other) => panic!("{op} planned {other:?}"),
    })
}

/// The view a recorded turn was decided on.
fn view_of(v: &Value) -> View {
    View {
        row: v["row"].as_object().map(|r| Row {
            approved: r["approved"].as_bool().expect("approved"),
            light: r["light"].as_bool().expect("light"),
            fingerprint: r["fingerprint"].as_str().expect("fingerprint").to_owned(),
            public_key: r["public_key"].as_str().expect("public_key").to_owned(),
            santree: r["santree"].as_bool().expect("santree"),
            providers: Some(r["providers"].clone()).filter(|p| !p.is_null()),
            watch: r["watch"].as_bool().expect("watch"),
            agent_version: r["agent_version"].as_str().map(str::to_owned),
        }),
        tunnel: v["tunnel"].as_bool().expect("tunnel"),
        name_taken_by: v["name_taken_by"].as_str().map(str::to_owned),
        session_host: v["session_host"].as_bool().expect("session_host"),
    }
}

/// Whether a write changes a row on this view, as the recorder's tables
/// answer: a row is there to change, a new key has none yet, santree only on
/// the approved row with this key.
fn changes(step: &Step, view: &View) -> bool {
    match step {
        Step::Enroll { .. } => view.row.is_none(),
        Step::SantreeOn { public_key, .. } => view
            .row
            .as_ref()
            .is_some_and(|r| r.approved && &r.public_key == public_key),
        _ => view.row.is_some(),
    }
}

/// A plan's reply once its steps ran against the recorder's effects: the
/// root helper and the gateway sync answer what the recorder makes them.
fn reply_of(p: &Plan, view: &View) -> Value {
    match &p.reply {
        Reply::Is(v) => v.clone(),
        Reply::OkOf(i) => json!({"ok": changes(&p.steps[*i], view)}),
        Reply::AnswerOf(i) => match p.steps[*i] {
            Step::RestartSessionHost => json!({"ok": true, "restarted": "turn"}),
            Step::GatewaySync => json!({"summary": "turn"}),
            ref s => panic!("{s:?} answers nothing"),
        },
    }
}

/// One turn of each write on a snapshot of the box's machines, Node's real
/// handlers with effects recorded (docs/daedalus-1.0/phases/6-rust,
/// check-write-turns.sh, which names the file in `WRITE_TURNS`): the planner
/// must plan the same steps in the same order and answer the same reply.
#[test]
#[ignore = "needs check-write-turns.sh's recording of a live snapshot"]
fn write_turns_on_the_snapshot() {
    let path = std::env::var("WRITE_TURNS").expect("WRITE_TURNS names the recording");
    let rec: Value = serde_json::from_str(&std::fs::read_to_string(path).expect("readable"))
        .expect("the recording parses");
    let cases = rec["cases"].as_array().expect("cases");
    let mut diffs = vec![];
    let mut by_op = std::collections::BTreeMap::<&str, usize>::new();
    let mut at_controller = std::collections::BTreeMap::<&str, usize>::new();
    for c in cases {
        let op = c["op"].as_str().expect("op");
        let input: Value = serde_json::from_str(c["text"].as_str().expect("text")).expect("json");
        let (steps, reply) = match forwarded(op, &input, &c["view"], &rec["releases"]) {
            Some(turn) => turn,
            None => {
                let view = view_of(&c["view"]);
                match decode(op, &input).and_then(|d| plan(d, &view)) {
                    Err(_) => (json!([]), json!({"refused": true})),
                    Ok(p) => (
                        Value::Array(p.steps.iter().map(step_json).collect()),
                        json!({"value": reply_of(&p, &view)}),
                    ),
                }
            }
        };
        let node = &c["node"];
        if steps != node["steps"] && controller_refuses(&node["steps"]) && reply["refused"] == true
        {
            // Node hands the controller a session verb its API refuses
            // (api/mod.rs `check_selector`, a BadRequest that throws); the
            // planner refuses it before. Refused, with no effect, both ways.
            *at_controller.entry(op).or_default() += 1;
            *by_op.entry(op).or_default() += 1;
            continue;
        }
        if steps != node["steps"] || reply != node["reply"] {
            diffs.push(format!(
                "DIFF {op} {}\n  node {} {}\n  rust {steps} {reply}",
                c["text"], node["steps"], node["reply"]
            ));
        }
        *by_op.entry(op).or_default() += 1;
    }
    for d in &diffs {
        println!("{d}");
    }
    let counts: Vec<String> = by_op.iter().map(|(op, n)| format!("{op} {n}")).collect();
    let refused: Vec<String> = at_controller
        .iter()
        .map(|(op, n)| format!("{op} {n}"))
        .collect();
    println!(
        "{} {} turns ({}), {} refused at the controller's door ({}), {} differ",
        if diffs.is_empty() { "PASS" } else { "FAIL" },
        cases.len(),
        counts.join(", "),
        at_controller.values().sum::<usize>(),
        refused.join(", "),
        diffs.len()
    );
    assert!(diffs.is_empty());
}

/// The release the box applies (wave 6.3.8): a release's version, at least
/// the first release that reads it, and never older than the machine runs.
#[test]
fn an_agent_apply_is_a_release_version_and_never_a_downgrade() {
    let set = |pin: Value| {
        decode(
            "machine.policy",
            &json!({"id": ID, "set": {"agentPin": pin}}),
        )
    };
    let Ok(Decoded::Policy { set: s, unset, .. }) = set(json!(" 0.40.1 ")) else {
        panic!("a version decodes");
    };
    assert_eq!(s.get("agentPin"), Some(&json!("0.40.1")));
    assert!(unset.is_empty());
    // Emptied: back to none applied.
    let Ok(Decoded::Policy { set: s, unset, .. }) = set(json!("")) else {
        panic!("an empty apply clears");
    };
    assert!(s.is_empty());
    assert_eq!(unset, vec!["agentPin".to_owned()]);
    for bad in [
        json!("v0.40.1"),
        json!("0.40"),
        json!("0.40.01"),
        json!("0.40.1-rc.1"),
        json!("0.40.1+g1"),
        json!("latest"),
        json!(40),
        json!("0.38.9"),
    ] {
        assert!(set(bad.clone()).is_err(), "{bad}");
    }
    // Never older than the release the machine runs; equal holds it there.
    let view = |runs: Option<&str>| View {
        row: Some(Row {
            agent_version: runs.map(str::to_owned),
            ..row()
        }),
        ..View::default()
    };
    let d = |pin: &str| set(json!(pin)).unwrap();
    assert!(plan(d("0.39.4"), &view(Some("0.40.0"))).is_err());
    assert!(plan(d("0.40.0"), &view(Some("0.40.0"))).is_ok());
    assert!(plan(d("0.41.0"), &view(Some("0.40.0"))).is_ok());
    // A machine that never said its release: the agent refuses a downgrade.
    assert!(plan(d("0.39.4"), &view(None)).is_ok());
    assert_eq!(release_version("0.40.0"), Some([0, 40, 0]));
    assert_eq!(release_version("1.0"), None);
}
