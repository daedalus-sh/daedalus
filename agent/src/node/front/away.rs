//! An app of another computer. This computer has one line, to its home, and
//! the home has one to each of its computers (crate::line): a visit is a talk
//! (`talk::VISIT`) from here to the home and from the home to the computer
//! with the app. Its first line says which app (`Ask`), the answer to it that
//! the way is open or not (`Said`), and what follows is the visitor's
//! request, checked here and once more where the app is.
//!
//! The home also says which apps there are (`talk::APPS`): a line with all of
//! them, and another one whenever that changes.

use std::io::{BufRead, BufReader, Read, Write};
use std::sync::Arc;
use std::time::{Duration, Instant};

use daedalus_core::net::line::Stream;
use serde::{Deserialize, Serialize};

use super::{carry, Elsewhere, Front, Why};
use crate::line::talk;
use crate::net::Sock;
use crate::node::line::NodeLine;
use crate::util::Shutdown;

/// How long the way to the app may take before a page says that its computer
/// does not answer. A person sees something within a second.
const WAY: Duration = Duration::from_millis(900);
/// The longest `Ask` or `Said`, and the longest list.
pub const LINE: usize = 4096;
const LIST: u64 = 1 << 20;
/// How long the other side has to say its first line.
const FIRST: Duration = Duration::from_secs(5);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Ask {
    pub app: String,
    /// The computer it is on; none when that computer is the one asked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub computer: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Said {
    /// The home, at once: it is awake, and asks the computer with the app.
    /// Whoever hears no more knows which of the two does not answer.
    Asking,
    Go,
    /// The computer it is on has no line now, or does not answer.
    Asleep,
    /// There is no such app any more, or none for the one who asks.
    Gone,
    /// Too many visits to that computer at once.
    Full,
}

impl Ask {
    /// Reads one, as the side that is asked.
    pub fn read(from: &mut Sock) -> Option<Self> {
        let line = carry::line(from, LINE, FIRST).ok()?;
        serde_json::from_str(&line).ok()
    }
    /// Asks, and waits for the answer until `until`.
    pub fn say(&self, to: &mut Sock, until: Instant) -> Option<Said> {
        let left =
            || Some(until.saturating_duration_since(Instant::now())).filter(|d| !d.is_zero());
        to.set_write_timeout(Some(left()?)).ok()?;
        to.write_all(&one_line(self)).ok()?;
        let mut asked = None;
        loop {
            let said = left().and_then(|d| carry::line(to, LINE, d).ok());
            match said.and_then(|s| serde_json::from_str(&s).ok()) {
                Some(Said::Asking) => asked = Some(Said::Asleep),
                None => return asked,
                said => return said,
            }
        }
    }
}

impl Said {
    pub fn say(self, to: &mut Sock) -> bool {
        let _ = to.set_write_timeout(Some(FIRST));
        to.write_all(&one_line(&self)).is_ok()
    }
}

pub fn one_line(what: &impl Serialize) -> Vec<u8> {
    let mut line = serde_json::to_vec(what).unwrap_or_default();
    line.push(b'\n');
    line
}

/// A connection to the front of the computer with this app.
pub fn open(line: &NodeLine, app: &Elsewhere) -> Result<Sock, Why> {
    let until = Instant::now() + WAY;
    let no_home = || Why::NoHome(app.name.clone());
    let talk = line.any(talk::VISIT, WAY).ok_or_else(no_home)?;
    let mut sock = Sock::Line(talk);
    let ask = Ask {
        app: app.id.clone(),
        computer: Some(app.computer.clone()),
    };
    match ask.say(&mut sock, until) {
        Some(Said::Go) => Ok(sock),
        Some(Said::Asleep) => Err(Why::Asleep {
            app: app.name.clone(),
            computer: app.computer_name.clone(),
        }),
        Some(Said::Gone) => Err(Why::NoApp(app.id.clone())),
        Some(Said::Full) => Err(Why::Full),
        Some(Said::Asking) | None => Err(no_home()),
    }
}

/// What the home opens on this computer's line: visits to the apps here.
/// Set before the first call, so that no line is up without it.
pub fn answer(front: &Arc<Front>, line: &NodeLine) {
    let front = Arc::downgrade(front);
    line.answer(Arc::new(move |what: String, talk: Stream| {
        let Some(front) = front.upgrade().filter(|_| what == talk::VISIT) else {
            return;
        };
        let mut sock = Sock::Line(talk);
        // The line is the home's: it proved the key this computer trusts.
        let Some(ask) = Ask::read(&mut sock).filter(|a| a.computer.is_none()) else {
            return;
        };
        if Said::Go.say(&mut sock) {
            front.line(sock, &ask.app);
        }
    }));
}

/// Keeps the list of the other computers' apps, until `stop`.
pub fn follow(front: &Front, line: &NodeLine, stop: &Shutdown) {
    while !stop.is_stopped() {
        // Out of its home, a computer knows no app but its own.
        if line.has_home() == Some(false) {
            front.there(vec![]);
        }
        let mut heard = false;
        if let Some(talk) = line.any(talk::APPS, WAY) {
            let mut from = BufReader::new(talk);
            loop {
                let mut text = Vec::new();
                let read = (&mut from).take(LIST).read_until(b'\n', &mut text);
                if !matches!(read, Ok(1..)) || !text.ends_with(b"\n") {
                    break;
                }
                let Ok(apps) = serde_json::from_slice::<Vec<Elsewhere>>(&text) else {
                    break;
                };
                heard = true;
                front.there(apps);
            }
        }
        // A home that is older knows no such talk.
        stop.wait(Duration::from_secs(if heard { 1 } else { 5 }));
    }
}
