//! The decoders against Node's own validators: `recorded.json` holds what
//! was recorded from Node for each input (`ok` false: Node refused it),
//! and each case here must decode to the same value or be refused too.
use super::*;
use serde_json::{json, Value};

fn recorded() -> Value {
    serde_json::from_str(include_str!("recorded.json")).expect("recorded.json parses")
}

/// A decoded input in the shape Node's were recorded in.
fn shape(op: &str, input: &Value, d: &Decoded) -> Value {
    match d {
        Decoded::Revoke { id } | Decoded::Forget { id } => {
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
        Decoded::Integration { input, .. } => input.clone(),
        Decoded::ForgetIntegration { id } => json!({ "id": id }),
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
fn a_computer_takes_an_added_part() {
    let hardware = json!({"case": "own-0a1b", "psu": "a-supply"});
    let input = json!({"id": ID, "set": {"hardware": hardware}});
    let Ok(Decoded::Policy { set, .. }) = decode("machine.policy", &input) else {
        panic!("refused");
    };
    assert_eq!(set["hardware"], hardware);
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
fn a_revoke_through_a_tunnel_tells_the_machine_at_once() {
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
            Step::SetRevoked { id: id() },
            Step::AfterDecision,
            Step::SyncNow,
        ]
    );
    assert_eq!(p.reply, Reply::Is(json!({"ok": true})));
    let gone = plan(Decoded::Revoke { id: id() }, &View::default()).unwrap();
    assert_eq!(gone.steps.len(), 2);
    assert_eq!(gone.reply, Reply::Is(json!({"ok": false})));
}

#[test]
fn forgetting_revokes_and_tells_a_machine_that_is_there_first() {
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
        vec![Step::DeleteNode { id: id() }, Step::AfterDecision]
    );
    assert_eq!(p.reply, Reply::Is(json!({"ok": false})));
    let view = View {
        row: Some(row()),
        tunnel: true,
        ..View::default()
    };
    let p = plan(Decoded::Forget { id: id() }, &view).unwrap();
    assert_eq!(p.steps[..2], [Step::SetRevoked { id: id() }, Step::SyncNow]);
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
        "This computer is not approved."
    );
    assert_eq!(
        reason(plan(d("SHA256:other"), &with(row(), true)).unwrap()),
        "This computer has another key now; reload the page."
    );
    assert_eq!(
        reason(plan(d("SHA256:abc"), &with(row(), false)).unwrap()),
        "This home runs no session host, so santree has nowhere to go."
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
