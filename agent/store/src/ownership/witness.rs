//! Independent replay barrier on a different filesystem from the controller
//! store. An interrupted operation leaves enrollment quarantined. Only an
//! explicit reconciliation may recover it. Never reseed on startup.
use super::*;
pub mod found;
pub mod repair;
use std::{
    collections::HashMap,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
    sync::Mutex,
    time::Instant,
};

/// Writers of this process waiting for a witness, by its directory's device
/// and inode. The kernel's lock has no queue: readers that overlap would
/// keep a writer out for as long as they keep coming, and who may link is
/// read for every message of every link.
static WRITERS: Mutex<Option<HashMap<(u64, u64), usize>>> = Mutex::new(None);

struct WriterWaits((u64, u64));
impl WriterWaits {
    fn new(at: (u64, u64)) -> Self {
        let mut all = WRITERS.lock().unwrap_or_else(|e| e.into_inner());
        *all.get_or_insert_default().entry(at).or_default() += 1;
        Self(at)
    }
    fn any(at: (u64, u64)) -> bool {
        let all = WRITERS.lock().unwrap_or_else(|e| e.into_inner());
        all.as_ref().is_some_and(|w| w.contains_key(&at))
    }
}
impl Drop for WriterWaits {
    fn drop(&mut self) {
        let mut all = WRITERS.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(n) = all.as_mut().and_then(|w| w.get_mut(&self.0)) {
            *n -= 1;
            if *n == 0 {
                all.as_mut().map(|w| w.remove(&self.0));
            }
        }
    }
}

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
        // or a signed-in person would look like nobody. A write lets the
        // links' brief shared locks drain, and no new one starts meanwhile:
        // a reader stands aside while a writer of this process waits.
        // Neither waits indefinitely.
        let limit = Duration::from_millis(if shared { 2000 } else { 500 });
        let start = Instant::now();
        let at = (m.dev(), m.ino());
        let _waits = (!shared).then(|| WriterWaits::new(at));
        loop {
            if shared && WriterWaits::any(at) && start.elapsed() < limit {
                std::thread::sleep(Duration::from_millis(1));
                continue;
            }
            let tried = if shared {
                directory.try_lock_shared()
            } else {
                directory.try_lock()
            };
            match tried {
                Ok(()) => break,
                Err(fs::TryLockError::WouldBlock) if start.elapsed() < limit => {
                    std::thread::sleep(Duration::from_millis(if shared { 5 } else { 1 }));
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

    /// Readers that overlap without a gap, as a flood of links makes them:
    /// every write still gets in, well inside its limit, and the readers go on.
    #[test]
    fn a_writer_gets_in_through_a_flood_of_readers() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("witness-flood-{}", std::process::id()));
        fs::create_dir_all(&dir)?;
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
        let (stop, reads) = (AtomicBool::new(false), AtomicU64::new(0));
        let refused = std::thread::scope(|s| {
            for _ in 0..16 {
                s.spawn(|| {
                    while !stop.load(Ordering::Relaxed) {
                        let lock = Locked::open(&dir, true).expect("a reader waits its turn");
                        std::thread::sleep(Duration::from_millis(2));
                        drop(lock);
                        reads.fetch_add(1, Ordering::Relaxed);
                    }
                });
            }
            let mut refused = 0;
            for _ in 0..60 {
                std::thread::sleep(Duration::from_millis(3));
                refused += u32::from(Locked::open(&dir, false).is_err());
            }
            stop.store(true, Ordering::Relaxed);
            refused
        });
        fs::remove_dir_all(&dir)?;
        assert_eq!(refused, 0);
        assert!(reads.load(Ordering::Relaxed) > 100);
        let left = WRITERS.lock().unwrap();
        assert!(left.as_ref().is_none_or(|w| w.is_empty()));
        Ok(())
    }
}
