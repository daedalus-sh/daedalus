//! The agent's own front (Daedalus 1.0 card 10.4): a visit to an app comes in
//! here, is checked, and is carried to the app, on this computer or on
//! another of the home.
//!
//! ```text
//! browser → http://photos.localhost → this front → the app's container
//!                                   → the home → the other computer's front → the app
//! ```
//!
//! **Closed unless a check said yes.** `decide::decide` is the one place that
//! lets a visit in. It is asked on the computer the visit comes in at and again
//! on the one with the app. Every app starts as "only my devices": there is no
//! public address, and nothing here listens beyond this computer.
//!
//! **The name.** Browsers take every name that ends in `.localhost` for the
//! computer they run on, so nothing is written anywhere for it (on a Mac see
//! `hosts.rs`), and each app's cookies and storage are its own. Without a port
//! in the address a browser calls port 80: the agent listens on 127.0.0.1:80
//! and [::1]:80 itself, being the system's service already, and only while
//! there is an app to open. When another program has port 80 the front takes
//! 8480 instead, says so where the address is shown, and moves back once 80 is
//! free.
//!
//! **The app itself** answers nobody but the front: its port is in its own
//! network alone (`os::containers::connect`).
//!
//! **Another computer's app** is asked for over the direct line, by way of the
//! home (`away.rs`, controller/visits.rs), which has a line to each of its
//! computers and lets nobody else speak. A computer that does not answer
//! at once is asleep as far as a visitor is concerned: a page says so within
//! a second.
//!
//! **Also on the home network** is a switch of each app, for a television or
//! what else cannot run Daedalus. Off, nothing listens. On, that one app has a
//! port of its own there and anybody on that network can open it.

mod away;
mod carry;
mod decide;
mod hosts;
pub(crate) mod http;
mod names;
mod page;
mod run;

use std::any::Any;
use std::collections::BTreeMap;
use std::io::{self, Read};
use std::net::{IpAddr, Shutdown, SocketAddr};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use daedalus_plan::document::Who;
use serde::{Deserialize, Serialize};

pub use away::{heard, one_line, Ask, Said};
use carry::Last;
pub use carry::{answers, carry, line};
use decide::{From, Named, No};
use http::Reader;
use names::Found;
pub use page::Why;
/// The apps' names, gone from this Mac.
#[cfg(target_os = "macos")]
pub fn names_off() -> Result<(), String> {
    hosts::none()
}

#[cfg(test)]
pub use run::run_at;
pub use run::run_loop;

use crate::core::shared::LinkHub;
use crate::ipc::door::{peer_allowed, Allowed, Peer};
use crate::net::Sock;
use crate::util::{write_atomic, Access, LockExt};

/// How long a browser may take to say what it wants.
const HEAD: Duration = Duration::from_secs(10);
/// Visits carried at once: in all, to one app, and at most this many refused
/// ones, which take nobody else's place.
const VISITS: usize = 256;
const EACH: usize = 64;
const REFUSED: usize = 16;
/// Where a phone joins, below the home's name (daedalus_core::joining).
const JOIN: &str = "/api/device/pair/";
/// What comes before a path in `App::at`, for one that answers on a socket.
pub const SOCKET: &str = "unix:";
/// `http://models.localhost/v1` on the computer that keeps the home; the same
/// word is its `App::at`, which no container and no port has.
pub const MODELS: &str = "models";
/// The ports of apps on the home network.
const NETWORK: std::ops::Range<u16> = 8501..8600;

/// An app of this computer.
#[derive(Clone, Debug, PartialEq)]
pub struct App {
    pub id: String,
    pub name: String,
    pub who: Who,
    /// The plan opens it on the home network.
    pub network: bool,
    /// Where it answers, for `os::containers::connect`.
    pub at: String,
    /// Why it cannot be opened now, in a sentence.
    pub not: Option<String>,
}

/// An app of another computer of the home, as the home says.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Elsewhere {
    pub id: String,
    pub name: String,
    /// The computer's ID, and what the home calls it.
    pub computer: String,
    pub computer_name: String,
}

/// What this computer keeps of its front.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    /// The other computers' apps, for when the home does not answer.
    there: Vec<Elsewhere>,
    /// What was said here about the home network, by app.
    network: BTreeMap<String, Switch>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Switch {
    /// None: as the plan says.
    on: Option<bool>,
    /// Its port there, the same for as long as it is known.
    port: u16,
}

