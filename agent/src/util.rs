//! Small helpers the agent's threads share.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub use daedalus_core::util::{wire_name, LockExt, Shutdown};

/// Start a named worker thread with a clone of the shared state and of the
/// stop, the way every worker of the service starts.
pub fn spawn_worker<S: Send + Sync + ?Sized + 'static>(
    name: &str,
    shared: &Arc<S>,
    stop: &Shutdown,
    work: impl FnOnce(Arc<S>, Shutdown) + Send + 'static,
) -> std::io::Result<std::thread::JoinHandle<()>> {
    let (shared, stop) = (Arc::clone(shared), stop.clone());
    std::thread::Builder::new()
        .name(name.into())
        .spawn(move || work(shared, stop))
}

/// Something bound now or later — a socket, a port — that must not stop
/// the service when it cannot be had: `bind` is tried at once and then
/// every `every` until it gives one (it logs its own failures), which is
/// held until this is dropped.
pub struct Rebinding<T> {
    held: Arc<Mutex<Option<T>>>,
    since: Arc<Mutex<Option<std::time::Instant>>>,
    stop: Shutdown,
}

impl<T: Send + 'static> Rebinding<T> {
    pub fn start(
        name: &str,
        every: Duration,
        mut bind: impl FnMut() -> Option<T> + Send + 'static,
    ) -> Self {
        let me = Self {
            held: Arc::new(Mutex::new(None)),
            since: Arc::new(Mutex::new(None)),
            stop: Shutdown::new(),
        };
        let (held, since, stop) = (Arc::clone(&me.held), Arc::clone(&me.since), me.stop.clone());
        let mut take = move || match bind() {
            Some(t) => {
                *held.lock_ok() = Some(t);
                *since.lock_ok() = Some(std::time::Instant::now());
                true
            }
            None => false,
        };
        if !take() {
            let _ = std::thread::Builder::new()
                .name(name.into())
                .spawn(move || {
                    while !stop.wait(every) {
                        if take() {
                            return;
                        }
                    }
                });
        }
        me
    }

    /// How long it has been held; None while it is not.
    pub fn up_for(&self) -> Option<Duration> {
        self.since.lock_ok().map(|t| t.elapsed())
    }
}

impl<T> Drop for Rebinding<T> {
    fn drop(&mut self) {
        self.stop.stop();
        drop(self.held.lock_ok().take());
    }
}

/// Who may read a file `write_atomic` writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// Whatever the directory and the umask give.
    Inherit,
    /// This unix mode, whatever the umask took off; Windows inherits the
    /// directory's ACL.
    Mode(u32),
    /// The owner alone: 0600 on unix; on Windows an explicit, protected
    /// ACL — SYSTEM and Administrators, nothing inherited — set as the
    /// file is created, never after (`os::create_private`).
    Private,
}

