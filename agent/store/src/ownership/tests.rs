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
const RUNNERS: &str = "runners";
fn start(store: &mut Store) -> Result<bool> {
    store.begin_family(RUNNERS, |tx| {
        tx.execute(
            "INSERT INTO migrations(area,version) VALUES('runners',1)",
            [],
        )?;
        Ok(())
    })
}
const REQUEST: Request = Request {
    principal: "alice",
    operation: "runner.start",
    target: "node.1",
    key: "A",
    intent: &[1; 32],
};

#[test]
fn restarts_never_reissue_effects() -> Result<()> {
    let dir = Fixture::new("restarts");
    let open = || Store::open(&dir.file());
    let mut store = open()?;
    assert!(store.admit(RUNNERS, REQUEST, true).is_err());
    assert!(start(&mut store)?);
    assert!(!start(&mut store)?);
    let Admission::New(id) = store.admit(RUNNERS, REQUEST, true)? else {
        panic!()
    };
    drop(store);
    let mut store = open()?;
    assert_eq!(
        store.admit(RUNNERS, REQUEST, true)?,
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
        assert!(store.admit(RUNNERS, changed, true).is_err());
        assert!(store.begin_effect(RUNNERS, id, changed, true).is_err());
    }
    assert!(store.admit(RUNNERS, REQUEST, false).is_err());
    assert!(store.begin_effect(RUNNERS, id, REQUEST, false).is_err());
    store.begin_effect(RUNNERS, id, REQUEST, true)?;
    // Simulated executor ran, reply lost. Crash, then retry.
    drop(store);
    let mut store = open()?;
    assert_eq!(
        store.uncertain(RUNNERS, 0)?,
        vec![(id, "runner.start".to_string(), "node.1".to_string())]
    );
    assert!(store.begin_effect(RUNNERS, id, REQUEST, true).is_err());
    assert_eq!(
        store.admit(RUNNERS, REQUEST, true)?,
        Admission::Existing(id)
    );
    store.observe(RUNNERS, id, Observation::Applied)?;
    assert!(store.observe(RUNNERS, id, Observation::Applied).is_err());
    let next = Request {
        key: "B",
        ..REQUEST
    };
    assert!(matches!(
        store.admit(RUNNERS, next, true)?,
        Admission::New(_)
    ));
    Ok(())
}

