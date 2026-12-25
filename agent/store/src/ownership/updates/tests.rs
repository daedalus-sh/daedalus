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

/// A started family holding `queue`.
fn begin(s: &mut Store, queue: &[Item]) {
    assert!(s.begin_updates().unwrap());
    if !queue.is_empty() {
        s.write_update_queue(0, queue, "op").unwrap();
    }
}

fn image_request(targets: &[(&str, Option<&str>)]) -> Value {
    json!({
        "targets": targets.iter().map(|(c, t)| json!({"container": c, "toTag": t})).collect::<Vec<_>>(),
        "confirm": [],
    })
}

fn admit(s: &mut Store, key: &str, kind: Kind, claims: bool) -> Result<i64> {
    let request = if kind == Kind::Image && !claims {
        image_request(&[("grafana", Some("12.1"))])
    } else {
        json!({"queue": claims})
    };
    let (a, _) = s.admit_update("op", key, "image.update", kind, &request, claims, true)?;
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
fn a_fresh_store_has_no_queue_until_it_starts_and_starts_once() {
    let dir = Fixture::new("fresh");
    let mut s = dir.open();
    assert!(s.update_queue().is_err());
    assert!(s.write_update_queue(0, &[], "op").is_err());
    assert!(!s.updates_installed().unwrap());
    let queued = [item("grafana", Some("12.1"))];
    begin(&mut s, &queued);
    assert!(!s.begin_updates().unwrap());
    let (r, q) = s.update_queue().unwrap();
    assert_eq!((r, &q[..]), (1, &queued[..]));
    // A pin added; a second tab's stale write conflicts.
    let more = [item("grafana", Some("12.1")), item("loki", None)];
    assert_eq!(
        s.write_update_queue(r, &more, "op").unwrap(),
        QueueWrite::Written { revision: r + 1 }
    );
    assert_eq!(
        s.write_update_queue(r, &[], "tab2").unwrap(),
        QueueWrite::Conflict { revision: r + 1 }
    );
    assert_eq!(s.update_queue().unwrap().1, more);
}

#[test]
fn pending_running_and_uncertain_are_told_apart() {
    let dir = Fixture::new("states");
    let mut s = dir.open();
    begin(&mut s, &[]);
    let id = admit(&mut s, "k1", Kind::Image, false).unwrap();
    assert_eq!(states(&s, "boot-1"), [(id, State::Pending)]);
    s.begin_update(id, "boot-1", "unit-a", true).unwrap();
    // Running in the life that handed it over.
    assert_eq!(states(&s, "boot-1"), [(id, State::Running)]);
    // The controller restarted: nobody can vouch for the worker.
    assert_eq!(states(&s, "boot-2"), [(id, State::Uncertain)]);
    // A second begin is refused: exactly one caller takes the run.
    assert!(s.begin_update(id, "boot-1", "unit-b", true).is_err());
    // The worker vanished without a result: uncertain in every life.
    s.lose_update(id).unwrap();
    assert_eq!(states(&s, "boot-1"), [(id, State::Uncertain)]);
    // The kind's target stays held: no second image run while unknown.
    assert!(admit(&mut s, "k2", Kind::Image, false).is_err());
    // Settled from what the box shows, not run again.
    s.reconcile_update(
        id,
        Observation::NotApplied,
        &json!({"state": "failed"}),
        false,
        "op",
    )
    .unwrap();
    assert_eq!(states(&s, "boot-1"), [(id, State::Cancelled)]);
    let id2 = admit(&mut s, "k2", Kind::Image, false).unwrap();
    s.begin_update(id2, "boot-1", "unit-c", true).unwrap();
    s.finish_update(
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
    admit(&mut s, "k3", Kind::Version, false).unwrap();
    admit(&mut s, "k4", Kind::Engine, false).unwrap();
}

#[test]
fn a_late_worker_is_refused() {
    let dir = Fixture::new("late");
    let mut s = dir.open();
    begin(&mut s, &[]);
    let id = admit(&mut s, "k1", Kind::Image, false).unwrap();
    s.begin_update(id, "boot-1", "unit-a", true).unwrap();
    // It goes quiet; the controller inspects the box and settles it.
    s.lose_update(id).unwrap();
    let done = json!({"state": "done"});
    s.reconcile_update(id, Observation::Applied, &done, true, "op")
        .unwrap();
    // The worker wakes up: refused at finish.
    assert!(s
        .finish_update(id, "unit-a", Observation::Applied, &done, true, "op")
        .is_err());
    assert!(s.lose_update(id).is_err());
    assert!(s.begin_update(id, "boot-2", "unit-a", true).is_err());
}

#[test]
fn a_batch_is_claimed_once_and_leaves_the_queue_only_when_it_landed() {
    let dir = Fixture::new("claim");
    let mut s = dir.open();
    begin(&mut s, &[]);
    // An empty queue is not a run.
    assert!(admit(&mut s, "q0", Kind::Image, true).is_err());
    let (r, _) = s.update_queue().unwrap();
    let batch = [item("grafana", Some("12.1")), item("loki", None)];
    s.write_update_queue(r, &batch, "op").unwrap();
    let request = json!({"queue": true});
    let (a, claim) = s
        .admit_update(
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
    assert!(admit(&mut s, "q2", Kind::Image, true).is_err());
    // The queue is still edited while it runs.
    s.begin_update(id, "boot-1", "unit-a", true).unwrap();
    let (r, _) = s.update_queue().unwrap();
    let changed = [
        item("grafana", Some("12.2")),
        item("loki", None),
        item("tempo", None),
    ];
    s.write_update_queue(r, &changed, "op").unwrap();
    // A failed batch stays queued as chosen.
    s.finish_update(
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
    s.begin_update(id, "boot-1", "unit-b", true).unwrap();
    let (r, _) = s.update_queue().unwrap();
    let during = [
        item("grafana", Some("12.3")),
        item("loki", None),
        item("tempo", None),
    ];
    s.write_update_queue(r, &during, "op").unwrap();
    // Landing needs an applied observation.
    assert!(s
        .finish_update(
            id,
            "unit-b",
            Observation::NotApplied,
            &json!({}),
            true,
            "op"
        )
        .is_err());
    s.finish_update(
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
    begin(&mut s, &[]);
    let (r, _) = s.update_queue().unwrap();
    assert!(s
        .write_update_queue(r, &[item("grafana", Some("sha256:00"))], "op")
        .is_err());
    // A request with a resolved artifact is refused at admission.
    for request in [
        json!({"targets": [{"container": "grafana", "digest": "sha256:00"}]}),
        json!({"targets": [{"container": "grafana", "toTag": "x@sha256:00"}]}),
    ] {
        assert!(s
            .admit_update(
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
}

#[test]
fn a_list_is_kept_with_when_it_was_computed() {
    let dir = Fixture::new("lists");
    let mut s = dir.open();
    begin(&mut s, &[]);
    assert_eq!(s.update_list("updates.pending").unwrap(), None);
    let body = json!({"behind": 1, "images": [{"container": "grafana"}]});
    s.write_update_list("updates.pending", &body, 1_700_000_000)
        .unwrap();
    assert_eq!(
        s.update_list("updates.pending").unwrap(),
        Some((body.clone(), 1_700_000_000))
    );
    assert!(s.write_update_list("updates.status", &body, 1).is_err());
    assert!(s.update_list("nope").is_err());
}

/// Reopen the store between every step: the state a crash leaves is the
/// one the next start reads, and every step is refused or repeated safely,
/// never applied twice.
#[test]
fn every_boundary_survives_a_restart() {
    let dir = Fixture::new("restart");
    let queued = [item("grafana", Some("12.1"))];
    begin(&mut dir.open(), &queued);
    let id = {
        let mut s = dir.open();
        admit(&mut s, "q1", Kind::Image, true).unwrap()
    };
    {
        let mut s = dir.open();
        // The retry after a lost acknowledgement finds the same run.
        assert_eq!(admit(&mut s, "q1", Kind::Image, true).unwrap(), id);
        s.begin_update(id, "boot-1", "unit-a", true).unwrap();
    }
    {
        let mut s = dir.open();
        // The controller came back: the run is uncertain, never resent.
        assert_eq!(states(&s, "boot-2"), [(id, State::Uncertain)]);
        assert!(s.begin_update(id, "boot-2", "unit-b", true).is_err());
        s.reconcile_update(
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
    begin(&mut s, &[]);
    s.0.execute(
        "INSERT INTO migrations(area,version) VALUES('updates',3)",
        [],
    )
    .unwrap();
    assert!(s.update_queue().is_err());
}

#[test]
fn the_last_runs_are_a_tail_of_the_newest_and_never_the_history() {
    let fixture = Fixture::new("tail");
    let mut s = fixture.open();
    begin(&mut s, &[]);
    assert!(s.last_update_runs("boot-1", 5).unwrap().is_empty());
    let mut ids = Vec::new();
    for n in 0..8 {
        let id = admit(&mut s, &format!("k{n}"), Kind::Image, false).unwrap();
        ids.push(id);
        let tail = s.last_update_runs("boot-1", 5).unwrap();
        let tail: Vec<i64> = tail.iter().map(|r| r.id).collect();
        assert_eq!(tail, ids[ids.len().saturating_sub(5)..]);
        s.begin_update(id, "boot-1", "unit", true).unwrap();
        s.finish_update(id, "unit", Observation::NotApplied, &json!({}), false, "op")
            .unwrap();
    }
}

/// Every row stays, a Claude Code run is a tools run, and one that never
/// ended holds nothing.
#[test]
fn a_store_of_the_last_version_is_brought_to_this_one() {
    let fixture = Fixture::new("upgrade");
    let mut s = fixture.open();
    begin(&mut s, &[item("grafana", None)]);
    let image = admit(&mut s, "a", Kind::Image, false).unwrap();
    let (done, open) = (image + 1, image + 2);
    s.0.execute_batch("DROP TABLE update_runs; DELETE FROM migrations WHERE area='updates';")
        .unwrap();
    s.0.execute_batch(&RUNS.replace("'tools'", "'claude-code'"))
        .unwrap();
    s.0.execute_batch(&format!(
        "INSERT INTO migrations(area,version) VALUES('updates',1);
         INSERT INTO runs(id,family,principal,operation,target,request_key,intent,state) VALUES
           ({done},'updates','op','claude-code-update','updates:claude-code','b',zeroblob(32),'applied'),
           ({open},'updates','op','claude-code-update','updates:claude-code','c',zeroblob(32),'uncertain');
         INSERT INTO update_runs(run,kind,request) VALUES
           ({image},'image','{{}}'),({done},'claude-code','{{}}'),({open},'claude-code','{{}}');"
    ))
    .unwrap();
    assert!(s.update_queue().is_err());
    for _ in 0..2 {
        assert!(!s.begin_updates().unwrap());
        assert_eq!(
            states(&s, "boot"),
            [
                (image, State::Pending),
                (done, State::Applied),
                (open, State::Cancelled)
            ]
        );
        assert_eq!(s.update_run_of(done).unwrap(), Some(Kind::Tools));
        assert_eq!(s.update_queue().unwrap().1.len(), 1);
    }
    admit(&mut s, "d", Kind::Tools, false).unwrap();
}
