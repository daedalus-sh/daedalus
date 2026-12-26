//! Whether this computer can do what it is asked, looked at before anything is
//! downloaded or changed: its processor, its system, its memory and its disk,
//! for each ability apart (needs.rs). What a check stops is that ability
//! alone; the others do not notice.
//!
//! - **One reader for each system**, `os::here`: it only reads, starts at most
//!   one short program and asks no administrator. What a system answers in text
//!   is taken apart in read.rs, so its tests run anywhere.
//! - **One answer** (`Check`) and one sentence, made here: the computer's page,
//!   `daedalus-agent status`, the refusal of a switch and of a plan all say
//!   the same words.
//! - **What cannot be read is not taken for a yes**: the check stops, and says
//!   that it could not be read.
//! - **When.** An ability is stopped as it is switched on (node/permit.rs), and
//!   apps again as one is added (`adding`, node/containers/runner.rs), with what
//!   that app needs. What already runs is not stopped for having less memory or
//!   disk than a new one would need.
//!
//! Something else to look at (a port, sleep) is one more `Check` with an ID of its
//! own: nothing that shows them knows the list.

mod image;
mod needs;
pub mod read;

use serde::{Deserialize, Serialize};

use crate::core::allow::{Entry, Switch};

pub use image::{layers, Layer, NO_BUILD};
#[cfg(target_os = "linux")]
pub use needs::fix;
pub use needs::look;

pub const MB: u64 = 1 << 20;
pub const GB: u64 = 1 << 30;

/// One thing looked at for one ability.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Check {
    /// `chip`, `system`, `memory`, `disk`; a later release may send another.
    pub id: String,
    /// What was looked at, for a person.
    pub name: String,
    /// What was found; null when it could not be read.
    pub found: Option<String>,
    pub needs: String,
    /// Why the ability is off and what to do; null when nothing is wrong.
    pub wrong: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Mac,
    Linux,
    Windows,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arch {
    X64,
    Arm64,
    Other,
}

/// The system, as it names itself.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct System {
    pub name: String,
    pub version: String,
    /// Windows alone: its versions are told apart by this number.
    pub build: Option<u32>,
    /// os-release's `ID` and `ID_LIKE`.
    pub like: Vec<String>,
}

/// What rootless podman takes of a Linux.
#[derive(Clone, Debug, PartialEq)]
pub struct Rootless {
    pub systemd: bool,
    pub cgroups2: bool,
    /// None: there is none. Some(None): it did not say its version.
    pub podman: Option<Option<(u32, u32)>>,
    pub newuidmap: bool,
}

/// A computer as `os::here` reads it. None is what could not be read.
#[derive(Clone, Debug, PartialEq)]
pub struct Here {
    pub kind: Kind,
    pub arch: Option<Arch>,
    /// The processor's name.
    pub chip: Option<String>,
    pub system: Option<System>,
    /// Linux alone.
    pub rootless: Option<Rootless>,
    /// A Mac alone: macOS lets it run a small Linux.
    pub virtualization: Option<bool>,
    pub memory: Option<u64>,
    /// What apps may still take: on a Mac, all its small Linux gets.
    pub memory_for_apps: Option<u64>,
    /// Free where apps are kept.
    pub disk: Option<u64>,
    /// Free where a person's own programs are.
    pub home_disk: Option<u64>,
    /// The apps' own disk is there already (a Mac).
    pub again: bool,
}

impl Here {
    fn this(&self) -> &'static str {
        match self.kind {
            Kind::Mac => "This Mac",
            Kind::Linux | Kind::Windows => "This computer",
        }
    }
}

/// `n` bytes as a person reads them: what there is is rounded down and what is
/// needed up, so that too little never looks like enough.
fn size(n: u64, up: bool) -> String {
    let (unit, word) = if n >= GB { (GB, "GB") } else { (MB, "MB") };
    let whole = if up { n.div_ceil(unit) } else { n / unit };
    format!("{whole} {word}")
}

/// What is asked of a check: who asks, what for, and what to do when it fails.
struct Ask<'a> {
    id: &'static str,
    name: &'static str,
    /// "Apps need", "Janitorr needs".
    who: &'a str,
    needs: String,
    found: Option<String>,
    ok: bool,
    todo: &'a str,
}

/// The one place the sentence is made.
fn check(here: &Here, a: Ask<'_>) -> Check {
    let this = here.this();
    let wrong = match &a.found {
        Some(_) if a.ok => None,
        Some(found) => Some(format!(
            "{} {}. {this} has {found}. {}",
            a.who, a.needs, a.todo
        )),
        None => Some(format!(
            "{} {}. What {} has could not be read. Restart it, and try again.",
            a.who,
            a.needs,
            this.replacen('T', "t", 1)
        )),
    };
    Check {
        id: a.id.into(),
        name: a.name.into(),
        found: a.found,
        needs: a.needs,
        wrong,
    }
}

