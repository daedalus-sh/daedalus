//! Independent replay barrier on a different filesystem from the controller
//! store. An interrupted operation leaves enrollment quarantined. Only an
//! explicit reconciliation may recover it. Never reseed on startup.
use super::*;
mod handoff;
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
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
        if shared {
            directory.try_lock_shared()?;
        } else {
            // Idle links briefly hold shared locks. Let those reads drain
            // without waiting indefinitely for another writer or recovery.
            let start = std::time::Instant::now();
            loop {
                match directory.try_lock() {
                    Ok(()) => break,
                    Err(std::fs::TryLockError::WouldBlock)
                        if start.elapsed() < std::time::Duration::from_millis(150) =>
                    {
                        std::thread::sleep(std::time::Duration::from_millis(5));
                    }
                    Err(e) => return Err(e.into()),
                }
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
        let mut stamp = [0; 32];
        File::open("/dev/urandom")?.read_exact(&mut stamp)?;
        let mut pending = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(self.path.join("pending"))?;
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

impl Store {
    /// Run once with the verified host epoch and the transferred Rust owner,
    /// before accepting any request. Neither side can be silently recreated.
    pub fn initialize_enrollment_witness(&mut self, path: &Path, f: Fence) -> Result<()> {
        let lock = Locked::open(path, false)?;
        ensure!(path.read_dir()?.next().is_none(), "existing witness");
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        check(&tx, f)?;
        tx.execute_batch(
            "CREATE TABLE enrollment_witness(
            id INTEGER PRIMARY KEY CHECK(id=1), stamp BLOB NOT NULL CHECK(length(stamp)=32)
        ) STRICT;",
        )?;
        enrollment::links::freeze(&tx)?;
        let stamp = lock.begin()?;
        tx.execute("INSERT INTO enrollment_witness VALUES(1,?)", [stamp])?;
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
