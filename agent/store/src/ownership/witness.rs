//! Independent replay barrier on a different filesystem from the controller
//! store. An interrupted operation leaves enrollment quarantined. Only an
//! explicit reconciliation may recover it. Never reseed on startup.
use super::*;
pub mod found;
pub mod repair;
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
    time::Instant,
};

/// A private controller-owned directory directly below a trusted host path.
/// Its lifetime includes the operation, including any committed refusal.
struct Locked<'a> {
    directory: File,
    path: &'a Path,
}

impl<'a> Locked<'a> {
    fn open(path: &'a Path, shared: bool) -> Result<Self> {
        let directory = OpenOptions::new()
            .read(true)
            .custom_flags(0o400000 | 0o200000)
            .open(path)?;
        let m = directory.metadata()?;
        ensure!(
            m.is_dir()
                && m.mode() & 0o7777 == 0o700
                && m.uid() == fs::metadata("/proc/self")?.uid(),
            "untrusted witness directory"
        );
        // Wait out the other side for a moment. A read waits longer than a
        // writer usually holds the lock (a machine's report, once a minute),
        // or a signed-in person would look like nobody. A write lets idle
        // links' brief shared locks drain. Neither waits indefinitely.
        let limit = Duration::from_millis(if shared { 2000 } else { 150 });
        let start = Instant::now();
        loop {
            let tried = if shared {
                directory.try_lock_shared()
            } else {
                directory.try_lock()
            };
            match tried {
                Ok(()) => break,
                Err(fs::TryLockError::WouldBlock) if start.elapsed() < limit => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(e) => return Err(e.into()),
            }
        }
        Ok(Self { directory, path })
    }
    fn current(&self) -> Result<[u8; 32]> {
        ensure!(
            !self.path.join("pending").try_exists()?,
            "reconciliation required"
        );
        let mut file = OpenOptions::new()
            .read(true)
            .custom_flags(0o400000 | 0o4000)
            .open(self.path.join("current"))?;
        let m = file.metadata()?;
        ensure!(
            m.is_file()
                && m.nlink() == 1
                && m.uid() == self.directory.metadata()?.uid()
                && m.mode() & 0o7777 == 0o600
                && m.len() == 32,
            "invalid witness"
        );
        let mut stamp = [0; 32];
        file.read_exact(&mut stamp)?;
        Ok(stamp)
    }

    fn begin(&self) -> Result<[u8; 32]> {
        self.pending(OpenOptions::new().create_new(true))
    }
    fn pending(&self, how: &mut OpenOptions) -> Result<[u8; 32]> {
        let mut stamp = [0; 32];
        File::open("/dev/urandom")?.read_exact(&mut stamp)?;
        let mut pending = how
            .write(true)
            .mode(0o600)
            .custom_flags(0o400000)
            .open(self.path.join("pending"))?;
        pending.set_permissions(fs::Permissions::from_mode(0o600))?;
        pending.write_all(&stamp)?;
        pending.sync_all()?;
        self.directory.sync_all()?;
        Ok(stamp)
    }
    fn publish(&self) -> Result<()> {
        fs::rename(self.path.join("pending"), self.path.join("current"))?;
        self.directory.sync_all()?;
        Ok(())
    }
}

fn check(db: &Connection, f: Fence) -> Result<()> {
    ensure!(
        f.family == enrollment::FAMILY && f.executor == Executor::Rust,
        "wrong owner"
    );
    require(db, f, false)
}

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
    pub fn initialize_enrollment_witness(&mut self, path: &Path, f: Fence) -> Result<()> {
        let lock = Locked::open(path, false)?;
        ensure!(path.read_dir()?.next().is_none(), "existing witness");
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        check(&tx, f)?;
        install(&tx, lock.begin()?)?;
        tx.commit()?;
        lock.publish()
    }

    fn lock_enrollment<'a>(
        &self,
        path: &'a Path,
        f: Fence,
        shared: bool,
    ) -> Result<(Locked<'a>, [u8; 32])> {
        let lock = Locked::open(path, shared)?;
        let old = lock.current()?;
        check(&self.0, f)?;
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
        f: Fence,
        action: impl FnOnce(&mut Store) -> Result<T>,
    ) -> Result<T> {
        let (_lock, _) = self.lock_enrollment(path, f, true)?;
        action(self)
    }

    /// Hold the host authority read lock around this whole call. Refusal can
    /// spend a challenge too, so advance even when the operation returns Err.
    /// No SQLite transaction spans the operation. Panic or power loss leaves
    /// the pending file in place until explicit recovery.
    pub fn witnessed_enrollment<T>(
        &mut self,
        path: &Path,
        f: Fence,
        action: impl FnOnce(&mut Store) -> Result<T>,
    ) -> Result<T> {
        let (lock, old) = self.lock_enrollment(path, f, false)?;
        let next = lock.begin()?;
        let result = action(self);
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        check(&tx, f)?;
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
