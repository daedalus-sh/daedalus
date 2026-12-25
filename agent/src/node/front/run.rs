//! The front's ports: open while there is an app to open, and closed with the
//! last one.

use std::collections::BTreeMap;
use std::io::{self, ErrorKind};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[cfg(target_os = "macos")]
use super::names;
use super::{away, Came, Front, Switch};
use crate::core::shared::Shared;
use crate::net::Sock;
use crate::util::{LockExt, Shutdown};

/// A browser's own choice, and what is taken while another program has it.
const PORT: u16 = 80;
const INSTEAD: std::ops::Range<u16> = 8480..8490;
const LOOK: Duration = Duration::from_secs(1);
/// How often port 80 is tried again, in looks.
const AGAIN: u32 = 5;
/// How often this computer's own address is read.
const ADDRESS: Duration = Duration::from_secs(60);
const LOCAL: [IpAddr; 2] = [
    IpAddr::V4(Ipv4Addr::LOCALHOST),
    IpAddr::V6(Ipv6Addr::LOCALHOST),
];

/// Ports that are listened on, until dropped.
struct Door {
    port: u16,
    stop: Arc<AtomicBool>,
    at: Vec<SocketAddr>,
    threads: Vec<std::thread::JoinHandle<()>>,
}

impl Drop for Door {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        for at in &self.at {
            let ip = match at.ip() {
                ip if ip.is_unspecified() => LOCAL[0],
                ip => ip,
            };
            // Whoever waits for the next visit wakes, and sees that it is over.
            let _ = TcpStream::connect_timeout(&(ip, at.port()).into(), Duration::from_secs(1));
        }
        // Closed when this is over, not a moment later.
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
    }
}

impl Door {
    fn open(
        front: &Arc<Front>,
        port: u16,
        listeners: Vec<TcpListener>,
        came: impl Fn(&Front, SocketAddr, SocketAddr) -> Came + Send + Sync + 'static,
    ) -> io::Result<Self> {
        let mut door = Self {
            port,
            stop: Arc::default(),
            at: Vec::new(),
            threads: Vec::new(),
        };
        let came = Arc::new(came);
        for listener in listeners {
            let at = listener.local_addr()?;
            let (front, stop, came) = (front.clone(), door.stop.clone(), came.clone());
            let thread = std::thread::Builder::new()
                .name("front".into())
                .spawn(move || accept(&front, &listener, &stop, &came))?;
            door.threads.push(thread);
            door.at.push(at);
        }
        Ok(door)
    }
}

fn accept<C>(front: &Arc<Front>, listener: &TcpListener, stop: &AtomicBool, came: &Arc<C>)
where
    C: Fn(&Front, SocketAddr, SocketAddr) -> Came + Send + Sync + 'static,
{
    loop {
        let next = listener.accept();
        if stop.load(Ordering::Acquire) {
            return;
        }
        let Ok((sock, from)) = next else {
            // Out of descriptors, say: no reason to spin.
            std::thread::sleep(Duration::from_millis(100));
            continue;
        };
        let Ok(at) = sock.local_addr() else { continue };
        let (front, came) = (front.clone(), came.clone());
        let thread = std::thread::Builder::new().name("front-visit".into());
        let spawned = thread.spawn(move || {
            let came = came(&front, from, at);
            front.serve(Sock::Tcp(sock), came);
        });
        if let Err(e) = spawned {
            tracing::warn!(error = %e, "front: no thread for a visit");
        }
    }
}

/// `port` on this computer alone. Some systems let a second program listen
/// on a port that another one has for every address, so it is asked first.
fn listen(port: u16) -> io::Result<Vec<TcpListener>> {
    for ip in LOCAL {
        let at = (ip, port).into();
        if TcpStream::connect_timeout(&at, Duration::from_millis(200)).is_ok() {
            return Err(ErrorKind::AddrInUse.into());
        }
    }
    let first = TcpListener::bind((LOCAL[0], port))?;
    match TcpListener::bind((LOCAL[1], port)) {
        Ok(second) => Ok(vec![first, second]),
        Err(e) if e.kind() == ErrorKind::AddrInUse => Err(e),
        // A computer without IPv6.
        Err(_) => Ok(vec![first]),
    }
}

fn here(front: &Arc<Front>, port: u16) -> io::Result<Door> {
    Door::open(front, port, listen(port)?, move |front, from, at| {
        Came::Here {
            caller: (front.ways.caller)(from, at),
            port,
        }
    })
}

/// The ports as they are, and what brings them to where they should be.
pub struct Doors {
    front: Arc<Front>,
    /// The one this computer uses, port 80 first when it has it.
    here: Vec<Door>,
    network: BTreeMap<String, Door>,
    looks: u32,
    /// The system did not let this agent have port 80, at the last look.
    refused: bool,
    port: u16,
    asked: Option<Instant>,
}

impl Doors {
    pub fn new(front: Arc<Front>) -> Self {
        Self {
            front,
            here: Vec::new(),
            network: BTreeMap::new(),
            looks: 0,
            refused: false,
            port: PORT,
            asked: None,
        }
    }

    /// The same with another port than 80, for a test beside others.
    #[cfg(test)]
    pub fn at(front: Arc<Front>, port: u16) -> Self {
        Self {
            port,
            ..Self::new(front)
        }
    }

