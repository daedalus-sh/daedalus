use super::*;
use std::path::PathBuf;

struct Fixture(PathBuf);
impl Fixture {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("ownership-{name}-{}", std::process::id()));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn file(&self) -> PathBuf {
        self.0.join("core.sqlite")
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
const ORIGINAL: Fence = Fence {
    family: "runners",
    epoch: "external-1",
    executor: Executor::Legacy,
    generation: 1,
};
const REQUEST: Request = Request {
    principal: "alice",
    operation: "runner.start",
    target: "node.1",
    key: "A",
    intent: &[1; 32],
};

#[test]
fn restarts_during_handoff_never_reissue_effects() -> Result<()> {
    let dir = Fixture::new("handoff");
    let open = || Store::open(&dir.file());
    let mut store = open()?;
    assert!(store.admit(ORIGINAL, REQUEST, true).is_err());
    store.enroll_family(ORIGINAL)?;
    assert!(store.enroll_family(ORIGINAL).is_err());
    let Admission::New(id) = store.admit(ORIGINAL, REQUEST, true)? else {
        panic!()
    };
    drop(store);
    let mut store = open()?;
    assert_eq!(
        store.admit(ORIGINAL, REQUEST, true)?,
        Admission::Existing(id)
    );
    for changed in [
        Request {
            key: "B",
            ..REQUEST
        },
        Request {
            intent: &[2; 32],
            ..REQUEST
        },
        Request {
            principal: "bob",
            ..REQUEST
        },
    ] {
        assert!(store.admit(ORIGINAL, changed, true).is_err());
        assert!(store.begin_effect(ORIGINAL, id, changed, true).is_err());
    }
    assert!(store.admit(ORIGINAL, REQUEST, false).is_err());
    assert!(store.begin_effect(ORIGINAL, id, REQUEST, false).is_err());
    store.begin_effect(ORIGINAL, id, REQUEST, true)?;
    // Simulated executor ran, reply lost. Crash, then retry.
    drop(store);
    let mut store = open()?;
    assert_eq!(
        store.uncertain(ORIGINAL, 0)?,
        vec![(id, "runner.start".to_string(), "node.1".to_string())]
    );
    assert!(store.begin_effect(ORIGINAL, id, REQUEST, true).is_err());
    assert_eq!(
        store.admit(ORIGINAL, REQUEST, true)?,
        Admission::Existing(id)
    );
    store.pause(ORIGINAL)?;
    drop(store);
    let mut store = open()?;
    assert!(store.admit(ORIGINAL, REQUEST, true).is_err());
    assert!(store
        .transfer(ORIGINAL, Executor::Rust, &[3; 32], &[3; 32])
        .is_err());
    store.observe(ORIGINAL, id, Observation::Applied)?;
    assert!(store
        .transfer(ORIGINAL, Executor::Rust, &[3; 32], &[4; 32])
        .is_err());
    let rust = store.transfer(ORIGINAL, Executor::Rust, &[3; 32], &[3; 32])?;
    drop(store);
    let mut store = open()?;
    assert!(store.resume(rust, &[4; 32]).is_err());
    assert!(store.admit(rust, REQUEST, true).is_err());
    store.resume(rust, &[3; 32])?;
    assert_eq!(store.admit(rust, REQUEST, true)?, Admission::Existing(id));
    let next = Request {
        key: "B",
        ..REQUEST
    };
    let Admission::New(b) = store.admit(rust, next, true)? else {
        panic!()
    };
    store.begin_effect(rust, b, next, true)?;
    store.observe(rust, b, Observation::Applied)?;
    store.pause(rust)?;
    let restored = store.transfer(rust, Executor::Legacy, &[4; 32], &[4; 32])?;
    assert_eq!(restored.generation, 3);
    store.resume(restored, &[4; 32])?;
    for stale in [
        rust,
        ORIGINAL,
        Fence {
            epoch: "external-2",
            ..restored
        },
    ] {
        assert!(store.admit(stale, next, true).is_err());
    }
    assert_eq!(store.admit(restored, next, true)?, Admission::Existing(b));
    assert!(store.admit(restored, next, false).is_err());
    Ok(())
}

#[test]
fn no_work_on_missing_locked_or_full_store() -> Result<()> {
    let dir = Fixture::new("faults");
    assert!(Store::open(&dir.0.join("missing/core.sqlite")).is_err());
    let mut store = Store::open(&dir.file())?;
    store.enroll_family(ORIGINAL)?;
    let mut other = Store::open(&dir.file())?;
    other.0.busy_timeout(Duration::ZERO)?;
    let lock = store
        .0
        .transaction_with_behavior(TransactionBehavior::Immediate)?;
    assert!(other.admit(ORIGINAL, REQUEST, true).is_err());
    lock.rollback()?;
    let pages: i64 = other
        .0
        .pragma_query_value(None, "page_count", |r| r.get(0))?;
    other.0.pragma_update(None, "max_page_count", pages)?;
    let mut full = false;
    for i in 0..1000 {
        let target = format!("node.{i}");
        if let Err(e) = other.admit(
            ORIGINAL,
            Request {
                target: &target,
                ..REQUEST
            },
            true,
        ) {
            assert_eq!(
                e.downcast_ref::<rusqlite::Error>()
                    .and_then(|e| e.sqlite_error_code()),
                Some(rusqlite::ErrorCode::DiskFull)
            );
            let count: i64 = store
                .0
                .query_row("SELECT count(*) FROM runs", [], |r| r.get(0))?;
            assert_eq!(count, i);
            full = true;
            break;
        }
    }
    assert!(full);
    Ok(())
}

#[test]
fn recover_reservations_without_releasing_in_flight_work() -> Result<()> {
    let dir = Fixture::new("reservations");
    let mut store = Store::open(&dir.file())?;
    store.enroll_family(ORIGINAL)?;
    let Admission::New(id) = store.admit(ORIGINAL, REQUEST, true)? else {
        panic!()
    };
    drop(store);
    let mut worker = Store::open(&dir.file())?;
    let mut recovery = Store::open(&dir.file())?;
    assert_eq!(
        recovery.pending(ORIGINAL, 0)?,
        [(id, REQUEST.operation.into(), REQUEST.target.into())]
    );
    assert!(recovery.pending(ORIGINAL, id)?.is_empty());
    assert!(recovery.uncertain(ORIGINAL, 0)?.is_empty());
    let stale = Fence {
        generation: 2,
        ..ORIGINAL
    };
    assert!(recovery.pending(stale, 0).is_err());
    assert!(recovery.cancel_pending(stale, id, true).is_err());
    assert!(recovery.cancel_pending(ORIGINAL, id, false).is_err());
    recovery.cancel_pending(ORIGINAL, id, true)?;
    assert!(worker.begin_effect(ORIGINAL, id, REQUEST, true).is_err());
    let retry = Request {
        key: "new",
        ..REQUEST
    };
    let Admission::New(next) = worker.admit(ORIGINAL, retry, true)? else {
        panic!()
    };
    worker.begin_effect(ORIGINAL, next, retry, true)?;
    assert!(recovery.cancel_pending(ORIGINAL, next, true).is_err());
    assert!(recovery.pending(ORIGINAL, 0)?.is_empty());
    assert_eq!(recovery.uncertain(ORIGINAL, 0)?[0].0, next);
    Ok(())
}

#[test]
fn apply_recovery_at_each_boundary() -> Result<()> {
    use daedalus_controller_core::apply::{
        Change, Check, Decision, Event, History, Plan, Requirement, Step,
    };
    let dir = Fixture::new("apply");
    let open = || Store::open(&dir.file());
    let mut db = open()?;
    let f = Fence {
        family: "site.apply",
        ..ORIGINAL
    };
    let r = Request {
        operation: f.family,
        target: "site.checkout",
        ..REQUEST
    };
    let p = Plan {
        digest: *r.intent,
        prerequisites_digest: None,
        change: Change::Topology,
        history: History::CommitAndPush,
        test_only: false,
        publication: true,
    };
    let check = Check {
        authorized: true,
        digest: p.digest,
        writer: true,
        matches: true,
        requirement: Requirement::Satisfied,
    };
    db.enroll_family(f)?;
    assert!(db.admit(f, r, true).is_err());
    assert!(db.admit_apply(f, r, &p, true).is_err());
    let intent = p.intent()?;
    let r = Request {
        intent: &intent,
        ..r
    };
    let Admission::New(id) = db.admit_apply(f, r, &p, true)? else {
        panic!()
    };
    assert!(db
        .admit_apply(
            f,
            r,
            &Plan {
                publication: false,
                ..p.clone()
            },
            true
        )
        .is_err());
    // A valid alternate plan with the same input digest must not recover
    // under the original approval, even before the first event is written.
    let alternate = Plan {
        publication: false,
        test_only: true,
        ..p.clone()
    };
    db.0.execute(
        "UPDATE apply_plans SET plan=? WHERE run=?",
        params![serde_json::to_vec(&alternate)?, id],
    )?;
    assert!(open()?.inspect_apply(f, id, check).is_err());
    db.0.execute(
        "UPDATE apply_plans SET plan=? WHERE run=?",
        params![serde_json::to_vec(&p)?, id],
    )?;
    assert!(db.begin_effect(f, id, r, true).is_err());
    let mut seq = 0;
    for step in [
        Step::Stage,
        Step::Build,
        Step::Commit,
        Step::Push,
        Step::BuildCommitted,
        Step::Activate,
        Step::Verify,
        Step::Publish,
    ] {
        let mut worker = open()?;
        assert_eq!(
            worker.inspect_apply(f, id, check)?,
            (seq, Decision::Start(step))
        );
        let start = Event::Started(step);
        assert!(worker
            .record_apply(
                f,
                id,
                seq,
                start,
                Check {
                    matches: false,
                    ..check
                }
            )
            .is_err());
        worker.record_apply(f, id, seq, start, check)?;
        drop(worker);
        assert!(db.record_apply(f, id, seq, start, check).is_err());
        seq += 1;
        let mut recovery = open()?;
        assert_eq!(
            recovery.inspect_apply(f, id, check)?,
            (seq, Decision::Inspect(step))
        );
        assert!(recovery.observe(f, id, Observation::Applied).is_err());
        assert!(recovery.pause(f).is_err());
        let verified = Event::Verified(step, [5; 32]);
        assert!(recovery
            .record_apply(
                f,
                id,
                seq,
                verified,
                Check {
                    digest: [3; 32],
                    ..check
                }
            )
            .is_err());
        if step == Step::Activate {
            for stale in [
                Check {
                    writer: false,
                    ..check
                },
                Check {
                    matches: false,
                    ..check
                },
                Check {
                    digest: [3; 32],
                    ..check
                },
            ] {
                for event in [Event::NotApplied(step), Event::RebootRequired] {
                    assert!(recovery.record_apply(f, id, seq, event, stale).is_err());
                }
            }
            // Removing just the last Start must never rewind to Start(Activate).
            let saved: Vec<u8> = recovery.0.query_row(
                "SELECT event FROM apply_events WHERE run=? AND seq=?",
                params![id, seq],
                |r| r.get(0),
            )?;
            recovery.0.execute(
                "DELETE FROM apply_events WHERE run=? AND seq=?",
                params![id, seq],
            )?;
            assert!(open()?.inspect_apply(f, id, check).is_err());
            recovery.0.execute(
                "INSERT INTO apply_events(run,seq,event) VALUES(?,?,?)",
                params![id, seq, saved],
            )?;
        }
        if step == Step::Push {
            let stale = seq;
            for _ in 0..140 {
                recovery.record_apply(f, id, seq, Event::NotApplied(step), check)?;
                seq += 1;
                recovery.record_apply(f, id, seq, start, check)?;
                seq += 1;
            }
            // An attempt count cannot disappear without invalidating the
            // independent checkpoint, even though the physical rows remain.
            assert_eq!(
                db.0.execute(
                    "UPDATE apply_events SET repeats=139 WHERE run=? AND repeats=140",
                    [id]
                )?,
                1
            );
            assert!(open()?.inspect_apply(f, id, check).is_err());
            db.0.execute(
                "UPDATE apply_events SET repeats=140 WHERE run=? AND repeats=139",
                [id],
            )?;
            assert!(open()?.record_apply(f, id, stale, verified, check).is_err());
            assert_eq!(
                open()?.inspect_apply(f, id, check)?,
                (seq, Decision::Inspect(step))
            );
            assert_eq!(
                recovery.0.query_row(
                    "SELECT count(*) FROM apply_events WHERE run=?",
                    [id],
                    |r| r.get::<_, i64>(0)
                )?,
                9
            );
            recovery.record_apply(f, id, seq, Event::NotApplied(step), check)?;
            seq += 1;
            assert_eq!(
                open()?.inspect_apply(f, id, check)?,
                (seq, Decision::Start(Step::Push))
            );
            recovery.record_apply(f, id, seq, start, check)?;
            seq += 1;
        }
        use daedalus_controller_core::apply::receipts::{Evidence, Receipt, Remote, System};
        let remote = Remote {
            upstream: "fixture",
            branch: "main",
            revision: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        };
        let evidence = match step {
            Step::Push => Some(Evidence::Push {
                expected: remote,
                observed: remote,
            }),
            Step::Activate => Some(Evidence::Activate {
                output: "output",
                observed: System {
                    running: "output",
                    boot: "output",
                },
            }),
            Step::Verify => Some(Evidence::Ready {
                target: "box",
                revision: "output",
                observed_target: "box",
                observed_revision: "output",
                proof: [1; 32],
            }),
            _ => None,
        };
        if let Some(evidence) = evidence {
            assert!(recovery.record_apply(f, id, seq, verified, check).is_err());
            for (run, sequence) in [(id + 1, seq), (id, seq - 1)] {
                assert!(recovery
                    .confirm_apply(
                        f,
                        id,
                        seq,
                        Receipt {
                            run,
                            sequence,
                            evidence
                        },
                        check
                    )
                    .is_err());
            }
            recovery.confirm_apply(
                f,
                id,
                seq,
                Receipt {
                    run: id,
                    sequence: seq,
                    evidence,
                },
                check,
            )?;
        } else {
            recovery.record_apply(f, id, seq, verified, check)?;
        }
        seq += 1;
    }
    assert_eq!(
        open()?.inspect_apply(f, id, check)?,
        (seq, Decision::Complete)
    );
    assert_eq!(db.admit_apply(f, r, &p, true)?, Admission::Existing(id));
    assert!(db.uncertain(f, 0)?.is_empty());
    Ok(())
}

#[test]
fn rejected_backup_does_not_repeat_activation_or_hide_a_reboot() -> Result<()> {
    use daedalus_controller_core::apply::{
        receipts::{Evidence, Receipt, Remote, System},
        Change, Check, Decision, EffectStatus, Event, History, Plan, Requirement, Step,
    };
    let dir = Fixture::new("backup");
    let open = || Store::open(&dir.file());
    let f = Fence {
        family: "site.apply",
        ..ORIGINAL
    };
    open()?.enroll_family(f)?;
    for reboot in [false, true] {
        let p = Plan {
            digest: [1; 32],
            prerequisites_digest: None,
            change: Change::Topology,
            history: History::CommitAndPush,
            test_only: false,
            publication: false,
        };
        let check = Check {
            digest: p.digest,
            authorized: true,
            writer: true,
            matches: true,
            requirement: Requirement::Satisfied,
        };
        let r = Request {
            operation: f.family,
            target: "site.checkout",
            key: if reboot { "boot" } else { "live" },
            intent: &p.intent()?,
            ..REQUEST
        };
        let Admission::New(id) = open()?.admit_apply(f, r, &p, true)? else {
            panic!()
        };
        let read = || open()?.apply_status(f, id, check);
        let append = |event| open()?.record_apply(f, id, read()?.0, event, check);
        let confirm = |evidence| {
            let sequence = read()?.0;
            open()?.confirm_apply(
                f,
                id,
                sequence,
                Receipt {
                    run: id,
                    sequence,
                    evidence,
                },
                check,
            )
        };
        let start = |step| -> Result<()> {
            assert_eq!(read()?.1, Decision::Start(step));
            append(Event::Started(step))
        };
        let remote = Remote {
            upstream: "origin",
            branch: "main",
            revision: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        };
        let previous = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
        let rejection = Evidence::RejectedPush {
            expected: remote,
            previous,
            observed: Remote {
                revision: previous,
                ..remote
            },
        };
        let retry = |activation| -> Result<()> {
            let (_, decision, status) = read()?;
            assert_eq!(status.activation, activation);
            assert_eq!(status.backup, EffectStatus::Pending);
            assert_eq!(decision, Decision::Start(Step::Push));
            assert!(append(Event::Started(Step::Push)).is_err());
            assert!(open()?
                .retry_apply_push(
                    f,
                    id,
                    read()?.0,
                    Remote {
                        revision: previous,
                        ..remote
                    },
                    check
                )
                .is_err());
            open()?.retry_apply_push(f, id, read()?.0, remote, check)?;
            assert!(confirm(rejection).is_err());
            append(Event::NotApplied(Step::Push))?;
            open()?.retry_apply_push(f, id, read()?.0, remote, check)?;
            assert_eq!(read()?.2.backup, EffectStatus::Inspect);
            for changed in [
                Remote {
                    branch: "other",
                    ..remote
                },
                Remote {
                    upstream: "other",
                    ..remote
                },
                Remote {
                    revision: previous,
                    ..remote
                },
            ] {
                assert!(confirm(Evidence::Push {
                    expected: changed,
                    observed: changed
                })
                .is_err());
            }
            confirm(Evidence::Push {
                expected: remote,
                observed: remote,
            })?;
            assert_eq!(read()?.2.backup, EffectStatus::Confirmed);
            assert_eq!(read()?.2.activation, activation);
            Ok(())
        };
        for step in [Step::Stage, Step::Build, Step::Commit] {
            start(step)?;
            append(Event::Verified(step, [1; 32]))?;
        }
        start(Step::Push)?;
        assert!(open()?
            .record_apply(
                f,
                id,
                read()?.0,
                Event::PushRejected([1; 32]),
                Check {
                    writer: false,
                    ..check
                }
            )
            .is_err());
        assert_eq!(read()?.1, Decision::Inspect(Step::Push));
        assert!(confirm(Evidence::RejectedPush {
            expected: remote,
            previous,
            observed: remote
        })
        .is_err());
        assert!(append(Event::PushRejected([1; 32])).is_err());
        confirm(rejection)?;
        start(Step::BuildCommitted)?;
        append(Event::Verified(Step::BuildCommitted, [2; 32]))?;
        start(Step::Activate)?;
        if reboot {
            append(Event::RebootRequired)?;
            retry(EffectStatus::AwaitReboot)?;
            assert_eq!(read()?.1, Decision::AwaitReboot);
            assert!(append(Event::Started(Step::Activate)).is_err());
        }
        confirm(Evidence::Activate {
            output: "new",
            observed: System {
                running: "new",
                boot: "new",
            },
        })?;
        start(Step::Verify)?;
        confirm(Evidence::Ready {
            target: "box",
            observed_target: "box",
            revision: remote.revision,
            observed_revision: remote.revision,
            proof: [3; 32],
        })?;
        if !reboot {
            retry(EffectStatus::Confirmed)?;
        }
        assert_eq!(read()?.1, Decision::Complete);
    }
    Ok(())
}

#[test]
fn restore_keeps_reservation_and_never_reports_original_success() -> Result<()> {
    use daedalus_controller_core::apply::{
        receipts::{Evidence, Receipt, System},
        Change, Check, Decision, Event, History, Plan, Requirement, Step,
    };
    let dir = Fixture::new("restore");
    let open = || Store::open(&dir.file());
    let f = Fence {
        family: "site.apply",
        ..ORIGINAL
    };
    open()?.enroll_family(f)?;
    let plan = Plan {
        digest: [1; 32],
        prerequisites_digest: None,
        change: Change::Topology,
        history: History::LocalOnly,
        test_only: false,
        publication: false,
    };
    let intent = plan.intent()?;
    let r = Request {
        operation: f.family,
        target: "site.checkout",
        intent: &intent,
        ..REQUEST
    };
    let Admission::New(id) = open()?.admit_apply(f, r, &plan, true)? else {
        panic!()
    };
    let check = Check {
        authorized: true,
        writer: true,
        matches: true,
        digest: plan.digest,
        requirement: Requirement::Satisfied,
    };
    let restore = Check {
        digest: [2; 32],
        ..check
    };
    let other = Request { key: "other", ..r };
    let mut seq = 0;
    let old = System {
        running: "old",
        boot: "old",
    };
    for current in [check, restore] {
        for step in [Step::Stage, Step::Build] {
            open()?.record_apply(f, id, seq, Event::Started(step), current)?;
            open()?.record_apply(f, id, seq + 1, Event::Verified(step, [1; 32]), current)?;
            seq += 2;
        }
        if current.digest == check.digest {
            for _ in 0..2 {
                open()?.record_apply(f, id, seq, Event::Started(Step::Activate), current)?;
                open()?.confirm_apply(
                    f,
                    id,
                    seq + 1,
                    Receipt {
                        run: id,
                        sequence: seq + 1,
                        evidence: Evidence::RefusedBeforeActivation {
                            output: "new",
                            previous: old,
                            observed: old,
                            proof: [4; 32],
                        },
                    },
                    current,
                )?;
                seq += 2;
            }
            assert_eq!(
                open()?.inspect_apply(f, id, check)?,
                (seq, Decision::ReviewRestore)
            );
            assert!(open()?
                .record_apply(f, id, seq, Event::Started(Step::Activate), check)
                .is_err());
            for denied in [
                check,
                Check {
                    authorized: false,
                    ..restore
                },
                Check {
                    matches: false,
                    ..restore
                },
            ] {
                assert!(open()?
                    .approve_apply_restore(f, id, seq, check, denied)
                    .is_err());
            }
            open()?.approve_apply_restore(f, id, seq, check, restore)?;
            seq += 1;
            assert_eq!(open()?.inspect_apply(f, id, check)?.1, Decision::Refresh);
            assert!(open()?.admit_apply(f, other, &plan, true).is_err());
        }
    }
    for (step, evidence) in [
        (
            Step::Activate,
            Evidence::Activate {
                output: "old",
                observed: old,
            },
        ),
        (
            Step::Verify,
            Evidence::Ready {
                target: "host",
                revision: "prior",
                observed_target: "host",
                observed_revision: "prior",
                proof: [5; 32],
            },
        ),
    ] {
        open()?.record_apply(f, id, seq, Event::Started(step), restore)?;
        assert!(open()?.admit_apply(f, other, &plan, true).is_err());
        open()?.confirm_apply(
            f,
            id,
            seq + 1,
            Receipt {
                run: id,
                sequence: seq + 1,
                evidence,
            },
            restore,
        )?;
        seq += 2;
    }
    assert_eq!(
        open()?.inspect_apply(f, id, check)?,
        (seq, Decision::Restored)
    );
    assert!(matches!(
        open()?.admit_apply(f, other, &plan, true)?,
        Admission::New(_)
    ));
    Ok(())
}

mod machine_registry {
    use super::super::machines::{digest, Image, Settled, FAMILY};
    use super::*;
    use serde_json::json;

