//! What this computer has, for node/inventory/: files of /etc, and three short
//! answers of `ss` and `systemctl`. Nothing here asks for more rights than the
//! agent has; what it may not read is said to be unknown.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use super::super::unix;
use super::{operator_uid, read, systemd};
use crate::exec::{self, locate, Text};
use crate::node::inventory::dns::{self, Server};
use crate::node::inventory::firewall::{self, Firewall, Rule, State};
use crate::node::inventory::owner::By;
use crate::node::inventory::ports::{self, Socket};
use crate::node::inventory::sharing::{self, Share};
use crate::node::inventory::ssh::{self, Config};
use crate::node::inventory::starts::{self, Start, When};
use crate::node::inventory::Found;

/// The services `install` registers, and the app it starts at a sign-in.
pub const OURS: &[&str] = &[systemd::SERVICE_UNIT, systemd::SESSION_UNIT, TRAY];
const TRAY: &str = concat!(daedalus_names::tray!(), ".desktop");

const WITHIN: Duration = Duration::from_secs(4);

fn said(program: &str, args: &[&str]) -> Result<String, String> {
    let path = locate(program).ok_or_else(|| format!("{program} is not on this computer"))?;
    let mut cmd = Command::new(path);
    cmd.args(args);
    exec::stdout_or(cmd, WITHIN, Text::Lossy).map_err(|e| format!("{program}: {e}"))
}

fn files(dir: impl AsRef<Path>) -> Vec<PathBuf> {
    let all = std::fs::read_dir(dir).into_iter().flatten().flatten();
    let mut all: Vec<PathBuf> = all.map(|e| e.path()).collect();
    all.sort();
    all
}

