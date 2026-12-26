//! The home's end of the direct lines (crate::line): it answers its
//! computers, and tells each over the link how to call.
//!
//! **When it is on.** From the first time the meeting server answers, and
//! then for good, with or without that server: on the home's own network a
//! line needs nobody else. `[controller] line = false` keeps it off, and the
//! computers forget it with their next question.
//!
//! **The meeting server knows the home by its key.** After a rotation the home
//! says its words there (`who::Words`), and again whenever its relay turns it
//! away, since that server keeps them in memory alone.
//!
//! **Who may speak** is one question, `Registry::may_speak`. It is asked
//! before anything a caller says is read, and again while its line is open.
//!
//! **What a line carries** is one of `talk`'s names: the link, which then
//! goes through the same admission as over TCP, the session host's own
//! connection, which the home only passes on, and visits to the apps of its
//! other computers (visits.rs).

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::Shutdown as Half;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use daedalus_core::meeting::address::{Address, Reach};
use daedalus_core::meeting::pass::{For, Pass, LINE_LIFE};
use daedalus_core::net::line::{Held, Line, Relay, Setup, Stream, KIND};

use super::link::Registry;
use super::rotation::Keys;
use super::visits::Visits;
use crate::identity::{node_id_of, Identity};
use crate::line::{talk, Ask, Kept, Told};
use crate::meeting::{number, Server};
use crate::net::{Dialer, Sock};
use crate::node::front::{self, FrontReport};
use crate::util::{LockExt, Shutdown};

pub const FILE: &str = "home-line.json";
/// How often the meeting server is asked whether it is there, until it was
/// once.
const HEALTH: Duration = Duration::from_secs(60);
/// A pass runs a week; it is made anew after a day, in seconds of the clock,
/// which goes on while a computer sleeps.
const PASS_FRESH: i64 = 24 * 3600;
/// How often the home's words are said to a server that did not take them.
const SAY_AGAIN: Duration = Duration::from_secs(30);
const SESSION_DIAL: Duration = Duration::from_secs(10);

pub struct Place {
    pub keys: Arc<Keys>,
    pub registry: Weak<Registry>,
    pub server: Server,
    /// Where its files are.
    pub dir: PathBuf,
    /// The UDP port computers on the same network call: the link's own
    /// number, which the host's firewall lets in. `None` is by the relay
    /// alone.
    pub port: Option<u16>,
    /// The way to the home's apps.
    pub visits: Arc<Visits>,
}

#[derive(Default)]
struct Now {
    on: Option<On>,
    /// The line of each computer, by its key.
    held: HashMap<[u8; 32], Held>,
    /// Each computer's newest note.
    notes: HashMap<[u8; 32], Address>,
}

/// While it answers.
struct On {
    line: Arc<Line>,
    id: Identity,
    /// The time of the pass it showed first (`Line::old_pass`).
    since: i64,
    note: Option<(Reach, String)>,
    passes: HashMap<String, (String, i64)>,
}

/// What the meeting server was told of who holds the settings, and when.
#[derive(Default)]
struct Said {
    words: Option<String>,
    at: Option<Instant>,
}

pub struct HomeLine {
    place: Place,
    now: Mutex<Now>,
    stop: Shutdown,
}

/// The home's lines, open while held.
pub struct Open(Arc<HomeLine>, Option<std::thread::JoinHandle<()>>);
impl Drop for Open {
    fn drop(&mut self) {
        self.0.stop.stop();
        if let Some(thread) = self.1.take() {
            let _ = thread.join();
        }
        self.0.off();
    }
}

fn unix() -> i64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.map_or(0, |t| t.as_secs() as i64)
}

impl HomeLine {
    /// Starts it, or waits for the meeting server to be there.
    pub fn open(place: Place) -> Result<Open> {
        let this = Arc::new(Self {
            place,
            now: Mutex::default(),
            stop: Shutdown::new(),
        });
        if let Some(registry) = this.place.registry.upgrade() {
            registry.answer_line(&this);
        }
        let run = this.clone();
        let thread = std::thread::Builder::new()
            .name("home-line".into())
            .spawn(move || run.run())?;
        Ok(Open(this, Some(thread)))
    }

    fn run(self: Arc<Self>) {
        let file = self.place.dir.join(FILE);
        let mut kept = Kept::load(&file);
        let mut asked: Option<Instant> = None;
        let mut said = Said::default();
        while !self.stop.is_stopped() {
            if !kept.on && asked.is_none_or(|at| at.elapsed() >= HEALTH) {
                asked = Some(Instant::now());
                if self.place.server.on() {
                    kept.on = true;
                    if let Err(e) = kept.keep(&file) {
                        tracing::warn!(error = format!("{e:#}"), "line: not kept");
                    }
                }
            }
            if kept.on {
                if let Err(e) = self.keep_up(&kept) {
                    tracing::warn!(error = format!("{e:#}"), "line: the home's end");
                }
            }
            self.say_who(&mut said);
            self.now.lock_ok().held.retain(|_, held| !held.ended());
            if self.stop.wait(Duration::from_secs(5)) {
                return;
            }
        }
    }