    const LEGACY: Fence = Fence {
        family: FAMILY,
        epoch: "external-1",
        executor: Executor::Legacy,
        generation: 1,
    };
    fn image(id: &str, policy: serde_json::Value) -> Image {
        json!({"id": id, "public_key": format!("key-{id}"), "state": "approved",
               "hostname": "pc", "os": "windows", "policy": policy})
        .as_object()
        .unwrap()
        .clone()
    }
    const A: &str = "0123456789abcdef";
    const B: &str = "fedcba9876543210";
    fn policy_write(id: &str) -> Request<'_> {
        Request {
            principal: "admin",
            operation: "machine.policy",
            target: id,
            key: "turn-1",
            intent: &[7; 32],
        }
    }
    /// Postgres as the mirror leaves it: the journal applied in order.
    fn replay(rows: &mut Vec<Image>, journal: &[super::super::machines::Entry]) {
        for (_, id, image) in journal {
            rows.retain(|r| r["id"] != json!(id));
            rows.extend(image.clone());
        }
    }

    /// Node → Rust at a checkpoint, one policy write, the mirror, and back:
    /// the old worker is fenced off at every step.
    #[test]
    fn handoff_one_policy_write_and_back() -> Result<()> {
        let dir = Fixture::new("machines");
        let mut store = Store::open(&dir.file())?;
        store.enroll_family(LEGACY)?;
        let postgres = vec![image(B, json!({})), image(A, json!({"santree": false}))];
        // Nothing is imported under a running owner.
        assert!(store.import_machines(LEGACY, &postgres).is_err());
        store.pause(LEGACY)?;
        let replica = store.import_machines(LEGACY, &postgres)?;
        assert_eq!(
            replica,
            digest(&postgres.iter().rev().cloned().collect::<Vec<_>>())?
        );
        let rust = store.transfer(LEGACY, Executor::Rust, &digest(&postgres)?, &replica)?;
        store.resume(rust, &replica)?;

        // The legacy worker of generation 1 writes nothing now.
        assert!(store.admit(LEGACY, policy_write(A), true).is_err());
        let Admission::New(run) = store.admit(rust, policy_write(A), true)? else {
            panic!()
        };
        let changed = image(A, json!({"santree": false, "awakeHold": true}));
        // Not before it is begun, never by the old owner.
        assert!(store
            .write_machines(rust, run, &[(A.into(), Some(changed.clone()))])
            .is_err());
        store.begin_effect(rust, run, policy_write(A), true)?;
        assert!(store
            .write_machines(LEGACY, run, &[(A.into(), Some(changed.clone()))])
            .is_err());
        store.write_machines(rust, run, &[(A.into(), Some(changed.clone()))])?;
        store.observe(rust, run, Observation::Applied)?;
        // A settled run writes nothing more.
        assert!(store
            .write_machines(rust, run, &[(A.into(), None)])
            .is_err());
        assert_eq!(store.machine(A)?, Some(changed.clone()));

        // The mirror: in order, no gap, no repeat.
        let journal = store.machine_journal(0, 64)?;
        assert_eq!(journal.len(), 1);
        assert!(store.ack_mirror(2, 2).is_err());
        assert!(store.ack_mirror(1, 2).is_err());
        let mut copy = postgres.clone();
        replay(&mut copy, &journal);

        // The way back waits for the mirror, then Postgres must match.
        store.pause(rust)?;
        assert!(store.machines_handback(rust).is_err());
        store.ack_mirror(1, 1)?;
        assert!(store.ack_mirror(1, 1).is_err());
        let source = store.machines_handback(rust)?;
        assert_eq!(source, digest(&copy)?);
        assert!(store
            .transfer(rust, Executor::Legacy, &source, &digest(&postgres)?)
            .is_err());
        let back = store.transfer(rust, Executor::Legacy, &source, &digest(&copy)?)?;
        store.resume(back, &source)?;
        // A late Rust worker after the transfer back is refused.
        assert!(store.admit(rust, policy_write(B), true).is_err());
        assert_eq!(back.generation, 3);
        Ok(())
    }

