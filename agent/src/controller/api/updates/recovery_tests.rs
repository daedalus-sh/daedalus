//! Real durable runs and synthetic root status files. The replacement
//! controller never receives an API call or a root helper in these tests.
use super::*;
use serde_json::json;
use std::path::PathBuf;

struct Fixture(PathBuf);
impl Fixture {
    fn new(epoch: &str) -> Self {
        let dir = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("update-recovery-{}", crate::util::mint_id()));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("core.sqlite");
        let mut store = Store::open(&path).unwrap();
        let legacy = Fence {
            family: updates::FAMILY,
            epoch,
            executor: Executor::Legacy,
            generation: 1,
        };
        store.enroll_family(legacy).unwrap();
        store.pause(legacy).unwrap();
        let checkpoint = store.import_updates(legacy, &[], "op").unwrap();
        let owner = store
            .transfer(legacy, Executor::Rust, &checkpoint, &checkpoint)
            .unwrap();
        store.resume(owner, &checkpoint).unwrap();
        TEST_STORE.with(|s| *s.borrow_mut() = Some(path.into()));
        Self(dir)
    }
    fn start(&self, verb: &str, unit: &str, began: &str, driven: bool) {
        let id = admit(verb, unit, None, false).unwrap().unwrap().id;
        let mut store = open().unwrap();
        let owner = store.updates_owner().unwrap().unwrap();
        if driven {
            store
                .begin_driven_update(owner.fence(), id, began, unit, &json!({}), true)
                .unwrap();
        } else {
            store
                .begin_update(owner.fence(), id, began, unit, true)
                .unwrap();
        }
    }
    fn publish(&self, verb: &str, status: Value) {
        std::fs::write(
            self.0.join(format!("{verb}-status.json")),
            status.to_string(),
        )
        .unwrap();
    }
    fn states(&self) -> Vec<State> {
        open()
            .unwrap()
            .update_runs(session(), 0, 64)
            .unwrap()
            .iter()
            .map(|r| r.state)
            .collect()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        TEST_STORE.with(|s| *s.borrow_mut() = None);
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn replacement_observes_delayed_terminal_status_without_resubmitting() {
    let f = Fixture::new(EPOCH);
    let verb = "engine-update";
    f.start(verb, "current", "previous-controller", false);
    f.publish(
        "image-update",
        json!({"id":"current","state":"done","phase":"complete"}),
    );
    let observations = [
        json!({"id":"old","state":"done","phase":"complete"}),
        json!({"id":"current","state":"running","phase":"switching"}),
        json!({"id":"current","state":"failed","error":"the host agent died during switch"}),
        json!({"id":"current","state":"failed","uncertain":true,"error":"recovery incomplete"}),
        json!({"id":"current","state":"failed","error":"Update interrupted or recovery incomplete. Inspect the run journal."}),
        json!({"id":"current","state":"failed","error":""}),
        json!({"id":"current","state":"done","phase":"switching"}),
        json!({"id":"current","state":"done","phase":"complete"}),
    ];
    let mut waits = 0;
    recover(&f.0, |delay| {
        assert_eq!(delay, Duration::from_secs((1 << waits).min(15)));
        assert_eq!(f.states(), [State::Uncertain]);
        f.publish(verb, observations[waits].clone());
        waits += 1;
        false
    });
    assert_eq!(waits, observations.len());
    assert_eq!(f.states(), [State::Applied]);
    recover(&f.0, |_| panic!("already drained"));
    assert_eq!(f.states(), [State::Applied]);
}

#[test]
fn live_relays_and_driven_journals_are_never_claimed_by_recovery() {
    let f = Fixture::new(EPOCH);
    f.start("engine-update", "relay", session(), false);
    f.start("version-update", "journal", "old-controller", true);
    for (verb, id) in [("engine-update", "relay"), ("version-update", "journal")] {
        f.publish(verb, json!({"id":id,"state":"done","phase":"complete"}));
    }
    recover(&f.0, |_| {
        panic!("neither run belongs to the recovery worker")
    });
    reconcile(&f.0);
    assert_eq!(f.states(), [State::Running, State::Uncertain]);
}

#[test]
fn replacement_does_not_adopt_a_different_epoch() {
    let f = Fixture::new("unrelated");
    f.start("engine-update", "old", "previous-controller", false);
    f.publish(
        "engine-update",
        json!({"id":"old","state":"done","phase":"complete"}),
    );
    recover(&f.0, |_| panic!("wrong owner"));
    assert_eq!(f.states(), [State::Uncertain]);
}

#[test]
fn shutdown_preserves_uncertain_run_and_the_next_start_can_settle_failure() {
    let f = Fixture::new(EPOCH);
    f.start("engine-update", "attempt", "previous-controller", false);
    recover(&f.0, |_| true);
    assert_eq!(f.states(), [State::Uncertain]);
    f.publish(
        "engine-update",
        json!({"id":"attempt","state":"failed","phase":"building","error":"build failed"}),
    );
    recover(&f.0, |_| panic!("failure already reported"));
    assert_eq!(f.states(), [State::Cancelled]);
}

#[test]
fn a_paused_owner_drains_all_four_verbs_and_keeps_a_reboot_batch() {
    let f = Fixture::new(EPOCH);
    let mut store = open().unwrap();
    let owner = store.updates_owner().unwrap().unwrap();
    let queue=updates::parse_queue(br#"[{"container":"grafana","toTag":"12.1","tag":"12.0","lockstep":[],"ceremony":null,"typed":""}]"#).unwrap();
    let rev = store.update_queue().unwrap().0;
    assert!(matches!(
        store
            .write_update_queue(owner.fence(), rev, &queue, "op")
            .unwrap(),
        QueueWrite::Written { .. }
    ));
    let id = admit("image-update", "batch", None, true)
        .unwrap()
        .unwrap()
        .id;
    store
        .begin_update(owner.fence(), id, "previous-controller", "image", true)
        .unwrap();
    for (verb, unit) in [
        ("version-update", "version"),
        ("claude-code-update", "claude"),
        ("engine-update", "engine"),
    ] {
        f.start(verb, unit, "previous-controller", false);
    }
    store.pause(owner.fence()).unwrap();
    assert!(store.updates_checkpoint(owner.fence()).is_err());
    for (verb, id, phase) in [
        ("image-update", "image", "reboot-required"),
        ("version-update", "version", "reboot-required"),
        ("claude-code-update", "claude", "no-change"),
        ("engine-update", "engine", "complete"),
    ] {
        f.publish(
            verb,
            json!({"id":id,"state":"done","phase":phase,"error":""}),
        );
    }
    recover(&f.0, |_| panic!("all four terminal receipts exist"));
    assert_eq!(f.states(), [State::Applied; 4]);
    assert_eq!(store.update_queue().unwrap().1, queue);
    assert!(store.updates_checkpoint(owner.fence()).is_ok());
}

#[test]
fn late_old_status_cannot_settle_a_replacement_generation() {
    let f = Fixture::new(EPOCH);
    let mut store = open().unwrap();
    let rust = store.updates_owner().unwrap().unwrap();
    store.pause(rust.fence()).unwrap();
    let digest = store.updates_checkpoint(rust.fence()).unwrap();
    let legacy = store
        .transfer(rust.fence(), Executor::Legacy, &digest, &digest)
        .unwrap();
    store.resume(legacy, &digest).unwrap();
    store.pause(legacy).unwrap();
    let digest = store.import_updates(legacy, &[], "op").unwrap();
    let next = store
        .transfer(legacy, Executor::Rust, &digest, &digest)
        .unwrap();
    store.resume(next, &digest).unwrap();
    f.start("engine-update", "new-unit", "previous-controller", false);
    f.publish(
        "engine-update",
        json!({"id":"old-unit","state":"done","phase":"complete"}),
    );
    recover(&f.0, |_| true);
    assert_eq!(f.states(), [State::Uncertain]);
    f.publish(
        "engine-update",
        json!({"id":"new-unit","state":"done","phase":"reboot-required","error":"reboot required"}),
    );
    recover(&f.0, |_| panic!("correct status available"));
    assert_eq!(f.states(), [State::Applied]);
}