    fn say_who(&self, said: &mut Said) {
        let registry = self.place.registry.upgrade();
        let words = registry.and_then(|r| r.who()?.words());
        let Some(words) = words else {
            return;
        };
        let refused = {
            let now = self.now.lock_ok();
            now.on.as_ref().is_some_and(|on| on.line.refused())
        };
        let known = said.words.as_ref() == Some(&words);
        if (known && !refused) || said.at.is_some_and(|at| at.elapsed() < SAY_AGAIN) {
            return;
        }
        said.at = Some(Instant::now());
        match self.place.server.say_who(&words) {
            Ok(()) => said.words = Some(words),
            Err(e) => {
                tracing::warn!(
                    error = format!("{e:#}"),
                    "line: the meeting server does not know this home's new key"
                );
            }
        }
    }

    /// Its line under the key the home has now (a rotation moves it), with a
    /// pass that has not ended.
    fn keep_up(self: &Arc<Self>, kept: &Kept) -> Result<()> {
        let id = self.place.keys.forward();
        let held = {
            let now = self.now.lock_ok();
            now.on.as_ref().map(|on| {
                (
                    on.line.clone(),
                    on.id.public_key() == id.public_key(),
                    on.since,
                )
            })
        };
        let line = match held {
            // One that the relay turned away for a pass that ended starts
            // again with the new one.
            Some((line, true, since))
                if !(line.old_pass() && (line.refused() || unix() - since >= LINE_LIFE)) =>
            {
                line
            }
            old => {
                if old.is_some() {
                    self.off();
                }
                self.start(kept, id)?
            }
        };
        let mine = line.address();
        let pass = {
            let mut now = self.now.lock_ok();
            let on = now.on.as_mut().context("just stopped")?;
            let known = on.passes.get(&mine).map(|(pass, _)| pass.clone());
            let pass = on.pass(&self.place.server, &mine)?;
            (known.as_ref() != Some(&pass)).then_some(pass)
        };
        if let Some(pass) = pass {
            line.set_relay(&Relay {
                url: self.place.server.url().into(),
                pass: Some(pass),
            })?;
        }
        Ok(())
    }

    fn start(self: &Arc<Self>, kept: &Kept, id: Identity) -> Result<Arc<Line>> {
        let line = Arc::new(Line::start(
            &id,
            Setup {
                address_key: kept.address_key.0,
                port: self.place.port,
                relays: vec![],
                roots: vec![],
            },
        )?);
        let registry = self.place.registry.clone();
        let speaks = move |key: &[u8; 32]| registry.upgrade().is_some_and(|r| r.may_speak(key));
        let this = Arc::downgrade(self);
        line.answer(Arc::new(speaks), move |held| {
            let this = this.clone();
            let spawned = std::thread::Builder::new()
                .name("line".into())
                .spawn(move || {
                    if let Some(this) = this.upgrade() {
                        this.serve(held);
                    }
                });
            if let Err(e) = spawned {
                tracing::warn!(error = %e, "line: no thread for a computer");
            }
        })?;
        tracing::info!(
            port = self.place.port,
            "line: the home answers its computers"
        );
        self.now.lock_ok().on = Some(On {
            line: line.clone(),
            id,
            since: unix(),
            note: None,
            passes: HashMap::new(),
        });
        Ok(line)
    }

    fn off(&self) {
        let on = {
            let mut now = self.now.lock_ok();
            for (_, held) in now.held.drain() {
                held.end();
            }
            now.on.take()
        };
        if let Some(on) = on {
            on.line.close();
        }
    }

    /// One computer's line, until it ends.
    fn serve(self: &Arc<Self>, held: Held) {
        let peer = held.peer;
        let node = node_id_of(&peer);
        let talks = match held.talks() {
            Ok(talks) => talks,
            Err(e) => {
                tracing::warn!(%node, error = format!("{e:#}"), "line: not heard");
                return;
            }
        };
        tracing::info!(%node, "line: a computer is on its line");
        // The newest is its line: it calls again when the last one is lost.
        if let Some(old) = self.now.lock_ok().held.insert(peer, held.clone()) {
            old.end();
        }
        while let Ok((what, talk)) = talks.recv() {
            let Some(registry) = self.place.registry.upgrade() else {
                break;
            };
            let (keys, stop) = (self.place.keys.clone(), self.stop.clone());
            let (node, this) = (node.clone(), self.clone());
            let spawned = std::thread::Builder::new()
                .name("line-talk".into())
                .spawn(move || match what.as_str() {
                    talk::LINK => super::link::serve_line(talk, &registry, &keys, &stop),
                    talk::APPS => this.place.visits.tell(talk, &registry, &peer, &node),
                    talk::VISIT => {
                        this.place.visits.visit(talk, &this, &registry, &peer, &node);
                    }
                    talk::ASK => this.place.visits.asked(talk, &registry, &peer, &node),
                    talk::SESSIONS => {
                        let address = registry.sessions_for(&peer);
                        if let Err(e) = sessions(talk, address) {
                            tracing::info!(%node, error = format!("{e:#}"), "line: the session host");
                        }
                    }
                    _ => tracing::info!(%node, "line: a talk this home does not know"),
                });
            if let Err(e) = spawned {
                tracing::warn!(error = %e, "line: no thread for a talk");
            }
        }
        held.end();
        tracing::info!(%node, "line: a computer left its line");
    }

