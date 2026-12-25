//! The open ports: what waits for others to begin, on TCP and UDP, with the
//! program behind it and who can reach it.

use std::collections::{BTreeMap, HashMap};
use std::net::IpAddr;

use super::firewall::{Firewall, Verdict};
use super::owner::{By, Container};
use super::{Found, Known, Owner, Part, Reach, Thing, Whose};

/// One open port on one address.
#[derive(Clone, Debug, PartialEq)]
pub struct Socket {
    pub udp: bool,
    /// None: every address of this computer.
    pub at: Option<IpAddr>,
    /// Every address of one kind alone: IPv6 or not.
    pub every: Option<bool>,
    pub port: u16,
    pub by: By,
}

impl Socket {
    /// A socket on `at`; the address that stands for all of a kind is not one.
    pub fn new(udp: bool, at: Option<IpAddr>, port: u16, by: By) -> Self {
        let all = at.filter(|a| a.is_unspecified());
        Self {
            udp,
            at: at.filter(|a| !a.is_unspecified()),
            every: all.map(|a| a.is_ipv6()),
            port,
            by,
        }
    }

    /// An address of its own kind, for the firewall.
    fn asked(&self) -> Self {
        let mut s = self.clone();
        s.at = self.at.or(self.every.map(|v6| {
            if v6 {
                std::net::Ipv6Addr::UNSPECIFIED.into()
            } else {
                std::net::Ipv4Addr::UNSPECIFIED.into()
            }
        }));
        s
    }
}

/// The part for the page, and each port's reach for the others that ask.
pub struct Ports {
    pub part: Part,
    reach: BTreeMap<(bool, u16), Reach>,
    /// Whether the ports could be read at all.
    pub told: bool,
}

impl Ports {
    /// Who can reach a TCP port; None when nothing has it open.
    pub fn tcp(&self, port: u16) -> Option<Reach> {
        self.reach.get(&(false, port)).copied()
    }
}

/// How far a socket is open by its own address, and what to say of an address
/// that tells nothing.
fn bound(s: &Socket, mine: &[IpAddr]) -> (Reach, Option<String>) {
    let Some(at) = s.at else {
        return (Reach::Anyone, None);
    };
    let at = match at {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(at, IpAddr::V4),
        v4 => v4,
    };
    if at.is_loopback() {
        return (Reach::Here, None);
    }
    let local = match at {
        IpAddr::V4(a) => a.is_private() || a.is_link_local() || shared(a),
        IpAddr::V6(a) => a.is_unique_local() || a.is_unicast_link_local(),
    };
    if !local {
        return (Reach::Anyone, None);
    }
    if mine.contains(&at) || matches!(at, IpAddr::V6(a) if a.is_unicast_link_local()) {
        return (Reach::Home, None);
    }
    (
        Reach::Unknown,
        Some(format!(
            "Only at {at}, which is not this computer's address at home"
        )),
    )
}

/// 100.64.0.0/10: a provider's or a private network's, never the internet's.
fn shared(a: std::net::Ipv4Addr) -> bool {
    let [x, y, ..] = a.octets();
    x == 100 && (64..128).contains(&y)
}

fn reach(s: &Socket, wall: &Firewall, mine: &[IpAddr]) -> (Reach, Option<String>) {
    let (open, note) = bound(s, mine);
    if open == Reach::Here {
        return (open, note);
    }
    // Docker opens its ports past the firewall's own list.
    if s.by.program.as_deref() == Some("docker-proxy") {
        return (open, note);
    }
    match wall.verdict(&s.asked()) {
        Verdict::AsOpened | Verdict::NotTold => (open, note),
        Verdict::Home if open == Reach::Anyone => (Reach::Home, note),
        Verdict::Home => (open, note),
        Verdict::Stopped => (
            Reach::Here,
            Some("Open, but the firewall lets nobody in".into()),
        ),
        Verdict::Only(who) => (
            Reach::Unknown,
            Some(format!("The firewall lets in only {who}")),
        ),
    }
}

