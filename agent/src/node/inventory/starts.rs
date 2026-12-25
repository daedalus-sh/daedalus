//! What starts by itself: when the computer does, when somebody signs in, at
//! a set time, or when somebody comes to it.

use std::collections::BTreeMap;

use super::owner::{stem, By};
use super::{Found, Known, Owner, Part, Thing};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum When {
    /// With the computer.
    Boot,
    Login,
    Clock,
    /// When somebody connects to it.
    Asked,
    /// When a file it watches does.
    Changed,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Start {
    pub name: String,
    /// The system's own words for it.
    pub about: Option<String>,
    pub when: When,
    pub by: By,
    pub wrong: Option<String>,
}

pub fn part(found: Found<Start>, known: &Known) -> Part {
    let mut things: Vec<Thing> = found
        .all
        .into_iter()
        .map(|s| {
            let mut notes: Vec<String> = s
                .about
                .filter(|a| !a.is_empty() && *a != s.name)
                .into_iter()
                .collect();
            notes.push(
                match s.when {
                    When::Boot => "With the computer",
                    When::Login => "When somebody signs in",
                    When::Clock => "At set times",
                    When::Asked => "When somebody connects",
                    When::Changed => "When a file changes",
                }
                .into(),
            );
            Thing {
                whose: known.whose(&s.by),
                what: s.name,
                notes,
                reach: None,
                wrong: s.wrong,
            }
        })
        .collect();
    // What is broken first, then what is not Daedalus's, and the system's own
    // last: a list cut short loses the least.
    let last = |o: Owner| match o {
        Owner::Other | Owner::Unknown => 0,
        Owner::Daedalus => 1,
        Owner::System => 2,
    };
    things.sort_by(|a, b| {
        (a.wrong.is_none(), last(a.whose.by), a.what.to_lowercase()).cmp(&(
            b.wrong.is_none(),
            last(b.whose.by),
            b.what.to_lowercase(),
        ))
    });
    Part {
        id: "starts".into(),
        name: "Starts by itself".into(),
        things,
        more: 0,
        untold: found.untold,
    }
}

const STOPPED: &str = "It stopped with an error";
const AGAIN: &str = "It keeps stopping and is started again";

/// systemd's state of a unit, from `systemctl list-units --all --plain
/// --no-legend --full`: loaded, active, what it does now, its description.
/// The words are the same in every language.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unit {
    pub about: String,
    pub wrong: Option<&'static str>,
}

pub fn units(said: &str) -> BTreeMap<String, Unit> {
    let one = |line: &str| {
        // A broken one has a mark before it.
        let line = line.trim_start_matches(|c: char| !c.is_ascii_alphanumeric());
        let mut rest = line;
        let mut word = || {
            let t = rest.trim_start();
            let (w, r) = t.split_once(char::is_whitespace).unwrap_or((t, ""));
            rest = r;
            w
        };
        let (name, load, active, sub) = (word(), word(), word(), word());
        if sub.is_empty() {
            return None;
        }
        let wrong = match (load, active, sub) {
            (_, "failed", _) => Some(STOPPED),
            (_, _, "auto-restart" | "auto-restart-queued") => Some(AGAIN),
            ("error" | "bad-setting", ..) => Some("Its settings could not be read"),
            _ => None,
        };
        Some((
            name.to_string(),
            Unit {
                about: rest.trim().into(),
                wrong,
            },
        ))
    };
    said.lines().filter_map(one).collect()
}

