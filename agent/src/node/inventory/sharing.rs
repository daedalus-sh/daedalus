//! Folders others on the network can open: Windows sharing (SMB, Samba) and
//! NFS.

use super::firewall::private;
use super::owner::By;
use super::ports::Ports;
use super::{Found, Known, Part, Reach, Thing};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    Smb,
    Nfs,
    /// Apple's older one.
    Afp,
}

impl Way {
    fn port(self) -> u16 {
        match self {
            Way::Smb => 445,
            Way::Nfs => 2049,
            Way::Afp => 548,
        }
    }
    fn name(self) -> &'static str {
        match self {
            Way::Smb => "Windows sharing (SMB)",
            Way::Nfs => "NFS",
            Way::Afp => "Apple's older sharing (AFP)",
        }
    }
    fn setting(self) -> &'static str {
        match self {
            Way::Smb => "smb",
            Way::Nfs => "nfs",
            Way::Afp => "afp",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Share {
    pub name: String,
    pub path: Option<String>,
    pub way: Way,
    /// Without a password.
    pub guests: bool,
    /// Whom it is for alone: addresses or networks; empty for anyone.
    pub only: Vec<String>,
    pub by: By,
}

pub fn part(found: &Found<Share>, ports: &Ports, known: &Known) -> Part {
    let one = |s: &Share| {
        let mut notes: Vec<String> = s.path.iter().filter(|p| **p != s.name).cloned().collect();
        notes.push(s.way.name().into());
        if s.guests {
            notes.push("Opens without a password".into());
        }
        if !s.only.is_empty() {
            notes.push(format!("Only for {}", super::listed(&s.only)));
        }
        let mut reach = match ports.tcp(s.way.port()) {
            Some(r) => r,
            None if ports.told => {
                notes.push("Sharing is off, so nobody can open it".into());
                Reach::Here
            }
            None => Reach::Unknown,
        };
        if reach == Reach::Anyone && !s.only.is_empty() {
            reach = if s.only.iter().all(|o| private(o)) {
                Reach::Home
            } else {
                Reach::Unknown
            };
        }
        let whose = known
            .site
            .as_ref()
            .and_then(|site| site.setting(s.way.setting()));
        Thing {
            what: s.name.clone(),
            notes,
            reach: Some(reach),
            whose: whose.unwrap_or_else(|| known.whose(&s.by)),
            wrong: None,
        }
    };
    Part {
        id: "sharing".into(),
        name: "Shared folders".into(),
        things: found.all.iter().map(one).collect(),
        more: 0,
        untold: found.untold.clone(),
    }
}

fn samba_by() -> By {
    By {
        program: Some("Samba".into()),
        ..By::default()
    }
}

/// Samba's smb.conf, and whether it takes more from another file.
pub fn samba(text: &str) -> (Vec<Share>, bool) {
    let (mut all, mut more): (Vec<Share>, bool) = (Vec::new(), false);
    let mut section = String::new();
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with(['#', ';']) {
            continue;
        }
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            section = name.trim().to_string();
            let low = section.to_lowercase();
            if low != "global" && low != "printers" && low != "print$" {
                all.push(Share {
                    name: if low == "homes" {
                        "Everyone's own folder".into()
                    } else {
                        section.clone()
                    },
                    path: None,
                    way: Way::Smb,
                    guests: false,
                    only: Vec::new(),
                    by: samba_by(),
                });
            }
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        // Its names are the same with and without spaces, in any case.
        let key = key.replace([' ', '\t'], "").to_lowercase();
        let value = value.trim();
        if matches!(key.as_str(), "include" | "configbackend") {
            more = true;
        }
        let low = section.to_lowercase();
        if matches!(low.as_str(), "" | "global" | "printers" | "print$") {
            continue;
        }
        let Some(share) = all.last_mut() else {
            continue;
        };
        match key.as_str() {
            "path" | "directory" => share.path = Some(value.into()),
            "guestok" | "public" => {
                share.guests = matches!(value.to_lowercase().as_str(), "yes" | "true" | "1")
            }
            "hostsallow" | "allowhosts" => {
                share.only = value
                    .split([' ', ',', '\t'])
                    .filter(|h| !h.is_empty())
                    .map(str::to_string)
                    .collect()
            }
            _ => {}
        }
    }
    (all, more)
}