    /// Where anything listens now.
    #[cfg(test)]
    pub fn open_at(&self) -> Vec<SocketAddr> {
        let all = self.here.iter().chain(self.network.values());
        all.flat_map(|d| d.at.clone()).collect()
    }

    pub fn look(&mut self) {
        let (any, network) = {
            let mut now = self.front.now.lock_ok();
            // What the plan opens there has its port from now on.
            let new: Vec<String> = now
                .here
                .iter()
                .filter(|a| a.network && !now.kept.network.contains_key(&a.id))
                .map(|a| a.id.clone())
                .collect();
            for app in new {
                if let Some(port) = now.kept.port_of(&app) {
                    now.kept.network.insert(app, Switch { on: None, port });
                    self.front.keep(&now.kept);
                }
            }
            let any = now.home.is_some() || !now.here.is_empty() || !now.kept.there.is_empty();
            let network: BTreeMap<String, u16> = now
                .here
                .iter()
                .filter_map(|a| Some((a.id.clone(), now.network_port(a)?)))
                .collect();
            (any, network)
        };
        let mut problem = self.look_here(any);
        self.network
            .retain(|app, door| network.get(app) == Some(&door.port));
        for (app, port) in network {
            if self.network.contains_key(&app) {
                continue;
            }
            let id = app.clone();
            let door = TcpListener::bind((Ipv4Addr::UNSPECIFIED, port)).and_then(|l| {
                Door::open(&self.front, port, vec![l], move |_, from, _| {
                    Came::Network(from.ip(), id.clone())
                })
            });
            match door {
                Ok(door) => drop(self.network.insert(app, door)),
                Err(e) => {
                    problem.get_or_insert(format!(
                        "{app} is not open on your home network: port {port} could not be used ({e})."
                    ));
                }
            }
        }
        let due = self.asked.is_none_or(|at| at.elapsed() > ADDRESS);
        let ip = (due && !self.network.is_empty()).then(crate::net::primary);
        let mut now = self.front.now.lock_ok();
        if let Some(found) = ip {
            self.asked = Some(Instant::now());
            now.ip = found.ipv4;
        }
        now.port = self.here.first().map(|d| d.port);
        if now.problem != problem {
            if let Some(problem) = &problem {
                tracing::warn!(%problem, "front");
            }
            now.problem = problem;
        }
    }

    fn look_here(&mut self, any: bool) -> Option<String> {
        if !any {
            self.here.clear();
            self.looks = 0;
            return None;
        }
        if self.here.first().is_some_and(|d| d.port == self.port) {
            return None;
        }
        if self.looks.is_multiple_of(AGAIN) {
            match here(&self.front, self.port) {
                Ok(door) => {
                    tracing::info!(port = self.port, "front: open on this computer");
                    // Pages open at the other port go on.
                    self.here.insert(0, door);
                    return None;
                }
                Err(e) => {
                    self.refused = e.kind() == ErrorKind::PermissionDenied;
                    tracing::debug!(error = %e, "front: port {} is not free", self.port);
                }
            }
        }
        self.looks = self.looks.wrapping_add(1);
        if self.here.is_empty() {
            let mut instead = INSTEAD;
            self.here
                .extend(instead.find_map(|p| here(&self.front, p).ok()));
        }
        if let (true, Some(d)) = (self.refused, self.here.first()) {
            return Some(format!(
                "The Daedalus agent runs here without administrator rights and may not use port {}, so the addresses of your apps end in :{}.",
                self.port, d.port
            ));
        }
        let by = match crate::os::port_holder(self.port) {
            Some(who) => format!(" ({who})"),
            None => String::new(),
        };
        Some(match self.here.first() {
            Some(d) => format!(
                "Another program on this computer uses port {}{by}, so the addresses of your apps end in :{}.",
                self.port, d.port
            ),
            None => format!("No app can be opened here: port {} and those from {} on are taken{by}.", self.port, INSTEAD.start),
        })
    }
}

/// The front, until `stop`.
pub fn run_loop(shared: Arc<Shared>, stop: Shutdown) {
    let doors = Doors::new(shared.front.clone());
    run(&shared, doors, &crate::core::paths::data_dir(), stop);
}

/// The same at a port and in a folder of its own, for a test.
#[cfg(test)]
pub fn run_at(shared: &Shared, port: u16, dir: &Path, stop: Shutdown) {
    run(shared, Doors::at(shared.front.clone(), port), dir, stop);
}

fn run(shared: &Shared, mut doors: Doors, dir: &Path, stop: Shutdown) {
    let front = shared.front.clone();
    front.open(dir.join("front.json"));
    let follower = {
        let (front, link, stop) = (front.clone(), shared.link.clone(), stop.clone());
        let thread = std::thread::Builder::new().name("front-apps".into());
        thread.spawn(move || away::follow(&front, &link.line, &stop))
    };
    if let Err(e) = follower {
        tracing::warn!(error = %e, "front: the other computers' apps are not followed");
    }
    loop {
        doors.look();
        #[cfg(target_os = "macos")]
        super::hosts::say(&labels(&front));
        if stop.wait(LOOK) {
            return;
        }
    }
}

#[cfg(target_os = "macos")]
fn labels(front: &Front) -> Vec<String> {
    let now = front.now.lock_ok();
    let all = names::all(&now.here, &now.kept.there).into_iter();
    let home = now.home.iter().map(|h| h.id.clone());
    home.chain(all.map(|(name, _)| name)).collect()
}