#[test]
fn no_work_on_missing_locked_or_full_store() -> Result<()> {
    let dir = Fixture::new("faults");
    assert!(Store::open(&dir.0.join("missing/core.sqlite")).is_err());
    let mut store = Store::open(&dir.file())?;
    start(&mut store)?;
    let mut other = Store::open(&dir.file())?;
    other.0.busy_timeout(Duration::ZERO)?;
    let lock = store
        .0
        .transaction_with_behavior(TransactionBehavior::Immediate)?;
    assert!(other.admit(RUNNERS, REQUEST, true).is_err());
    lock.rollback()?;
    let pages: i64 = other
        .0
        .pragma_query_value(None, "page_count", |r| r.get(0))?;
    other.0.pragma_update(None, "max_page_count", pages)?;
    let mut full = false;
    for i in 0..1000 {
        let target = format!("node.{i}");
        if let Err(e) = other.admit(
            RUNNERS,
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
    start(&mut store)?;
    let Admission::New(id) = store.admit(RUNNERS, REQUEST, true)? else {
        panic!()
    };
    drop(store);
    let mut worker = Store::open(&dir.file())?;
    let mut recovery = Store::open(&dir.file())?;
    assert_eq!(
        recovery.pending(RUNNERS, 0)?,
        [(id, REQUEST.operation.into(), REQUEST.target.into())]
    );
    assert!(recovery.pending(RUNNERS, id)?.is_empty());
    assert!(recovery.uncertain(RUNNERS, 0)?.is_empty());
    assert!(recovery.pending("other", 0).is_err());
    assert!(recovery.cancel_pending("other", id, true).is_err());
    assert!(recovery.cancel_pending(RUNNERS, id, false).is_err());
    recovery.cancel_pending(RUNNERS, id, true)?;
    assert!(worker.begin_effect(RUNNERS, id, REQUEST, true).is_err());
    let retry = Request {
        key: "new",
        ..REQUEST
    };
    let Admission::New(next) = worker.admit(RUNNERS, retry, true)? else {
        panic!()
    };
    worker.begin_effect(RUNNERS, next, retry, true)?;
    assert!(recovery.cancel_pending(RUNNERS, next, true).is_err());
    assert!(recovery.pending(RUNNERS, 0)?.is_empty());
    assert_eq!(recovery.uncertain(RUNNERS, 0)?[0].0, next);
    Ok(())
}

mod machine_registry {
    use super::super::machines::{Image, Settled, FAMILY};
    use super::*;
    use serde_json::json;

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
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }
    /// One policy write: only by a begun run that has not settled.
    #[test]
    fn a_write_needs_a_begun_run() -> Result<()> {
        let dir = Fixture::new("machines");
        let mut store = Store::open(&dir.file())?;
        assert!(store.machines().is_err());
        assert!(store.admit(FAMILY, policy_write(A), true).is_err());
        store.stage_machines(&[image(B, json!({})), image(A, json!({"santree": false}))])?;
        assert!(store.begin_machines().is_err(), "it started once");
        let Admission::New(run) = store.admit(FAMILY, policy_write(A), true)? else {
            panic!()
        };
        let changed = image(A, json!({"santree": false, "awakeHold": true}));
        let write = [(A.to_owned(), Some(changed.clone()))];
        assert!(store.write_machines(run, &write).is_err());
        store.begin_effect(FAMILY, run, policy_write(A), true)?;
        store.write_machines(run, &write)?;
        store.observe(FAMILY, run, Observation::Applied)?;
        assert!(store.write_machines(run, &[(A.into(), None)]).is_err());
        assert_eq!(store.machine(A)?, Some(changed.clone()));
        assert_eq!(
            store.machine_journal(0, 64)?,
            vec![(1, A.to_owned(), Some(changed))]
        );
        Ok(())
    }

    /// A deletion journals as none; an image under another id is refused whole.
    #[test]
    fn writes_are_checked_and_whole() -> Result<()> {
        let dir = Fixture::new("machines-checked");
        let mut store = Store::open(&dir.file())?;
        store.stage_machines(&[image(A, json!({})), image(B, json!({}))])?;
        let Admission::New(bad) = store.admit(FAMILY, policy_write(A), true)? else {
            panic!()
        };
        store.begin_effect(FAMILY, bad, policy_write(A), true)?;
        assert!(store
            .write_machines(
                bad,
                &[(B.into(), None), (A.into(), Some(image(B, json!({}))))]
            )
            .is_err());
        // Nothing of the refused run landed, and the run may still write.
        assert_eq!(store.machines()?.len(), 2);
        assert_eq!(store.machine_journal(0, 64)?, vec![]);
        store.write_machines(bad, &[(B.into(), None)])?;
        assert_eq!(store.machines()?, vec![image(A, json!({}))]);
        assert_eq!(store.machine_journal(0, 64)?, vec![(1, B.into(), None)]);
        Ok(())
    }

    /// A run whose effect lost its answer stays in doubt until it is settled on
    /// evidence; the doubt names the step in flight, and a run
    /// that crashed between steps still says whether a write had landed.
    #[test]
    fn a_doubt_names_its_step_and_is_settled_once() -> Result<()> {
        let dir = Fixture::new("machines-doubts");
        let mut store = Store::open(&dir.file())?;
        store.stage_machines(&[image(A, json!({})), image(B, json!({}))])?;
        let step = json!({"SetRevoked": {"id": A}});

        // Run 1: a write, then a handed step whose answer is lost.
        let Admission::New(one) = store.admit(FAMILY, policy_write(A), true)? else {
            panic!()
        };
        // Not before the run is begun.
        assert!(store.mark(one, Some(&step), "t0", false).is_err());
        store.begin_effect(FAMILY, one, policy_write(A), true)?;
        store.write_machines(one, &[(A.into(), None)])?;
        store.mark(one, Some(&step), "2026-12-18T01:00:00Z", false)?;
        // Run 2: crashed before anything was marked or written.
        let two_req = Request {
            key: "turn-2",
            ..policy_write(B)
        };
        let Admission::New(two) = store.admit(FAMILY, two_req, true)? else {
            panic!()
        };
        store.begin_effect(FAMILY, two, two_req, true)?;
        let doubts = store.doubts()?;
        assert_eq!(doubts.len(), 2);
        assert_eq!(doubts[0].run, one);
        assert_eq!(doubts[0].step, step);
        // The journal says run 1 landed, whatever its mark says.
        assert!(doubts[0].landed);
        assert_eq!(doubts[1].step, serde_json::Value::Null);
        assert!(!doubts[1].landed);

        store.settle(one, Settled::Applied)?;
        assert!(store.settle(one, Settled::Applied).is_err());
        // Nothing to inspect: it may or may not have run, and says so.
        store.settle(two, Settled::Unknown)?;
        assert_eq!(store.doubts()?, vec![]);
        let unknown = store.unknown_runs(8)?;
        assert_eq!(unknown.len(), 1);
        assert_eq!((unknown[0].run, unknown[0].target.as_str()), (two, B));
        Ok(())
    }
}