    /// A deletion journals as none; an image under another id, a bad id or a
    /// set naming one machine twice is refused whole.
    #[test]
    fn writes_are_checked_and_whole() -> Result<()> {
        let dir = Fixture::new("machines-checked");
        let mut store = Store::open(&dir.file())?;
        store.enroll_family(LEGACY)?;
        store.pause(LEGACY)?;
        let rows = vec![image(A, json!({})), image(B, json!({}))];
        assert!(store
            .import_machines(LEGACY, &[image(A, json!({})), image(A, json!({}))])
            .is_err());
        let sum = store.import_machines(LEGACY, &rows)?;
        let rust = store.transfer(LEGACY, Executor::Rust, &sum, &sum)?;
        store.resume(rust, &sum)?;
        let Admission::New(bad) = store.admit(rust, policy_write(A), true)? else {
            panic!()
        };
        store.begin_effect(rust, bad, policy_write(A), true)?;
        assert!(store
            .write_machines(
                rust,
                bad,
                &[(B.into(), None), (A.into(), Some(image(B, json!({}))))]
            )
            .is_err());
        // Nothing of the refused run landed, and the run may still write.
        assert_eq!(store.machines()?.len(), 2);
        assert_eq!(store.machine_journal(0, 64)?, vec![]);
        store.write_machines(rust, bad, &[(B.into(), None)])?;
        assert_eq!(store.machines()?, vec![image(A, json!({}))]);
        assert_eq!(store.machine_journal(0, 64)?, vec![(1, B.into(), None)]);
        assert_eq!(store.mirror_position()?, (0, 1));
        Ok(())
    }

