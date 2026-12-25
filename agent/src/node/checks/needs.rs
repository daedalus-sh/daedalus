//! What each ability needs, for each system. Every number has where it is from
//! beside it.

use super::{check, disk, size, Arch, Ask, Check, Here, Kind, System, GB};
use crate::core::allow::Entry;

/// An image takes this many times its download while it is brought: it is
/// there packed and unpacked at once. 36 of this program's own apps' images,
/// 2026-12-25: unpacked they are 1.8 to 3.9 times their download.
pub const UNPACKED: u64 = 5;

/// What apps are left with to write, beside their images. A Linux gives them
/// this from the start, a Mac each time after the first.
pub const DISK: u64 = 2 * GB;
/// A Mac's first time: 16 GB for the smallest disk its apps get
/// (os/macos/linux.rs `start`), their Linux (355 MB, 96 MB to download), and
/// the rest left to macOS.
const MAC_FIRST: u64 = 20 * GB;
/// Three apps with a database and the Linux under them were 1055 MB
/// (agent/macos/linux/NOTES.md): 2 GB holds them. A Mac gives its small Linux 2 GB
/// of 8 (os/macos/linux.rs `memory_mb`).
const LINUX_MEMORY: u64 = 2 * GB;
const MAC_MEMORY: u64 = 8 * GB;
/// The first macOS the small Linux was made and measured on (NOTES.md).
const MACOS_APPS: u32 = 26;
/// The oldest podman whose answers are read (Debian 12's).
const PODMAN: (u32, u32) = (4, 3);

/// code.claude.com/docs/en/setup, "System requirements" (2026-12-25): 4 GB or
/// more, x64 or ARM64, and the systems in `claude_system`.
const CLAUDE_MEMORY: u64 = 4 * GB;
/// Claude Code 2.1.354 is one file of 326 MB; an update is there beside the old.
const CLAUDE_DISK: u64 = GB;

/// Lemonade's FAQ: a model takes its file's size and 2 to 4 GB more. The
/// smallest it suggests to talk to is 0.25 GB.
const MODELS_MEMORY: u64 = 4 * GB;
/// Its installer (24 MB at most), what runs the models, and a small one:
/// most it suggests are under 1 GB or far over, and say their own size.
const MODELS_DISK: u64 = 2 * GB;
/// Its Mac programs say so themselves (`LC_BUILD_VERSION`, 2026.52.0).
const MACOS_MODELS: u32 = 26;

const APPLE: &str = "Apple silicon";
const BOTH: &str = "a 64-bit Intel, AMD or ARM processor";
const X64: &str = "a 64-bit Intel or AMD processor";

/// All that `entry` needs, looked at; empty for an ability that needs nothing
/// of a computer but the agent.
pub fn look(entry: Entry, here: &Here) -> Vec<Check> {
    match entry {
        Entry::Apps => apps(here),
        Entry::Providers => models(here),
        Entry::ClaudeSessions | Entry::RemoteControl => claude(here),
        _ => Vec::new(),
    }
}

/// What an ability needs of the system: the words, and whether it has it.
struct Wants {
    needs: String,
    ok: bool,
}

fn chip(here: &Here, who: &str, needs: &str, takes: &[Arch], them: &str) -> Check {
    check(
        here,
        Ask {
            id: "chip",
            name: "Processor",
            who,
            needs: needs.into(),
            // Its name alone says nothing of what it runs.
            found: here
                .arch
                .and_then(|a| here.chip.clone().or_else(|| unnamed(a))),
            ok: here.arch.is_some_and(|a| takes.contains(&a)),
            todo: &format!("Use another computer for {them}."),
        },
    )
}

/// A virtual machine's processor may have no name.
fn unnamed(a: Arch) -> Option<String> {
    let words = match a {
        Arch::X64 => X64,
        Arch::Arm64 => "a 64-bit ARM processor",
        Arch::Other => "another kind of processor",
    };
    Some(words.into())
}

fn memory(here: &Here, who: &str, needs: u64, them: &str) -> Check {
    // As it is sold: a computer keeps a little of it for itself.
    let whole = here.memory.map(|m| (m + GB / 2) / GB * GB);
    check(
        here,
        Ask {
            id: "memory",
            name: "Memory",
            who,
            needs: format!("{} of memory", size(needs, true)),
            found: match whole {
                Some(0) => here.memory.map(|m| size(m, false)),
                _ => whole.map(|m| size(m, false)),
            },
            ok: whole.is_some_and(|m| m >= needs),
            todo: &format!("Use another computer for {them}."),
        },
    )
}

