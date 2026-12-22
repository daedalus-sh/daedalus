//! neighbours.rs on Windows, where no uid names a peer or an owner: each
//! question is refused, and a socket is a type without a value, so nothing
//! can be read from one, written to one or admitted through one.
use daedalus_controller_core::Unsupported;
use std::{
    convert::Infallible,
    fs::File,
    io,
    path::Path,
    pin::Pin,
    task::{Context, Poll},
};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

const SOCKET: Unsupported = Unsupported("name the user at the other end of a socket");
const OWNER: Unsupported = Unsupported("name a file's owner by uid");

pub struct Credentials(Infallible);
impl Credentials {
    pub fn uid(&self) -> u32 {
        match self.0 {}
    }
}

pub struct UnixStream(Infallible);
impl UnixStream {
    pub async fn connect(_: impl AsRef<Path>) -> io::Result<Self> {
        Err(SOCKET.into())
    }
    pub fn peer_cred(&self) -> io::Result<Credentials> {
        match self.0 {}
    }
}
impl AsyncRead for UnixStream {
    fn poll_read(
        self: Pin<&mut Self>,
        _: &mut Context<'_>,
        _: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        match self.0 {}
    }
}
impl AsyncWrite for UnixStream {
    fn poll_write(self: Pin<&mut Self>, _: &mut Context<'_>, _: &[u8]) -> Poll<io::Result<usize>> {
        match self.0 {}
    }
    fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        match self.0 {}
    }
    fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        match self.0 {}
    }
}

pub struct UnixListener(Infallible);
impl UnixListener {
    pub fn from_std(l: blocking::UnixListener) -> io::Result<Self> {
        match l.0 {}
    }
    pub async fn accept(&self) -> io::Result<(UnixStream, ())> {
        match self.0 {}
    }
}

pub mod blocking {
    use super::*;
    use std::{net::Shutdown, time::Duration};

    pub struct UnixListener(pub(super) Infallible);

    pub struct UnixStream(Infallible);
    impl UnixStream {
        pub fn connect(_: impl AsRef<Path>) -> io::Result<Self> {
            Err(SOCKET.into())
        }
        pub fn set_read_timeout(&self, _: Option<Duration>) -> io::Result<()> {
            match self.0 {}
        }
        pub fn set_write_timeout(&self, _: Option<Duration>) -> io::Result<()> {
            match self.0 {}
        }
        pub fn shutdown(&self, _: Shutdown) -> io::Result<()> {
            match self.0 {}
        }
    }
    impl io::Read for UnixStream {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            match self.0 {}
        }
    }
    impl io::Write for UnixStream {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            match self.0 {}
        }
        fn flush(&mut self) -> io::Result<()> {
            match self.0 {}
        }
    }
}

pub fn peer_uid(_: &blocking::UnixStream) -> Option<u32> {
    None
}
pub fn neighbour(_: &Path) -> io::Result<u32> {
    Err(OWNER.into())
}
pub fn is_file_of(_: &Path, _: u32) -> io::Result<bool> {
    Err(OWNER.into())
}
pub fn is_own_file(_: &Path) -> io::Result<bool> {
    Err(OWNER.into())
}
pub fn open_plain_of(_: &Path, _: u32) -> io::Result<File> {
    Err(OWNER.into())
}
pub fn open_lock(_: &Path) -> io::Result<File> {
    Err(OWNER.into())
}
pub fn bind_private(_: &Path, _: bool) -> anyhow::Result<blocking::UnixListener> {
    Err(SOCKET.into())
}
pub fn is_private(_: &std::fs::Metadata) -> bool {
    false
}
pub fn closed_to_others(_: &std::fs::Metadata) -> io::Result<()> {
    Err(OWNER.into())
}

/// This one Windows can do: the link itself is opened, and is no regular file.
pub fn open_plain(path: &Path) -> io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    let file = File::options()
        .read(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(file)
}