/// The units linked to start (`multi-user.target.wants/nginx.service`), as
/// `(what wants it, unit, shipped with the system)`, with what systemd says
/// of each.
pub fn systemd(links: &[(String, String, bool)], said: &BTreeMap<String, Unit>) -> Vec<Start> {
    let mut all: BTreeMap<String, Start> = BTreeMap::new();
    for (wants, unit, shipped) in links {
        // Not at the start: on the way down, asleep, or in an emergency.
        const NEVER: [&str; 10] = [
            "shutdown",
            "reboot",
            "poweroff",
            "halt",
            "kexec",
            "sleep",
            "suspend",
            "hibernate",
            "emergency",
            "factory-reset",
        ];
        let target = wants.split('.').next().unwrap_or_default();
        if NEVER.contains(&target) || target.starts_with("initrd") || target == "rescue" {
            continue;
        }
        let Some((_, kind)) = unit.rsplit_once('.') else {
            continue;
        };
        let when = match kind {
            "service" => When::Boot,
            "timer" => When::Clock,
            "socket" => When::Asked,
            "path" => When::Changed,
            _ => continue,
        };
        let of = said.get(unit);
        // What a timer or a socket starts is what breaks.
        let started = said.get(&format!("{}.service", stem(unit)));
        let wrong = of
            .and_then(|u| u.wrong)
            .or_else(|| started.and_then(|u| u.wrong));
        all.entry(unit.clone()).or_insert_with(|| Start {
            name: if kind == "socket" {
                unit.clone()
            } else {
                stem(unit).into()
            },
            about: of.map(|u| u.about.clone()).filter(|a| a != unit),
            when,
            by: By {
                service: Some(format!("{}.service", stem(unit))),
                unit: Some(unit.clone()),
                system: *shipped || unit.starts_with("systemd-"),
                ..By::default()
            },
            wrong: wrong.map(Into::into),
        });
    }
    all.into_values().collect()
}

/// A program for every sign-in (`~/.config/autostart/*.desktop`): its name,
/// unless it is switched off.
pub fn desktop(file: &str, text: &str) -> Option<Start> {
    let of = |key: &str| {
        let mut all = text.lines().filter_map(|l| l.split_once('='));
        all.find(|(k, _)| k.trim() == key).map(|(_, v)| v.trim())
    };
    if of("Hidden") == Some("true") || of("X-GNOME-Autostart-enabled") == Some("false") {
        return None;
    }
    let id = file.strip_suffix(".desktop")?;
    let name = of("Name").unwrap_or(id).to_string();
    Some(Start {
        by: By {
            program: Some(name.clone()),
            service: None,
            ..By::default()
        },
        name,
        about: None,
        when: When::Login,
        wrong: None,
    })
}

/// A launchd job's file, as XML: its name, and when it starts. Its program
/// and what that is given are left where they are.
pub fn plist(xml: &str, login: bool) -> Option<Start> {
    let after = |key: &str| {
        let rest = xml.split_once(&format!("<key>{key}</key>"))?.1;
        Some(rest.trim_start())
    };
    let yes = |key: &str| after(key).is_some_and(|v| v.starts_with("<true/>"));
    let label = after("Label")?.strip_prefix("<string>")?;
    let label = label.split_once("</string>")?.0.to_string();
    if yes("Disabled") {
        return None;
    }
    // `KeepAlive` may be a list of reasons; each of them starts it.
    let kept = after("KeepAlive").is_some_and(|v| !v.starts_with("<false/>"));
    let when = if yes("RunAtLoad") || kept {
        if login {
            When::Login
        } else {
            When::Boot
        }
    } else if after("StartInterval").is_some() || after("StartCalendarInterval").is_some() {
        When::Clock
    } else {
        When::Asked
    };
    Some(Start {
        by: By {
            service: Some(label.clone()),
            ..By::default()
        },
        name: label,
        about: None,
        when,
        wrong: None,
    })
}

/// `launchctl list`: each job's last end, by name. A negative number is a
/// signal it was ended with; one that runs now is not broken.
pub fn launchctl(said: &str) -> (BTreeMap<String, Option<&'static str>>, u32) {
    let mut apple = 0;
    let mut all = BTreeMap::new();
    for line in said.lines() {
        let mut cells = line.split('\t');
        let (Some(pid), Some(status), Some(label)) = (cells.next(), cells.next(), cells.next())
        else {
            continue;
        };
        let Ok(status) = status.trim().parse::<i32>() else {
            continue;
        };
        if label.starts_with("com.apple.") {
            apple += 1;
        }
        // Stopped as it was asked to: SIGTERM and SIGKILL.
        let broken = pid.trim() == "-" && !matches!(status, 0 | -15 | -9);
        all.insert(label.trim().to_string(), broken.then_some(STOPPED));
    }
    (all, apple)
}

