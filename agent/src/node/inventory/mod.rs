//! What this computer has, ours or not: its open ports, DNS, remote login
//! (SSH), shared folders and what starts by itself. Reading only.
//!
//! - **One function for each thing and system**, `os::inventory`: it reads the
//!   system's own short answers and files and gives back what is below. The
//!   text is taken apart here, so its tests run on every system.
//! - **One shape** (`Thing`): what it is, who can reach it, whose it is, and
//!   what is wrong with it. What the system does not tell is said beside them
//!   (`Part::untold`), never guessed.
//! - **Whose it is** comes from what Daedalus knows it made (owner.rs): its own
//!   process, the services its installer registers, and the server's site.
//! - **Private.** Read when somebody looks and then forgotten: it is in no
//!   status, log or metric, and leaves this computer for its home alone, when
//!   `allow` has `inventory`. Of a program its name is taken, never its command
//!   line; of a settings file the few lines named here, never a key.

pub mod dns;
pub mod firewall;
pub mod owner;
pub mod ports;
pub mod sharing;
pub mod ssh;
pub mod starts;

use serde::{Deserialize, Serialize};

pub use owner::{Known, Owner, Site, Whose};

/// Who can reach a thing, from the narrowest.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Reach {
    /// This computer alone.
    Here,
    /// The home network.
    Home,
    /// Anyone who can reach this computer.
    Anyone,
    /// The system did not tell.
    #[serde(other)]
    Unknown,
}

impl Reach {
    /// How wide it is; not known is more than nobody.
    fn width(self) -> u8 {
        match self {
            Reach::Here => 0,
            Reach::Unknown => 1,
            Reach::Home => 2,
            Reach::Anyone => 3,
        }
    }

    pub fn wider(self, other: Self) -> Self {
        if other.width() > self.width() {
            other
        } else {
            self
        }
    }
}

/// One thing of this computer.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Thing {
    pub what: String,
    /// What else is known of it, a few words each.
    pub notes: Vec<String>,
    /// None where the question makes no sense.
    pub reach: Option<Reach>,
    pub whose: Whose,
    pub wrong: Option<String>,
}

/// One kind of thing.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Part {
    /// `ports`, `dns`, `ssh`, `sharing`, `starts`; a later release may send another.
    pub id: String,
    pub name: String,
    pub things: Vec<Thing>,
    /// How many more there are than are listed.
    pub more: u32,
    /// What the system did not tell, a sentence each.
    pub untold: Vec<String>,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Inventory {
    pub parts: Vec<Part>,
}

/// What a page is told of a computer.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "lowercase")]
pub enum Look {
    Read(Inventory),
    /// Its owner did not switch it on.
    Off,
    /// Its Daedalus is from before this.
    Older,
    /// It did not answer.
    Away,
}

/// What one of the system's readers found, and what it could not.
#[derive(Clone, Debug, PartialEq)]
pub struct Found<T> {
    pub all: Vec<T>,
    pub untold: Vec<String>,
}

impl<T> Default for Found<T> {
    fn default() -> Self {
        Self {
            all: Vec::new(),
            untold: Vec::new(),
        }
    }
}

impl<T> Found<T> {
    pub fn untold(why: impl Into<String>) -> Self {
        Self {
            untold: vec![why.into()],
            ..Self::default()
        }
    }
}

/// What the system said, before it is put together.
#[derive(Default)]
pub struct Read {
    pub ports: Found<ports::Socket>,
    pub firewall: firewall::Firewall,
    pub dns: Found<dns::Server>,
    pub ssh: ssh::Settings,
    pub sharing: Found<sharing::Share>,
    pub starts: Found<starts::Start>,
    /// This computer's addresses on the home network.
    pub addresses: Vec<std::net::IpAddr>,
}

/// The most things of one kind.
const MOST: usize = 1000;
/// The longest one word of it may be.
const LONGEST: usize = 200;
/// All of it, as text: under the longest line of the link (`MAX_LINE`).
const WHOLE: usize = 700 << 10;

/// This computer, now. Every reader runs at once, each with its own deadline.
pub fn look(known: &Known) -> Inventory {
    use crate::os::inventory as os;
    let read = std::thread::scope(|s| {
        let ports = s.spawn(os::ports);
        let wall = s.spawn(os::firewall);
        let dns = s.spawn(os::dns);
        let ssh = s.spawn(os::ssh);
        let sharing = s.spawn(os::sharing);
        let starts = s.spawn(os::starts);
        let mine = crate::os::primary_adapter().ipv4;
        const FAILED: &str = "This could not be read.";
        Read {
            ports: ports.join().unwrap_or_else(|_| Found::untold(FAILED)),
            firewall: wall.join().unwrap_or_default(),
            dns: dns.join().unwrap_or_else(|_| Found::untold(FAILED)),
            ssh: ssh.join().unwrap_or_default(),
            sharing: sharing.join().unwrap_or_else(|_| Found::untold(FAILED)),
            starts: starts.join().unwrap_or_else(|_| Found::untold(FAILED)),
            addresses: mine.and_then(|a| a.parse().ok()).into_iter().collect(),
        }
    });
    put_together(read, known)
}

/// The whole answer, bounded, from what was read.
pub fn put_together(mut read: Read, known: &Known) -> Inventory {
    if let Some(wall) = known.site.as_ref().and_then(|s| s.firewall()) {
        read.firewall = wall;
    }
    let ports = ports::part(&read.ports, &read.firewall, &read.addresses, known);
    let ssh = ssh::part(&read.ssh, &ports, known);
    let sharing = sharing::part(&read.sharing, &ports, known);
    let dns = dns::part(read.dns, known);
    let starts = starts::part(read.starts, known);
    let parts = [ports.part, dns, ssh, sharing, starts];
    bounded(Inventory {
        parts: parts.into(),
    })
}

/// No more than the link carries, and nothing in it that is not text.
fn bounded(mut all: Inventory) -> Inventory {
    for part in &mut all.parts {
        keep(part, MOST);
        for t in &mut part.things {
            clean(&mut t.what);
            t.notes.iter_mut().for_each(clean);
            if let Some(name) = &mut t.whose.name {
                clean(name);
            }
            if let Some(wrong) = &mut t.wrong {
                clean(wrong);
            }
        }
        part.untold.iter_mut().for_each(clean);
    }
    while serde_json::to_string(&all).map_or(0, |t| t.len()) > WHOLE {
        let Some(longest) = all.parts.iter_mut().max_by_key(|p| p.things.len()) else {
            break;
        };
        if longest.things.is_empty() {
            break;
        }
        let half = longest.things.len() / 2;
        keep(longest, half);
    }
    all
}

/// The first `most` of a part; the rest are counted.
fn keep(part: &mut Part, most: usize) {
    let over = part.things.len().saturating_sub(most);
    part.things.truncate(most);
    part.more += over as u32;
}

/// The names in it are other programs': one line, and not without end.
fn clean(s: &mut String) {
    if s.chars().any(char::is_control) {
        *s = s.replace(char::is_control, " ");
    }
    if s.chars().count() > LONGEST {
        *s = s.chars().take(LONGEST).chain(['…']).collect();
    }
}

/// `n` things in a list for a person: "a, b and c".
pub(crate) fn listed(all: &[String]) -> String {
    match all {
        [] => String::new(),
        [one] => one.clone(),
        [most @ .., last] => format!("{} and {last}", most.join(", ")),
    }
}

#[cfg(test)]
mod tests;
