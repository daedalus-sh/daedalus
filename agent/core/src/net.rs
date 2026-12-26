//! How a node reaches the box: the `Dialer`, which every connection to the
//! controller (link/) and, on an agent, to the session host goes through,
//! and the `Sock` it hands back.
//!
//! **The Dialer.** A machine without a tunnel config dials TCP as it always
//! has (`Direct`). A machine with one (tunnel/, `tunnel.toml`: a Mac signed
//! in from its menu bar) reaches the box ONLY through its own WireGuard
//! tunnel (`Tunnel`) — the box, the tunnel's one address, and nothing else,
//! and never around it: no fallback to the LAN, so a broken tunnel config fails
//! closed instead of quietly talking to whoever answers on the network. A
//! tunnel config that could not be brought up (`Refused`) refuses every
//! dial and says why.
//!
//! **The line** (line.rs) is not a dial: the agent tries it before the
//! Dialer, with a tunnel or without one, and it reaches the holder of the
//! pinned key or nobody.

#[cfg(feature = "line")]
pub mod line;

use std::io::{self, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpStream, ToSocketAddrs};
use std::time::Duration;

use crate::ipc::deadline::Deadline;

/// One connection to the box: a TCP socket, a TCP stream inside the
/// machine's WireGuard tunnel (tunnel/), or a talk over its direct line. What the link (tls.rs) and the
/// santree pipe (santree.rs) use of a `TcpStream`, and nothing else.
pub enum Sock {
    Tcp(TcpStream),
    #[cfg(any(target_os = "macos", target_os = "linux", target_os = "ios"))]
    Tunnel(crate::tunnel::Stream),
    /// A talk over the direct line to the home.
    #[cfg(feature = "line")]
    Line(line::Stream),
    /// A socket of this computer: a Mac's to an app in its small Linux, the
    /// home's from its gateway.
    #[cfg(unix)]
    Unix(std::os::unix::net::UnixStream),
    /// The link's TLS, carrying a phone's visit to an app.
    Tls(crate::link::stream::Stream),
}

impl From<TcpStream> for Sock {
    fn from(s: TcpStream) -> Self {
        Sock::Tcp(s)
    }
}

/// Wakes a read or a write that waits on `s`: on Windows ending a socket does
/// not, and the thread would sit there until its time is up.
#[cfg(windows)]
fn wake(s: &TcpStream) {
    use std::os::windows::io::AsRawSocket;
    #[link(name = "kernel32")]
    extern "system" {
        fn CancelIoEx(file: *mut std::ffi::c_void, one: *mut std::ffi::c_void) -> i32;
    }
    // SAFETY: a handle that is open for as long as `s` is borrowed; no
    // memory is handed over.
    unsafe {
        CancelIoEx(s.as_raw_socket() as *mut _, std::ptr::null_mut());
    }
}

/// Ends a socket. macOS refuses to end both ways once the other side has ended
/// its own, and ends neither: then ours is what is left to end.
fn cut(how: Shutdown, end: impl Fn(Shutdown) -> io::Result<()>) -> io::Result<()> {
    match end(how) {
        Err(_) if how == Shutdown::Both => end(Shutdown::Write),
        ended => ended,
    }
}

/// How long a call may wait. macOS refuses to say it (EINVAL) of a socket whose
/// other side has closed: what that side sent is still there to read, and
/// nothing waits any more, so there is nothing to refuse.
#[cfg(unix)]
fn wait(set: io::Result<()>) -> io::Result<()> {
    match set {
        Err(e) if e.kind() == io::ErrorKind::InvalidInput && e.raw_os_error().is_some() => Ok(()),
        set => set,
    }
}

impl Sock {
    pub fn set_read_timeout(&self, d: Option<Duration>) -> io::Result<()> {
        match self {
            Sock::Tcp(s) => s.set_read_timeout(d),
            #[cfg(any(target_os = "macos", target_os = "linux", target_os = "ios"))]
            Sock::Tunnel(s) => s.set_read_timeout(d),
            #[cfg(feature = "line")]
            Sock::Line(s) => s.set_read_timeout(d),
            #[cfg(unix)]
            Sock::Unix(s) => wait(s.set_read_timeout(d)),
            Sock::Tls(s) => s.set_read_timeout(d),
        }
    }

    pub fn set_write_timeout(&self, d: Option<Duration>) -> io::Result<()> {
        match self {
            Sock::Tcp(s) => s.set_write_timeout(d),
            #[cfg(any(target_os = "macos", target_os = "linux", target_os = "ios"))]
            Sock::Tunnel(s) => s.set_write_timeout(d),
            #[cfg(feature = "line")]
            Sock::Line(s) => s.set_write_timeout(d),
            #[cfg(unix)]
            Sock::Unix(s) => wait(s.set_write_timeout(d)),
            Sock::Tls(s) => s.set_write_timeout(d),
        }
    }

