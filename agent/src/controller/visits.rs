//! The home between a visitor and an app on another of its computers (card
//! 10.4, node/front/): each computer has its one line here, so a visit comes
//! in on the visitor's and goes out on the app's.
//!
//! **Who may** is `Registry::may_speak`, asked before anything a computer says
//! on its line is read and again for each visit. A line whose computer leaves
//! the home is cut, and what it carries with it.
//!
//! **What the home reads** is which app is asked for. The request itself it
//! passes on as it comes; it is checked by the front where the app is.
//!
//! **A phone** has no front of its own: this one is its (`phone`). Its
//! request comes over the link's TLS, which proved the phone's key.
//!
//! **Apps of the home itself.** A server whose apps have a front of their own
//! (Traefik) keeps it. `[[controller.front]]` names the ones that were moved to
//! this one, each with where it answers; there are none unless it says so. A
//! home that a computer keeps itself has one front for everything, that
//! computer's.

use std::any::Any;
use std::collections::BTreeMap;
use std::io::{ErrorKind, Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use daedalus_core::net::line::Stream;
use daedalus_plan::document::Who;
use serde::{Deserialize, Serialize};

use super::line::HomeLine;
use super::link::Registry;
use crate::core::config::MovedApp;
use crate::ipc::door::Allowed;
use crate::line::talk;
use crate::link::wire::{NodeKind, NodeState};
use crate::net::Sock;
use crate::node::asks;
use crate::node::front::{one_line, App, Ask, Elsewhere, Front, Said, Ways, Why, SOCKET};
use crate::util::{write_atomic, Access, LockExt};

pub const FILE: &str = "home-apps.json";
/// What the home itself is called where a computer's ID stands.
pub const HOME: &str = "home";
/// How long the computer with the app has to answer. The visitor's waits a
/// little longer (node/front/away.rs), and knows by then that the home does.
const WAY: Duration = Duration::from_millis(700);
const LOOK: Duration = Duration::from_millis(500);
/// Visits at once to one computer. Its line takes 64 talks, the link's too.
const EACH: usize = 48;

/// An app, by ID and name.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Has {
    id: String,
    name: String,
}

/// The apps of each computer, by its ID. Kept: one that sleeps while the home
/// starts again still has its apps.
type Known = BTreeMap<String, Vec<Has>>;

pub struct Visits {
    file: PathBuf,
    known: Mutex<Known>,
    /// The home's own: this computer's, or one for the apps that were moved
    /// to it (`moved`).
    front: Arc<Front>,
    computer: String,
    under_way: Mutex<BTreeMap<String, Arc<AtomicUsize>>>,
}

/// A front for the apps of a server that has another one.
pub fn moved(moved: Vec<MovedApp>) -> Arc<Front> {
    let front = Front::new(Ways {
        // Nobody comes in here but over the line.
        caller: Box::new(|_, _| None),
        allowed: Box::new(|| Allowed { peers: vec![] }),
        app: Box::new(|at| match at.strip_prefix(SOCKET) {
            #[cfg(unix)]
            Some(path) => std::os::unix::net::UnixStream::connect(path).map(Sock::Unix),
            _ => {
                let at = at.parse().map_err(|_| ErrorKind::InvalidInput)?;
                TcpStream::connect_timeout(&at, Duration::from_secs(5)).map(Sock::Tcp)
            }
        }),
        away: Box::new(|app| Err(Why::NoApp(app.id.clone()))),
        computer: crate::core::facts::hostname(),
    });
    front.here(
        moved
            .into_iter()
            .map(|m| App {
                id: m.id,
                name: m.name,
                who: Who::Devices,
                network: false,
                at: m.at.to_string(),
                not: None,
            })
            .collect(),
    );
    Arc::new(front)
}

impl Visits {
    pub fn new(dir: &std::path::Path, front: Arc<Front>) -> Self {
        let file = dir.join(FILE);
        let known = std::fs::read(&file).ok();
        let known = known.and_then(|text| serde_json::from_slice(&text).ok());
        Self {
            file,
            known: Mutex::new(known.unwrap_or_default()),
            front,
            computer: crate::core::facts::hostname(),
            under_way: Mutex::default(),
        }
    }

    /// The apps that open at `asker`: those of every other computer of the
    /// home.
    pub(super) fn all(&self, registry: &Registry, asker: &str) -> Vec<Elsewhere> {
        let computers = registry.list().into_iter().filter(|c| {
            matches!(c.state, NodeState::Approved) && matches!(c.kind, NodeKind::Agent)
        });
        let computers: Vec<_> = computers.collect();
        let mut known = self.known.lock_ok();
        let before = known.clone();
        for c in &computers {
            // Without a status it was not heard since the home started.
            let Some(status) = &c.status else { continue };
            let front = status.front.iter().flat_map(|f| &f.apps);
            let own = front.filter(|a| a.computer.is_none());
            let has: Vec<_> = own
                .map(|a| Has {
                    id: a.id.clone(),
                    name: a.name.clone(),
                })
                .collect();
            if has.is_empty() {
                known.remove(&c.id);
            } else {
                known.insert(c.id.clone(), has);
            }
        }
        if *known != before {
            known.retain(|id, _| computers.iter().any(|c| c.id == *id));
            let text = serde_json::to_vec(&*known).unwrap_or_default();
            if let Err(e) = write_atomic(&self.file, &text, Access::Private) {
                tracing::warn!(error = %e, "visits: the apps are not kept");
            }
        }
        let own = self.front.offers().into_iter();
        let mut all: Vec<_> = own
            .map(|(id, name)| Elsewhere {
                id,
                name,
                computer: HOME.into(),
                computer_name: self.computer.clone(),
            })
            .collect();
        for c in computers.iter().filter(|c| c.id != asker) {
            let name = registry.node_name(&c.id).unwrap_or_else(|| c.id.clone());
            let has = known.get(&c.id).into_iter().flatten();
            all.extend(has.map(|a| Elsewhere {
                id: a.id.clone(),
                name: a.name.clone(),
                computer: c.id.clone(),
                computer_name: name.clone(),
            }));
        }
        all
    }

