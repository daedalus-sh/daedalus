use super::*;
use serde_json::json;
use std::path::PathBuf;

struct Fixture(PathBuf);
impl Fixture {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("updates-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn open(&self) -> Store {
        Store::open(&self.0.join("core.sqlite")).unwrap()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const LEGACY: Fence = Fence {
    family: FAMILY,
    epoch: "external-1",
    executor: Executor::Legacy,
    generation: 1,
};

fn item(container: &str, to_tag: Option<&str>) -> Item {
    Item {
        container: container.into(),
        to_tag: to_tag.map(str::to_string),
        tag: "1.0".into(),
        lockstep: Vec::new(),
        ceremony: None,
        typed: String::new(),
    }
}

/// The handoff in: pause the legacy owner, import, compare, transfer,
/// resume. Returns the Rust fence.
fn hand_in(s: &mut Store, queue: &[Item]) -> Fence<'static> {
    s.enroll_family(LEGACY).unwrap();
    s.pause(LEGACY).unwrap();
    let sum = s.import_updates(LEGACY, queue, "op").unwrap();
    // The app's copy, read again after the import, canonicalized.
    let replica = digest(&parse_queue(&serde_json::to_vec(queue).unwrap()).unwrap());
    assert_eq!(s.updates_checkpoint(LEGACY).unwrap(), sum);
    let rust = s.transfer(LEGACY, Executor::Rust, &sum, &replica).unwrap();
    s.resume(rust, &sum).unwrap();
    rust
}

fn image_request(targets: &[(&str, Option<&str>)]) -> Value {
    json!({
        "targets": targets.iter().map(|(c, t)| json!({"container": c, "toTag": t})).collect::<Vec<_>>(),
        "confirm": [],
    })
}

fn admit(s: &mut Store, f: Fence, key: &str, kind: Kind, claims: bool) -> Result<i64> {
    let request = if kind == Kind::Image && !claims {
        image_request(&[("grafana", Some("12.1"))])
    } else {
        json!({"queue": claims})
    };
    let (a, _) = s.admit_update(f, "op", key, "image.update", kind, &request, claims, true)?;
    Ok(match a {
        Admission::New(id) | Admission::Existing(id) => id,
    })
}

fn states(s: &Store, session: &str) -> Vec<(i64, State)> {
    s.update_runs(session, 0, 64)
        .unwrap()
        .into_iter()
        .map(|r| (r.id, r.state))
        .collect()
}

#[test]
fn a_fresh_store_has_no_queue_and_the_legacy_owner_cannot_write_it() {
    let dir = Fixture::new("fresh");
    let mut s = dir.open();
    assert!(s.update_queue().is_err());
    s.enroll_family(LEGACY).unwrap();
    // Not paused: no import.
    assert!(s.import_updates(LEGACY, &[], "op").is_err());
    s.pause(LEGACY).unwrap();
    s.import_updates(LEGACY, &[], "op").unwrap();
    assert_eq!(s.update_queue().unwrap().1, Vec::<Item>::new());
    // The legacy owner holds the queue in the app: the store's copy is not
    // its to write, nor is it the Rust owner's before the transfer.
    assert!(s.write_update_queue(LEGACY, 1, &[], "op").is_err());
    let not_yet = Fence {
        executor: Executor::Rust,
        generation: 2,
        ..LEGACY
    };
    assert!(s.write_update_queue(not_yet, 1, &[], "op").is_err());
}

#[test]
fn handoff_in_edits_and_the_way_back_carry_the_latest_queue() {
    let dir = Fixture::new("handoff");
    let mut s = dir.open();
    let queued = [item("grafana", Some("12.1"))];
    let rust = hand_in(&mut s, &queued);
    let (r, q) = s.update_queue().unwrap();
    assert_eq!(q, queued);
    // A pin added and one taken away; a second tab's stale write conflicts.
    let more = [item("grafana", Some("12.1")), item("loki", None)];
    assert_eq!(
        s.write_update_queue(rust, r, &more, "op").unwrap(),
        QueueWrite::Written { revision: r + 1 }
    );
    assert_eq!(
        s.write_update_queue(rust, r, &[], "tab2").unwrap(),
        QueueWrite::Conflict { revision: r + 1 }
    );
    // A transfer compared against a copy that differs is refused.
    s.pause(rust).unwrap();
    let back = s.updates_handback(rust).unwrap();
    assert_eq!(back, more);
    let sum = s.updates_checkpoint(rust).unwrap();
    assert!(s
        .transfer(rust, Executor::Legacy, &sum, &digest(&queued))
        .is_err());
    let legacy = s
        .transfer(rust, Executor::Legacy, &sum, &digest(&back))
        .unwrap();
    assert_eq!(legacy.generation, 3);
    s.resume(legacy, &sum).unwrap();
    // The Rust owner of generation 2 writes nothing any more.
    assert!(s.write_update_queue(rust, r + 1, &[], "op").is_err());
}

#[test]
fn pending_running_and_uncertain_are_told_apart() {
    let dir = Fixture::new("states");
    let mut s = dir.open();
    let rust = hand_in(&mut s, &[]);
    let id = admit(&mut s, rust, "k1", Kind::Image, false).unwrap();
    assert_eq!(states(&s, "boot-1"), [(id, State::Pending)]);
    s.begin_update(rust, id, "boot-1", "unit-a", true).unwrap();
    // Running in the life that handed it over.
    assert_eq!(states(&s, "boot-1"), [(id, State::Running)]);
    s.progress_update(rust, id, "unit-a", "building").unwrap();
    assert_eq!(s.update_runs("boot-1", 0, 8).unwrap()[0].phase, "building");
    // The controller restarted: nobody can vouch for the worker.
    assert_eq!(states(&s, "boot-2"), [(id, State::Uncertain)]);
    // A second begin is refused: exactly one caller takes the run.
    assert!(s.begin_update(rust, id, "boot-1", "unit-b", true).is_err());
    // The worker vanished without a result: uncertain in every life.
    s.lose_update(rust, id).unwrap();
    assert_eq!(states(&s, "boot-1"), [(id, State::Uncertain)]);
    // The kind's target stays held: no second image run while unknown.
    assert!(admit(&mut s, rust, "k2", Kind::Image, false).is_err());
    // Settled from what the box shows, not run again.
    s.reconcile_update(
        rust,
        id,
        Observation::NotApplied,
        &json!({"state": "failed"}),
        false,
        "op",
    )
    .unwrap();
    assert_eq!(states(&s, "boot-1"), [(id, State::Cancelled)]);
    let id2 = admit(&mut s, rust, "k2", Kind::Image, false).unwrap();
    s.begin_update(rust, id2, "boot-1", "unit-c", true).unwrap();
    s.finish_update(
        rust,
        id2,
        "unit-c",
        Observation::Applied,
        &json!({"state": "done", "phase": "complete"}),
        true,
        "op",
    )
    .unwrap();
    assert_eq!(states(&s, "boot-1")[1], (id2, State::Applied));
    // One kind does not hold another's target.
    admit(&mut s, rust, "k3", Kind::Version, false).unwrap();
    admit(&mut s, rust, "k4", Kind::Engine, false).unwrap();
}

#[test]
fn a_late_worker_is_refused_also_after_the_family_came_back() {
    let dir = Fixture::new("late");
    let mut s = dir.open();
    let rust = hand_in(&mut s, &[]);
    let id = admit(&mut s, rust, "k1", Kind::Image, false).unwrap();
    s.begin_update(rust, id, "boot-1", "unit-a", true).unwrap();
    // The handoff back pauses: the running attempt is not cancelled, and
    // the transfer waits for it.
    s.pause(rust).unwrap();
    assert_eq!(states(&s, "boot-1"), [(id, State::Running)]);
    let sum = s.updates_checkpoint(rust);
    assert!(sum.is_err(), "drain first");
    // The worker may still report while the family drains.
    s.progress_update(rust, id, "unit-a", "switching").unwrap();
    // It goes quiet; the controller inspects the box and settles it.
    s.lose_update(rust, id).unwrap();
    s.reconcile_update(
        rust,
        id,
        Observation::Applied,
        &json!({"state": "done"}),
        true,
        "op",
    )
    .unwrap();
    let sum = s.updates_checkpoint(rust).unwrap();
    let legacy = s.transfer(rust, Executor::Legacy, &sum, &sum).unwrap();
    s.resume(legacy, &sum).unwrap();
    // The worker of generation 2 wakes up: refused at progress and finish.
    assert!(s.progress_update(rust, id, "unit-a", "verify").is_err());
    let late = |s: &mut Store, f: Fence| {
        s.finish_update(
            f,
            id,
            "unit-a",
            Observation::Applied,
            &json!({"state": "done"}),
            true,
            "op",
        )
    };
    assert!(late(&mut s, rust).is_err());
    // And again after the family moved back to Rust (generation 4).
    s.pause(legacy).unwrap();
    let sum = s.updates_checkpoint(legacy).unwrap();
    let rust4 = s.transfer(legacy, Executor::Rust, &sum, &sum).unwrap();
    s.resume(rust4, &sum).unwrap();
    assert_eq!(rust4.generation, 4);
    assert!(late(&mut s, rust).is_err());
    assert!(late(&mut s, rust4).is_err(), "settled runs stay settled");
    assert!(s.lose_update(rust, id).is_err());
    assert!(s.begin_update(rust, id, "boot-2", "unit-a", true).is_err());
}

#[test]
fn a_batch_is_claimed_once_and_leaves_the_queue_only_when_it_landed() {
    let dir = Fixture::new("claim");
    let mut s = dir.open();
    let rust = hand_in(&mut s, &[]);
    // An empty queue is not a run.
    assert!(admit(&mut s, rust, "q0", Kind::Image, true).is_err());
    let (r, _) = s.update_queue().unwrap();
    let batch = [item("grafana", Some("12.1")), item("loki", None)];
    s.write_update_queue(rust, r, &batch, "op").unwrap();
    let request = json!({"queue": true});
    let (a, claim) = s
        .admit_update(
            rust,
            "op",
            "q1",
            "updates.queue_run",
            Kind::Image,
            &request,
            true,
            true,
        )
        .unwrap();
    let Admission::New(id) = a else { panic!() };
    assert_eq!(claim.as_deref(), Some(&batch[..]));
    // The same request again is the same run with the same batch.
    let (again, claim2) = s
        .admit_update(
            rust,
            "op",
            "q1",
            "updates.queue_run",
            Kind::Image,
            &request,
            true,
            true,
        )
        .unwrap();
    assert_eq!((again, claim2), (Admission::Existing(id), claim));
    // Another door, another key: the batch is not claimed twice.
    assert!(admit(&mut s, rust, "q2", Kind::Image, true).is_err());
    // The queue is still edited while it runs.
    s.begin_update(rust, id, "boot-1", "unit-a", true).unwrap();
    let (r, _) = s.update_queue().unwrap();
    let changed = [
        item("grafana", Some("12.2")),
        item("loki", None),
        item("tempo", None),
    ];
    s.write_update_queue(rust, r, &changed, "op").unwrap();
    // A failed batch stays queued as chosen.
    s.finish_update(
        rust,
        id,
        "unit-a",
        Observation::NotApplied,
        &json!({"state": "failed"}),
        false,
        "op",
    )
    .unwrap();
    assert_eq!(s.update_queue().unwrap().1, changed);
    // One that landed takes only the exact items it claimed.
    let (_, claim) = s
        .admit_update(
            rust,
            "op",
            "q3",
            "updates.queue_run",
            Kind::Image,
            &request,
            true,
            true,
        )
        .unwrap();
    let id = s.update_runs("b", 0, 64).unwrap().last().unwrap().id;
    assert_eq!(claim.as_deref(), Some(&changed[..]));
    s.begin_update(rust, id, "boot-1", "unit-b", true).unwrap();
    let (r, _) = s.update_queue().unwrap();
    let during = [
        item("grafana", Some("12.3")),
        item("loki", None),
        item("tempo", None),
    ];
    s.write_update_queue(rust, r, &during, "op").unwrap();
    // Landing needs an applied observation.
    assert!(s
        .finish_update(
            rust,
            id,
            "unit-b",
            Observation::NotApplied,
            &json!({}),
            true,
            "op"
        )
        .is_err());
    s.finish_update(
        rust,
        id,
        "unit-b",
        Observation::Applied,
        &json!({"state": "done"}),
        true,
        "op",
    )
    .unwrap();
    assert_eq!(s.update_queue().unwrap().1, [item("grafana", Some("12.3"))]);
}

#[test]
fn artifacts_are_resolved_when_the_run_executes() {
    let dir = Fixture::new("fresh-artifacts");
    let mut s = dir.open();
    // A queue carrying a resolved digest is not the app's queue.
    let with_digest = br#"[{"container":"grafana","toTag":"12.1","tag":"12.0","lockstep":[],"ceremony":null,"typed":"","digest":"sha256:00"}]"#;
    assert!(parse_queue(with_digest).is_err());
    assert!(parse_queue(br#"[{"container":"grafana","toTag":"12.1@sha256:00","tag":"12.0","lockstep":[],"ceremony":null,"typed":""}]"#).is_err());
    let rust = hand_in(&mut s, &[]);
    let (r, _) = s.update_queue().unwrap();
    assert!(s
        .write_update_queue(rust, r, &[item("grafana", Some("sha256:00"))], "op")
        .is_err());
    // A request with a resolved artifact is refused at admission.
    for request in [
        json!({"targets": [{"container": "grafana", "digest": "sha256:00"}]}),
        json!({"targets": [{"container": "grafana", "toTag": "x@sha256:00"}]}),
    ] {
        assert!(s
            .admit_update(
                rust,
                "op",
                "d",
                "image.update",
                Kind::Image,
                &request,
                false,
                true
            )
            .is_err());
    }
    // A run admitted before a pause never executes after it: the pause
    // cancels it, and the next owner admits it again from the queue as it
    // then is, to be resolved then.
    s.write_update_queue(rust, r, &[item("grafana", Some("12.1"))], "op")
        .unwrap();
    let id = admit(&mut s, rust, "q1", Kind::Image, true).unwrap();
    s.pause(rust).unwrap();
    assert_eq!(states(&s, "boot-1"), [(id, State::Cancelled)]);
    let sum = s.updates_checkpoint(rust).unwrap();
    let legacy = s.transfer(rust, Executor::Legacy, &sum, &sum).unwrap();
    s.resume(legacy, &sum).unwrap();
    s.pause(legacy).unwrap();
    let rust4 = s.transfer(legacy, Executor::Rust, &sum, &sum).unwrap();
    s.resume(rust4, &sum).unwrap();
    assert!(s.begin_update(rust, id, "boot-1", "unit-a", true).is_err());
    assert!(s.begin_update(rust4, id, "boot-1", "unit-a", true).is_err());
    let id2 = admit(&mut s, rust4, "q2", Kind::Image, true).unwrap();
    assert!(id2 > id);
    s.begin_update(rust4, id2, "boot-1", "unit-a", true)
        .unwrap();
}

#[test]
fn lists_are_kept_by_the_rust_owner_and_dropped_by_an_import() {
    let dir = Fixture::new("lists");
    let mut s = dir.open();
    let rust = hand_in(&mut s, &[]);
    assert_eq!(s.update_list("updates.pending").unwrap(), None);
    let body = json!({"behind": 1, "images": [{"container": "grafana"}]});
    s.write_update_list(rust, "updates.pending", &body, 1_700_000_000)
        .unwrap();
    assert_eq!(
        s.update_list("updates.pending").unwrap(),
        Some((body.clone(), 1_700_000_000))
    );
    assert!(s
        .write_update_list(rust, "updates.status", &body, 1)
        .is_err());
    assert!(s.update_list("nope").is_err());
    // Back to the app and in again: the lists start empty.
    s.pause(rust).unwrap();
    assert!(s
        .write_update_list(rust, "versions.pending", &body, 1)
        .is_err());
    let sum = s.updates_checkpoint(rust).unwrap();
    let legacy = s.transfer(rust, Executor::Legacy, &sum, &sum).unwrap();
    s.resume(legacy, &sum).unwrap();
    assert!(s
        .write_update_list(legacy, "versions.pending", &body, 1)
        .is_err());
    s.pause(legacy).unwrap();
    s.import_updates(legacy, &[], "op").unwrap();
    assert_eq!(s.update_list("updates.pending").unwrap(), None);
}

/// Reopen the store between every step: the state a crash leaves is the
/// one the next start reads, and every step is refused or repeated safely,
/// never applied twice.
#[test]
fn every_boundary_survives_a_restart() {
    let dir = Fixture::new("restart");
    let queued = [item("grafana", Some("12.1"))];
    {
        let mut s = dir.open();
        s.enroll_family(LEGACY).unwrap();
        s.pause(LEGACY).unwrap();
    }
    let sum = {
        let mut s = dir.open();
        // Paused across the restart: the import may run (again).
        s.import_updates(LEGACY, &queued, "op").unwrap();
        s.import_updates(LEGACY, &queued, "op").unwrap()
    };
    let rust = {
        let mut s = dir.open();
        assert_eq!(s.updates_checkpoint(LEGACY).unwrap(), sum);
        s.transfer(LEGACY, Executor::Rust, &sum, &sum).unwrap()
    };
    {
        let mut s = dir.open();
        // Transferred but not resumed: no writes, no runs yet.
        assert!(admit(&mut s, rust, "q1", Kind::Image, true).is_err());
        assert!(s.transfer(LEGACY, Executor::Rust, &sum, &sum).is_err());
        s.resume(rust, &sum).unwrap();
    }
    let id = {
        let mut s = dir.open();
        admit(&mut s, rust, "q1", Kind::Image, true).unwrap()
    };
    {
        let mut s = dir.open();
        // The retry after a lost acknowledgement finds the same run.
        assert_eq!(admit(&mut s, rust, "q1", Kind::Image, true).unwrap(), id);
        s.begin_update(rust, id, "boot-1", "unit-a", true).unwrap();
    }
    {
        let mut s = dir.open();
        // The controller came back: the run is uncertain, never resent.
        assert_eq!(states(&s, "boot-2"), [(id, State::Uncertain)]);
        assert!(s.begin_update(rust, id, "boot-2", "unit-b", true).is_err());
        s.reconcile_update(
            rust,
            id,
            Observation::Applied,
            &json!({"state": "done"}),
            true,
            "op",
        )
        .unwrap();
    }
    let s = dir.open();
    assert_eq!(s.update_queue().unwrap().1, Vec::<Item>::new());
    assert_eq!(states(&s, "boot-2"), [(id, State::Applied)]);
}

#[test]
fn a_later_schema_is_refused() {
    let dir = Fixture::new("schema");
    let mut s = dir.open();
    hand_in(&mut s, &[]);
    s.0.execute(
        "INSERT INTO migrations(area,version) VALUES('updates',2)",
        [],
    )
    .unwrap();
    assert!(s.update_queue().is_err());
}

/// 6.7.4: a run the controller drives keeps its context and its journal
/// across a restart, is adopted by the next controller life rather than
/// left for a status file, and is settled only by its driver.
#[test]
fn a_driven_run_keeps_its_journal_and_is_adopted_after_a_restart() {
    let dir = Fixture::new("driven");
    let (rust, id) = {
        let mut s = dir.open();
        let rust = hand_in(&mut s, &[item("grafana", None)]);
        let id = admit(&mut s, rust, "q1", Kind::Image, true).unwrap();
        // Nothing driven yet: the 6.7.3 store, unchanged.
        assert!(s.driven_updates().unwrap().is_empty());
        assert!(!s.update_runs("boot-1", 0, 8).unwrap()[0].driven);
        let context = json!({"pins": {"grafana": {"tag": "12.0"}}, "site": {}});
        s.begin_driven_update(rust, id, "boot-1", "run-a", &context, true)
            .unwrap();
        (rust, id)
    };
    {
        let mut s = dir.open();
        let line = |n: i64| json!({"entry": "started", "value": {"effect": "build", "n": n}});
        s.append_update_step(rust, id, "run-a", 0, &line(0))
            .unwrap();
        // A gap, a line written twice, another worker: refused.
        assert!(s
            .append_update_step(rust, id, "run-a", 2, &line(2))
            .is_err());
        assert!(s
            .append_update_step(rust, id, "run-a", 0, &line(0))
            .is_err());
        assert!(s
            .append_update_step(rust, id, "run-b", 1, &line(1))
            .is_err());
        s.append_update_step(rust, id, "run-a", 1, &line(1))
            .unwrap();
        assert_eq!(states(&s, "boot-1"), [(id, State::Running)]);
        let runs = s.update_runs("boot-1", 0, 8).unwrap();
        assert!(runs[0].driven);
    }
    {
        let mut s = dir.open();
        // The next controller life: in flight, someone else's, to adopt.
        assert_eq!(states(&s, "boot-2"), [(id, State::Uncertain)]);
        let flying = s.driven_updates().unwrap();
        assert_eq!(flying.len(), 1);
        assert_eq!(flying[0].unit, "run-a");
        assert_eq!(flying[0].session.as_deref(), Some("boot-1"));
        assert_eq!(flying[0].context["pins"]["grafana"]["tag"], "12.0");
        let journal = s.update_steps(id).unwrap();
        assert_eq!(journal.len(), 2);
        assert_eq!(journal[1].0["value"]["n"], 1);
        assert!(s.adopt_update(rust, id, "boot-2", "run-b").is_err());
        s.adopt_update(rust, id, "boot-2", "run-a").unwrap();
        assert_eq!(states(&s, "boot-2"), [(id, State::Running)]);
        s.append_update_step(rust, id, "run-a", 2, &json!({"entry": "replied"}))
            .unwrap();
        s.finish_update(
            rust,
            id,
            "run-a",
            Observation::Applied,
            &json!({"state": "done", "phase": "complete"}),
            true,
            "controller",
        )
        .unwrap();
    }
    let mut s = dir.open();
    assert!(s.driven_updates().unwrap().is_empty());
    assert_eq!(s.update_queue().unwrap().1, Vec::<Item>::new());
    // Ended: no more lines, no adoption.
    assert!(s
        .append_update_step(rust, id, "run-a", 3, &json!({}))
        .is_err());
    assert!(s.adopt_update(rust, id, "boot-3", "run-a").is_err());
}

#[test]
fn a_driven_run_given_up_on_is_not_resumed() {
    let dir = Fixture::new("driven-lost");
    let mut s = dir.open();
    let rust = hand_in(&mut s, &[]);
    let id = admit(&mut s, rust, "k", Kind::Image, false).unwrap();
    s.begin_driven_update(rust, id, "boot-1", "run-a", &json!({}), true)
        .unwrap();
    s.lose_update(rust, id).unwrap();
    assert!(s.driven_updates().unwrap().is_empty());
    assert!(s.adopt_update(rust, id, "boot-2", "run-a").is_err());
    // Held for a person, who settles it from the box.
    assert!(admit(&mut s, rust, "k2", Kind::Image, false).is_err());
    s.reconcile_update(
        rust,
        id,
        Observation::NotApplied,
        &json!({"state": "failed"}),
        false,
        "op",
    )
    .unwrap();
    assert!(admit(&mut s, rust, "k2", Kind::Image, false).is_ok());
}