    /// The link's `line`, asked by an approved computer over its link. An
    /// error while there is no line yet: the computer keeps what it knows and
    /// asks again. A home that has none at all says so (`Told::default`).
    pub fn tell(&self, key: &[u8; 32], ask: &Ask) -> Result<Told> {
        let mut now = self.now.lock_ok();
        let on = now.on.as_mut().context("no line yet")?;
        let reach = on.line.reach();
        if on.note.as_ref().is_none_or(|(said, _)| *said != reach) {
            let number = number::next(&self.place.dir.join(number::FILE))?;
            let note = Address::sign(&on.id, number, reach.clone())?;
            on.note = Some((reach, note));
        }
        let mut told = Told {
            note: on.note.as_ref().map(|(_, note)| note.clone()),
            relay: Some(self.place.server.url().into()),
            pass: None,
        };
        if let Some(note) = &ask.note {
            let theirs = Address::open(note, key)?;
            anyhow::ensure!(theirs.reach.kind == KIND, "an address of another kind");
            told.pass = Some(on.pass(&self.place.server, &theirs.reach.address)?);
            let newest = match now.notes.get(key) {
                Some(known) => theirs.newer(known),
                None => Some(theirs),
            };
            if let Some(newest) = newest {
                now.notes.insert(*key, newest);
            }
        }
        Ok(told)
    }

    /// The line to the computer with this key, if it is up.
    pub fn held(&self, key: &[u8; 32]) -> Option<Held> {
        let held = self.now.lock_ok().held.get(key).cloned();
        held.filter(|held| !held.ended())
    }

    /// The addresses the apps of this computer have on every other one.
    pub fn addresses(&self, id: &str, report: &mut FrontReport) {
        if let Some(registry) = self.place.registry.upgrade() {
            let there = self.place.visits.all(&registry, "");
            front::addresses(&there, id, report);
        }
    }

    /// A request from a phone (link/accept.rs), to its end.
    pub fn phone(&self, visitor: Sock, joins: bool) {
        let Some(registry) = self.place.registry.upgrade() else {
            return;
        };
        self.place.visits.phone(visitor, joins, self, &registry);
    }

    /// Where the computer with this key said it is reached.
    pub fn note(&self, key: &[u8; 32]) -> Option<Address> {
        self.now.lock_ok().notes.get(key).cloned()
    }
}

impl On {
    /// The home's word to the relay for this address, a day old at most.
    fn pass(&mut self, server: &Server, address: &str) -> Result<String> {
        let now = unix();
        self.passes
            .retain(|_, (_, at)| (0..PASS_FRESH).contains(&(now - *at)));
        if let Some((pass, _)) = self.passes.get(address) {
            return Ok(pass.clone());
        }
        let line = For::Line(address.into());
        let pass = Pass::sign(&self.id, &server.name, line, now)?;
        self.passes.insert(address.into(), (pass.clone(), now));
        Ok(pass)
    }
}

/// Passes a talk on to the session host, which proves itself to the caller
/// and checks the caller's key: nothing here is read.
fn sessions(talk: Stream, address: Option<String>) -> Result<()> {
    let address = address.context("not for this computer, or none runs here")?;
    let host = Dialer::Direct.connect(&address, SESSION_DIAL);
    let host = host.map_err(anyhow::Error::msg)?;
    host.set_nodelay()?;
    both(Sock::Line(talk), host)?;
    Ok(())
}

/// What each side says, to the other, until both are done.
pub(super) fn both(a: Sock, b: Sock) -> std::io::Result<()> {
    let (back_from, back_to) = (b.try_clone()?, a.try_clone()?);
    let back = std::thread::Builder::new()
        .name("line-talk".into())
        .spawn(move || carry(back_from, back_to))?;
    carry(a, b);
    let _ = back.join();
    Ok(())
}

/// One direction, until it ends; an error ends the other one too.
fn carry(mut from: Sock, mut to: Sock) {
    let mut part = vec![0; 16 * 1024];
    let whole = loop {
        match from.read(&mut part) {
            Ok(0) => break true,
            Ok(n) if to.write_all(&part[..n]).is_ok() => {}
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            _ => break false,
        }
    };
    if whole {
        let _ = to.shutdown(Half::Write);
    } else {
        let _ = to.shutdown(Half::Both);
        let _ = from.shutdown(Half::Both);
    }
}

#[cfg(all(test, not(windows)))]
mod tests;