/// What the front does, as the pages show it.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FrontReport {
    /// What opens on this computer.
    pub apps: Vec<Opens>,
    /// Why addresses have a port in them, or none open at all.
    pub problem: Option<String>,
    /// Where the pages of the home open, on the computer that keeps it itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub home: Option<String>,
    /// Where its models answer a program of its owner there, without `/v1`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub models: Option<String>,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Opens {
    pub id: String,
    pub name: String,
    /// The other computer it is on, by name; None for one of this computer.
    pub computer: Option<String>,
    /// In a browser here. None while nothing listens.
    pub address: Option<String>,
    /// Whether it is also open on the home network; None for another
    /// computer's, which is asked there.
    pub network: Option<bool>,
    /// Its address there.
    pub network_address: Option<String>,
}

/// The way to an app of this computer, and to one of another.
type ToApp = dyn Fn(&str) -> io::Result<Sock> + Send + Sync;
type ToOther = dyn Fn(&Elsewhere) -> Result<Sock, Why> + Send + Sync;

/// What the front asks of the computer; a test says it itself.
pub struct Ways {
    /// Whose the other end of a connection from this computer is, given that end
    /// and ours.
    pub caller: Box<dyn Fn(SocketAddr, SocketAddr) -> Option<Peer> + Send + Sync>,
    /// Who may come in from this computer.
    pub allowed: Box<dyn Fn() -> Allowed + Send + Sync>,
    /// A connection to an app of this computer (`App::at`).
    pub app: Box<ToApp>,
    /// A connection to the front of the computer with this app.
    pub away: Box<ToOther>,
    /// What this computer is called on its network.
    pub computer: String,
}

#[derive(Default)]
struct Now {
    here: Vec<App>,
    /// The pages of the home this computer keeps. No app of its person's:
    /// it is in no list, and never open on the home network.
    home: Option<App>,
    /// The models of that home, for its owner's own programs on this
    /// computer: nobody who comes another way finds them here.
    models: Option<App>,
    kept: Kept,
    /// The port that is open on this computer, once one is.
    port: Option<u16>,
    problem: Option<String>,
    /// This computer's address on the home network, read while an app is open
    /// there.
    ip: Option<String>,
    /// The visits to each app.
    visits: BTreeMap<String, usize>,
}

pub struct Front {
    ways: Ways,
    file: OnceLock<PathBuf>,
    now: Mutex<Now>,
    open: AtomicUsize,
    refused: AtomicUsize,
}

/// Finds the way to another computer's app, with what is held for as long as
/// it is open.
pub type Away<'a> = &'a (dyn Fn(&Elsewhere) -> Result<(Sock, Box<dyn Any>), Why> + Sync);

/// How a connection came in.
#[derive(Clone)]
enum Came<'a> {
    Here {
        caller: Option<Peer>,
        port: u16,
    },
    /// Over the line, for this app.
    Line(String),
    /// From a phone of the home, whose key was proved: the other computers' apps, and
    /// the way to them.
    Phone(&'a [Elsewhere], Away<'a>),
    /// From a phone on its way in, whose key was proved and whose owner said
    /// yes: to the home's pages, for the join and nothing else.
    Joining,
    /// To the port this app has on the home network.
    Network(IpAddr, String),
}

/// One of a number of places, given back when dropped.
struct Slot<'a>(&'a AtomicUsize);
impl<'a> Slot<'a> {
    fn take(count: &'a AtomicUsize, most: usize) -> Option<Self> {
        let slot = Self(count);
        (count.fetch_add(1, Ordering::AcqRel) < most).then_some(slot)
    }
}
impl Drop for Slot<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// A visit counted against its app.
struct Visit<'a>(&'a Front, String);
impl Drop for Visit<'_> {
    fn drop(&mut self) {
        let mut now = self.0.now.lock_ok();
        if let Some(n) = now.visits.get_mut(&self.1) {
            *n -= 1;
            if *n == 0 {
                now.visits.remove(&self.1);
            }
        }
    }
}