fn system(here: &Here, who: &str, wants: impl Fn(&System) -> Wants, plain: &str) -> Check {
    let wants = match &here.system {
        Some(s) => wants(s),
        None => Wants {
            needs: plain.into(),
            ok: false,
        },
    };
    let todo = match here.kind {
        Kind::Mac => "Update macOS, and try again.",
        Kind::Windows => "Update Windows, and try again.",
        Kind::Linux => "Update its system, and try again.",
    };
    check(
        here,
        Ask {
            id: "system",
            name: "System",
            who,
            needs: wants.needs,
            found: here.system.as_ref().map(named),
            ok: wants.ok,
            todo,
        },
    )
}

/// "macOS 26.1", "Debian GNU/Linux 12".
fn named(s: &System) -> String {
    format!("{} {}", s.name, s.version).trim().to_string()
}

fn numbers(version: &str) -> (u32, u32) {
    let mut n = version.split('.').map(|p| p.parse().unwrap_or(0));
    (n.next().unwrap_or(0), n.next().unwrap_or(0))
}

fn macos(from: u32) -> impl Fn(&System) -> Wants {
    move |s| Wants {
        needs: format!("macOS {from} or newer"),
        ok: numbers(&s.version).0 >= from,
    }
}

// ── apps ──────────────────────────────────────────────────────────────────

fn apps(here: &Here) -> Vec<Check> {
    let who = "Apps need";
    match here.kind {
        Kind::Mac => vec![
            chip(here, who, APPLE, &[Arch::Arm64], "them"),
            small_linux(here, who),
            memory(here, who, MAC_MEMORY, "them"),
            disk(
                here,
                who,
                if here.again { DISK } else { MAC_FIRST },
                here.disk,
            ),
        ],
        Kind::Linux => vec![
            chip(here, who, BOTH, &[Arch::X64, Arch::Arm64], "them"),
            rootless(here, who),
            memory(here, who, LINUX_MEMORY, "them"),
            disk(here, who, DISK, here.disk),
        ],
        // The agent runs none on Windows (`os::containers::SUPPORTED`).
        Kind::Windows => Vec::new(),
    }
}

/// macOS new enough, and one that may run the small Linux: a Mac that is itself
/// a virtual one may not.
fn small_linux(here: &Here, who: &str) -> Check {
    let plain = format!("macOS {MACOS_APPS} or newer");
    let c = system(here, who, macos(MACOS_APPS), &plain);
    // An Intel Mac is told so by its processor.
    if c.wrong.is_some() || here.arch != Some(Arch::Arm64) || here.virtualization == Some(true) {
        return c;
    }
    let found = here.virtualization.and(c.found);
    check(
        here,
        Ask {
            id: "system",
            name: "System",
            who,
            needs: format!("{plain} that may run a small Linux"),
            found: found.map(|f| format!("{f}, which may not")),
            ok: false,
            todo: "Use another computer for them.",
        },
    )
}

/// How to install what is missing, for the distributions it is known for.
fn install(like: &[String]) -> &'static str {
    let is = |id: &str| like.iter().any(|l| l == id);
    if is("debian") || is("ubuntu") {
        "Run: sudo apt install -y podman uidmap slirp4netns passt aardvark-dns catatonit dbus-user-session"
    } else if is("fedora") {
        "Run: sudo dnf install -y podman"
    } else {
        "Install podman, newuidmap and a D-Bus user session."
    }
}

/// `what`, and how to install what podman takes on this system.
#[cfg(target_os = "linux")]
pub fn fix(what: &str, like: &[String]) -> String {
    format!("{what}. {}", install(like))
}