/// Windows: the names under a `Run` key (`reg query …\Run`). What each starts, with
/// all it is given, stays there.
pub fn run_key(said: &str) -> Vec<Start> {
    let one = |line: &str| {
        let line = line.strip_prefix("    ")?;
        let name = ["    REG_SZ", "    REG_EXPAND_SZ"]
            .iter()
            .find_map(|t| line.split_once(t))?
            .0
            .trim();
        (!name.is_empty() && !name.starts_with('(')).then(|| login(name))
    };
    said.lines().filter_map(one).collect()
}

/// Something that starts with every sign-in, by name alone.
pub fn login(name: &str) -> Start {
    Start {
        name: name.into(),
        about: None,
        when: When::Login,
        by: By {
            program: Some(name.into()),
            ..By::default()
        },
        wrong: None,
    }
}

/// One of Windows's services, as it lists them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Service {
    pub name: String,
    pub shown: String,
    /// The program it runs, from which only its place is taken.
    pub path: String,
    pub running: bool,
    /// How it ended: 0, or 1077 for one not started yet.
    pub ended: u32,
}

pub fn services(all: Vec<Service>) -> Vec<Start> {
    let one = |s: Service| {
        let path = s.path.trim_start_matches('"').to_lowercase();
        let system = [
            "c:\\windows\\",
            "%systemroot%\\",
            "\\systemroot\\",
            "system32\\",
        ]
        .iter()
        .any(|p| path.starts_with(p));
        Start {
            when: When::Boot,
            by: By {
                service: Some(s.name.clone()),
                system,
                ..By::default()
            },
            wrong: (!s.running && !matches!(s.ended, 0 | 1077)).then(|| STOPPED.into()),
            about: Some(s.shown).filter(|n| *n != s.name),
            name: s.name,
        }
    };
    all.into_iter().map(one).collect()
}

/// One of Windows's scheduled tasks, by the file it is kept in: its name, and
/// when it starts. Nothing of what it runs is taken.
pub fn task(name: &str, xml: &str) -> Option<Start> {
    let settings = xml.split("<Settings>").nth(1).unwrap_or_default();
    if settings.contains("<Enabled>false</Enabled>") {
        return None;
    }
    let when = if xml.contains("<BootTrigger") {
        When::Boot
    } else if xml.contains("<LogonTrigger") {
        When::Login
    } else if xml.contains("<TimeTrigger") || xml.contains("<CalendarTrigger") {
        When::Clock
    } else {
        // Started by hand, or by something Windows notices.
        return None;
    };
    Some(Start {
        when,
        ..login(name)
    })
}

/// The names a person switched off in Task Manager (`…\StartupApproved\Run`):
/// their value starts with an odd number.
pub fn switched_off(said: &str) -> Vec<String> {
    let one = |line: &str| {
        let (name, value) = line
            .strip_prefix("    ")?
            .split_once("    REG_BINARY    ")?;
        let first = u8::from_str_radix(value.get(..2)?, 16).ok()?;
        (first % 2 == 1).then(|| name.trim().to_string())
    };
    said.lines().filter_map(one).collect()
}

/// Apple's own jobs, as one: there are hundreds, and nobody put them there.
pub fn macos_itself(jobs: u32) -> Start {
    Start {
        name: "macOS itself".into(),
        about: Some(format!("{jobs} programs of its own")),
        when: When::Boot,
        by: By {
            program: Some("macOS".into()),
            system: true,
            ..By::default()
        },
        wrong: None,
    }
}
