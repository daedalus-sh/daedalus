//! The witness file: private to this process, never reached through a link.
use anyhow::{ensure, Result};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
    path::Path,
};

const MAX: u64 = 4 << 20;
const NOFOLLOW: i32 = rustix::fs::OFlags::NOFOLLOW.bits() as i32;

pub(super) fn read(path: &Path) -> Result<String> {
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
    Ok(text)
}

/// Atomic: a private temporary file in the same directory, synced, renamed
/// over the witness, and the directory synced.
pub(super) fn replace(path: &Path, text: &str) -> Result<()> {
    let dir = path
        .parent()
        .ok_or_else(|| anyhow::anyhow!("MCP token witness needs a directory"))?;
    let tmp = path.with_extension("next");
    let _ = fs::remove_file(&tmp);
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