impl Front {
    /// This computer's own.
    pub fn here_and_away(link: &Arc<LinkHub>) -> Self {
        let link = link.clone();
        Self::new(Ways {
            caller: Box::new(crate::os::caller),
            allowed: Box::new(crate::os::operator_allowed),
            app: Box::new(|at| match at.strip_prefix(SOCKET) {
                None if at == MODELS => crate::node::asks::at_home()
                    .unwrap_or_else(|| Err(io::ErrorKind::NotFound.into())),
                #[cfg(any(target_os = "macos", target_os = "linux"))]
                Some(path) => std::os::unix::net::UnixStream::connect(path).map(Sock::Unix),
                _ => crate::os::containers::connect(at),
            }),
            away: Box::new(move |app| away::open(&link.line, app)),
            computer: crate::core::facts::hostname(),
        })
    }

    pub fn new(ways: Ways) -> Self {
        Self {
            ways,
            file: OnceLock::new(),
            now: Mutex::default(),
            open: AtomicUsize::new(0),
            refused: AtomicUsize::new(0),
        }
    }

    /// Where it keeps what it knows, read now. Without, nothing is kept.
    pub fn open(&self, file: PathBuf) {
        let kept = std::fs::read(&file).ok();
        let kept = kept.and_then(|text| serde_json::from_slice(&text).ok());
        self.now.lock_ok().kept = kept.unwrap_or_default();
        let _ = self.file.set(file);
    }

    /// The apps of this computer, as they are now.
    pub fn here(&self, apps: Vec<App>) {
        self.now.lock_ok().here = apps;
    }

    /// The home's pages are here, on this socket.
    pub fn home(&self, id: &str, name: &str, socket: &std::path::Path) {
        let at = format!("{SOCKET}{}", socket.display());
        self.now.lock_ok().home = Some(App {
            id: id.into(),
            name: name.into(),
            who: Who::Devices,
            network: false,
            at,
            not: None,
        });
    }

    /// The home's models answer here (node/asks.rs).
    pub fn models(&self) {
        self.now.lock_ok().models = Some(App {
            id: MODELS.into(),
            name: "The models of your home".into(),
            who: Who::Devices,
            network: false,
            at: MODELS.into(),
            not: None,
        });
    }

    /// What a visitor from elsewhere can open here, by ID and name.
    pub fn offers(&self) -> Vec<(String, String)> {
        let now = self.now.lock_ok();
        let all = now.home.iter().chain(&now.here);
        all.map(|a| (a.id.clone(), a.name.clone())).collect()
    }

    /// The other computers' apps, as the home says.
    pub fn there(&self, apps: Vec<Elsewhere>) {
        let mut now = self.now.lock_ok();
        if now.kept.there != apps {
            now.kept.there = apps;
            self.keep(&now.kept);
        }
    }

    fn keep(&self, kept: &Kept) {
        let Some(file) = self.file.get() else { return };
        let text = serde_json::to_vec(kept).unwrap_or_default();
        if let Err(e) = write_atomic(file, &text, Access::Private) {
            tracing::warn!(error = %e, "front: not kept");
        }
    }

    /// Whether an app of this computer is open on the home network from now
    /// on.
    pub fn set_network(&self, app: &str, on: bool) -> Result<(), String> {
        let mut now = self.now.lock_ok();
        if !now.here.iter().any(|a| a.id == app) {
            return Err(format!("there is no app {app} on this computer"));
        }
        let port = now.kept.port_of(app).ok_or("no port is free for it")?;
        let switch = Switch { on: Some(on), port };
        now.kept.network.insert(app.into(), switch);
        self.keep(&now.kept);
        Ok(())
    }

    pub fn report(&self) -> FrontReport {
        let now = self.now.lock_ok();
        let apps = names::all(&now.here, &now.kept.there)
            .into_iter()
            .filter_map(|(label, found)| {
                let address = now.port.map(|port| address(&label, port));
                Some(match found {
                    Found::Here(a) => {
                        let port = now.network_port(&a);
                        Opens {
                            network: Some(port.is_some()),
                            network_address: port
                                .zip(now.ip.as_ref())
                                .map(|(port, ip)| format!("http://{ip}:{port}")),
                            id: a.id,
                            name: a.name,
                            computer: None,
                            address,
                        }
                    }
                    Found::There(a) => Opens {
                        id: a.id,
                        name: a.name,
                        computer: Some(a.computer_name),
                        address,
                        network: None,
                        network_address: None,
                    },
                    Found::Several(_) | Found::Nothing => return None,
                })
            })
            .collect();
        FrontReport {
            apps,
            problem: now.problem.clone(),
            home: (now.home.as_ref().zip(now.port)).map(|(h, port)| address(&h.id, port)),
            models: (now.models.as_ref().zip(now.port)).map(|(m, port)| address(&m.id, port)),
        }
    }

