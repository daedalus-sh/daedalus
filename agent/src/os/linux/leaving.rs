//! Daedalus taken off a Linux computer (remove/): what systemd and the
//! accounts hold of it.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::systemd::{
    manager_socket, require_root_and_systemd, session_user, systemctl, user_systemctl, INSTALL_DIR,
    SERVICE_UNIT, SESSION_UNIT,
};
use crate::remove::wipe::Why;
use crate::remove::{list, System};

#[derive(Default)]
pub struct Leaving;

impl System for Leaving {
    fn gone(&mut self, id: &str, keep: bool) -> Result<(), Why> {
        match id {
            list::JOBS => jobs(),
            "apps-running" => crate::node::containers::depart(keep),
            "lingering" => lingering(),
            "units" => units(),
            "apps-account" => return super::containers::account_stays(),
            list::WINDOW_OPEN => end(crate::TRAY_EXE),
            _ => Err(format!("nothing here removes {id}")),
        }
        .map_err(Why::Failed)
    }
}

/// The service, each person's session and the Claude it started, stopped and
/// not started again.
fn jobs() -> Result<(), String> {
    require_root_and_systemd("uninstall").map_err(|e| format!("{e:#}"))?;
    let _ = systemctl(&["disable", "--now", SERVICE_UNIT]);
    let state = systemctl(&["show", "--property=ActiveState", "--value", SERVICE_UNIT])
        .map_err(|e| format!("{e:#}"))?;
    if !["inactive", "failed"].contains(&state.trim()) {
        return Err(format!("{SERVICE_UNIT} is {}", state.trim()));
    }
    let claude = format!("{}.service", crate::core::paths::claude_unit_name());
    for (user, uid) in managers() {
        let _ = user_systemctl(&user, uid, &["disable", "--now", SESSION_UNIT]);
        for verb in ["stop", "reset-failed"] {
            let _ = user_systemctl(&user, uid, &[verb, &claude, "claude-session-*.service"]);
        }
    }
    end(crate::SERVICE_NAME)
}

/// The files are gone: whoever read them reads again.
fn units() -> Result<(), String> {
    for (user, uid) in managers() {
        let _ = user_systemctl(&user, uid, &["daemon-reload"]);
        let _ = user_systemctl(&user, uid, &["reset-failed", SESSION_UNIT]);
    }
    systemctl(&["daemon-reload"]).map_err(|e| format!("{e:#}"))?;
    let _ = systemctl(&["reset-failed", SERVICE_UNIT]);
    Ok(())
}

/// Everybody whose systemd runs now.
fn managers() -> Vec<(String, u32)> {
    let passwd = std::fs::read_to_string("/etc/passwd").unwrap_or_default();
    let all = passwd.lines().filter_map(|l| {
        let mut f = l.split(':');
        let user = f.next()?;
        Some((user.to_string(), f.nth(1)?.parse().ok()?))
    });
    all.filter(|(_, uid)| manager_socket(*uid).exists())
        .collect()
}

/// Off again only where install turned it on.
fn lingering() -> Result<(), String> {
    let Some(u) = session_user().filter(|u| u.enabled_linger) else {
        return Ok(());
    };
    if !Path::new("/var/lib/systemd/linger").join(&u.user).exists() {
        return Ok(());
    }
    super::containers::tool("loginctl", &["disable-linger", &u.user]).map(drop)
}

/// Every running copy of this program of ours ended, but the one that does it.
fn end(name: &str) -> Result<(), String> {
    let exe = Path::new(INSTALL_DIR).join(name);
    let mut deleted = exe.clone().into_os_string();
    deleted.push(" (deleted)");
    let deleted = PathBuf::from(deleted);
    let ours = |pid: u32| {
        let at = std::fs::read_link(format!("/proc/{pid}/exe"));
        pid != std::process::id() && at.is_ok_and(|at| at == exe || at == deleted)
    };
    for signal in [libc::SIGTERM, libc::SIGKILL] {
        for pid in super::processes().filter(|p| ours(*p)) {
            // SAFETY: a signal to a process that was just seen to be ours.
            unsafe { libc::kill(pid as libc::pid_t, signal) };
        }
        let until = Instant::now() + Duration::from_secs(5);
        while Instant::now() < until {
            if !super::runs(ours) {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    Err(format!("{} still runs", exe.display()))
}