    /// Nagle off: the link's lines and santree's keystrokes go out at once
    /// (a tunnel stream has it off from the start: tunnel/).
    pub fn set_nodelay(&self) -> io::Result<()> {
        match self {
            Sock::Tcp(s) => s.set_nodelay(true),
            #[cfg(any(target_os = "macos", target_os = "linux", target_os = "ios"))]
            Sock::Tunnel(_) => Ok(()),
            #[cfg(feature = "line")]
            Sock::Line(_) => Ok(()),
            #[cfg(unix)]
            Sock::Unix(_) => Ok(()),
            Sock::Tls(_) => Ok(()),
        }
    }

    /// Whoever is still sending hears that it is over as soon as this is closed,
    /// even when all they sent was read. Without it their system waits for room
    /// that nobody tells it of.
    pub fn hang_up(&self) {
        if let Sock::Tcp(s) = self {
            let _ = socket2::SockRef::from(s).set_linger(Some(Duration::ZERO));
        }
    }

    pub fn peer_addr(&self) -> io::Result<SocketAddr> {
        match self {
            Sock::Tcp(s) => s.peer_addr(),
            #[cfg(any(target_os = "macos", target_os = "linux", target_os = "ios"))]
            Sock::Tunnel(s) => Ok(s.peer_addr()),
            #[cfg(feature = "line")]
            Sock::Line(_) => Err(io::ErrorKind::Unsupported.into()),
            #[cfg(unix)]
            Sock::Unix(_) => Err(io::ErrorKind::Unsupported.into()),
            Sock::Tls(_) => Err(io::ErrorKind::Unsupported.into()),
        }
    }

    pub fn shutdown(&self, how: Shutdown) -> io::Result<()> {
        match self {
            Sock::Tcp(s) => {
                let ended = cut(how, |how| s.shutdown(how));
                #[cfg(windows)]
                if how == Shutdown::Both {
                    wake(s);
                }
                ended
            }
            #[cfg(any(target_os = "macos", target_os = "linux", target_os = "ios"))]
            Sock::Tunnel(s) => s.shutdown(how),
            #[cfg(feature = "line")]
            Sock::Line(s) => s.shutdown(how),
            #[cfg(unix)]
            Sock::Unix(s) => cut(how, |how| s.shutdown(how)),
            Sock::Tls(s) => s.shutdown(how),
        }
    }

    /// Another handle on the same connection, as `TcpStream::try_clone`:
    /// the timeouts are the connection's, shared by every handle.
    pub fn try_clone(&self) -> io::Result<Self> {
        Ok(match self {
            Sock::Tcp(s) => Sock::Tcp(s.try_clone()?),
            #[cfg(any(target_os = "macos", target_os = "linux", target_os = "ios"))]
            Sock::Tunnel(s) => Sock::Tunnel(s.clone()),
            #[cfg(feature = "line")]
            Sock::Line(s) => Sock::Line(s.clone()),
            #[cfg(unix)]
            Sock::Unix(s) => Sock::Unix(s.try_clone()?),
            Sock::Tls(s) => Sock::Tls(s.clone()),
        })
    }
}

impl Read for Sock {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Sock::Tcp(s) => s.read(buf),
            #[cfg(any(target_os = "macos", target_os = "linux", target_os = "ios"))]
            Sock::Tunnel(s) => s.read(buf),
            #[cfg(feature = "line")]
            Sock::Line(s) => s.read(buf),
            #[cfg(unix)]
            Sock::Unix(s) => s.read(buf),
            Sock::Tls(s) => s.read(buf),
        }
    }
}

impl Write for Sock {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Sock::Tcp(s) => s.write(buf),
            #[cfg(any(target_os = "macos", target_os = "linux", target_os = "ios"))]
            Sock::Tunnel(s) => s.write(buf),
            #[cfg(feature = "line")]
            Sock::Line(s) => s.write(buf),
            #[cfg(unix)]
            Sock::Unix(s) => s.write(buf),
            Sock::Tls(s) => s.write(buf),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Sock::Tcp(s) => s.flush(),
            #[cfg(any(target_os = "macos", target_os = "linux", target_os = "ios"))]
            Sock::Tunnel(_) => Ok(()),
            #[cfg(feature = "line")]
            Sock::Line(_) => Ok(()),
            #[cfg(unix)]
            Sock::Unix(_) => Ok(()),
            Sock::Tls(_) => Ok(()),
        }
    }
}

