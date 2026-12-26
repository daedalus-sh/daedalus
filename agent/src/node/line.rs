//! This computer's line to its home (crate::line).
//!
//! **What it needs.** The home says over the link, however that came up, how
//! it is called: its signed note, its relay and a pass (`told`). That is kept,
//! so the next start calls by the line at once. The note is believed only
//! when the key this computer trusts signed it and nothing newer is known.
//!
//! **In which order.** The line first: straight to the home where the
//! networks allow it, else through its relay. Where neither answers, the way
//! the link always went, and the line is tried again in the background; once
//! it answers the link moves over (`better`).

use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use daedalus_core::meeting::address::{Address, Reach};
use daedalus_core::meeting::signed::Bytes32;
use daedalus_core::net::line::{Held, How, Line, Relay, Setup, Stream, KIND};

use crate::identity::{digest, Identity};
use crate::line::{talk, Ask, Kept, Known, Told};
use crate::link::Way;
use crate::meeting::number;
use crate::util::{LockExt, Shutdown};

pub const FILE: &str = "line.json";
/// How long the home has to answer a call. Through a relay without UDP the
/// first one takes about four seconds.
const CALL: Duration = Duration::from_secs(8);
/// How long a new talk may take on a line that is up.
const OPEN: Duration = Duration::from_secs(5);
/// Between two calls that failed, the shortest and the longest. A person waits
/// for these when a computer woke up: its line is gone, and the first call may
/// come before its network.
const AGAIN: Duration = Duration::from_secs(1);
const AGAIN_MAX: Duration = Duration::from_secs(60);
/// The home is asked again this often: its note may be newer, and a pass
/// runs a week.
const ASK_EVERY: Duration = Duration::from_secs(600);
/// The same while it never said: its line may have just come on.
const ASK_FIRST: Duration = Duration::from_secs(15);
/// How often this computer's own address is looked at.
const LOOK: Duration = Duration::from_secs(2);
/// A line that ended sooner than this waits before the next call, so that a
/// network which drops it again and again keeps the way of before.
const STEADY: Duration = Duration::from_secs(60);

#[derive(Default)]
struct Now {
    open: Option<Open>,
    line: Option<Arc<Line>>,
    /// The line, and since when it is up.
    held: Option<(Held, Instant)>,
    /// Who answered there with another key than the trusted one.
    other: Option<Held>,
    /// This computer's own note, and what it says.
    mine: Option<(Reach, String)>,
    /// When the home was asked last on this link, and with which note.
    asked: Option<(Instant, Option<String>)>,
    looked: Option<Instant>,
    /// No call before this, and the wait after the next one that fails.
    not_before: Option<Instant>,
    wait: Duration,
}

/// What the link's loop brings when it starts.
struct Open {
    dir: PathBuf,
    id: Identity,
    kept: Kept,
}

/// Told what a talk is for, on a thread of its own.
pub type Answers = Arc<dyn Fn(String, Stream) + Send + Sync>;

#[derive(Default)]
pub struct NodeLine {
    /// What takes a talk the home opens.
    answers: OnceLock<Answers>,
    now: Mutex<Now>,
    /// One call at a time.
    calling: Mutex<()>,
}

impl NodeLine {
    /// The link's loop starts: `dir` is where the file is.
    pub fn open(&self, dir: PathBuf, id: Identity) {
        let kept = Kept::load(&dir.join(FILE));
        self.now.lock_ok().open = Some(Open { dir, id, kept });
    }

    /// The home this computer trusts is another, or none: nothing said by the
    /// last one is kept, and its line ends.
    pub fn forget(&self) {
        let mut now = self.now.lock_ok();
        now.end();
        let Some(open) = now.open.as_mut() else {
            return;
        };
        if open.kept.home.take().is_some() {
            open.keep();
        }
    }

    /// The home's key is `new` from now on (node/who.rs); where it is stays.
    pub fn follow(&self, new: &[u8; 32]) {
        let mut now = self.now.lock_ok();
        now.end();
        now.not_before = None;
        now.wait = AGAIN;
        let Some(open) = now.open.as_mut() else {
            return;
        };
        if let Some(home) = open.kept.home.as_mut().filter(|home| home.key.0 != *new) {
            let before = std::mem::replace(&mut home.key, Bytes32(*new));
            home.signed_by.get_or_insert(before);
            open.keep();
        }
    }

