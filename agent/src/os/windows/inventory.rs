//! What this PC has, for node/inventory/: the registry, `netstat` and
//! `tasklist`, whose answers are read by their shape: their words are in the
//! system's language.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use super::system_tool;
use crate::exec::{self, Text};
use crate::node::inventory::dns::{self, Server};
use crate::node::inventory::firewall::{self, Firewall};
use crate::node::inventory::owner::By;
use crate::node::inventory::ports::{self, Socket};
use crate::node::inventory::sharing::{self, Share};
use crate::node::inventory::ssh::{self, Config};
use crate::node::inventory::starts::{self, Start};
use crate::node::inventory::Found;

/// The service `install` registers, and the app it starts at a sign-in.
pub const OURS: &[&str] = &[crate::SERVICE_NAME, daedalus_names::TRAY];

const WITHIN: Duration = Duration::from_secs(4);
const SERVICES: &str = r"HKLM\SYSTEM\CurrentControlSet\Services";

fn said(tool: &str, args: &[&str]) -> Result<String, String> {
    let path = system_tool(tool).ok_or_else(|| format!("{tool} is not there"))?;
    let mut cmd = Command::new(path);
    cmd.args(args);
    exec::stdout_or(cmd, WITHIN, Text::Lossy).map_err(|e| format!("{tool}: {e}"))
}

/// A key of the registry as text; nothing for one that is not there.
fn key(path: &str, all: bool) -> String {
    let mut args = vec!["query", path];
    if all {
        args.push("/s");
    }
    said("reg.exe", &args).unwrap_or_default()
}

pub fn ports() -> Found<Socket> {
    let programs = said("tasklist.exe", &["/svc", "/fo", "csv", "/nh"]).unwrap_or_default();
    match said("netstat.exe", &["-ano"]) {
        Ok(text) => Found {
            all: ports::netstat(&text, &ports::tasklist(&programs)),
            untold: Vec::new(),
        },
        Err(why) => Found::untold(format!("The open ports could not be read: {why}.")),
    }
}

pub fn firewall() -> Firewall {
    let policy = format!(r"{SERVICES}\SharedAccess\Parameters\FirewallPolicy");
    firewall::windows(&key(&policy, true))
}

pub fn dns() -> Found<Server> {
    let mine = super::primary_adapter().ipv4;
    let of = |v: &str| key(&format!(r"{SERVICES}\{v}\Parameters\Interfaces"), true);
    let mut all = dns::windows(&of("Tcpip"), mine.as_deref());
    // Those of IPv6 say no address of this computer: only what is typed in.
    let six = dns::windows(&of("Tcpip6"), None);
    all.extend(six.into_iter().filter(|s| s.by == dns::By::Hand));
    Found {
        untold: if all.is_empty() {
            vec!["Windows did not say which DNS servers it asks.".into()]
        } else {
            Vec::new()
        },
        all,
    }
}

pub fn ssh() -> ssh::Settings {
    let by = By {
        service: Some("sshd".into()),
        system: true,
        ..By::default()
    };
    let data = std::env::var_os("ProgramData").unwrap_or_else(|| r"C:\ProgramData".into());
    let dir = PathBuf::from(data).join("ssh");
    let text = std::fs::read_to_string(dir.join("sshd_config"));
    // One `Include` names its files as anywhere; here they are not followed.
    ssh::Settings {
        config: text.ok().map(|t| Config::parse(&t, &|_| Vec::new())),
        untold: Vec::new(),
        by,
    }
}

pub fn sharing() -> Found<Share> {
    let shares = key(&format!(r"{SERVICES}\LanmanServer\Shares"), false);
    Found {
        all: sharing::windows(&shares),
        untold: vec![
            "Windows also shares each whole drive with its administrators (C$), which is not listed here."
                .into(),
        ],
    }
}

/// The names of the files under `dir`, but for `skip`, with their folders.
fn tasks(dir: &Path, before: &str, all: &mut Vec<(String, PathBuf)>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = format!("{before}{}", e.file_name().to_string_lossy());
        match e.file_type() {
            // Windows's own.
            Ok(t) if t.is_dir() && name != "Microsoft" => {
                tasks(&e.path(), &format!("{name}\\"), all)
            }
            Ok(t) if t.is_file() => all.push((name, e.path())),
            _ => {}
        }
    }
}

/// Windows writes its tasks in UTF-16.
fn text(path: &Path) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    if bytes.starts_with(&[0xff, 0xfe]) {
        let wide = bytes[2..].chunks_exact(2);
        let wide: Vec<u16> = wide.map(|b| u16::from_le_bytes([b[0], b[1]])).collect();
        return Some(String::from_utf16_lossy(&wide));
    }
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

pub fn starts() -> Found<Start> {
    let mut found = Found::default();
    match super::telemetry::automatic_services() {
        Ok(all) => found.all = starts::services(all),
        Err(why) => found
            .untold
            .push(format!("Windows's services could not be read: {why}.")),
    }
    const AT: &str = r"Software\Microsoft\Windows\CurrentVersion";
    // Whoever is signed in has a tree of their own here.
    let people = key("HKU", false);
    let people = people
        .lines()
        .map(str::trim)
        .filter(|l| l.starts_with(r"HKEY_USERS\S-1-5-21-") && !l.ends_with("_Classes"));
    for tree in ["HKLM"].into_iter().chain(people) {
        let mut all = starts::run_key(&key(&format!(r"{tree}\{AT}\Run"), false));
        if tree == "HKLM" {
            all.extend(starts::run_key(&key(
                r"HKLM\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run",
                false,
            )));
        }
        let off = starts::switched_off(&key(
            &format!(r"{tree}\{AT}\Explorer\StartupApproved"),
            true,
        ));
        all.retain(|s| !off.contains(&s.name));
        for s in &mut all {
            s.by.service = OURS.contains(&s.name.as_str()).then(|| s.name.clone());
        }
        found.all.extend(all);
    }
    let windows = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    let mut files = Vec::new();
    tasks(
        &PathBuf::from(windows).join(r"System32\Tasks"),
        "",
        &mut files,
    );
    found.all.extend(
        files
            .iter()
            .filter_map(|(name, path)| starts::task(name, &text(path)?)),
    );
    found
        .untold
        .push("Windows does not say whether what starts at a sign-in works.".into());
    found
}