    /// A connection from the home's line to one app of this computer.
    pub fn line(&self, sock: Sock, app: &str) {
        self.serve(sock, Came::Line(app.into()));
    }

    /// A phone's connection to the home.
    pub fn phone(&self, sock: Sock, there: &[Elsewhere], away: Away) {
        self.serve(sock, Came::Phone(there, away));
    }

    /// The same before it is in.
    pub fn joining(&self, sock: Sock) {
        self.serve(sock, Came::Joining);
    }

    /// One connection, to its end.
    fn serve(&self, sock: Sock, came: Came) {
        // A stranger's connections are counted apart: many of them keep
        // nobody else out. What refuses them is `decide`.
        let known = match &came {
            Came::Here { caller, .. } => peer_allowed(caller.as_ref(), &(self.ways.allowed)()),
            Came::Line(_) | Came::Phone(..) | Came::Joining | Came::Network(..) => true,
        };
        let slot = match known {
            true => Slot::take(&self.open, VISITS),
            false => Slot::take(&self.refused, REFUSED),
        };
        let Ok(mut back) = sock.try_clone() else {
            return;
        };
        let _ = back.set_write_timeout(Some(HEAD));
        if slot.is_none() {
            let _ = Why::Full.send(false, &mut back);
            let _ = back.shutdown(Shutdown::Both);
            return;
        }
        let mut visitor = Reader::new(sock);
        let (person, why) = match visitor.head(Some(HEAD)) {
            Ok(None) => return,
            Err(e) if e.kind() != io::ErrorKind::InvalidData => return,
            Err(_) => (false, Why::Garbled),
            Ok(Some(head)) => {
                let person = page::person(&head);
                match self.visit(visitor, head, &came) {
                    Ok(()) => return,
                    Err(why) => (person, why),
                }
            }
        };
        let _ = why.send(person, &mut back);
        let _ = back.shutdown(Shutdown::Write);
        // What the visitor still sends is read for a moment, or the page would
        // be lost with it.
        let _ = back.set_read_timeout(Some(Duration::from_millis(200)));
        let mut left = [0; 4096];
        if (0..64).all(|_| matches!(back.read(&mut left), Ok(1..))) {
            back.hang_up();
        }
        let _ = back.shutdown(Shutdown::Both);
    }