    /// What to ask the home now, if anything; `fresh` on a new link.
    pub fn ask(&self, fresh: bool) -> Option<Ask> {
        let mut now = self.now.lock_ok();
        now.open.as_ref()?;
        if fresh {
            now.asked = None;
            now.looked = None;
        }
        if now.looked.is_some_and(|at| at.elapsed() < LOOK) {
            return None;
        }
        now.looked = Some(Instant::now());
        let note = match now.note() {
            Ok(note) => note,
            Err(e) => {
                tracing::warn!(
                    error = format!("{e:#}"),
                    "line: this computer's note was not made"
                );
                return None;
            }
        };
        let known = now.open.as_ref().is_some_and(|o| o.kept.home.is_some());
        let every = if known { ASK_EVERY } else { ASK_FIRST };
        let due = match &now.asked {
            None => true,
            Some((at, with)) => at.elapsed() >= every || *with != note,
        };
        if !due {
            return None;
        }
        now.asked = Some((Instant::now(), note.clone()));
        Some(Ask { note })
    }

    /// The home's answer, over a link that proved `key`.
    pub fn told(&self, key: &[u8; 32], told: Told) {
        if let Err(e) = self.take(key, told) {
            tracing::warn!(error = format!("{e:#}"), "line: the home's answer");
        }
    }
    fn take(&self, key: &[u8; 32], told: Told) -> Result<()> {
        let mut locked = self.now.lock_ok();
        let now = &mut *locked;
        let open = now.open.as_mut().context("not started")?;
        let Some(note) = told.note else {
            // The home has no line, or no longer.
            if open.kept.home.take().is_some() {
                open.keep();
            }
            return Ok(());
        };
        let new = Address::open(&note, key)?;
        // A note the key of before signed says nothing beside one of today's.
        let today = |h: &Known| h.key.0 == *key && h.signed_by.is_none();
        let before = open.kept.home.clone().filter(today);
        let mut known = Known {
            key: Bytes32(*key),
            signed_by: None,
            note,
            relay: told.relay,
            pass: told.pass,
        };
        if let Some(before) = &before {
            let held = Address::open(&before.note, key)?;
            // An older note says nothing: the one known stays.
            if held != new && new.newer(&held).is_none() {
                known.note = before.note.clone();
            }
            if known.pass.is_none() && known.relay == before.relay {
                known.pass = before.pass.clone();
            }
        }
        if open.kept.home.as_ref() == Some(&known) {
            return Ok(());
        }
        let moved = before.is_none_or(|b| b.note != known.note || b.pass.is_none());
        let relay = known.relay();
        open.kept.home = Some(known);
        open.keep();
        if moved {
            // Where to call is new: no waiting for the next try.
            now.not_before = None;
            now.wait = AGAIN;
        }
        match (&now.line, relay) {
            (Some(line), Some(relay)) => line.set_relay(&relay),
            (Some(_), None) => Ok(()),
            (None, _) => now.start().map(|_| ()),
        }
    }

    /// Whether the home whose key has the digest `pin` ever said how it is
    /// called.
    pub fn knows(&self, pin: &[u8; 32]) -> bool {
        let now = self.now.lock_ok();
        let home = now.open.as_ref().and_then(|open| open.kept.home.as_ref());
        home.is_some_and(|home| digest(&home.key.0) == *pin)
    }

    /// The link's own talk to that home, calling it first where no line is
    /// up; None where the line does not reach it.
    pub fn link(&self, pin: &[u8; 32]) -> Option<Stream> {
        let held = self.call(pin)?;
        let talk = held.open(talk::LINK, OPEN);
        talk.map_err(|e| {
            tracing::info!(error = %e, "line: no talk");
            self.failed();
        })
        .ok()
    }

