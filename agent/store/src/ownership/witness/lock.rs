//! The witness's directory on Linux and macOS: its owner and modes checked, never
//! through a link, locked while it is used.
use anyhow::{ensure, Result};
use rustix::fs::OFlags;
use std::{
    collections::HashMap,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
    path::Path,
    sync::Mutex,
    time::{Duration, Instant},
};

fn flags(f: OFlags) -> i32 {
    f.bits() as i32
}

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
pub(super) struct Locked<'a> {
    directory: File,
    path: &'a Path,
}

impl<'a> Locked<'a> {
    pub(super) fn open(path: &'a Path, shared: bool) -> Result<Self> {
        let directory = OpenOptions::new()
            .read(true)
            .custom_flags(flags(OFlags::NOFOLLOW | OFlags::DIRECTORY))
            .open(path)?;
        let m = directory.metadata()?;
        ensure!(
            m.is_dir()
                && m.mode() & 0o7777 == 0o700
                && m.uid() == rustix::process::geteuid().as_raw(),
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
    pub(super) fn current(&self) -> Result<[u8; 32]> {
        ensure!(
            !self.path.join("pending").try_exists()?,
            "reconciliation required"
        );
        let mut file = OpenOptions::new()
            .read(true)
            .custom_flags(flags(OFlags::NOFOLLOW | OFlags::NONBLOCK))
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

    pub(super) fn begin(&self) -> Result<[u8; 32]> {
        self.pending(OpenOptions::new().create_new(true))
    }
    pub(super) fn pending(&self, how: &mut OpenOptions) -> Result<[u8; 32]> {
        let mut stamp = [0; 32];
        File::open("/dev/urandom")?.read_exact(&mut stamp)?;
        let mut pending = how
            .write(true)
            .mode(0o600)
            .custom_flags(flags(OFlags::NOFOLLOW))
            .open(self.path.join("pending"))?;
        pending.set_permissions(fs::Permissions::from_mode(0o600))?;
        pending.write_all(&stamp)?;
        pending.sync_all()?;
        self.directory.sync_all()?;
        Ok(stamp)
    }
    pub(super) fn publish(&self) -> Result<()> {
        fs::rename(self.path.join("pending"), self.path.join("current"))?;
        self.directory.sync_all()?;
        Ok(())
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
        let _ = fs::remove_dir_all(&dir);
        assert_eq!(refused, 0);
        assert!(reads.load(Ordering::Relaxed) > 100);
        let left = WRITERS.lock().unwrap();
        assert!(left.as_ref().is_none_or(|w| w.is_empty()));
        Ok(())
    }
}