    /// A request to its app, or why not.
    fn visit(&self, visitor: Reader, head: http::Head, came: &Came) -> Result<(), Why> {
        let body = head.request().map_err(|_| Why::Garbled)?;
        let asked = head.one("host").unwrap_or_default();
        let label = decide::label(decide::host(asked).0).unwrap_or_default();
        let (found, network) = {
            let now = self.now.lock_ok();
            let own = |id: &str| {
                let app = now.home.iter().chain(&now.here).find(|a| a.id == id);
                app.map_or(Found::Nothing, |a| Found::Here(a.clone()))
            };
            let home = now.home.iter().find(|h| h.id == label);
            let found = match came {
                // What it asks for is looked at here, before any app is.
                Came::Joining if !head.first[1].starts_with(JOIN) => Found::Nothing,
                Came::Here { .. } | Came::Phone(..) | Came::Joining if home.is_some() => {
                    home.map_or(Found::Nothing, |h| Found::Here(h.clone()))
                }
                Came::Here { .. } if label == MODELS && now.models.is_some() => {
                    now.models.clone().map_or(Found::Nothing, Found::Here)
                }
                Came::Here { .. } => names::find(&label, &now.here, &now.kept.there),
                Came::Phone(there, _) => names::find(&label, &now.here, there),
                Came::Joining => Found::Nothing,
                Came::Line(app) | Came::Network(_, app) => own(app),
            };
            let on = match &found {
                Found::Here(a) => now.network_port(a).is_some(),
                _ => false,
            };
            (found, on)
        };
        let who = match &found {
            Found::Here(a) => a.who,
            _ => Who::Devices,
        };
        let (from, named) = match came {
            Came::Here { caller, port } => (
                From::Here {
                    caller: caller.clone(),
                    allowed: (self.ways.allowed)(),
                },
                Named::App {
                    label: &label,
                    port: *port,
                },
            ),
            Came::Phone(..) | Came::Joining => (
                From::Line,
                Named::App {
                    label: &label,
                    port: 80,
                },
            ),
            // The name it had where the visit came in is that computer's.
            Came::Line(app) => (From::Line, Named::Carried { app }),
            Came::Network(ip, _) => (
                From::Network(*ip),
                Named::Address {
                    computer: &self.ways.computer,
                },
            ),
        };
        decide::decide(&from, who, network, &head, named).map_err(|no| match no {
            No::Stranger => Why::Stranger,
            No::Name => Why::NoApp(shown(asked)),
            No::Page => Why::Page,
        })?;

        match found {
            Found::Nothing => Err(Why::NoApp(shown(&label))),
            Found::Several(all) => {
                let port = match came {
                    Came::Here { port, .. } => *port,
                    _ => 80,
                };
                let all = all.into_iter();
                Err(Why::Which(
                    label,
                    all.map(|(name, on)| (address(&name, port), on)).collect(),
                ))
            }
            Found::Here(a) => {
                let _visit = self.enter(&a.id)?;
                if let Some(why) = a.not {
                    return Err(Why::Off { app: a.name, why });
                }
                let app = (self.ways.app)(&a.at).map_err(|e| {
                    tracing::info!(app = %a.id, error = %e, "front: the app does not answer");
                    Why::Silent(a.name.clone())
                })?;
                let mark = format!("{}~", a.id);
                let last = Last {
                    from: match came {
                        Came::Network(ip, _) => ip.to_canonical().to_string(),
                        _ => "127.0.0.1".into(),
                    },
                    mark: matches!(came, Came::Network(..)).then_some(mark.as_str()),
                };
                self.carried(visitor, head, body, app, Some(&last), a.name)
            }
            Found::There(a) => {
                let _visit = self.enter(&format!("{}/{}", a.computer, a.id))?;
                let (app, _held) = match came {
                    Came::Phone(_, away) => away(&a)?,
                    _ => ((self.ways.away)(&a)?, Box::new(()) as Box<dyn Any>),
                };
                self.carried(visitor, head, body, app, None, a.name)
            }
        }
    }

    fn carried(
        &self,
        visitor: Reader,
        head: http::Head,
        body: http::Body,
        app: Sock,
        last: Option<&Last>,
        name: String,
    ) -> Result<(), Why> {
        carry(visitor, head, body, app, last).map_err(|e| {
            tracing::info!(app = %name, error = %e, "front: no answer");
            Why::Silent(name)
        })
    }

    fn enter(&self, app: &str) -> Result<Visit<'_>, Why> {
        let mut now = self.now.lock_ok();
        let n = now.visits.entry(app.into()).or_default();
        if *n >= EACH {
            return Err(Why::Full);
        }
        *n += 1;
        Ok(Visit(self, app.into()))
    }
}

impl Now {
    /// The port an app has on the home network, while it is open there.
    fn network_port(&self, app: &App) -> Option<u16> {
        let switch = self.kept.network.get(&app.id)?;
        switch.on.unwrap_or(app.network).then_some(switch.port)
    }
}

impl Kept {
    /// The port of an app on the home network: the one it had, or a new one.
    fn port_of(&self, app: &str) -> Option<u16> {
        if let Some(switch) = self.network.get(app) {
            return Some(switch.port);
        }
        let had = |p: &u16| self.network.values().any(|s| s.port == *p);
        NETWORK.into_iter().find(|p| !had(p))
    }
}

/// An app's address in a browser on the computer whose front has `port`.
/// The addresses a computer's own apps have on every other computer of the
/// home, in place of the ones it has for them itself.
pub fn addresses(there: &[Elsewhere], computer: &str, report: &mut FrontReport) {
    for (label, found) in names::all(&[], there) {
        let Found::There(a) = found else { continue };
        let own = report.apps.iter_mut().filter(|o| o.computer.is_none());
        for o in own.filter(|o| a.computer == computer && o.id == a.id) {
            o.address = Some(address(&label, 80));
        }
    }
}

fn address(label: &str, port: u16) -> String {
    match port {
        80 => format!("http://{label}.localhost"),
        port => format!("http://{label}.localhost:{port}"),
    }
}

/// A name somebody typed, short enough to say back.
fn shown(name: &str) -> String {
    let name = name.strip_suffix(".localhost").unwrap_or(name);
    name.chars().filter(|c| !c.is_control()).take(40).collect()
}

#[cfg(test)]
pub(crate) mod tests;
