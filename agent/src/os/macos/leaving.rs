//! Daedalus taken off a Mac (remove/): what launchd and macOS hold of it.

use std::path::{Path, PathBuf};

use super::bundle;
use super::launchd::{account_of_uid, is_root, launchctl_timeout, DAEMON_LABEL, TRAY_LABEL};
use crate::jobs::{launchd_label, loaded_jobs};
use crate::remove::wipe::{self, Why};
use crate::remove::{list, System};

pub struct Leaving;

impl System for Leaving {
    fn gone(&mut self, id: &str, keep: bool) -> Result<(), Why> {
        match id {
            list::JOBS => jobs(),
            "apps-running" => crate::node::containers::depart(keep),
            "app-names" => names(),
            list::WINDOW_OPEN => window(),
            "app-dragged" => return dragged(),
            _ => Err(format!("nothing here removes {id}")),
        }
        .map_err(Why::Failed)
    }
}

/// A job ended and unloaded. One that is not loaded is that already.
fn bootout(target: &str) -> Result<(), String> {
    let _ = launchctl_timeout(&["bootout", target], 60);
    let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        // `print` fails for a job that is not there.
        if launchctl_timeout(&["print", target], 20).is_err() {
            return Ok(());
        }
        if std::time::Instant::now() >= until {
            return Err(format!("{target} still runs"));
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
}

/// The same, for whoever it runs as.
pub(super) fn bootout_everywhere(label: &str) -> Result<(), String> {
    bootout(&format!("system/{label}"))?;
    for uid in people() {
        bootout(&format!("gui/{uid}/{label}"))?;
        bootout(&format!("user/{uid}/{label}"))?;
    }
    Ok(())
}

/// The service, and the builds it ran. The window's job still stands.
fn jobs() -> Result<(), String> {
    if !is_root() {
        return Err("it needs root: sudo daedalus-agent uninstall".into());
    }
    // The window started this one, and closes before the end.
    // SAFETY: no arguments; failing (already a group leader) is harmless.
    unsafe {
        libc::setsid();
    }
    bootout(&format!("system/{DAEMON_LABEL}"))?;
    everybodys(&launchd_label("runner-"))
}

/// The jobs whose label begins so, of everybody who is signed in.
fn everybodys(prefix: &str) -> Result<(), String> {
    for uid in people() {
        let list = launchctl_timeout(&["asuser", &uid.to_string(), "/bin/launchctl", "list"], 20)
            .unwrap_or_default();
        for label in loaded_jobs(&list, prefix) {
            bootout(&format!("gui/{uid}/{label}"))?;
        }
    }
    Ok(())
}

/// Whoever has a home here, by its folder's owner.
fn people() -> Vec<u32> {
    use std::os::unix::fs::MetadataExt;
    let all = std::fs::read_dir("/Users").into_iter().flatten().flatten();
    let uids = all.filter_map(|e| Some(std::fs::symlink_metadata(e.path()).ok()?.uid()));
    let mut uids: Vec<u32> = uids
        .filter(|u| account_of_uid(*u).is_some() && *u != 0)
        .collect();
    uids.sort_unstable();
    uids.dedup();
    uids
}

/// The window and its menu, then the Claude it started: it would start it
/// again.
fn window() -> Result<(), String> {
    for uid in people() {
        bootout(&format!("gui/{uid}/{TRAY_LABEL}"))?;
    }
    // One opened by hand is no job.
    let mut cmd = std::process::Command::new("/usr/bin/pkill");
    cmd.arg("-f").arg(format!(
        "{}/Contents/MacOS/{}",
        bundle::APP_NAME,
        crate::TRAY_EXE
    ));
    let _ = crate::exec::stdout_or(
        cmd,
        std::time::Duration::from_secs(20),
        crate::exec::Text::Lossy,
    );
    everybodys(&launchd_label(&crate::core::paths::claude_unit_name()))?;
    everybodys(&launchd_label("claude-session-"))
}

/// The names of the apps in /etc/hosts.
fn names() -> Result<(), String> {
    crate::node::front::names_off()
}

/// The copy a person dragged to Applications, if it is this app.
fn dragged() -> Result<(), Why> {
    let copy = PathBuf::from(bundle::APPLICATIONS_COPY);
    let ours = bundle::info(&copy).is_ok_and(|i| i.id == bundle::BUNDLE_ID);
    if !ours || wipe::is_link(Path::new(&copy)) {
        return Ok(());
    }
    wipe::all(&copy)
}