const ROOM: &str = "Make room, and try again.";

fn disk(here: &Here, who: &str, needs: u64, free: Option<u64>) -> Check {
    check(
        here,
        Ask {
            id: "disk",
            name: "Disk",
            who,
            needs: format!("{} of free disk", size(needs, true)),
            found: free.map(|f| format!("{} free", size(f, false))),
            ok: free.is_some_and(|f| f >= needs),
            todo: ROOM,
        },
    )
}

/// All that is wrong, one sentence after another; None when nothing is. With
/// the wrong processor nothing else is worth doing, so that is all it says.
pub fn wrong(checks: &[Check]) -> Option<String> {
    let chip = checks.iter().find(|c| c.id == "chip" && c.wrong.is_some());
    if let Some(chip) = chip {
        return chip.wrong.clone();
    }
    let all: Vec<&str> = checks.iter().filter_map(|c| c.wrong.as_deref()).collect();
    (!all.is_empty()).then(|| all.join(" "))
}

/// Why `entry` cannot be switched on here.
pub fn stops(entry: Entry) -> Option<String> {
    wrong(&look(entry, &crate::os::here()))
}

/// The processor and the system alone: without them nothing runs, however much
/// room there is.
pub fn stops_what_runs(here: &Here) -> Option<String> {
    let all = look(Entry::Apps, here);
    let of = |c: &Check| c.id == "chip" || c.id == "system";
    wrong(&all.into_iter().filter(of).collect::<Vec<_>>())
}

/// Each switch with what its ability needs here.
pub fn on_switches(switches: &mut [Switch], here: &Here) {
    for s in switches {
        s.checks = Entry::parse(&s.entry).map_or_else(Vec::new, |e| look(e, here));
    }
}

// ── an app that is added ──────────────────────────────────────────────────

/// What the apps now added say they need, beyond what they had.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Added {
    pub names: Vec<String>,
    /// Bytes; 0 when they say nothing.
    pub memory: u64,
}

impl Added {
    /// "Janitorr needs", "Janitorr and Immich need".
    fn who(&self) -> String {
        match &self.names[..] {
            [] => "It needs".into(),
            [one] => format!("{one} needs"),
            [most @ .., last] => format!("{} and {last} need", most.join(", ")),
        }
    }
}

/// Before anything of it is here: all that apps need, and the memory these say
/// they do. `kept` is what the apps that stay were given; on a Mac all of them
/// share one part of its memory, which nothing outside can look into.
pub fn adding(here: &Here, added: &Added, kept: u64) -> Vec<Check> {
    let mut all = look(Entry::Apps, here);
    if added.memory > 0 {
        let taken = if here.kind == Kind::Mac { kept } else { 0 };
        let free = here.memory_for_apps.map(|m| m.saturating_sub(taken));
        all.push(check(
            here,
            Ask {
                id: "memory",
                name: "Memory",
                who: &added.who(),
                needs: format!("{} of free memory", size(added.memory, true)),
                found: free.map(|f| format!("{} free", size(f, false))),
                ok: free.is_some_and(|f| f >= added.memory),
                todo: "Turn off another app, and try again.",
            },
        ));
    }
    all
}

/// The disk an added app takes: what its images download, unpacked beside it,
/// and the room apps are left with. `free` is where they are kept.
pub fn fits(here: &Here, added: &Added, images: &[Layer], free: Option<u64>) -> Check {
    let download: u64 = images.iter().map(|l| l.size).sum();
    let needs = download * needs::UNPACKED + needs::DISK;
    disk(here, &added.who(), needs, free)
}

/// With less than this left a disk is full: programs that write stop here and
/// there before the last byte is gone.
const FULL: u64 = 100 * MB;

/// Which disk is full, and what to do: the system's, the one with the apps'
/// data at `base`, or one a folder is kept on. None while all have room;
/// what cannot be read is not said to be full.
pub fn full(
    here: &Here,
    system: Option<u64>,
    apps: (&str, Option<u64>),
    others: &[(String, Option<u64>)],
) -> Option<String> {
    let is = |free: Option<u64>| free.is_some_and(|f| f < FULL);
    let which = if is(system) {
        format!("{}'s disk is full", here.this())
    } else if is(apps.1) {
        format!("The disk with the apps' data, {}, is full", apps.0)
    } else {
        let (at, _) = others.iter().find(|(_, free)| is(*free))?;
        format!("The disk with {at} is full")
    };
    Some(format!(
        "{which}. Make room on it, and everything goes on by itself."
    ))
}

/// The room for the small Linux of a Mac, which is `needs` bytes with its download.
#[cfg(target_os = "macos")]
pub fn room_for_linux(here: &Here, needs: u64) -> Option<String> {
    wrong(&[disk(here, "Apps need", needs + GB, here.disk)])
}

#[cfg(test)]
mod tests;
