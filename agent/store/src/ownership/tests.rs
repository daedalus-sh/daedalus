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
    /// The tunnel is the enrollment record's word: unknown without one, held
    /// while the row stands, released once the cleanup removed it.
    #[test]
    fn a_machine_s_tunnel_is_enrollment_s_record() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("tunnel-{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        let store = Store::open(&dir.join("core.sqlite"))?;
        assert_eq!(store.enrollment_tunnel(A)?, None);
        store.0.execute_batch(include_str!("enrollment.sql"))?;
        store.0.execute(
            "INSERT INTO enrollment_tunnels VALUES(?,7,'192.0.2.7',1)",
            [A],
        )?;
        assert_eq!(store.enrollment_tunnel(A)?, Some(true));
        assert_eq!(store.enrollment_tunnel(B)?, Some(false));
        store.0.execute("DELETE FROM enrollment_tunnels", [])?;
        assert_eq!(store.enrollment_tunnel(A)?, Some(false));
        assert!(store.enrollment_tunnel("x' OR 1").is_err());
        std::fs::remove_dir_all(&dir)?;
        Ok(())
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
        let step = json!({"SetRevoked": {"id": A}});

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
        // Node's own record of a write is nothing to re-issue.
        store.0.execute(
            "UPDATE runs SET operation='machines.write.observed' WHERE id=?",
            [two],
        )?;
        assert_eq!(store.unknown_runs(8)?, vec![]);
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
