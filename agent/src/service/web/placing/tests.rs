//! The decisions behind the page. The order itself is proven between
//! processes in controller/line/tests/orders.rs.
use super::*;
use crate::controller::placing::tests::catalog;
use crate::core::status::StatusDocument;
use crate::node::containers::{ContainerApp, ContainersReport};

fn report(apps: &[&str]) -> ContainersReport {
    let app = |id: &&str| ContainerApp {
        version: None,
        newer: None,
        id: id.to_string(),
        name: id.to_string(),
        waiting: None,
        without: vec![],
        runs: vec![],
        addresses: vec![],
    };
    ContainersReport {
        on: true,
        takes_orders: true,
        problem: None,
        doing: None,
        notes: vec![],
        apps: apps.iter().map(app).collect(),
        kept: vec![],
        left: Default::default(),
        can_undo: false,
        last: None,
    }
}

fn computer(n: u8, name: &str, containers: Option<ContainersReport>) -> Known {
    let status = StatusDocument {
        containers,
        ..Default::default()
    };
    Known {
        node: NodeSummary {
            id: format!("c{n}"),
            public_key: hex::encode([n; 32]),
            os: Some("macos".into()),
            status: Some(status),
            ..crate::api::wire::tests::summary()
        },
        name: name.into(),
        owner: Some(1),
        reached: true,
    }
}

fn studio() -> Known {
    computer(1, "studio", Some(report(&[])))
}

fn on(id: &str, name: &str, now: Now) -> Placed {
    Placed {
        app: "memos".into(),
        name: "Memos".into(),
        computer: id.into(),
        computer_name: name.into(),
        gone: false,
        reached: true,
        now,
        data: now != Now::Refused,
        deleting: false,
        sent: true,
        refused: None,
        said: None,
        entered: Default::default(),
        mark: "old".into(),
    }
}

fn ask(app: &str, values: &[(&str, &str)]) -> PutIn {
    let values = values.iter().map(|(k, v)| (k.to_string(), v.to_string()));
    PutIn {
        app: app.into(),
        computer: "c1".into(),
        values: values.collect(),
    }
}

fn why(did: Result<Put, String>) -> String {
    did.err().expect("it was let through")
}

#[test]
fn a_person_picks_a_computer_and_the_app_goes_there() {
    let all = [studio()];
    let Ok(put) = decide(ask("memos", &[]), &catalog(), &all, None, Some(1), false) else {
        panic!("refused")
    };
    assert_eq!(
        (put.app.as_str(), put.on.name.as_str()),
        ("memos", "studio")
    );
    assert_eq!((put.on.key, put.only), (Bytes32([1; 32]), None));
    assert_eq!(put.plan.machine, "studio");
    assert!(put.values.is_empty());
    let nowhere = PutIn {
        computer: "c9".into(),
        ..ask("memos", &[])
    };
    let nowhere = decide(nowhere, &catalog(), &all, None, Some(1), false);
    assert_eq!(why(nowhere), "That is not one of your computers.");
    let nobody = decide(ask("nobody", &[]), &catalog(), &all, None, Some(1), false);
    assert_eq!(why(nobody), "The catalog has no such app.");
    let native = decide(ask("immich", &[]), &catalog(), &all, None, Some(1), false);
    assert!(why(native).starts_with("It needs NixOS"));
}

#[test]
fn an_app_stays_where_it_is() {
    let stays = "It stays there: Daedalus cannot move it yet.";
    let here = catalog().here("memos", true, vec![]);
    let did = decide(ask("memos", &[]), &here, &[studio()], None, Some(1), false);
    assert_eq!(
        why(did),
        format!("Memos is on server, and so is its data. {stays}")
    );
    // Off at the server, with its data there.
    let kept = catalog().here("memos", false, vec![env!("CARGO_MANIFEST_DIR").into()]);
    let did = decide(ask("memos", &[]), &kept, &[studio()], None, Some(1), false);
    assert_eq!(why(did), format!("The data of Memos is on server. {stays}"));
    // To be added there by the next apply.
    let did = decide(
        ask("memos", &[]),
        &catalog(),
        &[studio()],
        None,
        Some(1),
        true,
    );
    assert!(why(did).starts_with("Memos is to be added on server"));
    // Another computer has it, and the home knows nothing of that.
    let all = [studio(), computer(2, "attic", Some(report(&["memos"])))];
    let did = decide(ask("memos", &[]), &catalog(), &all, None, Some(1), false);
    assert_eq!(why(did), format!("Memos runs on attic already. {stays}"));
    // Where it is, it may be put again.
    let all = [computer(1, "studio", Some(report(&["memos"])))];
    let had = Some(on("c1", "studio", Now::Runs));
    assert!(decide(ask("memos", &[]), &catalog(), &all, had, Some(1), false).is_ok());
}

