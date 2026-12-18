//! The same managed file exercises the Node exporter, Apply verifier, deploy
//! reader and Nix registry mapper. Keep this synthetic, including env values.
use daedalus_controller_core::render::registry;
use daedalus_deploy::apps::{parse_committed, register_file};
use daedalus_deploy::desired::{export, import, Transfer};
use daedalus_deploy::mirror::Checkpoint;
use serde_json::{json, Value};

const FIXTURE: &str = include_str!("../fixtures/desired.json");

#[test]
fn application_from_file_is_independent_of_history() {
    let mut rows = import(FIXTURE.as_bytes()).unwrap();
    assert_eq!(rows.len(), 1);
    let app = &mut rows[0];
    assert!(app.build_on_box);
    assert_eq!(app.build_publish, "candidate");
    assert_eq!(app.build_strategy, "railpack");
    assert_eq!(app.tasks[0].task_id, "rotate");
    assert_eq!(app.tasks[1].task_id, "clean");
    assert_eq!(app.env_vars[0].key, "COLOR");
    assert!(!app.deploy_enable);
    assert!(app.github_repo_id.is_none());
    app.id = "database-id".into();
    app.github_repo_id = Some(123);
    app.updated_at = "newer".into();
    let mut control = app.clone();
    control.name = "control".into();
    control.managed_in_nix = true;
    rows.push(control);
    assert_eq!(export(&rows).unwrap(), FIXTURE.as_bytes());
    let mut projected = serde_json::to_value(&rows[0]).unwrap();
    let doc: Value = serde_json::from_str(FIXTURE).unwrap();
    projected["build"] = doc["apps"]["demo"]["build"].clone();
    projected["notes"] = json!([["purpose", "demo"], ["2", "second"], ["10", "first"]]);
    assert_eq!(
        registry::render(&json!([projected])).unwrap(),
        FIXTURE.as_bytes()
    );
}

#[test]
fn register_keeps_settled_apps_and_round_trips_new_ones() {
    let committed = parse_committed(FIXTURE).unwrap();
    let mut rows = import(FIXTURE.as_bytes()).unwrap();
    let mut waiting = rows[0].clone();
    waiting.name = "another".into();
    waiting.awaiting_image = true;
    rows.push(waiting);
    let expected = export(&rows).unwrap();
    rows[0].build_publish = "live".into(); // a pending, unrelated edit
    let file = register_file(&rows, &committed).unwrap();
    assert_eq!(file.text.as_bytes(), expected);
    assert_eq!(file.added, ["another"]);
    assert!(
        !register_file(&rows, &parse_committed(&file.text).unwrap())
            .unwrap()
            .changed
    );
    rows.pop();
    let removed = register_file(&rows, &parse_committed(&file.text).unwrap()).unwrap();
    assert_eq!(removed.text, FIXTURE);
}

#[test]
fn refuses_edits_between_export_and_transfer() {
    let mut rows = import(FIXTURE.as_bytes()).unwrap();
    let file = FIXTURE.as_bytes();
    let at = Checkpoint {
        epoch: [1; 16],
        position: 9,
    };
    let transfer = Transfer::preview("head", at, file, &rows).unwrap();
    transfer.verify("head", at, file, &rows).unwrap();
    assert!(transfer.verify("new", at, file, &rows).is_err());
    assert!(transfer
        .verify("head", Checkpoint { position: 10, ..at }, file, &rows)
        .is_err());
    assert!(transfer
        .verify(
            "head",
            Checkpoint {
                epoch: [2; 16],
                ..at
            },
            file,
            &rows
        )
        .is_err());
    assert!(transfer
        .verify("head", at, FIXTURE.trim().as_bytes(), &rows)
        .is_err());
    rows[0].build_publish = "live".into();
    assert!(transfer.verify("head", at, file, &rows).is_err());
    assert!(Transfer::preview("new", at, file, &rows).is_err());
    let new_file = export(&rows).unwrap();
    assert!(transfer.verify("head", at, &new_file, &rows).is_err());
}

