//! Independent replay barrier on a different filesystem from the controller
//! store. An interrupted operation leaves enrollment quarantined. Only an
//! explicit reconciliation may recover it. Never reseed on startup.
use super::*;
pub mod found;
pub mod repair;
use lock::Locked;
use std::fs::OpenOptions;

#[cfg_attr(not(target_os = "linux"), path = "witness/no_lock.rs")]
mod lock;

/// The store's half of the witness, holding `stamp`.
fn install(tx: &Connection, stamp: [u8; 32]) -> Result<()> {
    tx.execute_batch(
        "CREATE TABLE enrollment_witness(
            id INTEGER PRIMARY KEY CHECK(id=1), stamp BLOB NOT NULL CHECK(length(stamp)=32)
        ) STRICT;",
    )?;
    enrollment::links::freeze(tx)?;
    tx.execute("INSERT INTO enrollment_witness VALUES(1,?)", [stamp])?;
    Ok(())
}

impl Store {
    /// For tests: a witness over rows staged by `enrollment/staging.rs`. A new
    /// site gets both halves from `found_site`.
    #[cfg(any(test, feature = "testing"))]
    pub fn initialize_enrollment_witness(&mut self, path: &Path, epoch: &str) -> Result<()> {
        let lock = Locked::open(path, false)?;
        ensure!(path.read_dir()?.next().is_none(), "existing witness");
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        enrollment::active(&tx, epoch)?;
        install(&tx, lock.begin()?)?;
        tx.commit()?;
        lock.publish()
    }

    fn lock_enrollment<'a>(
        &self,
        path: &'a Path,
        epoch: &str,
        shared: bool,
    ) -> Result<(Locked<'a>, [u8; 32])> {
        let lock = Locked::open(path, shared)?;
        let old = lock.current()?;
        enrollment::active(&self.0, epoch)?;
        ensure!(
            self.0.query_row(
                "SELECT EXISTS(SELECT 1 FROM enrollment_witness WHERE id=1 AND stamp=?)",
                [old],
                |r| r.get::<_, bool>(0)
            )?,
            "restored enrollment state"
        );
        Ok((lock, old))
    }

    pub fn has_enrollment_witness(&self) -> Result<bool> {
        Ok(self.0.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='enrollment_witness')",
            [],
            |r| r.get(0),
        )?)
    }

    /// Session lookup may touch last_seen or mark an already idle session
    /// expired. Neither can revive a grant by restoring an older snapshot.
    pub fn with_current_sessions<T>(
        &mut self,
        path: &Path,
        epoch: &str,
        action: impl FnOnce(&mut Store) -> Result<T>,
    ) -> Result<T> {
        let (_lock, _) = self.lock_enrollment(path, epoch, true)?;
        action(self)
    }

    /// Hold the host authority read lock around this whole call. Refusal can
    /// spend a challenge too, so advance even when the operation returns Err.
    /// No SQLite transaction spans the operation. Panic or power loss leaves
    /// the pending file in place until explicit recovery.
    pub fn witnessed_enrollment<T>(
        &mut self,
        path: &Path,
        epoch: &str,
        action: impl FnOnce(&mut Store) -> Result<T>,
    ) -> Result<T> {
        let (lock, old) = self.lock_enrollment(path, epoch, false)?;
        let next = lock.begin()?;
        let result = action(self);
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        enrollment::active(&tx, epoch)?;
        ensure!(
            tx.execute(
                "UPDATE enrollment_witness SET stamp=? WHERE id=1 AND stamp=?",
                params![next, old]
            )? == 1,
            "enrollment state changed"
        );
        tx.commit()?;
        lock.publish()?;
        result
    }
}