fn rootless(here: &Here, who: &str) -> Check {
    let needs = format!("systemd and podman {}.{} or newer", PODMAN.0, PODMAN.1);
    let empty = System::default();
    let s = here.system.as_ref().unwrap_or(&empty);
    let mut lacks = Vec::new();
    let mut todo = install(&s.like);
    let mut read = here.system.is_some();
    match &here.rootless {
        None => read = false,
        Some(r) => {
            match r.podman {
                None => lacks.push("no podman".to_string()),
                Some(None) => read = false,
                Some(Some(v)) if v < PODMAN => {
                    lacks.push(format!("podman {}.{}", v.0, v.1));
                    todo = "Update its system, and try again.";
                }
                Some(Some(_)) => {}
            }
            if !r.newuidmap {
                lacks.push("no newuidmap".into());
            }
            // Nothing to install helps where these are not.
            if !r.cgroups2 {
                lacks.push("no cgroups v2".into());
                todo = "Update its system, and try again.";
            }
            if !r.systemd {
                lacks.push("no systemd".into());
                todo = "Use another computer for them.";
            }
        }
    }
    let podman = (here.rootless.as_ref()).and_then(|r| r.podman.flatten());
    let found = match (&lacks[..], podman) {
        ([], Some(v)) => format!("{} with podman {}.{}", named(s), v.0, v.1),
        _ => format!("{} with {}", named(s), lacks.join(", ")),
    };
    check(
        here,
        Ask {
            id: "system",
            name: "System",
            who,
            needs,
            found: read.then_some(found),
            ok: lacks.is_empty(),
            todo,
        },
    )
}

// ── Claude and models ─────────────────────────────────────────────────────

/// The versions of a Linux that are named; one of another distribution is not
/// refused, since its own packages say what they take.
fn linux(named: &'static [(&'static str, &'static str, (u32, u32))]) -> impl Fn(&System) -> Wants {
    move |s| {
        let own = named
            .iter()
            .find(|(id, ..)| s.like.first().is_some_and(|l| l == id));
        match own {
            Some((_, name, from)) => Wants {
                needs: match from.1 {
                    0 => format!("{name} {} or newer", from.0),
                    minor => format!("{name} {}.{minor:02} or newer", from.0),
                },
                // One that is always the newest has no number (Debian's testing).
                ok: s.version.is_empty() || numbers(&s.version) >= *from,
            },
            None => Wants {
                needs: "Linux".into(),
                ok: true,
            },
        }
    }
}

/// The build a Windows is told by.
fn windows(words: &'static str, from: u32) -> impl Fn(&System) -> Wants {
    move |s| Wants {
        needs: words.into(),
        ok: s.build.is_some_and(|b| b >= from),
    }
}

fn claude(here: &Here) -> Vec<Check> {
    let who = "Claude needs";
    let system = match here.kind {
        Kind::Mac => system(here, who, macos(13), "macOS 13 or newer"),
        // Windows Server 2019 is the same build.
        Kind::Windows => {
            let words = "Windows 10 version 1809 or newer";
            system(here, who, windows(words, 17_763), words)
        }
        Kind::Linux => system(
            here,
            who,
            linux(&[
                ("ubuntu", "Ubuntu", (20, 4)),
                ("debian", "Debian", (10, 0)),
                ("alpine", "Alpine", (3, 19)),
            ]),
            "Linux",
        ),
    };
    vec![
        chip(here, who, BOTH, &[Arch::X64, Arch::Arm64], "it"),
        system,
        memory(here, who, CLAUDE_MEMORY, "it"),
        disk(here, who, CLAUDE_DISK, here.home_disk),
    ]
}

/// Lemonade's README and its installers: a Mac with Apple silicon, Windows 11,
/// Ubuntu 24.04, Debian 13 and Fedora 43.
fn models(here: &Here) -> Vec<Check> {
    let who = "Models need";
    let (chips, takes, system): (_, &[Arch], _) = match here.kind {
        Kind::Mac => (
            APPLE,
            &[Arch::Arm64],
            system(here, who, macos(MACOS_MODELS), "macOS 26 or newer"),
        ),
        Kind::Windows => (
            X64,
            &[Arch::X64],
            system(here, who, windows("Windows 11", 22_000), "Windows 11"),
        ),
        Kind::Linux => (
            BOTH,
            &[Arch::X64, Arch::Arm64],
            system(
                here,
                who,
                linux(&[
                    ("ubuntu", "Ubuntu", (24, 4)),
                    ("debian", "Debian", (13, 0)),
                    ("fedora", "Fedora", (43, 0)),
                ]),
                "Linux",
            ),
        ),
    };
    vec![
        chip(here, who, chips, takes, "them"),
        system,
        memory(here, who, MODELS_MEMORY, "them"),
        disk(here, who, MODELS_DISK, here.home_disk),
    ]
}
