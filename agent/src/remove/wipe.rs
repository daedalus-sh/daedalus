//! Taking a file or a folder of ours away, and nothing beside it.
//!
//! A link is never followed: a link is removed, or left, as a link. A disk or
//! a folder of a person's that is mounted inside is not ours, so then the
//! whole folder stays and it is said where it is.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::Instant;

/// Why something stays, for a person.
#[derive(Clone, Debug, PartialEq)]
pub enum Why {
    /// It is not ours: it stays, and it is said where it is.
    Theirs(String),
    /// It is ours and could not be removed.
    Failed(String),
}

impl Why {
    pub fn words(self) -> String {
        match self {
            Self::Theirs(why) | Self::Failed(why) => why,
        }
    }
}

fn failed(e: std::io::Error) -> Why {
    Why::Failed(e.to_string())
}

fn a_link() -> Why {
    Why::Theirs("it is a link to somewhere else, which Daedalus did not make".into())
}

/// Whether `path` has a name of `names`, where `*` is anything.
pub fn named(name: &str, names: &[&str]) -> bool {
    names.iter().any(|n| {
        let (from, rest) = n.split_once('*').unwrap_or((n, ""));
        if from.len() == n.len() {
            return name == *n;
        }
        let Some(mut left) = name.strip_prefix(from) else {
            return false;
        };
        let (parts, to) = rest.rsplit_once('*').unwrap_or(("", rest));
        for part in parts.split('*') {
            match left.find(part) {
                Some(at) => left = &left[at + part.len()..],
                None => return false,
            }
        }
        left.ends_with(to)
    })
}

/// The first link on the way from `base` (not it) down to `path` (not it).
/// `path` as text, below `base`: nothing of it is resolved.
pub fn link_on_the_way(base: &Path, path: &Path) -> Option<PathBuf> {
    let below = path.strip_prefix(base).ok()?;
    let mut at = base.to_path_buf();
    let mut parts = below.components().peekable();
    while let Some(part) = parts.next() {
        at.push(part);
        if parts.peek().is_some() && is_link(&at) {
            return Some(at);
        }
    }
    None
}

pub fn is_link(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink())
}

/// Something is at `path`, a link that leads nowhere too.
pub fn there(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok()
}

/// What is mounted at `path` or inside it, if anything.
fn mounted(path: &Path) -> Option<PathBuf> {
    #[cfg(target_os = "linux")]
    {
        let text = std::fs::read_to_string("/proc/self/mountinfo").unwrap_or_default();
        mounted_in(&text, path)
    }
    #[cfg(all(unix, not(target_os = "linux")))]
    {
        use std::os::unix::fs::MetadataExt;
        fn other(at: &Path, disk: u64) -> Option<PathBuf> {
            let m = std::fs::symlink_metadata(at).ok()?;
            if m.dev() != disk {
                return Some(at.into());
            }
            if !m.is_dir() {
                return None;
            }
            let all = std::fs::read_dir(at).ok()?;
            all.flatten().find_map(|e| other(&e.path(), disk))
        }
        let disk = std::fs::symlink_metadata(path.parent()?).ok()?.dev();
        other(path, disk)
    }
    #[cfg(windows)]
    {
        // A disk mounted in a folder is a link there, which is not followed.
        let _ = path;
        None
    }
}

/// The same from the text of /proc/self/mountinfo, where a bind mount of the
/// same disk is too.
#[cfg(target_os = "linux")]
pub fn mounted_in(mountinfo: &str, path: &Path) -> Option<PathBuf> {
    let all = crate::telemetry::parse::linux_sys::mountinfo(mountinfo);
    let mut points = all.into_iter().map(|m| PathBuf::from(m.mount_point));
    points.find(|p| p.starts_with(path))
}

/// `path` gone, whatever is in it. Not there is gone.
pub fn all(path: &Path) -> Result<(), Why> {
    let meta = match std::fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(failed(e)),
    };
    if meta.file_type().is_symlink() {
        return Err(a_link());
    }
    if !meta.is_dir() {
        return file(path);
    }
    if let Some(at) = mounted(path) {
        return Err(Why::Failed(format!(
            "another disk or folder is mounted at {}",
            at.display()
        )));
    }
    // By open folders, never by name: a link put there meanwhile is removed,
    // not followed.
    match std::fs::remove_dir_all(path) {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(failed(e)),
        _ => Ok(()),
    }
}

/// One file or one link gone, never a folder.
pub fn file(path: &Path) -> Result<(), Why> {
    match std::fs::symlink_metadata(path) {
        Ok(m) if m.is_dir() => Err(Why::Theirs(
            "it is a folder, which Daedalus did not make".into(),
        )),
        _ => match std::fs::remove_file(path) {
            Err(e) if e.kind() != ErrorKind::NotFound => Err(failed(e)),
            _ => Ok(()),
        },
    }
}

/// A folder gone if nothing is in it; the names of what is, otherwise.
pub fn empty(path: &Path) -> Result<Vec<String>, Why> {
    if is_link(path) {
        return Err(a_link());
    }
    let mut inside: Vec<String> = match std::fs::read_dir(path) {
        Ok(all) => all
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect(),
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(failed(e)),
    };
    if inside.is_empty() {
        if let Some(at) = mounted(path) {
            return Err(Why::Failed(format!(
                "something is mounted at {}",
                at.display()
            )));
        }
        return match std::fs::remove_dir(path) {
            Err(e) if e.kind() != ErrorKind::NotFound => Err(failed(e)),
            _ => Ok(vec![]),
        };
    }
    inside.sort();
    Ok(inside)
}

/// The room `path` takes on its disk, no link followed, and whether all of it
/// was counted: at `until` the count stops.
pub fn size(path: &Path, until: Option<Instant>) -> (u64, bool) {
    let Ok(m) = std::fs::symlink_metadata(path) else {
        return (0, true);
    };
    #[cfg(unix)]
    let own = std::os::unix::fs::MetadataExt::blocks(&m) * 512;
    #[cfg(not(unix))]
    let own = m.len();
    if !m.is_dir() {
        return (own, true);
    }
    let mut all = own;
    for e in std::fs::read_dir(path).into_iter().flatten().flatten() {
        if until.is_some_and(|t| Instant::now() >= t) {
            return (all, false);
        }
        let (bytes, whole) = size(&e.path(), until);
        all += bytes;
        if !whole {
            return (all, false);
        }
    }
    (all, true)
}
