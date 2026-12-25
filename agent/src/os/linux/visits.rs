//! The way to an app's container (node/front/): into its own network, which
//! nothing on this computer leads to. A port on 127.0.0.1 would be open to
//! every account here and to every page in a browser.

use std::collections::BTreeMap;
use std::fs::File;
use std::io;
use std::net::{IpAddr, TcpStream};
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

/// A container's network, and its address there.
#[derive(Clone)]
struct Way(Arc<File>, IpAddr);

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
    Ok(Way(Arc::new(net), ip))
}

fn same(a: &File, b: &File) -> io::Result<bool> {
    use std::os::unix::fs::MetadataExt;
    let (a, b) = (a.metadata()?, b.metadata()?);
    Ok((a.dev(), a.ino()) == (b.dev(), b.ino()))
}

/// On a thread of its own, which alone goes there and ends: a socket stays in
/// the network it was made in.
fn go(Way(net, ip): Way, port: u16) -> io::Result<TcpStream> {
    let thread = std::thread::Builder::new().name("front-app".into());
    let going = thread.spawn(move || {
        // SAFETY: the descriptor is open for as long as `net` is held.
        if unsafe { libc::setns(net.as_raw_fd(), libc::CLONE_NEWNET) } != 0 {
            return Err(io::Error::last_os_error());
        }
        TcpStream::connect_timeout(&(ip, port).into(), WITHIN)
    })?;
    going.join().unwrap_or_else(|_| Err(no("it was cut short")))
}