#[test]
fn a_private_app_goes_to_its_owners_computers_alone() {
    let private = catalog().word("memos", "/version", json!(4));
    let private = private.word("memos", "/private", json!(true));
    let someones = "The app is private, and this computer is someone else’s.";
    let mut theirs = studio();
    theirs.owner = Some(2);
    let nobodys = Known {
        owner: None,
        ..studio()
    };
    for k in [&theirs, &nobodys] {
        let all = std::slice::from_ref(k);
        let did = decide(ask("memos", &[]), &private, all, None, Some(1), false);
        assert_eq!(why(did), someones);
    }
    // Who asks is not known: nobody's.
    let did = decide(ask("memos", &[]), &private, &[nobodys], None, None, false);
    assert_eq!(why(did), someones);
    let Ok(put) = decide(
        ask("memos", &[]),
        &private,
        &[studio()],
        None,
        Some(1),
        false,
    ) else {
        panic!("refused")
    };
    assert_eq!(put.only, Some(1));
    // One that is not private goes to any.
    assert!(decide(
        ask("memos", &[]),
        &catalog(),
        &[theirs],
        None,
        Some(1),
        false
    )
    .is_ok());
}

#[test]
fn a_computer_that_cannot_says_why() {
    let because = |k: &Known| why_not(k, None).unwrap_or_default();
    let allow = "studio is not allowed to run apps. Turn that on in Daedalus on studio.";
    assert_eq!(because(&computer(1, "studio", None)), allow);
    let off = ContainersReport {
        on: false,
        ..report(&[])
    };
    assert_eq!(because(&computer(1, "studio", Some(off))), allow);
    let old = ContainersReport {
        takes_orders: false,
        ..report(&[])
    };
    let old = computer(1, "studio", Some(old));
    assert_eq!(because(&old), "Update Daedalus on studio first.");
    let mut windows = studio();
    windows.node.os = Some("windows".into());
    assert_eq!(
        because(&windows),
        "Daedalus does not run apps on Windows yet."
    );
    // Away is no reason: it does it when it is back.
    let away = Known {
        reached: false,
        ..studio()
    };
    assert_eq!(why_not(&away, None), None);
}

#[test]
fn what_a_person_enters_is_needed_and_in_no_message() {
    let secrets = json!({
        "database": {"source": "generated", "variable": "POSTGRES_PASSWORD"},
        "key": {"source": "entered", "variable": "MEMOS_KEY"},
        "more": {"source": "entered", "required": false},
    });
    let asks = catalog().word("memos", "/secrets", secrets).word(
        "memos",
        "/runs/memos/secrets",
        json!(["key", "more"]),
    );
    let all = [studio()];
    let put = |values: &[(&str, &str)], had| {
        decide(ask("memos", values), &asks, &all, had, Some(1), false)
    };
    assert_eq!(
        why(put(&[], None)),
        "Memos needs MEMOS_KEY. Enter it first."
    );
    assert_eq!(
        why(put(&[("key", "  ")], None)),
        "Memos needs MEMOS_KEY. Enter it first."
    );
    let said = [
        put(&[("key", "hunter2\nOTHER=x")], None),
        put(&[("key", "k"), ("more", "hunter2")], None),
        put(&[("other", "hunter2")], None),
        put(&[("key", &"hunter2".repeat(VALUE))], None),
    ];
    for did in said {
        let why = why(did);
        assert!(!why.contains("hunter2"), "{why}");
    }
    let Ok(sent) = put(&[("key", " k=1 "), ("more", "A=1\r\nB=2\r\n")], None) else {
        panic!("refused")
    };
    assert_eq!(sent.values["key"], "MEMOS_KEY=k=1\n");
    assert_eq!(sent.values["more"], "A=1\nB=2\n");
    assert!(!serde_json::to_string(&sent.plan).unwrap().contains("k=1"));
    // The computer has it already: it is not asked for twice.
    let mut had = on("c1", "studio", Now::Runs);
    had.entered = ["key".to_string()].into();
    assert!(put(&[], Some(had)).is_ok());
    // Another computer had it: that one's is not this one's.
    let mut had = on("c2", "attic", Now::Refused);
    had.entered = ["key".to_string()].into();
    assert_eq!(
        why(put(&[], Some(had))),
        "Memos needs MEMOS_KEY. Enter it first."
    );
}

#[test]
fn the_page_says_when_the_catalog_has_another_version() {
    let all = [studio()];
    let had = |mark: String| {
        let had = Placed {
            mark,
            ..on("c1", "studio", Now::Runs)
        };
        places("memos", &catalog(), &all, Some(had), Some(1)).unwrap()
    };
    let same = catalog().plan("memos", "studio", &[]).unwrap();
    assert!(!had(mark(&same, "memos")).newer);
    let old = had("old".into());
    assert!(old.newer);
    assert_eq!(
        (old.there, old.elsewhere, old.cannot.len()),
        (None, None, 0)
    );
    assert!(places("nobody", &catalog(), &all, None, Some(1)).is_none());
}