pub fn part(found: &Found<Socket>, wall: &Firewall, mine: &[IpAddr], known: &Known) -> Ports {
    // One port of one program is one thing, on however many addresses; its
    // reach is the widest of them.
    type Of = (u16, Whose, bool);
    type One = (u16, bool, Owner, Option<String>);
    let mut all: BTreeMap<One, (Reach, Vec<String>)> = BTreeMap::new();
    let mut widest: BTreeMap<(bool, u16), Reach> = BTreeMap::new();
    for s in &found.all {
        let whose = known.whose(&s.by);
        let (reach, note) = reach(s, wall, mine);
        let w = widest.entry((s.udp, s.port)).or_insert(reach);
        *w = w.wider(reach);
        let (r, notes) = all
            .entry((s.port, s.udp, whose.by, whose.name))
            .or_insert((reach, Vec::new()));
        if reach != *r && r.wider(reach) == reach {
            *r = reach;
            notes.clear();
        }
        if reach == *r {
            notes.extend(note.filter(|n| !notes.contains(n)));
        }
    }
    // TCP and UDP of one port are one line when they say the same.
    let mut lines: Vec<(Of, bool, Reach, Vec<String>)> = Vec::new();
    for ((port, udp, by, name), (reach, notes)) in all {
        let whose = Whose { by, name };
        let same = lines.iter_mut().find(|((p, w, u), _, r, n)| {
            *p == port && *w == whose && !*u && udp && *r == reach && *n == notes
        });
        match same {
            Some((_, both, ..)) => *both = true,
            None => lines.push(((port, whose, udp), false, reach, notes)),
        }
    }
    let mut things: Vec<Thing> = lines
        .into_iter()
        .map(|((port, whose, udp), both, reach, mut notes)| {
            let kind = match (udp, both) {
                (_, true) => "TCP and UDP",
                (true, _) => "UDP",
                _ => "TCP",
            };
            notes.insert(0, kind.into());
            Thing {
                what: format!("Port {port}"),
                notes,
                reach: Some(reach),
                whose,
                wrong: None,
            }
        })
        .collect();
    // What others can reach first; within it by number, as it stands.
    things.sort_by_key(|t| std::cmp::Reverse(t.reach.map(Reach::width)));
    let mut untold = found.untold.clone();
    untold.extend(wall.untold.iter().cloned());
    if things.iter().any(|t| t.whose.by == Owner::Unknown) {
        untold.push("The system did not say which program holds some of these ports.".into());
    }
    Ports {
        part: Part {
            id: "ports".into(),
            name: "Open ports".into(),
            things,
            more: 0,
            untold,
        },
        reach: widest,
        told: found.untold.is_empty() || !found.all.is_empty(),
    }
}

/// `192.168.1.5:22`, `[::1]:631`, `*:443`, `[fe80::1%en0]:123`; the address is
/// None for `*`.
fn address(s: &str) -> Option<(Option<IpAddr>, u16)> {
    let (at, port) = s.rsplit_once(':')?;
    let port = port.parse().ok().filter(|p| *p != 0)?;
    let at = at.trim_start_matches('[').trim_end_matches(']');
    let (at, way) = at.split_once('%').unwrap_or((at, ""));
    // Everything on the way that leads to this computer alone (`fe80::1%lo0`).
    let at = if way.starts_with("lo") { "::1" } else { at };
    if at == "*" {
        return Some((None, port));
    }
    Some((Some(at.parse().ok()?), port))
}

