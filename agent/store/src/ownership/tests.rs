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
