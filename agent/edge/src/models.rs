//! The gateway's way to the controller for a model name given to computers:
//! bytes from one private bridge to the controller's socket. It chooses
//! nothing and reads nothing. The controller checks the key of each request
//! and picks the computer (agent/src/controller/models.rs).
use std::{io, os::unix::net::UnixStream, time::Duration};

const SOCKET: &str = "/run/models/models.sock";
/// The controller says it is full from 128 on; the rest here is for that word.
const SLOTS: usize = 160;
/// Longer than the controller lets a computer say nothing (900 s), so that the
/// one who ends a silent answer is the one who can say why.
const IDLE: Duration = Duration::from_secs(1000);

pub fn run() -> io::Result<()> {
    crate::ingress::carry(SOCKET, SLOTS, IDLE)
}

pub fn check() -> io::Result<()> {
    UnixStream::connect(SOCKET).map(drop)
}