/// Linux: `ss -H -l -n -t -u -p -e --cgroup`. It names the program of this
/// process's own user alone (of everybody's for `root`), and the service of
/// all.
pub fn ss(said: &str, containers: &HashMap<String, String>, root: bool) -> Vec<Socket> {
    let one = |line: &str| {
        let mut words = line.split_whitespace();
        let udp = match words.next()? {
            "udp" => true,
            "tcp" => false,
            _ => return None,
        };
        // State, two counts, the address.
        let (at, port) = address(words.nth(3)?)?;
        let users = line.split_once("users:((\"").map(|(_, u)| u);
        let program = users.and_then(|u| u.split_once('"')).map(|(p, _)| p);
        let pid = users
            .and_then(|u| u.split_once("pid="))
            .and_then(|(_, p)| p.split([',', ')']).next()?.parse().ok());
        let cgroup = line.split_once(" cgroup:").map(|(_, c)| c);
        let cgroup = cgroup.and_then(|c| c.split(" <->").next()).map(str::trim);
        let cgroup = cgroup.map(|c| c.split(" v6only:").next().unwrap_or(c));
        Some(Socket::new(
            udp,
            at,
            port,
            behind(
                program.map(str::to_string),
                pid,
                cgroup.unwrap_or_default(),
                containers,
                root,
            ),
        ))
    };
    said.lines().filter_map(one).collect()
}

/// The service or container a control group is of.
fn behind(
    program: Option<String>,
    pid: Option<u32>,
    cgroup: &str,
    containers: &HashMap<String, String>,
    root: bool,
) -> By {
    let mut by = By {
        pid,
        program,
        ..By::default()
    };
    for step in cgroup.split('/').rev() {
        let id = ["libpod-", "docker-", "crio-", "cri-containerd-"]
            .iter()
            .find_map(|p| step.strip_prefix(p)?.strip_suffix(".scope"));
        if let Some(id) = id.filter(|i| i.len() == 64) {
            by.container = Some(Container {
                id: id.into(),
                name: containers.get(id).cloned(),
            });
            return by;
        }
        // A person's own programs run in a scope or below `user@`: the
        // program says more than those.
        if step.ends_with(".service") && !step.starts_with("user@") {
            // systemd's own parts, by their one prefix.
            by.system = step.starts_with("systemd-");
            by.service = Some(step.replace("\\x2d", "-"));
            return by;
        }
    }
    // Root is told of every program: what has none is the kernel's own (NFS,
    // WireGuard).
    if root && by.pid.is_none() {
        by.program = Some("Linux".into());
        by.system = true;
        return by;
    }
    // systemd holds a port until somebody comes to it.
    by.system = by.pid == Some(1);
    by
}

/// podman's own list of its containers (`containers.json`): identity to name,
/// nothing else of it.
pub fn podman_names(json: &str) -> Vec<(String, String)> {
    #[derive(serde::Deserialize)]
    struct One {
        id: String,
        #[serde(default)]
        names: Vec<String>,
    }
    let all: Vec<One> = serde_json::from_str(json).unwrap_or_default();
    all.into_iter()
        .filter_map(|c| Some((c.id, c.names.into_iter().next()?)))
        .collect()
}

/// macOS: `lsof -nP +c 0 -iTCP -sTCP:LISTEN -iUDP -F pcPnT`, one field a line, and
/// each process's program as `ps -axo pid=,comm=` has it.
pub fn lsof(said: &str, programs: &HashMap<u32, String>) -> Vec<Socket> {
    let mut all = Vec::new();
    let (mut by, mut udp) = (By::default(), false);
    for line in said.lines() {
        let Some(kind) = line.chars().next() else {
            continue;
        };
        let value = &line[kind.len_utf8()..];
        match kind {
            'p' => {
                let pid = value.parse().ok();
                let path = pid.and_then(|p| programs.get(&p));
                by = By {
                    pid,
                    program: path.map(|p| app_of(p)),
                    system: path.is_some_and(|p| of_macos(p)),
                    ..By::default()
                };
            }
            // lsof's own word for it, when `ps` has none.
            'c' if by.program.is_none() => by.program = Some(value.replace("\\x20", " ")),
            'P' => udp = value == "UDP",
            // One with another end is a conversation, not an open port.
            'n' if !value.contains("->") => {
                if let Some((at, port)) = address(value) {
                    all.push(Socket::new(udp, at, port, by.clone()));
                }
            }
            _ => {}
        }
    }
    all
}

