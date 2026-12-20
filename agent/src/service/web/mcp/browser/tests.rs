//! The browser's words for each update operation: the outcome Node's
//! `defineFlow` returns, the refusals that start nothing, and the inputs the
//! validators would have refused.
use super::super::super::machine_writes::{Grant, GRANT};
use super::super::super::machines::{Fake, FAKE};
use super::super::super::COMPARING;
use super::*;
use crate::ipc::rpc::{ApiError, ErrorCode};
use serde_json::{json, value::to_raw_value};
use std::sync::{Arc, Mutex as Shared};

fn text(r: Reply) -> String {
    r.expect("an answer").get().to_owned()
}

#[test]
fn a_flow_answers_as_define_flow_does() {
    let value = obj(vec![("id", s("r1")), ("target", s("t3code"))]);
    assert_eq!(
        text(reply(&outcome(Flow::Value(value)).unwrap())),
        r#"{"ok":true,"id":"r1","target":"t3code"}"#
    );
    assert_eq!(
        text(reply(
            &outcome(Flow::Refused("busy".into(), "an update is running".into())).unwrap()
        )),
        r#"{"ok":false,"code":"busy","reason":"an update is running"}"#
    );
    assert!(outcome(Flow::Threw("moving".into())).is_err());
    assert!(outcome(Flow::Value(J::Arr(vec![]))).is_err());
    assert!(queue(Flow::Value(obj(vec![]))).is_err());
    assert_eq!(
        text(reply(&queue(Flow::Value(J::Arr(vec![]))).unwrap())),
        "[]"
    );
}

#[tokio::test]
async fn a_write_needs_a_grant_and_never_runs_in_a_comparison() {
    assert!(writer("engine.update").is_err());
    let grant = Grant::own(Some("santiago".into()), "nonce");
    let actor = GRANT.scope(grant, async { writer("engine.update") }).await;
    assert_eq!(actor.unwrap(), "santiago");
    let grant = Grant::own(Some("santiago".into()), "nonce");
    let refused = COMPARING
        .scope(
            std::cell::Cell::new(false),
            GRANT.scope(grant, async { writer("engine.update") }),
        )
        .await;
    assert!(refused.is_err());
}

#[test]
fn the_inputs_are_held_to_the_validators() {
    let form = json!({"container":"pg","toTag":null,"tag":"17.2","lockstep":[],"ceremony":null,"typed":""});
    assert!(Item::of_form(&form).is_some());
    for bad in [
        json!({"container":"","toTag":null,"tag":"17.2","lockstep":[],"ceremony":null,"typed":""}),
        json!({"container":"pg","tag":"17.2","lockstep":[],"ceremony":null,"typed":""}),
        json!({"container":"pg","toTag":1,"tag":"17.2","lockstep":[],"ceremony":null,"typed":""}),
        json!({"container":"pg","toTag":null,"tag":"17.2","lockstep":[1],"ceremony":null,"typed":""}),
    ] {
        assert!(Item::of_form(&bad).is_none(), "{bad}");
    }
    let input =
        image_input(&json!({"targets":[{"container":"pg","toTag":"17.3"},{"container":"zot"}]}))
            .unwrap();
    assert_eq!(
        input.targets,
        [("pg".into(), Some("17.3".into())), ("zot".into(), None)]
    );
    assert!(input.confirm.is_empty() && input.reviewed.is_empty());
    let input = image_input(&json!({"targets":[],"confirm":["pg"],"reviewed":[form]})).unwrap();
    assert_eq!((input.confirm.len(), input.reviewed.len()), (1, 1));
    for bad in [
        json!({}),
        json!({"targets":[{"container":""}]}),
        json!({"targets":[{"container":"pg","toTag":3}]}),
        json!({"targets":[],"confirm":"pg"}),
        json!({"targets":[],"reviewed":[{"container":"pg"}]}),
    ] {
        assert!(image_input(&bad).is_none(), "{bad}");
    }
}

#[tokio::test]
async fn invalid_input_is_refused_before_the_grant_is_read() {
    let ctx = Context::configured();
    for (entry, input) in [
        (
            queue_add_entry as fn(&Context, Value) -> Entry<'_>,
            json!({"container":"pg"}),
        ),
        (queue_remove_entry, json!({"container":""})),
        (queue_clear_entry, json!({"completed":"all"})),
        (image_update_entry, json!({"targets":"pg"})),
        (
            version_update_entry,
            json!({"target":"t3code","values":{"version":1}}),
        ),
        (version_update_entry, json!({"values":{}})),
    ] {
        assert!(
            matches!(entry(&ctx, input.clone()).await, Err(OpError::Invalid)),
            "{input}"
        );
    }
}

fn error(code: ErrorCode, msg: &str) -> Result<Box<RawValue>, ApiError> {
    Err(ApiError::new(code, msg))
}
fn ok(v: serde_json::Value) -> Result<Box<RawValue>, ApiError> {
    Ok(to_raw_value(&v).unwrap())
}