    /// `talk::APPS`: all of them, and again whenever they change.
    pub fn tell(&self, talk: Stream, registry: &Registry, key: &[u8; 32], asker: &str) {
        let mut to = Sock::Line(talk);
        let mut said = None;
        let _ = to.set_write_timeout(Some(Duration::from_secs(10)));
        while registry.may_speak(key) {
            let all = self.all(registry, asker);
            if said.as_ref() != Some(&all) {
                if to.write_all(&one_line(&all)).is_err() {
                    return;
                }
                said = Some(all);
            }
            // Nothing is asked here: this waits, and notices the end.
            let _ = to.set_read_timeout(Some(LOOK));
            match to.read(&mut [0; 64]) {
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
                _ => return,
            }
        }
    }

    /// A phone's request, to its end: found, checked and answered here, as a
    /// computer's own front does. One that `joins` finds its way in alone.
    pub fn phone(&self, visitor: Sock, joins: bool, line: &HomeLine, registry: &Registry) {
        if joins {
            return self.front.joining(visitor);
        }
        let away = |app: &Elsewhere| {
            let ask = Ask {
                app: app.id.clone(),
                computer: Some(app.computer.clone()),
            };
            match self.way(&ask, line, registry, "") {
                Ok(Some((to, place))) => Ok((to, Box::new(place) as Box<dyn Any>)),
                Ok(None) | Err(Said::Gone) => Err(Why::NoApp(app.id.clone())),
                Err(Said::Full) => Err(Why::Full),
                Err(_) => Err(Why::Asleep {
                    app: app.name.clone(),
                    computer: app.computer_name.clone(),
                }),
            }
        };
        let mut there = self.all(registry, "");
        there.retain(|a| a.computer != HOME);
        self.front.phone(visitor, &there, &away);
    }

    /// `talk::VISIT`: to the app, or why not.
    pub fn visit(
        &self,
        talk: Stream,
        line: &HomeLine,
        registry: &Registry,
        key: &[u8; 32],
        asker: &str,
    ) {
        let mut from = Sock::Line(talk);
        if !registry.may_speak(key) {
            return;
        }
        let Some(ask) = Ask::read(&mut from) else {
            return;
        };
        if !Said::Asking.say(&mut from) {
            return;
        }
        let to = match self.way(&ask, line, registry, asker) {
            Ok(to) => to,
            Err(said) => {
                said.say(&mut from);
                return;
            }
        };
        if !Said::Go.say(&mut from) {
            return;
        }
        let _ = from.set_write_timeout(None);
        match to {
            None => self.front.line(from, &ask.app),
            Some((to, _place)) => {
                let _ = to.set_write_timeout(None);
                let _ = super::line::both(from, to);
            }
        }
    }

    /// `talk::ASK`: an app on one of its computers asks the models of a home
    /// that is kept here. That computer looked whether it is the app; here it
    /// is asked whether the app is one of that computer's.
    pub fn asked(&self, talk: Stream, registry: &Registry, key: &[u8; 32], asker: &str) {
        let mut from = Sock::Line(talk);
        if !registry.may_speak(key) {
            return;
        }
        let Some(ask) = Ask::read(&mut from) else {
            return;
        };
        let has = self.all(registry, "");
        let known = has.iter().any(|a| a.computer == asker && a.id == ask.app);
        // A server's own gateway answers its apps, and nothing answers here.
        if !known || !asks::is_home() {
            Said::Gone.say(&mut from);
        } else if Said::Go.say(&mut from) {
            asks::to_home(from);
        }
    }

    /// The way to an app: none where it is the home's own.
    #[allow(clippy::type_complexity)]
    fn way(
        &self,
        ask: &Ask,
        line: &HomeLine,
        registry: &Registry,
        asker: &str,
    ) -> Result<Option<(Sock, Place)>, Said> {
        let until = Instant::now() + WAY;
        let computer = ask.computer.as_deref().unwrap_or(HOME);
        let all = self.all(registry, asker);
        if !all
            .iter()
            .any(|a| a.computer == computer && a.id == ask.app)
        {
            return Err(Said::Gone);
        }
        if computer == HOME {
            return Ok(None);
        }
        let found = registry.get(computer, false).map_err(|_| Said::Gone)?;
        let key = hex::decode(&found.node.public_key).ok();
        let key: [u8; 32] = key.and_then(|k| k.try_into().ok()).ok_or(Said::Gone)?;
        let held = line.held(&key).ok_or(Said::Asleep)?;
        let count = self
            .under_way
            .lock_ok()
            .entry(computer.into())
            .or_default()
            .clone();
        let place = Place::take(count).ok_or(Said::Full)?;
        let to = held.open(talk::VISIT, WAY).map_err(|_| Said::Asleep)?;
        let mut to = Sock::Line(to);
        let ask = Ask {
            app: ask.app.clone(),
            computer: None,
        };
        match ask.say(&mut to, until) {
            Some(Said::Go) => Ok(Some((to, place))),
            Some(other) => Err(other),
            None => Err(Said::Asleep),
        }
    }
}

/// One of the visits a computer takes at once, given back when dropped.
struct Place(Arc<AtomicUsize>);
impl Place {
    fn take(count: Arc<AtomicUsize>) -> Option<Self> {
        let place = Self(count);
        (place.0.fetch_add(1, Ordering::AcqRel) < EACH).then_some(place)
    }
}
impl Drop for Place {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}