/// How this machine reaches the box (module doc). Cheap to clone: the
/// tunnel is shared.
#[derive(Clone)]
pub enum Dialer {
    /// TCP over whatever network the machine is on.
    Direct,
    /// Only the box's address inside the machine's own tunnel.
    #[cfg(any(target_os = "macos", target_os = "linux", target_os = "ios"))]
    Tunnel(std::sync::Arc<crate::tunnel::Tunnel>),
    /// A tunnel config is there but the tunnel is not: every dial refused,
    /// with why.
    Refused(String),
}

impl Dialer {
    /// Whether a tunnel config governs this machine (up or refused): SRV
    /// discovery is skipped then, since the address is the tunnel's.
    pub fn tunnelled(&self) -> bool {
        !matches!(self, Dialer::Direct)
    }

    /// Connect to `address` (`host:port`), all of it — every address the
    /// name resolves to, one after another — within `within`. Through a
    /// tunnel every dial goes to the box, the tunnel's one address, at
    /// `address`'s port: the host part is however the box was named (the
    /// controller's address from the log-in, the session host's from the
    /// policy) and is never resolved — the pinned keys prove who answers.
    /// Nothing else is reachable through it.
    pub fn connect(&self, address: &str, within: Duration) -> Result<Sock, String> {
        match self {
            Dialer::Direct => connect_tcp(address, within).map(Sock::Tcp),
            #[cfg(any(target_os = "macos", target_os = "linux", target_os = "ios"))]
            Dialer::Tunnel(t) => {
                let port = address
                    .rsplit_once(':')
                    .and_then(|(_, p)| p.parse::<u16>().ok())
                    .filter(|p| *p != 0)
                    .ok_or_else(|| format!("{address} is not host:port"))?;
                t.connect(port, within).map(Sock::Tunnel)
            }
            Dialer::Refused(why) => Err(why.clone()),
        }
    }
}

/// Which of `addresses` take a connection now, in the order given: a home on
/// two networks is met on one of them. Who answers is for the pinned key to say.
pub fn answering(addresses: &[String]) -> Vec<String> {
    const WITHIN: Duration = Duration::from_secs(2);
    std::thread::scope(|s| {
        let tries: Vec<_> = addresses
            .iter()
            .map(|at| s.spawn(move || connect_tcp(at, WITHIN).is_ok()))
            .collect();
        let answered = tries.into_iter().map(|t| t.join().unwrap_or(false));
        let pairs = addresses.iter().zip(answered);
        pairs
            .filter(|(_, yes)| *yes)
            .map(|(at, _)| at.clone())
            .collect()
    })
}

/// TCP to `address`: each address it resolves to in turn, all within one
/// deadline.
fn connect_tcp(address: &str, within: Duration) -> Result<TcpStream, String> {
    let deadline = Deadline::after(within);
    let addrs: Vec<_> = address
        .to_socket_addrs()
        .map_err(|e| format!("{address} does not resolve: {e}"))?
        .collect();
    let mut why = String::from("no address");
    for a in &addrs {
        if deadline.passed() {
            why = "no answer in time".into();
            break;
        }
        match TcpStream::connect_timeout(a, deadline.timeout(within)) {
            Ok(s) => return Ok(s),
            Err(e) => why = e.to_string(),
        }
    }
    Err(format!("{address} did not answer ({why})"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An app that answers at once and hangs up has answered.
    #[cfg(unix)]
    #[test]
    fn what_a_closed_socket_sent_can_still_be_read() {
        use std::io::{Read, Write};
        let (ours, mut theirs) = std::os::unix::net::UnixStream::pair().unwrap();
        theirs.write_all(b"hello").unwrap();
        drop(theirs);
        let mut ours = Sock::Unix(ours);
        ours.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        ours.set_write_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut said = String::new();
        ours.read_to_string(&mut said).unwrap();
        assert_eq!(said, "hello");
        // No time at all is still a mistake of the caller.
        assert!(ours.set_read_timeout(Some(Duration::ZERO)).is_err());
    }

    #[test]
    fn a_direct_dial_tries_every_address_within_one_deadline() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = l.local_addr().unwrap().to_string();
        let s = Dialer::Direct.connect(&at, Duration::from_secs(2)).unwrap();
        assert!(matches!(s, Sock::Tcp(_)));
        drop(l);
        let e = Dialer::Direct
            .connect(&at, Duration::from_secs(2))
            .err()
            .unwrap();
        assert!(e.contains("did not answer"), "{e}");
        assert!(Dialer::Direct
            .connect("nope", Duration::from_secs(1))
            .is_err());
        // A refused tunnel refuses everything, with its reason.
        let r = Dialer::Refused("tunnel.toml: broken".into());
        assert!(r.tunnelled());
        assert_eq!(
            r.connect(&at, Duration::from_secs(1)).err().unwrap(),
            "tunnel.toml: broken"
        );
        assert!(!Dialer::Direct.tunnelled());
    }
}
