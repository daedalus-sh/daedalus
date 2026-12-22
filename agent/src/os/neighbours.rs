//! What the controller alone asks of the OS: the sockets it shares with its
//! neighbours (the adapters, the readers, the host's own units), whose peer
//! the kernel names by uid, and files whose owner decides whether they count.
use std::{fs::File, io, path::Path};

pub use std::os::unix::net as blocking;
pub use tokio::net::{UnixListener, UnixStream};

use super::unix::own_uid;
pub use super::unix::peer_uid;

/// The user a socket's directory was made for: neither root nor this one.
/// systemd makes it for one unit alone, so that is who must answer.
pub fn neighbour(socket: &Path) -> io::Result<u32> {
    use std::os::unix::fs::MetadataExt;
    let dir = socket.parent().ok_or(io::ErrorKind::InvalidInput)?;
    let owner = std::fs::metadata(dir)?.uid();
    if owner == 0 || Some(owner) == own_uid() {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok(owner)
}

/// Whether `path` is a regular file of that user, itself and not through a
/// link.
pub fn is_file_of(path: &Path, uid: u32) -> io::Result<bool> {
    use std::os::unix::fs::MetadataExt;
    let m = path.symlink_metadata()?;
    Ok(m.is_file() && m.uid() == uid)
}

/// The same for the user this process runs as.
pub fn is_own_file(path: &Path) -> io::Result<bool> {
    is_file_of(path, own_uid().ok_or(io::ErrorKind::Unsupported)?)
}

/// Open a regular file to read: never through a link, never waiting on a
/// FIFO.
pub fn open_plain(path: &Path) -> io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    let file = File::options()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_NOCTTY)
        .open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(file)
}

/// The same, for a file only that user may have written.
pub fn open_plain_of(path: &Path, uid: u32) -> io::Result<File> {
    use std::os::unix::fs::MetadataExt;
    let file = open_plain(path)?;
    let m = file.metadata()?;
    if m.uid() != uid || m.mode() & 0o022 != 0 {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok(file)
}

/// Open a lock file, made for this user alone when it is not there.
pub fn open_lock(path: &Path) -> io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    let file = File::options()
        .read(true)
        .write(true)
        .truncate(false)
        .create(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(file)
}

/// Listen at `path`, in a directory of this user's that nobody else may write
/// or list, over a socket left by a run that ended. `shared`: another user
/// reaches it through the directory's group, which may only traverse it; the
/// socket is then open and the caller's peer check is the gate.
pub fn bind_private(path: &Path, shared: bool) -> anyhow::Result<blocking::UnixListener> {
    use anyhow::{ensure, Context};
    use std::os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt};
    ensure!(path.is_absolute(), "a socket needs an absolute path");
    let uid = own_uid().context("this process's own user")?;
    let dir = path.parent().context("no directory")?.symlink_metadata()?;
    let closed = if shared { 0o067 } else { 0o077 };
    ensure!(
        dir.is_dir() && dir.uid() == uid && dir.mode() & closed == 0,
        "unsafe socket directory"
    );
    if let Ok(meta) = path.symlink_metadata() {
        ensure!(
            meta.file_type().is_socket() && meta.uid() == uid,
            "unsafe socket"
        );
        match blocking::UnixStream::connect(path) {
            Err(e) if e.kind() == io::ErrorKind::ConnectionRefused => std::fs::remove_file(path)?,
            _ => anyhow::bail!("socket occupied"),
        }
    }
    let listener = blocking::UnixListener::bind(path)?;
    let mode = if shared { 0o666 } else { 0o600 };
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))?;
    listener.set_nonblocking(true)?;
    Ok(listener)
}

/// This user's file, that nobody else may read or write.
pub fn is_private(m: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    Some(m.uid()) == own_uid() && m.mode() & 0o777 == 0o600
}

/// Refuses a file someone besides its owner may write.
pub fn closed_to_others(m: &std::fs::Metadata) -> io::Result<()> {
    use std::os::unix::fs::MetadataExt;
    if m.mode() & 0o022 != 0 {
        return Err(io::Error::other(format!(
            "mode {:o} is group/other-writable",
            m.mode() & 0o777
        )));
    }
    Ok(())
}
