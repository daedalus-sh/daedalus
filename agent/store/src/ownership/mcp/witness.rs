//! The revocations of MCP tokens, kept outside the controller store.
//!
//! The store sits on a snapshotted dataset; restoring an older snapshot would
//! bring back a token revoked after it was taken. This file lives on a path
//! nothing snapshots (the host passes it as `DAEDALUS_MCP_TOKEN_WITNESS`),
//! holds only the ids of revoked rows (never a digest or a label) and only
//! grows: a revocation is written here BEFORE the store, so a crash between
//! the two leaves the token refused. The door refuses every token while the
//! file is missing or unreadable once Rust owns the family; `seal` writes it
//! from the store's own revoked rows, at the transfer or by an explicit
//! recovery step, never on startup.
use anyhow::{ensure, Result};
use std::{
    collections::BTreeSet,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
    path::Path,
};

const HEADER: &str = "daedalus-mcp-revoked-v1\n";
const MAX: u64 = 4 << 20;
// The platform's O_NOFOLLOW (its value differs between Linux and macOS).
const NOFOLLOW: i32 = rustix::fs::OFlags::NOFOLLOW.bits() as i32;
// One controller process writes the witness; this keeps two revocations
// from racing on the read-modify-write.
static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn uuid(s: &str) -> bool {
    s.len() == 36
        && s.bytes().enumerate().all(|(i, c)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                c == b'-'
            } else {
                c.is_ascii_digit() || matches!(c, b'a'..=b'f')
            }
        })
}

/// The revoked ids the witness holds. An error for a missing, foreign,
/// group- or world-accessible or malformed file: the caller fails closed.
pub fn read(path: &Path) -> Result<BTreeSet<String>> {
    let mut file = OpenOptions::new()
        .read(true)
        .custom_flags(NOFOLLOW)
        .open(path)?;
    let m = file.metadata()?;
    ensure!(
        m.is_file()
            && m.nlink() == 1
            && m.mode() & 0o077 == 0
            && m.uid() == rustix::process::geteuid().as_raw()
            && m.len() <= MAX,
        "untrusted MCP token witness"
    );
    let mut text = String::new();
    (&mut file).take(MAX + 1).read_to_string(&mut text)?;
    let body = text
        .strip_prefix(HEADER)
        .ok_or_else(|| anyhow::anyhow!("invalid MCP token witness"))?;
    let mut ids = BTreeSet::new();
    for line in body.lines() {
        ensure!(
            uuid(line) && ids.insert(line.to_owned()),
            "invalid MCP token witness"
        );
    }
    ensure!(
        body.is_empty() || body.ends_with('\n'),
        "truncated MCP token witness"
    );
    Ok(ids)
}

/// Replace the witness with `ids`, atomically: a private temporary file in
/// the same directory, synced, renamed over it, and the directory synced.
fn write(path: &Path, ids: &BTreeSet<String>) -> Result<()> {
    let dir = path
        .parent()
        .ok_or_else(|| anyhow::anyhow!("MCP token witness needs a directory"))?;
    let tmp = path.with_extension("next");
    let _ = fs::remove_file(&tmp);
    let mut text = String::from(HEADER);
    for id in ids {
        ensure!(uuid(id), "invalid MCP token id");
        text.push_str(id);
        text.push('\n');
    }
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .custom_flags(NOFOLLOW)
        .open(&tmp)?;
    file.set_permissions(fs::Permissions::from_mode(0o600))?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    drop(file);
    fs::rename(&tmp, path)?;
    File::open(dir)?.sync_all()?;
    Ok(())
}

/// Add one revoked id. Called before the store records the revocation.
pub fn add(path: &Path, id: &str) -> Result<()> {
    ensure!(uuid(id), "invalid MCP token id");
    let _held = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut ids = read(path)?;
    if ids.insert(id.to_owned()) {
        write(path, &ids)?;
    }
    Ok(())
}

/// Write the witness from scratch, keeping any id it already holds: a
/// revocation is never forgotten by resealing.
pub fn seal(path: &Path, revoked: impl IntoIterator<Item = String>) -> Result<usize> {
    let _held = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut ids = match path.symlink_metadata() {
        Ok(_) => read(path)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => BTreeSet::new(),
        Err(e) => return Err(e.into()),
    };
    ids.extend(revoked);
    write(path, &ids)?;
    Ok(ids.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir() -> std::path::PathBuf {
        let mut bytes = [0u8; 8];
        File::open("/dev/urandom")
            .unwrap()
            .read_exact(&mut bytes)
            .unwrap();
        let d =
            std::env::temp_dir().join(format!("mcp-witness-{:016x}", u64::from_le_bytes(bytes)));
        fs::create_dir(&d).unwrap();
        // macOS keeps the temporary directory behind a symlink.
        d.canonicalize().unwrap()
    }
    const A: &str = "00000000-0000-4000-8000-000000000001";
    const B: &str = "00000000-0000-4000-8000-000000000002";

    #[test]
    fn a_witness_only_grows_and_refuses_what_it_cannot_trust() -> Result<()> {
        let d = dir();
        let w = d.join("mcp-revoked");
        assert!(read(&w).is_err(), "a missing witness is no answer");
        assert_eq!(seal(&w, [A.to_owned()])?, 1);
        add(&w, B)?;
        add(&w, B)?;
        assert_eq!(read(&w)?, BTreeSet::from([A.to_owned(), B.to_owned()]));
        // Resealing from a store that lost B (a restored snapshot) keeps it.
        assert_eq!(seal(&w, [A.to_owned()])?, 2);
        assert!(read(&w)?.contains(B));
        assert!(add(&w, "not-a-uuid").is_err());
        fs::set_permissions(&w, fs::Permissions::from_mode(0o644))?;
        assert!(read(&w).is_err(), "a readable witness is not trusted");
        fs::set_permissions(&w, fs::Permissions::from_mode(0o600))?;
        fs::write(&w, format!("{HEADER}{A}"))?;
        fs::set_permissions(&w, fs::Permissions::from_mode(0o600))?;
        assert!(read(&w).is_err(), "a truncated line is refused");
        fs::write(&w, "other\n")?;
        assert!(read(&w).is_err());
        fs::remove_dir_all(d)?;
        Ok(())
    }
}