fn name(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

fn root() -> bool {
    unix::own_uid() == Some(0)
}

/// The home of the person this computer is of: who installed the agent, or
/// whose account it runs as.
fn home() -> Option<PathBuf> {
    let uid = operator_uid().or_else(|| unix::own_uid().filter(|u| *u != 0))?;
    unix::home_of(uid)
}

pub fn ports() -> Found<Socket> {
    let mut names = HashMap::new();
    let person = home().map(|h| h.join(".local/share/containers/storage"));
    for storage in person
        .into_iter()
        .chain(["/var/lib/containers/storage".into()])
    {
        for list in ["containers.json", "volatile-containers.json"] {
            let list = read(storage.join("overlay-containers").join(list));
            names.extend(ports::podman_names(&list.unwrap_or_default()));
        }
    }
    let args = ["-H", "-l", "-n", "-t", "-u", "-p", "-e", "--cgroup"];
    match said("ss", &args) {
        Ok(text) => Found {
            all: ports::ss(&text, &names, root()),
            untold: Vec::new(),
        },
        Err(why) => Found::untold(format!("The open ports could not be read: {why}.")),
    }
}

pub fn firewall() -> Firewall {
    let ufw = read("/etc/ufw/ufw.conf");
    if ufw.is_some_and(|t| firewall::setting(&t, "ENABLED") == Some("yes")) {
        return ufw_rules();
    }
    if said("systemctl", &["is-active", "firewalld"]).is_ok() {
        return firewalld();
    }
    // Rules written straight into the kernel: whether there are any, not what
    // they say.
    let hand = root()
        .then(|| said("nft", &["list", "chains"]).ok())
        .flatten();
    match hand {
        Some(chains) if !chains.contains("hook input") => Firewall {
            state: State::Off,
            untold: Vec::new(),
        },
        _ => Firewall {
            state: State::NotTold,
            untold: vec!["What the firewall stops is not known, so some of these ports may be closed to others.".into()],
        },
    }
}

fn ufw_rules() -> Firewall {
    let four = read("/etc/ufw/user.rules");
    let six = read("/etc/ufw/user6.rules").unwrap_or_default();
    let Some(four) = four else {
        return Firewall {
            state: State::NotTold,
            untold: vec!["The firewall (ufw) is on, and its rules could not be read.".into()],
        };
    };
    let mut rules = firewall::ufw(&four, false);
    rules.extend(firewall::ufw(&six, true));
    let otherwise = read("/etc/default/ufw").unwrap_or_default();
    let open = firewall::setting(&otherwise, "DEFAULT_INPUT_POLICY") == Some("ACCEPT");
    Firewall {
        state: if open {
            State::Except(rules)
        } else {
            State::On(rules)
        },
        untold: Vec::new(),
    }
}

fn firewalld() -> Firewall {
    let of = |kind: &str, name: &str| {
        // A name from a file, so never a path.
        if name.contains('/') {
            return None;
        }
        ["/etc/firewalld", "/usr/lib/firewalld"]
            .iter()
            .find_map(|d| read(format!("{d}/{kind}/{name}.xml")))
    };
    let conf = read("/etc/firewalld/firewalld.conf").unwrap_or_default();
    let zone = firewall::setting(&conf, "DefaultZone").unwrap_or("public");
    let Some(zone) = of("zones", zone).map(|t| firewall::firewalld(&t)) else {
        return Firewall {
            state: State::NotTold,
            untold: vec!["The firewall (firewalld) is on, and its rules could not be read.".into()],
        };
    };
    let mut rules = zone.ports;
    let mut services = zone.services;
    let mut at = 0;
    while let Some(service) = services.get(at) {
        if let Some(text) = of("services", service) {
            let more = firewall::firewalld(&text);
            rules.extend(more.ports);
            let more = more.services.into_iter();
            let more: Vec<_> = more.filter(|s| !services.contains(s)).collect();
            services.extend(more);
        }
        at += 1;
    }
    if zone.all {
        rules.push(Rule::allow());
    }
    let mut untold = Vec::new();
    if zone.rich || Path::new("/etc/firewalld/direct.xml").exists() {
        untold.push("The firewall also has rules written by hand, which are not looked at.".into());
    }
    Firewall {
        state: State::On(rules),
        untold,
    }
}

pub fn dns() -> Found<Server> {
    let Some(text) = read("/etc/resolv.conf") else {
        return Found::untold("The DNS settings could not be read.");
    };
    let all = dns::resolv_conf(&text);
    // systemd-resolved answers here itself: whom it asks is in its own file.
    if all.iter().any(|s| s.at == "127.0.0.53") {
        if let Some(behind) = read("/run/systemd/resolve/resolv.conf") {
            return Found {
                all: dns::resolv_conf(&behind),
                untold: Vec::new(),
            };
        }
    }
    Found {
        all,
        untold: Vec::new(),
    }
}

pub fn ssh() -> ssh::Settings {
    let by = By {
        service: Some("sshd.service".into()),
        ..By::default()
    };
    let path = Path::new("/etc/ssh/sshd_config");
    if !path.exists() {
        return ssh::Settings {
            by,
            ..ssh::Settings::default()
        };
    }
    let Some(text) = read(path) else {
        return ssh::Settings {
            by,
            config: None,
            untold: vec!["The settings of SSH may not be read here.".into()],
        };
    };
    ssh::Settings {
        config: Some(Config::parse(&text, &|p| unix::included("/etc/ssh", p))),
        untold: Vec::new(),
        by,
    }
}

pub fn sharing() -> Found<Share> {
    let mut found = Found::default();
    let smb = Path::new("/etc/samba/smb.conf");
    match read(smb) {
        Some(text) => {
            let (all, more) = sharing::samba(&text);
            found.all.extend(all);
            if more {
                found.untold.push(
                    "Samba takes more of its settings from another place, which is not looked at."
                        .into(),
                );
            }
        }
        None if smb.exists() => found
            .untold
            .push("Samba's settings may not be read here.".into()),
        None => {}
    }
    let shares = files("/var/lib/samba/usershares");
    found.all.extend(
        shares
            .iter()
            .filter_map(read)
            .filter_map(|t| sharing::usershare(&t)),
    );
    let by = By {
        program: Some("NFS".into()),
        ..By::default()
    };
    let more = files("/etc/exports.d");
    let more = more.into_iter().filter(|p| name(p).ends_with(".exports"));
    for path in more.chain(["/etc/exports".into()]) {
        let text = read(path).unwrap_or_default();
        found.all.extend(sharing::exports(&text, &by));
    }
    found
}

/// The units linked under `dir`'s `*.wants` and `*.requires`.
fn links(dir: impl AsRef<Path>, shipped: bool) -> Vec<(String, String, bool)> {
    let mut all = Vec::new();
    for wants in files(dir) {
        let by = name(&wants);
        if by.ends_with(".wants") || by.ends_with(".requires") {
            all.extend(files(&wants).iter().map(|u| (by.clone(), name(u), shipped)));
        }
    }
    all
}

pub fn starts() -> Found<Start> {
    let mut found = Found::default();
    let list = [
        "list-units",
        "--all",
        "--plain",
        "--no-legend",
        "--no-pager",
        "--full",
    ];
    let state = said("systemctl", &list).unwrap_or_else(|why| {
        found
            .untold
            .push(format!("Whether they work is not known: {why}."));
        String::new()
    });
    let mut all = links("/etc/systemd/system", false);
    let shipped = ["/usr/lib/systemd/system", "/lib/systemd/system"];
    if let Some(dir) = shipped.iter().find(|d| Path::new(d).is_dir()) {
        all.extend(links(dir, true));
    }
    found.all = starts::systemd(&all, &starts::units(&state));

    let home = home();
    let mut login = links("/etc/systemd/user", false);
    if let Some(home) = &home {
        login.extend(links(home.join(".config/systemd/user"), false));
    }
    let login = starts::systemd(&login, &Default::default());
    if !login.is_empty() {
        found
            .untold
            .push("Whether what starts at a sign-in works is not known.".into());
    }
    found.all.extend(login.into_iter().map(|s| Start {
        when: if s.when == When::Boot {
            When::Login
        } else {
            s.when
        },
        ..s
    }));
    let mut desktops: Vec<PathBuf> = files("/etc/xdg/autostart");
    if let Some(home) = &home {
        // A person's own entry stands for the computer's of the same name.
        let own = files(home.join(".config/autostart"));
        desktops.retain(|d| !own.iter().any(|o| name(o) == name(d)));
        desktops.extend(own);
    }
    for path in desktops {
        let file = name(&path);
        let start = read(&path).and_then(|t| starts::desktop(&file, &t));
        found.all.extend(start.map(|mut s| {
            s.by.service = OURS.contains(&file.as_str()).then_some(file);
            s
        }));
    }
    for dir in [
        "cron.d",
        "cron.hourly",
        "cron.daily",
        "cron.weekly",
        "cron.monthly",
    ] {
        let jobs = files(Path::new("/etc").join(dir));
        let jobs = jobs.iter().map(|p| name(p)).filter(|n| !n.starts_with('.'));
        found.all.extend(jobs.map(|n| Start {
            about: Some("cron".into()),
            when: When::Clock,
            ..starts::login(&n)
        }));
    }
    if [
        "/var/spool/cron/crontabs",
        "/var/spool/cron",
        "/etc/crontab",
    ]
    .iter()
    .any(|p| Path::new(p).exists())
    {
        found
            .untold
            .push("What people wrote into their own cron tables is not looked at.".into());
    }
    found
}