#[test]
fn malformed_or_unsafe_records_do_not_export() {
    let mut rows = import(FIXTURE.as_bytes()).unwrap();
    for damaged in [
        FIXTURE.replace(r#""managedBy":"daedalus","version":1,"#, ""),
        FIXTURE.replace("\"version\":1", "\"version\":2"),
        FIXTURE.replace("\"stage\":", "\"stage\": \"off\", \"stage\":"),
        FIXTURE.replace("\"stage\":", "\"unknown\": null, \"stage\":"),
        FIXTURE.replace("demo-env.sops", "other-env.sops"),
        FIXTURE.replace("\"candidate\"", "\"invalid\""),
        FIXTURE.replace("\"COLOR\"", "\"API_TOKEN\""),
        FIXTURE.replace("\"clean\"", "\"rotate\""),
        FIXTURE.replace("\"ALPHA\"", "\"COLOR\""),
    ] {
        assert!(import(damaged.as_bytes()).is_err());
        assert!(parse_committed(&damaged).is_none());
    }
    rows.push(rows[0].clone());
    assert!(export(&rows).is_err());
    rows.pop();
    rows[0].env_vars[0].key = "API_TOKEN".into();
    assert_eq!(export(&rows).unwrap_err(), "apps.env requires a vault slot");
}

#[test]
fn independent_approval_binds_app_key_value_and_transfer() {
    use daedalus_deploy::apps::parse_committed_with_policy;
    use daedalus_deploy::desired::{export_with_policy, import_with_policy, PublicClientSettings};
    use daedalus_deploy::verbs::is_secret_name;
    use sha2::{Digest, Sha256};
    let mut rows = import(FIXTURE.as_bytes()).unwrap();
    rows[0].env_vars[0].key = "CLIENT_TOKEN".into();
    let approved = format!("{:x}", Sha256::digest(b"blue"));
    let policy = PublicClientSettings::from_export(
        &json!({"publicClientSettings":{"demo":{"CLIENT_TOKEN":approved}}}),
    );
    let file = export_with_policy(&rows, &policy).unwrap();
    assert!(is_secret_name("CLIENT_TOKEN")); // classification cannot grant reveal
    assert!(export(&rows).is_err());
    assert!(import(&file).is_err());
    assert!(import_with_policy(&file, &policy).is_ok());
    let text = std::str::from_utf8(&file).unwrap();
    assert!(parse_committed(text).is_none());
    let committed = parse_committed_with_policy(text, policy.clone()).unwrap();
    assert!(!register_file(&rows, &committed).unwrap().changed);
    let at = Checkpoint {
        epoch: [1; 16],
        position: 9,
    };
    let transfer = Transfer::preview_with_policy("head", at, &file, &rows, &policy).unwrap();
    transfer
        .verify_with_policy("head", at, &file, &rows, &policy)
        .unwrap();
    assert!(transfer.verify("head", at, &file, &rows).is_err());
    for wrong in [
        json!({"publicClientSettings":{"other":{"CLIENT_TOKEN":approved}}}),
        json!({"publicClientSettings":{"demo":{"OTHER_TOKEN":approved}}}),
        json!({"publicClientSettings":{"demo":{"CLIENT_TOKEN":"*"}}}),
        json!({"demo":{"CLIENT_TOKEN":approved}}),
    ] {
        let wrong = PublicClientSettings::from_export(&wrong);
        assert!(export_with_policy(&rows, &wrong).is_err());
        assert!(import_with_policy(&file, &wrong).is_err());
    }
    let changed = PublicClientSettings::from_export(
        &json!({"publicClientSettings":{"demo":{"CLIENT_TOKEN":approved,"OTHER_TOKEN":approved}}}),
    );
    assert!(transfer
        .verify_with_policy("head", at, &file, &rows, &changed)
        .is_err());
    rows[0].env_vars[0].value.push(' ');
    assert!(export_with_policy(&rows, &policy).is_err());
    assert!(import_with_policy(text.replace("blue", "blue ").as_bytes(), &policy).is_err());
}