/// One share a person made in a file manager (`net usershare`): a small file
/// of `key=value`.
pub fn usershare(text: &str) -> Option<Share> {
    let of = |key: &str| {
        let mut all = text.lines().filter_map(|l| l.split_once('='));
        all.find(|(k, _)| *k == key).map(|(_, v)| v.trim())
    };
    Some(Share {
        name: of("sharename")?.into(),
        path: of("path").map(str::to_string),
        way: Way::Smb,
        guests: of("guest_ok") == Some("y"),
        only: Vec::new(),
        by: samba_by(),
    })
}

/// NFS's exports: a folder, and whom it is for: `/srv/photos
/// 192.168.1.0/24(rw,sync) laptop(ro)`.
pub fn exports(text: &str, by: &By) -> Vec<Share> {
    let text = text.replace("\\\n", " ");
    let one = |line: &str| {
        let line = line.split('#').next()?.trim();
        let (path, rest) = match line.strip_prefix('"') {
            Some(quoted) => quoted.split_once('"')?,
            None => line.split_once([' ', '\t']).unwrap_or((line, "")),
        };
        if path.is_empty() {
            return None;
        }
        let only: Vec<String> = rest
            .split_whitespace()
            .filter(|w| !w.starts_with('-'))
            .map(|w| w.split('(').next().unwrap_or(w).to_string())
            .collect();
        // `*`, or options with no name before them: anyone.
        let anyone = only.iter().any(|o| o.is_empty() || o == "*");
        Some(Share {
            name: path.replace("\\040", " "),
            path: None,
            way: Way::Nfs,
            // NFS asks for no password: who may is by the computer.
            guests: true,
            only: if anyone { Vec::new() } else { only },
            by: by.clone(),
        })
    };
    text.lines().filter_map(one).collect()
}

/// macOS: `sharing -l`, one block for each folder; what is on is a `1`.
pub fn macos(said: &str) -> Vec<Share> {
    struct Folder {
        name: String,
        path: Option<String>,
    }
    let mut all = Vec::new();
    let mut folder: Option<Folder> = None;
    let mut way: Option<(Way, bool, bool)> = None;
    for line in said.lines() {
        let line = line.trim();
        if line.starts_with('}') {
            if let (Some(f), Some((w, true, guests))) = (&folder, way.take()) {
                all.push(Share {
                    name: f.name.clone(),
                    path: f.path.clone(),
                    way: w,
                    guests,
                    only: Vec::new(),
                    by: By {
                        program: Some("File Sharing".into()),
                        system: true,
                        ..By::default()
                    },
                });
            }
            continue;
        }
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let (key, value) = (key.trim(), value.trim());
        if value == "{" {
            way = match key {
                "smb" => Some((Way::Smb, false, false)),
                "afp" => Some((Way::Afp, false, false)),
                _ => None,
            };
            continue;
        }
        match (&mut way, key) {
            (Some(w), "shared") => w.1 = value == "1",
            (Some(w), "guest access") => w.2 = value == "1",
            (None, "name") => {
                folder = Some(Folder {
                    name: value.into(),
                    path: None,
                })
            }
            (None, "path") => {
                if let Some(f) = &mut folder {
                    f.path = Some(value.into());
                }
            }
            _ => {}
        }
    }
    all
}

/// Windows: `reg query …\LanmanServer\Shares`. One value a share, its parts
/// apart by a written `\0`.
pub fn windows(said: &str) -> Vec<Share> {
    let one = |line: &str| {
        let (_, value) = line.split_once("REG_MULTI_SZ")?;
        let of = |key: &str| {
            let mut all = value.trim().split("\\0").filter_map(|p| p.split_once('='));
            all.find(|(k, _)| *k == key).map(|(_, v)| v.to_string())
        };
        // 0 is a folder; the others are printers and pipes.
        (of("Type")? == "0").then_some(())?;
        Some(Share {
            name: of("ShareName")?,
            path: of("Path"),
            way: Way::Smb,
            guests: false,
            only: Vec::new(),
            by: By {
                program: Some("File sharing".into()),
                system: true,
                ..By::default()
            },
        })
    };
    said.lines().filter_map(one).collect()
}
