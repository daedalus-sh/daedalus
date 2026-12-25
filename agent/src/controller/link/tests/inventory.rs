//! What a computer has, asked over the link: `machines.inventory`'s way.

use super::*;
use crate::api::wire::Capability;
use crate::core::allow::{Allow, Entry};
use crate::node::inventory::{Inventory, Owner, Part, Thing, Whose};

const MARK: &str = "garden-camera-4711";

/// As much as the link may be asked to carry (`inventory::bounded`).
fn much() -> Inventory {
    let thing = |i: usize| Thing {
        what: format!("{MARK} {i} {}", "x".repeat(600)),
        notes: vec![],
        reach: None,
        whose: Whose {
            by: Owner::Unknown,
            name: None,
        },
        wrong: None,
    };
    Inventory {
        parts: vec![Part {
            id: "ports".into(),
            name: "Open ports".into(),
            things: (0..900).map(thing).collect(),
            more: 3000,
            untold: vec![],
        }],
    }
}

/// Answers the first `inventory` it is asked, or says it never was.
fn answers(mut t: ltls::Tls, with: Inventory) -> std::thread::JoinHandle<(ltls::Tls, bool)> {
    std::thread::spawn(move || {
        let until = Instant::now() + Duration::from_secs(4);
        while Instant::now() < until {
            let Ok(ltls::Recv::Line(l)) = t.recv() else {
                continue;
            };
            let l: serde_json::Value = serde_json::from_slice(&l).unwrap();
            if l["m"] == name::INVENTORY {
                assert_eq!(l["p"], serde_json::json!({}));
                let answer = serde_json::json!({ "id": l["id"], "ok": with });
                t.send(&answer.to_string()).unwrap();
                return (t, true);
            }
        }
        (t, false)
    })
}

#[test]
fn a_look_is_handed_on_whole_and_kept_nowhere() {
    let ctl = controller(fast());
    let nid = id(61);
    approve(&ctl.registry, &nid, claude_policy());
    let (t, _) = raw(&ctl, &nid).unwrap();
    let machine = answers(t, much());
    let all = ctl.registry.inventory(&nid.node_id()).unwrap();
    assert_eq!(all, much());
    let (_t, asked) = machine.join().unwrap();
    assert!(asked);
    // Neither the machine's page, nor the list, nor a metric has a word of it.
    let detail = ctl.registry.get(&nid.node_id(), true).unwrap();
    for kept in [
        serde_json::to_string(&detail).unwrap(),
        serde_json::to_string(&ctl.registry.list()).unwrap(),
        ctl.registry.metrics(),
    ] {
        assert!(!kept.is_empty() && !kept.contains(MARK));
    }
}

#[test]
fn an_agent_from_before_it_is_never_asked() {
    let ctl = controller(fast());
    let nid = id(62);
    approve(&ctl.registry, &nid, claude_policy());
    let older = |h: &mut Hello| h.capabilities.retain(|c| *c != Capability::Inventory);
    let (t, _) = raw_hello(&ctl, &nid, older).unwrap();
    let machine = answers(t, much());
    let e = ctl.registry.inventory(&nid.node_id()).unwrap_err();
    assert_eq!(e.code, ErrorCode::Unsupported, "{}", e.msg);
    assert!(!machine.join().unwrap().1);
}

#[test]
fn a_computer_that_is_away_or_not_known_says_so() {
    let ctl = controller(fast());
    let nid = id(63);
    let code = || ctl.registry.inventory(&nid.node_id()).unwrap_err().code;
    assert_eq!(code(), ErrorCode::NotFound);
    approve(&ctl.registry, &nid, claude_policy());
    assert_eq!(code(), ErrorCode::Unavailable);
}

#[test]
fn a_computer_answers_only_while_its_owner_allows_it() {
    let ctl = controller(fast());
    let nid = id(64);
    approve(&ctl.registry, &nid, claude_policy());
    let shared = node_shared();
    // Everything but this: how it is doing does not bring it along.
    let but: Vec<String> = Entry::all()
        .filter(|e| *e != Entry::Inventory)
        .map(|e| e.name().into())
        .collect();
    shared.settings.set_allow(Allow::of(Some(&but)));
    let to = target(&ctl, pin_of(&ctl.id));
    let node = spawn_node(to.clone(), nid.clone(), Arc::clone(&shared), "look");
    let there = || summary(&ctl, &nid).is_some_and(|s| s.status.is_some());
    wait_for("the machine", 5, there);
    let e = ctl.registry.inventory(&nid.node_id()).unwrap_err();
    assert_eq!(e.code, ErrorCode::Refused, "{}", e.msg);

    shared.settings.set_allow(Allow::all());
    // Two people look at once: both are answered, and the link goes on.
    let answers: Vec<_> = std::thread::scope(|s| {
        let ask = || ctl.registry.inventory(&nid.node_id());
        let two = [s.spawn(ask), s.spawn(ask)];
        two.map(|t| t.join().unwrap()).into()
    });
    for all in answers {
        let ids: Vec<String> = all.unwrap().parts.into_iter().map(|p| p.id).collect();
        assert_eq!(ids, ["ports", "dns", "ssh", "sharing", "starts"]);
    }
    let command = ctl.registry.command(&nid.node_id(), Command::CheckUpdate);
    assert!(command.unwrap().delivered);
    // Its own document says nothing of what was found.
    let status = serde_json::to_string(&crate::core::status::document(&shared)).unwrap();
    assert!(!status.contains("\"parts\"") && !status.contains("Open ports\""));
    node.stop();
}

/// A home from before it: the name in the hello and in the list is one it does
/// not know, and it reads the rest.
#[test]
fn an_older_home_reads_the_hello_and_the_list_past_the_new_name() {
    let hello = hello_of(&Config::default(), &id(65), &facts());
    let text = serde_json::to_string(&hello).unwrap();
    assert!(text.contains("\"inventory\""));
    let before: Hello =
        serde_json::from_str(&text.replace("\"inventory\"", "\"not_known_yet\"")).unwrap();
    assert!(before.capabilities.contains(&Capability::Unknown));
    let view = r#"{"entries":["state","not_known_yet"],"complete":true}"#;
    let view: crate::core::allow::View = serde_json::from_str(view).unwrap();
    assert_eq!(view.entries, Some(vec![Entry::State]));
}
