//! The way to an app's container (node/front/) and from it (node/asks.rs): in
//! its own network, which nothing on this computer leads to. A port on 127.0.0.1 would be open to
//! every account here and to every page in a browser.

use std::collections::BTreeMap;
use std::fs::File;
use std::io;
use std::net::{IpAddr, Ipv4Addr, TcpListener, TcpStream};
use std::os::fd::AsRawFd;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::containers::Podman;
use crate::net::Sock;
use crate::node::containers::Machine;
use crate::util::{LockExt, Shutdown};

/// An app that is up takes a connection at once.
const WITHIN: Duration = Duration::from_secs(2);
const ASK: Duration = Duration::from_secs(10);

/// A container's network, its address there, and the process it began with.
#[derive(Clone)]
struct Way(Arc<File>, IpAddr, u32);

static WAYS: Mutex<BTreeMap<String, Way>> = Mutex::new(BTreeMap::new());

fn no(why: impl Into<String>) -> io::Error {
    io::Error::other(why.into())
}

/// `<container>:<port>`.
pub fn connect(at: &str) -> io::Result<Sock> {
    let (name, port) = at.rsplit_once(':').ok_or_else(|| no("no port"))?;
    let port: u16 = port.parse().map_err(|_| no("no port"))?;
    let known = WAYS.lock_ok().get(name).cloned();
    if let Some(way) = known {
        // Started again since: its network is another.
        if let Ok(sock) = go(way, port) {
            return Ok(Sock::Tcp(sock));
        }
    }
    let way = find(name).inspect_err(|_| drop(WAYS.lock_ok().remove(name)))?;
    WAYS.lock_ok().insert(name.into(), way.clone());
    go(way, port).map(Sock::Tcp)
}

fn find(name: &str) -> io::Result<Way> {
    let what = "--format={{.State.Running}} {{.State.Pid}} {{range .NetworkSettings.Networks}}{{.IPAddress}} {{end}}";
    let args = ["container", "inspect", what, name].map(String::from);
    let said = Podman::new(Shutdown::new())
        .podman(&args, None, ASK)
        .map_err(no)?;
    let mut words = said.split_whitespace();
    let mut word = || words.next().unwrap_or_default();
    let (running, pid, ip) = (word(), word(), word());
    let pid: u32 = pid.parse().unwrap_or(0);
    if running != "true" || pid == 0 {
        return Err(no(format!("{name} is not running")));
    }
    let ip = ip
        .parse()
        .map_err(|_| no(format!("{name} has no address")))?;
    let net = File::open(format!("/proc/{pid}/ns/net"))?;
    // Never this computer's own network, whatever podman says.
    let own = File::open("/proc/self/ns/net")?;
    if same(&net, &own)? {
        return Err(no(format!("{name} has no network of its own")));
    }
    Ok(Way(Arc::new(net), ip, pid))
}

fn same(a: &File, b: &File) -> io::Result<bool> {
    use std::os::unix::fs::MetadataExt;
    let (a, b) = (a.metadata()?, b.metadata()?);
    Ok((a.dev(), a.ino()) == (b.dev(), b.ino()))
}

fn go(Way(net, ip, _): Way, port: u16) -> io::Result<TcpStream> {
    there(net, move || {
        TcpStream::connect_timeout(&(ip, port).into(), WITHIN)
    })
}

/// On a thread of its own, which alone goes there and ends: a socket stays in
/// the network it was made in.
fn there<T: Send + 'static>(
    net: Arc<File>,
    what: impl FnOnce() -> io::Result<T> + Send + 'static,
) -> io::Result<T> {
    let thread = std::thread::Builder::new().name("front-app".into());
    let going = thread.spawn(move || {
        // SAFETY: the descriptor is open for as long as `net` is held.
        if unsafe { libc::setns(net.as_raw_fd(), libc::CLONE_NEWNET) } != 0 {
            return Err(io::Error::last_os_error());
        }
        what()
    })?;
    going.join().unwrap_or_else(|_| Err(no("it was cut short")))
}

/// A port of 127.0.0.1 in a container's own network, answered from here.
pub struct Door {
    on: TcpListener,
    net: Arc<File>,
    pid: u32,
}

impl Door {
    pub fn open(container: &str, port: u16) -> io::Result<Self> {
        let Way(net, _, pid) = find(container)?;
        let on = there(net.clone(), move || {
            TcpListener::bind((Ipv4Addr::LOCALHOST, port))
        })?;
        on.set_nonblocking(true)?;
        Ok(Self { on, net, pid })
    }

    /// The next that comes; None when nobody did `within`. An error: the
    /// container ended, or began again with another network.
    pub fn next(&self, within: Duration) -> io::Result<Option<Sock>> {
        let mut on = libc::pollfd {
            fd: self.on.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        let limit = i32::try_from(within.as_millis()).unwrap_or(i32::MAX);
        // SAFETY: one whole pollfd, held for the length of the call.
        unsafe { libc::poll(&raw mut on, 1, limit) };
        match self.on.accept() {
            Ok((sock, _)) => {
                sock.set_nonblocking(false)?;
                return Ok(Some(Sock::Tcp(sock)));
            }
            Err(e) if e.kind() != io::ErrorKind::WouldBlock => return Err(e),
            Err(_) => {}
        }
        let now = File::open(format!("/proc/{}/ns/net", self.pid))?;
        match same(&now, &self.net)? {
            true => Ok(None),
            false => Err(no("it began again")),
        }
    }
}