    /// The link's talk to whoever answers the home's line with another key,
    /// and that key; once for each answer.
    pub fn other(&self) -> Option<(Stream, [u8; 32])> {
        let held = self.now.lock_ok().other.take()?;
        let talk = held.open(talk::LINK, OPEN).ok()?;
        Some((talk, held.peer))
    }

    /// Another talk to that home over the line that is up, if one is.
    pub fn talk(&self, pin: &[u8; 32], what: &str) -> Option<Stream> {
        let held = self.now.lock_ok().up()?;
        if digest(&held.peer) != *pin {
            return None;
        }
        held.open(what, OPEN).ok()
    }

    /// Another talk over the line that is up, if one is: to the home, whose
    /// line it is.
    pub fn any(&self, what: &str, within: Duration) -> Option<Stream> {
        let held = self.now.lock_ok().up()?;
        held.open(what, within).ok()
    }

    /// What takes the talks the home opens, for every line from now on.
    pub fn answer(&self, answers: Answers) {
        let _ = self.answers.set(answers);
    }

    /// Whether this computer knows a home by its line; None before it looked.
    pub fn has_home(&self) -> Option<bool> {
        let now = self.now.lock_ok();
        now.open.as_ref().map(|open| open.kept.home.is_some())
    }

    /// Hears what the home opens on a line, until it ends.
    fn hear(&self, held: &Held) {
        let Some(answers) = self.answers.get().cloned() else {
            return;
        };
        let talks = match held.talks() {
            Ok(talks) => talks,
            Err(e) => {
                tracing::warn!(error = format!("{e:#}"), "line: the home is not heard");
                return;
            }
        };
        let run = move || {
            while let Ok((what, talk)) = talks.recv() {
                let answers = answers.clone();
                let thread = std::thread::Builder::new().name("line-talk".into());
                if let Err(e) = thread.spawn(move || answers(what, talk)) {
                    tracing::warn!(error = %e, "line: no thread for a talk");
                }
            }
        };
        let _ = std::thread::Builder::new()
            .name("line-talks".into())
            .spawn(run);
    }

    /// The home refused what came over the line, or did not answer: the way
    /// of before is next, and the line waits.
    pub fn failed(&self) {
        let mut now = self.now.lock_ok();
        now.end();
        now.later();
    }

    /// The line that is up, or a new one if it is time to call.
    fn call(&self, pin: &[u8; 32]) -> Option<Held> {
        let _one = self.calling.lock_ok();
        let (line, to) = {
            let mut now = self.now.lock_ok();
            if let Some(held) = now.up() {
                return (digest(&held.peer) == *pin).then_some(held);
            }
            if now.not_before.is_some_and(|at| Instant::now() < at) {
                return None;
            }
            let home = now.open.as_ref()?.kept.home.as_ref()?;
            if digest(&home.key.0) != *pin {
                return None;
            }
            let signer = home.signed_by.unwrap_or(home.key);
            let mut to = Address::open(&home.note, &signer.0).ok()?;
            if home.relay().is_none() {
                // The relay lets nobody in without a pass.
                to.reach.relays.clear();
                if to.reach.direct.is_empty() {
                    return None;
                }
            }
            let line = match &now.line {
                Some(line) if !line.old_pass() => line.clone(),
                _ => match now.start() {
                    Ok(line) => line,
                    Err(e) => {
                        tracing::warn!(error = format!("{e:#}"), "line: not started");
                        now.later();
                        return None;
                    }
                },
            };
            (line, to)
        };
        // Outside the lock: the link asks about the line meanwhile.
        let called = line.dial(&to, CALL);
        let mut now = self.now.lock_ok();
        match called {
            Ok(held) if digest(&held.peer) != *pin => {
                tracing::info!("line: another key answers");
                now.other = Some(held);
                now.later();
                None
            }
            Ok(held) => {
                tracing::info!("line: up");
                self.hear(&held);
                now.held = Some((held.clone(), Instant::now()));
                Some(held)
            }
            Err(e) => {
                tracing::info!(error = format!("{e:#}"), "line: the home does not answer");
                now.later();
                None
            }
        }
    }

