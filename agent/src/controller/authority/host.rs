//! The record on Linux: root's file in root's directory under /var/lib, none
//! of them reached through a link, the directory locked while it is used.
use anyhow::{ensure, Result};
use std::{
    fs::{File, OpenOptions},
    io::Read,
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
};

/// The locked directory, and the record's bytes.
pub(super) fn open(root: &Path) -> Result<(File, Vec<u8>)> {
    // Check the protected parent before traversing it.
    let parent = root
        .parent()
        .ok_or_else(|| anyhow::anyhow!("missing parent"))?
        .symlink_metadata()?;
    ensure!(
        parent.is_dir() && parent.uid() == 0 && parent.mode() & 0o7777 == 0o755,
        "untrusted parent"
    );
    let open = |p: &Path| {
        OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(p)
    };
    let guard = open(root)?;
    let dir = guard.metadata()?;
    ensure!(
        dir.is_dir() && dir.uid() == 0 && dir.mode() & 0o7777 == 0o755,
        "untrusted directory"
    );
    guard.try_lock_shared()?;
    let input = open(&root.join("record"))?;
    let m = input.metadata()?;
    ensure!(
        m.is_file()
            && m.uid() == 0
            && m.mode() & 0o7777 == 0o644
            && m.nlink() == 1
            && m.len() <= 1024,
        "untrusted record"
    );
    let mut bytes = Vec::new();
    input.take(1025).read_to_end(&mut bytes)?;
    Ok((guard, bytes))
}