/// Replace `path` with `bytes` so a reader — or a crash, or a power cut —
/// sees the old file or the new one, never a torn one: written to a
/// temporary file beside it that did not exist before (so a planted
/// symlink or a file someone else opened is never written through),
/// flushed to disk, renamed over it, and on unix the directory flushed
/// too. Every file the agent writes goes through here.
pub fn write_atomic(path: &Path, bytes: &[u8], access: Access) -> std::io::Result<()> {
    use std::io::Write;
    let dir = path
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let tmp = dir.join(format!(".{name}.{}.tmp", std::process::id()));
    // One of ours from a run that died mid-write; `create_new` below
    // refuses whatever is there, ours or not.
    let _ = std::fs::remove_file(&tmp);
    let written = (|| {
        let mut f = match access {
            Access::Private => crate::os::create_private(&tmp)?,
            Access::Inherit | Access::Mode(_) => {
                let mut opts = std::fs::OpenOptions::new();
                opts.write(true).create_new(true);
                #[cfg(unix)]
                if let Access::Mode(m) = access {
                    use std::os::unix::fs::OpenOptionsExt;
                    opts.mode(m);
                }
                opts.open(&tmp)?
            }
        };
        let (one, two) = bytes.split_at(bytes.len() / 2);
        f.write_all(one)?;
        power_cut();
        f.write_all(two)?;
        power_cut();
        #[cfg(unix)]
        if let Access::Mode(m) = access {
            use std::os::unix::fs::PermissionsExt;
            f.set_permissions(std::fs::Permissions::from_mode(m))?;
        }
        f.sync_all()?;
        drop(f);
        power_cut();
        std::fs::rename(&tmp, path)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    written?;
    power_cut();
    #[cfg(unix)]
    if let Ok(d) = std::fs::File::open(dir) {
        let _ = d.sync_all();
    }
    Ok(())
}

/// Between two steps of `write_atomic`, or of an update's files, where a power cut can come.
#[cfg(not(test))]
pub(crate) fn power_cut() {}
/// A test's process ends here, at once, the n-th time it passes by
/// (`CUT_AT`; 0, never).
#[cfg(test)]
pub(crate) fn power_cut() {
    use std::sync::atomic::Ordering;
    if CUT_AT.load(Ordering::Relaxed) > 0 && CUT_AT.fetch_sub(1, Ordering::Relaxed) == 1 {
        std::process::abort();
    }
}
#[cfg(test)]
pub static CUT_AT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// A fingerprint as the menu shows it: the first two groups and the last —
/// `f876:e2c7…8029`. Anything else goes through `short`.
pub fn short_fingerprint(fp: &str) -> String {
    let groups: Vec<&str> = fp.split(':').collect();
    if groups.len() < 4 || groups.iter().any(|g| g.is_empty()) {
        return short(fp);
    }
    format!("{}:{}…{}", groups[0], groups[1], groups[groups.len() - 1])
}

/// The menu's rule for a long value: past `SHORT_MAX` characters, the first
/// `SHORT_HEAD`, an ellipsis, and the last `SHORT_TAIL`. The whole value is
/// in the item's submenu, with Copy.
pub fn short(value: &str) -> String {
    let n = value.chars().count();
    if n <= SHORT_MAX {
        return value.to_string();
    }
    let head: String = value.chars().take(SHORT_HEAD).collect();
    let tail: String = value.chars().skip(n - SHORT_TAIL).collect();
    format!("{head}…{tail}")
}

pub const SHORT_MAX: usize = 28;
pub const SHORT_HEAD: usize = 18;
pub const SHORT_TAIL: usize = 8;

/// A request id — a session verb's, a residency verb's, a root run's:
/// sixteen lowercase hex characters from the OS's randomness.
pub fn mint_id() -> String {
    let mut b = [0u8; 8];
    rand_core::RngCore::fill_bytes(&mut rand_core::OsRng, &mut b);
    hex::encode(b)
}

/// A record id — a build's, a deployment's: a UUID v4 from the OS's
/// randomness, lowercase 8-4-4-4-12, the shape PostgreSQL's `uuid` column
/// and every build reader require. Never `mint_id` for a stored record.
pub fn mint_uuid() -> String {
    let mut b = [0u8; 16];
    rand_core::RngCore::fill_bytes(&mut rand_core::OsRng, &mut b);
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h = hex::encode(b);
    format!(
        "{}-{}-{}-{}-{}",
        &h[..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..]
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shortening_rule() {
        assert_eq!(
            short_fingerprint(
                "f876:e2c7:1a0b:2c3d:4e5f:6a7b:8c9d:0e1f:2a3b:4c5d:6e7f:8a9b:0c1d:2e3f:4a5b:8029"
            ),
            "f876:e2c7…8029"
        );
        assert_eq!(short("box.lan:7788"), "box.lan:7788");
        let exactly = "a".repeat(SHORT_MAX);
        assert_eq!(short(&exactly), exactly);
        let long = "averyveryverylonghostname.example.org:51820";
        let s = short(long);
        assert_eq!(s, "averyveryverylongh…rg:51820");
        assert_eq!(s.chars().count(), SHORT_HEAD + 1 + SHORT_TAIL);
        // Not a fingerprint: the general rule.
        assert_eq!(short_fingerprint("abc"), "abc");
        // Characters, never bytes: no panic on a multi-byte one.
        assert_eq!(short(&"é".repeat(40)).chars().count(), 27);
    }

    #[test]
    fn a_record_id_is_a_lowercase_uuid_v4_and_a_request_id_is_not() {
        let id = mint_uuid();
        assert_eq!(id.len(), 36);
        assert_eq!(id.as_bytes()[14], b'4', "version nibble: {id}");
        assert!(
            matches!(id.as_bytes()[19], b'8' | b'9' | b'a' | b'b'),
            "variant: {id}"
        );
        assert!(id
            .bytes()
            .enumerate()
            .all(|(i, b)| if matches!(i, 8 | 13 | 18 | 23) {
                b == b'-'
            } else {
                matches!(b, b'0'..=b'9' | b'a'..=b'f')
            }));
        assert_ne!(id, mint_uuid());
        assert_eq!(mint_id().len(), 16);
    }

    #[test]
    fn a_stop_reaches_a_waiter_at_once_and_a_nudge_only_those_who_asked() {
        let stop = Shutdown::new();
        assert!(!stop.wait(Duration::ZERO));
        let waiter = {
            let stop = stop.clone();
            std::thread::spawn(move || {
                let t = std::time::Instant::now();
                (stop.wait(Duration::from_secs(30)), t.elapsed())
            })
        };
        let nudged = {
            let stop = stop.clone();
            std::thread::spawn(move || stop.wait_nudged(stop.nudges(), Duration::from_secs(30)))
        };
        std::thread::sleep(Duration::from_millis(50));
        stop.nudge();
        assert!(!nudged.join().unwrap(), "a nudge is not a stop");
        std::thread::sleep(Duration::from_millis(50));
        assert!(!waiter.is_finished(), "a plain wait ignores nudges");
        stop.stop();
        let (stopped, took) = waiter.join().unwrap();
        assert!(stopped && took < Duration::from_secs(1), "{took:?}");
        assert!(stop.is_stopped() && stop.wait(Duration::from_secs(30)));
    }

    #[test]
    fn an_atomic_write_replaces_the_file_whole_and_leaves_no_temporary() {
        let dir = std::env::temp_dir().join(format!("daedalus-atomic-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("state.json");
        write_atomic(&p, b"one", Access::Inherit).unwrap();
        write_atomic(&p, b"two", Access::Private).unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), b"two");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let m = std::fs::metadata(&p).unwrap().permissions().mode() & 0o777;
            assert_eq!(m, 0o600);
        }
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A symlink planted where a private file goes is replaced, never
    /// written through, and the file is 0600 whatever the umask.
    #[cfg(unix)]
    #[test]
    fn a_private_write_never_follows_a_planted_link() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("daedalus-plant-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let victim = dir.join("victim");
        std::fs::write(&victim, b"untouched").unwrap();
        let key = dir.join("identity.key");
        std::os::unix::fs::symlink(&victim, &key).unwrap();
        write_atomic(&key, b"secret", Access::Private).unwrap();
        assert_eq!(std::fs::read(&victim).unwrap(), b"untouched");
        let m = std::fs::symlink_metadata(&key).unwrap();
        assert!(m.file_type().is_file());
        assert_eq!(m.permissions().mode() & 0o777, 0o600);
        // A key others could read is refused.
        std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(crate::os::ensure_private(&key).is_err());
        std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert!(crate::os::ensure_private(&key).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