/// `ps -axo pid=,comm=`: on a Mac the whole path of the program.
pub fn ps(said: &str) -> HashMap<u32, String> {
    let one = |l: &str| {
        let (pid, path) = l.trim().split_once(' ')?;
        Some((pid.parse().ok()?, path.trim().to_string()))
    };
    said.lines().filter_map(one).collect()
}

/// What people call the program at a path: its app, or its file.
pub fn app_of(path: &str) -> String {
    let mut steps = path.split('/');
    match steps.find_map(|s| s.strip_suffix(".app")) {
        Some(app) => app.into(),
        None => path.rsplit('/').next().unwrap_or(path).into(),
    }
}

/// Where only macOS itself puts programs: nobody else can write there.
pub fn of_macos(path: &str) -> bool {
    [
        "/System/",
        "/usr/libexec/",
        "/usr/sbin/",
        "/usr/bin/",
        "/sbin/",
        "/bin/",
    ]
    .iter()
    .any(|p| path.starts_with(p))
}

/// Windows: `netstat -ano`. What waits for others has no other end: its foreign
/// address is `0.0.0.0:0` or `[::]:0` (TCP) or `*:*` (UDP), in every language;
/// the word for its state is not the same in all.
pub fn netstat(said: &str, programs: &HashMap<u32, Task>) -> Vec<Socket> {
    let one = |line: &str| {
        let words: Vec<&str> = line.split_whitespace().collect();
        let (udp, pid) = match words.as_slice() {
            ["TCP", _, "0.0.0.0:0" | "[::]:0", .., pid] => (false, pid),
            ["UDP", _, "*:*", pid] => (true, pid),
            _ => return None,
        };
        let (at, port) = address(words[1])?;
        let pid: u32 = pid.parse().ok()?;
        let task = programs.get(&pid);
        let service = task.and_then(|t| match t.services.as_slice() {
            [one] => Some(one.clone()),
            _ => None,
        });
        Some(Socket::new(
            udp,
            at,
            port,
            By {
                pid: Some(pid),
                program: if pid == 4 {
                    Some("Windows".into())
                } else {
                    task.map(|t| t.program.clone())
                },
                // Windows runs its own services in this one program.
                system: pid == 4
                    || task.is_some_and(|t| {
                        OF_WINDOWS.iter().any(|p| t.program.eq_ignore_ascii_case(p))
                    }),
                service,
                unit: None,
                container: None,
            },
        ))
    };
    said.lines().filter_map(one).collect()
}

const OF_WINDOWS: [&str; 6] = [
    "svchost.exe",
    "lsass.exe",
    "wininit.exe",
    "services.exe",
    "spoolsv.exe",
    "System",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Task {
    pub program: String,
    pub services: Vec<String>,
}

/// `tasklist /svc /fo csv /nh`: `"svchost.exe","1048","RpcEptMapper,RpcSs"`.
/// A program that is no service has a word for "none" there, in the system's
/// language: only what Windows can name a service counts.
pub fn tasklist(said: &str) -> HashMap<u32, Task> {
    let one = |line: &str| {
        let line = line.trim().strip_prefix('"')?.strip_suffix('"')?;
        let mut cells = line.split("\",\"");
        let (program, pid) = (cells.next()?, cells.next()?.parse().ok()?);
        let services = cells.next().unwrap_or_default();
        let hosted = OF_WINDOWS.iter().any(|p| program.eq_ignore_ascii_case(p));
        let services = services
            .split(',')
            .filter(|s| hosted && !s.is_empty() && !s.contains([' ', '/']))
            .map(str::to_string)
            .collect();
        Some((
            pid,
            Task {
                program: program.into(),
                services,
            },
        ))
    };
    said.lines().filter_map(one).collect()
}