    /// Whether a line is up, for a link that goes the way of before.
    pub fn better(&self, pin: &[u8; 32]) -> bool {
        let held = self.now.lock_ok().up();
        held.is_some_and(|held| digest(&held.peer) == *pin)
    }

    /// Calls the home in the background while `wanted` says the link goes
    /// another way, until `stop`.
    pub fn keep_trying(&self, stop: &Shutdown, wanted: impl Fn() -> Option<[u8; 32]>) {
        while !stop.wait(Duration::from_secs(1)) {
            if let Some(pin) = wanted() {
                self.call(&pin);
            }
        }
    }

    #[cfg(test)]
    pub fn running(&self) -> Option<Arc<Line>> {
        self.now.lock_ok().line.clone()
    }

    pub fn close(&self) {
        let line = {
            let mut now = self.now.lock_ok();
            now.end();
            now.line.take()
        };
        if let Some(line) = line {
            line.close();
        }
    }
}

/// How a line goes now; None between two paths.
pub fn way(held: &Held) -> Option<Way> {
    Some(match held.how()? {
        How::Direct => Way::Direct,
        How::Relay => Way::Relay,
    })
}

impl Open {
    fn keep(&self) {
        if let Err(e) = self.kept.keep(&self.dir.join(FILE)) {
            tracing::warn!(error = format!("{e:#}"), "line: not kept");
        }
    }
}

impl Known {
    fn relay(&self) -> Option<Relay> {
        let url = self.relay.clone()?;
        let pass = self.pass.clone()?;
        Some(Relay {
            url,
            pass: Some(pass),
        })
    }
}

impl Now {
    fn up(&mut self) -> Option<Held> {
        let (held, since) = self.held.as_ref()?;
        if !held.ended() {
            return Some(held.clone());
        }
        tracing::info!("line: down");
        if since.elapsed() < STEADY {
            self.later();
        } else {
            self.not_before = None;
            self.wait = AGAIN;
        }
        self.held = None;
        None
    }

    fn end(&mut self) {
        if let Some(held) = self.other.take() {
            held.end();
        }
        if let Some((held, _)) = self.held.take() {
            held.end();
        }
    }

    fn later(&mut self) {
        let wait = self.wait.clamp(AGAIN, AGAIN_MAX);
        self.not_before = Some(Instant::now() + wait);
        self.wait = wait * 2;
    }

    fn start(&mut self) -> Result<Arc<Line>> {
        if let Some(old) = self.line.take() {
            old.close();
        }
        let open = self.open.as_ref().context("not started")?;
        let relay = open.kept.home.as_ref().and_then(Known::relay);
        let line = Arc::new(Line::start(
            &open.id,
            Setup {
                address_key: open.kept.address_key.0,
                port: Some(0),
                relays: relay.into_iter().collect(),
                roots: vec![],
            },
        )?);
        // The address key is new where there was no file.
        open.keep();
        self.line = Some(line.clone());
        Ok(line)
    }

    /// This computer's note, signed again when what it says changed.
    fn note(&mut self) -> Result<Option<String>> {
        let (Some(line), Some(open)) = (&self.line, &self.open) else {
            return Ok(None);
        };
        let reach = line.reach();
        debug_assert_eq!(reach.kind, KIND);
        if self.mine.as_ref().is_none_or(|(said, _)| *said != reach) {
            let number = number::next(&open.dir.join(number::FILE))?;
            let note = Address::sign(&open.id, number, reach.clone())?;
            self.mine = Some((reach, note));
        }
        Ok(self.mine.as_ref().map(|(_, note)| note.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A line that is lost soon after it came up, and two calls nobody
    /// answers: seconds in all. One that never stays is called once a minute.
    #[test]
    fn a_computer_that_woke_calls_again_within_seconds() {
        let mut now = Now::default();
        let mut wait = || {
            now.later();
            now.not_before.unwrap() - Instant::now()
        };
        let first: Duration = (0..3).map(|_| wait()).sum();
        assert!(first < Duration::from_secs(10), "{first:?}");
        let last = (0..5).map(|_| wait()).last().unwrap();
        assert!(last > AGAIN_MAX - Duration::from_secs(5), "{last:?}");
    }
}
