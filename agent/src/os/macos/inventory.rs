//! What this Mac has, for node/inventory/: Apple's own tools, and the files
//! launchd starts things from.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use super::super::unix;
use super::{launchd, operator_uid};
use crate::exec::{self, Text};
use crate::node::inventory::dns::{self, Server};
use crate::node::inventory::firewall::{self, Firewall};
use crate::node::inventory::owner::By;
use crate::node::inventory::ports::{self, Socket};
use crate::node::inventory::sharing::{self, Share};
use crate::node::inventory::ssh::{self, Config};
use crate::node::inventory::starts::{self, Start};
use crate::node::inventory::Found;

/// The jobs `install` registers.
pub const OURS: &[&str] = &[launchd::DAEMON_LABEL, launchd::TRAY_LABEL];

const WITHIN: Duration = Duration::from_secs(4);

fn said(program: &str, args: &[&str]) -> Result<String, String> {
    let mut cmd = Command::new(program);
    cmd.args(args);
    let name = program.rsplit('/').next().unwrap_or(program);
    exec::stdout_or(cmd, WITHIN, Text::Lossy).map_err(|e| format!("{name}: {e}"))
}

pub fn ports() -> Found<Socket> {
    let programs = said("/bin/ps", &["-axo", "pid=,comm="]).unwrap_or_default();
    let mut cmd = Command::new("/usr/sbin/lsof");
    cmd.args([
        "-nP",
        "+c",
        "0",
        "-iTCP",
        "-sTCP:LISTEN",
        "-iUDP",
        "-F",
        "pcPnT",
    ]);
    // It ends with 1 when one of what it was asked for has none.
    match exec::stdout_any(cmd, WITHIN, Text::Lossy) {
        Ok((_, text)) => Found {
            all: ports::lsof(&text, &ports::ps(&programs)),
            untold: Vec::new(),
        },
        Err(e) => Found::untold(format!("The open ports could not be read: lsof: {e}.")),
    }
}

pub fn firewall() -> Firewall {
    let tool = "/usr/libexec/ApplicationFirewall/socketfilterfw";
    let state = said(tool, &["--getglobalstate"]).unwrap_or_default();
    let apps = said(tool, &["--listapps"]).unwrap_or_default();
    firewall::macos(&format!("{state}\n{apps}"))
}

pub fn dns() -> Found<Server> {
    let settings = "/Library/Preferences/SystemConfiguration/preferences.plist";
    let by_hand = plist(Path::new(settings)).map(|x| dns::macos_by_hand(&x));
    match said("/usr/sbin/scutil", &["--dns"]) {
        Ok(text) => Found {
            all: dns::scutil(&text, &by_hand.unwrap_or_default()),
            untold: Vec::new(),
        },
        Err(why) => Found::untold(format!("The DNS settings could not be read: {why}.")),
    }
}

pub fn ssh() -> ssh::Settings {
    let text = std::fs::read_to_string("/etc/ssh/sshd_config");
    ssh::Settings {
        untold: match &text {
            Ok(_) => Vec::new(),
            Err(_) => vec!["The settings of SSH could not be read.".into()],
        },
        config: text
            .ok()
            .map(|t| Config::parse(&t, &|p| unix::included("/etc/ssh", p))),
        by: By {
            program: Some("Remote Login".into()),
            system: true,
            ..By::default()
        },
    }
}

pub fn sharing() -> Found<Share> {
    match said("/usr/sbin/sharing", &["-l"]) {
        Ok(text) => Found {
            all: sharing::macos(&text),
            untold: Vec::new(),
        },
        Err(why) => Found::untold(format!("The shared folders could not be read: {why}.")),
    }
}

/// A property list as XML: most are; one that is not goes through Apple's own
/// tool.
fn plist(path: &Path) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    if !bytes.starts_with(b"bplist") {
        return Some(String::from_utf8_lossy(&bytes).into_owned());
    }
    let path = path.to_str()?;
    said("/usr/bin/plutil", &["-convert", "xml1", "-o", "-", path]).ok()
}

pub fn starts() -> Found<Start> {
    let mut found = Found::default();
    let (state, apple) =
        starts::launchctl(&said("/bin/launchctl", &["list"]).unwrap_or_else(|why| {
            found
                .untold
                .push(format!("Whether they work is not known: {why}."));
            String::new()
        }));
    let mut dirs: Vec<(PathBuf, bool)> = vec![
        ("/Library/LaunchDaemons".into(), false),
        ("/Library/LaunchAgents".into(), true),
    ];
    if let Some(home) = operator_uid().and_then(unix::home_of) {
        dirs.push((home.join("Library/LaunchAgents"), true));
    }
    let mut login = false;
    for (dir, of_login) in dirs {
        let all = std::fs::read_dir(dir).into_iter().flatten().flatten();
        for file in all.map(|e| e.path()) {
            if file.extension().is_none_or(|e| e != "plist") {
                continue;
            }
            let Some(mut start) = plist(&file).and_then(|x| starts::plist(&x, of_login)) else {
                continue;
            };
            if of_login {
                login = true;
            } else {
                let broken = state.get(&start.name).copied().flatten();
                start.wrong = broken.map(Into::into);
            }
            found.all.push(start);
        }
    }
    if apple > 0 {
        found.all.push(starts::macos_itself(apple));
    }
    found.untold.push(
        "macOS does not say which apps open at a sign-in. System Settings › General › Login Items shows them."
            .into(),
    );
    if login {
        found
            .untold
            .push("Whether what starts at a sign-in works is not known.".into());
    }
    found
}