#[test]
fn a_restart_reads_the_helper_as_power_ts_does() {
    let said = |a| reports::stringify(Some(&reboot_answer(a)));
    assert_eq!(
        said(ok(
            json!({"run":"r","verb":"reboot","outcome":"done","detail":"going down"})
        )),
        r#"{"state":"rebooting","detail":"going down"}"#
    );
    assert_eq!(
        said(ok(
            json!({"run":"r","verb":"reboot","outcome":"refused","detail":""})
        )),
        r#"{"state":"refused","reason":"the restart refused"}"#
    );
    assert_eq!(
        said(ok(
            json!({"outcome":"failed","detail":"a rebuild is running"})
        )),
        r#"{"state":"refused","reason":"a rebuild is running"}"#
    );
    assert_eq!(
        said(ok(json!({"outcome":null}))),
        r#"{"state":"refused","reason":"the restart null"}"#
    );
    assert_eq!(
        said(error(
            ErrorCode::Unavailable,
            "the root helper's answer broke off: eof"
        )),
        r#"{"state":"unconfirmed"}"#
    );
    assert_eq!(
        said(error(ErrorCode::Unavailable, "no root helper")),
        r#"{"state":"refused","reason":"no root helper"}"#
    );
}

#[test]
fn a_t3_pin_must_be_the_offer_still_fresh() {
    // 40 s after the reading below.
    const NOW: f64 = 1_765_000_000_000.0;
    let rev = "a".repeat(40);
    let hash = "b".repeat(52);
    let cargo = format!("0{}", "c".repeat(51));
    let values = json!({
        "version": "0.0.21", "rev": rev, "srchash": hash, "pnpmhash": hash,
        "cargohash": cargo, "chromeversion": "131.0.6778.85", "chromehash": hash,
    });
    let doc = |at: &str, update: serde_json::Value| {
        json!({"schemaVersion":1,"generatedAt":at,"reachable":true,"update":update}).to_string()
    };
    let offer = |current: bool, blocked: serde_json::Value| json!({"version":"0.0.21","current":current,"blocked":blocked,"values":values});
    let supplied: Vec<(String, String)> = values
        .as_object()
        .unwrap()
        .iter()
        .map(|(k, v)| (k.clone(), v.as_str().unwrap().to_owned()))
        .collect();
    let fresh = doc("2025-12-06T05:46:00Z", offer(false, json!(null)));
    let pin = reports::t3::confirmed_pin(Some(fresh.as_bytes()), NOW, &supplied).expect(&fresh);
    assert_eq!(pin.len(), 7);
    assert_eq!(pin[0], ("version".into(), "0.0.21".into()));
    for stale in [
        doc("2025-12-06T05:30:00Z", offer(false, json!(null))),
        doc("2025-12-06T05:46:00Z", offer(true, json!(null))),
        doc("2025-12-06T05:46:00Z", offer(false, json!("needs Node 26"))),
        doc("2025-12-06T05:46:00Z", json!(null)),
    ] {
        assert!(
            reports::t3::confirmed_pin(Some(stale.as_bytes()), NOW, &supplied).is_none(),
            "{stale}"
        );
    }
    let mut other = supplied.clone();
    other[0].1 = "c".repeat(40);
    assert!(reports::t3::confirmed_pin(Some(fresh.as_bytes()), NOW, &other).is_none());
    assert!(reports::t3::confirmed_pin(Some(fresh.as_bytes()), NOW, &supplied[1..]).is_none());
    assert!(reports::t3::confirmed_pin(None, NOW, &supplied).is_none());
}

#[tokio::test]
async fn a_queue_edit_writes_the_store_and_answers_the_queue() {
    let dir = std::env::temp_dir().join(crate::util::mint_id());
    std::fs::create_dir_all(dir.join("export")).unwrap();
    std::fs::write(
        dir.join("export/updates.json"),
        json!({"daedalusExport":1,"schemaVersion":1,"data":{"queue":"store"}}).to_string(),
    )
    .unwrap();
    let mut ctx = Context::configured();
    ctx.export = Some(dir.join("export"));
    let writes = Arc::new(Shared::new(Vec::new()));
    let seen = writes.clone();
    let fake = Fake {
        store: dir.join("absent.sqlite"),
        vendor: Box::new(|_| None),
        answer: Box::new(move |q| {
            let v = match q {
                ApiRequest::UpdatesQueueRead => json!({"owner":"rust","paused":false,
                    "generation":2,"revision":4,"queue":"[]","sha256":null}),
                ApiRequest::UpdatesQueueWrite(w) => {
                    seen.lock().unwrap().push(w.queue.clone());
                    json!({"outcome":"written","revision":5})
                }
                other => panic!("unexpected {other:?}"),
            };
            Ok(to_raw_value(&v).unwrap())
        }),
    };
    let form = json!({"container":"pg","toTag":"17.3","tag":"17.2","lockstep":[],"ceremony":"bounces every app","typed":"pg"});
    let grant = Grant::own(Some("santiago".into()), "nonce");
    let out = FAKE
        .scope(fake, GRANT.scope(grant, queue_add_entry(&ctx, form)))
        .await;
    let item = r#"[{"container":"pg","toTag":"17.3","tag":"17.2","lockstep":[],"ceremony":"bounces every app","typed":"pg"}]"#;
    assert_eq!(text(out), item);
    assert_eq!(*writes.lock().unwrap(), [item]);
    let _ = std::fs::remove_dir_all(&dir);
}