    /// A run whose effect lost its answer blocks the way back until it is
    /// settled on evidence; the doubt names the step in flight, and a run
    /// that crashed between steps still says whether a write had landed.
    #[test]
    fn a_doubt_names_its_step_and_settling_it_frees_the_handoff() -> Result<()> {
        let dir = Fixture::new("machines-doubts");
        let mut store = Store::open(&dir.file())?;
        store.enroll_family(LEGACY)?;
        store.pause(LEGACY)?;
        let rows = vec![image(A, json!({})), image(B, json!({}))];
        let sum = store.import_machines(LEGACY, &rows)?;
        let rust = store.transfer(LEGACY, Executor::Rust, &sum, &sum)?;
        store.resume(rust, &sum)?;
        let step = json!({"DropToken": {"id": A}});

        // Run 1: a write, then a handed step whose answer is lost.
        let Admission::New(one) = store.admit(rust, policy_write(A), true)? else {
            panic!()
        };
        // Not before the run is begun.
        assert!(store.mark(rust, one, Some(&step), "t0", false).is_err());
        store.begin_effect(rust, one, policy_write(A), true)?;
        store.write_machines(rust, one, &[(A.into(), None)])?;
        store.mark(rust, one, Some(&step), "2026-12-18T01:00:00Z", false)?;
        // Run 2: crashed before anything was marked or written.
        let two_req = Request {
            key: "turn-2",
            ..policy_write(B)
        };
        let Admission::New(two) = store.admit(rust, two_req, true)? else {
            panic!()
        };
        store.begin_effect(rust, two, two_req, true)?;
        let doubts = store.doubts(rust)?;
        assert_eq!(doubts.len(), 2);
        assert_eq!(doubts[0].run, one);
        assert_eq!(doubts[0].step, step);
        // The journal says run 1 landed, whatever its mark says.
        assert!(doubts[0].landed);
        assert_eq!(doubts[1].step, serde_json::Value::Null);
        assert!(!doubts[1].landed);

        // The way back waits on both.
        store.pause(rust)?;
        store.ack_mirror(1, 1)?;
        let source = store.machines_handback(rust)?;
        assert!(store
            .transfer(rust, Executor::Legacy, &source, &source)
            .is_err());
        // Settled while paused, each once; then the handoff goes through.
        store.settle(rust, one, Settled::Applied)?;
        assert!(store.settle(rust, one, Settled::Applied).is_err());
        // Nothing to inspect: it may or may not have run, and says so.
        store.settle(rust, two, Settled::Unknown)?;
        assert_eq!(store.doubts(rust)?, vec![]);
        let unknown = store.unknown_runs(8)?;
        assert_eq!(unknown.len(), 1);
        assert_eq!((unknown[0].run, unknown[0].target.as_str()), (two, B));
        let back = store.transfer(rust, Executor::Legacy, &source, &source)?;
        // A stale owner settles nothing.
        assert!(store.settle(rust, one, Settled::Cancelled).is_err());
        assert_eq!(back.generation, 3);
        Ok(())
    }
}

/// A store at ownership schema 2 opens at 3: every run, its id and the
/// sequence kept, references intact, and `unknown` now a state a run takes.
#[test]
fn a_schema_2_store_opens_with_the_unknown_outcome() -> Result<()> {
    let dir = Fixture::new("schema-3");
    let mut store = Store::open(&dir.file())?;
    store.enroll_family(ORIGINAL)?;
    let Admission::New(first) = store.admit(ORIGINAL, REQUEST, true)? else {
        panic!()
    };
    store.begin_effect(ORIGINAL, first, REQUEST, true)?;
    drop(store);
    // Back to 2, as the box's store is: the old check, the old version.
    let db = rusqlite::Connection::open(dir.file())?;
    db.execute_batch(
        "PRAGMA foreign_keys=OFF;
         BEGIN;
         CREATE TABLE old(
           id INTEGER PRIMARY KEY AUTOINCREMENT,
           family TEXT NOT NULL REFERENCES owners(family),
           generation INTEGER NOT NULL, principal TEXT NOT NULL,
           operation TEXT NOT NULL, target TEXT NOT NULL,
           request_key TEXT NOT NULL,
           intent BLOB NOT NULL CHECK(length(intent)=32),
           state TEXT NOT NULL CHECK(state IN ('pending','uncertain','applied','restored','cancelled')),
           UNIQUE(principal,operation,target,request_key)) STRICT;
         INSERT INTO old SELECT * FROM runs;
         DROP TABLE runs;
         ALTER TABLE old RENAME TO runs;
         UPDATE sqlite_sequence SET seq=41 WHERE name='runs';
         CREATE UNIQUE INDEX active_target ON runs(target) WHERE state IN ('pending','uncertain');
         DELETE FROM migrations WHERE area='ownership' AND version=3;
         COMMIT;",
    )?;
    assert!(db
        .execute("UPDATE runs SET state='unknown' WHERE id=?", [first])
        .is_err());
    drop(db);
    let mut store = Store::open(&dir.file())?;
    // The run survived, still uncertain, so the handoff still waits on it.
    assert_eq!(store.uncertain(ORIGINAL, 0)?.len(), 1);
    store
        .0
        .execute("UPDATE runs SET state='unknown' WHERE id=?", [first])?;
    let next = Request {
        key: "B",
        target: "node.2",
        ..REQUEST
    };
    let Admission::New(second) = store.admit(ORIGINAL, next, true)? else {
        panic!()
    };
    assert_eq!(second, 42, "the sequence is kept: ids are never reused");
    // Opening again changes nothing.
    drop(store);
    Store::open(&dir.file())?;
    Ok(())
}
