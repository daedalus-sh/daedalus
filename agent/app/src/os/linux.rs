//! Linux: one app per user (a file lock), `xdg-open`, polkit's prompt. The
//! session is a systemd user unit, so this app is optional to the machine.
use std::time::{Duration, Instant};

use anyhow::{bail, Result};
use daedalus_agent::core::paths;
use tauri::menu::Menu;
use tauri::{AppHandle, Wry};

use crate::doorbell;

/// The libraries the icon needs at run time, Ayatana's first.
const APPINDICATOR: &[&str] = &[
    "libayatana-appindicator3.so.1",
    "libappindicator3.so.1",
    "libayatana-appindicator3.so",
    "libappindicator3.so",
];

/// Whether to go on, and with the window: None when another runs. An update
/// starts this one while the old is still leaving, so it is waited out.
pub fn begin() -> Result<Option<bool>> {
    let window = std::env::args().any(|a| a == super::WINDOW_ARG);
    if !["DISPLAY", "WAYLAND_DISPLAY"]
        .iter()
        .any(|v| std::env::var_os(v).is_some_and(|x| !x.is_empty()))
    {
        bail!("no graphical session (neither DISPLAY nor WAYLAND_DISPLAY is set); the session unit runs Claude remote control without the tray");
    }
    if window && doorbell::ring() {
        return Ok(None);
    }
    let dir = paths::user_log_dir();
    let _ = std::fs::create_dir_all(&dir);
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(f) = daedalus_agent::os::lock_exclusive(&dir.join("tray.lock")) {
            // Held for the life of the process.
            std::mem::forget(f);
            return Ok(Some(window));
        }
        if Instant::now() > until {
            return Ok(None);
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

/// Asked first, because the icon's crate panics without its library.
/// The system draws the window's own frame here.
pub fn check_window(_: &AppHandle) -> Result<()> {
    Ok(())
}

pub fn has_tray() -> bool {
    APPINDICATOR.iter().any(|name| {
        let Ok(c) = std::ffi::CString::new(*name) else {
            return false;
        };
        // SAFETY: dlopen with a valid name; the handle is closed at once.
        unsafe {
            let h = libc::dlopen(c.as_ptr(), libc::RTLD_LAZY);
            !h.is_null() && libc::dlclose(h) == 0
        }
    })
}

pub fn open(target: &str) {
    run(std::process::Command::new("xdg-open").arg(target));
}

/// This program again from its path: a newer file by then.
pub fn relaunch() {
    if let Ok(exe) = std::env::current_exe() {
        run(&mut std::process::Command::new(exe));
    }
}

fn run(cmd: &mut std::process::Command) {
    use std::os::unix::process::CommandExt;
    if let Ok(mut child) = cmd.process_group(0).spawn() {
        std::thread::spawn(move || child.wait());
    }
}

pub fn quitting() {}
pub fn has_window(_: &AppHandle, _: bool) {}
pub fn open_login_items() {}
pub fn service_switched_off() -> bool {
    false
}

/// No menu bar: the window's page has it all.
pub fn app_menu(app: &AppHandle) -> tauri::Result<Menu<Wry>> {
    Menu::new(app)
}

/// The agent's `uninstall` as root, and what it said.
pub fn uninstall(exe: &std::path::Path, args: &[String]) -> Result<Option<String>, String> {
    let by_hand = "In a terminal:\n  sudo daedalus-agent uninstall";
    elevated(exe, args, by_hand).map(Some)
}

/// Run `pair` as root through polkit's `pkexec`, which asks for an
/// administrator in the desktop's own prompt.
/// Without pkexec, or when polkit could not ask, the answer is the exact
/// `sudo` line to type instead.
pub fn pair_elevated(
    exe: &std::path::Path,
    args: &[String],
    p: &daedalus_agent::node::pair::Pairing,
) -> Result<String, String> {
    let by_hand = format!(
        "In a terminal:\n  {}",
        daedalus_agent::node::pair::command_line(&p.pin, p.controller.as_deref())
    );
    let said = elevated(exe, args, &by_hand)?;
    Ok(if said.is_empty() {
        format!("paired: this computer trusts {}", p.pin)
    } else {
        said
    })
}

/// `exe args…` as root through pkexec: what it said. `by_hand` is how to do it
/// without this window.
fn elevated(exe: &std::path::Path, args: &[String], by_hand: &str) -> Result<String, String> {
    let Some(pkexec) = find_pkexec() else {
        return Err(format!(
            "this desktop has no pkexec to ask for an administrator. {}",
            by_hand
        ));
    };
    let argv = crate::elevate::pkexec_argv(&pkexec, exe, args);
    let out = std::process::Command::new(&argv[0])
        .args(&argv[1..])
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("could not start pkexec: {e}. {}", by_hand))?;
    match out.status.code() {
        Some(0) => Ok(String::from_utf8_lossy(&out.stdout).trim().to_string()),
        // pkexec's own: dismissed or not authorised (126), or no agent to
        // ask with (127).
        Some(126) => Err(format!(
            "the administrator prompt was dismissed. {}",
            by_hand
        )),
        Some(127) => Err(format!(
            "polkit could not ask for an administrator here. {}",
            by_hand
        )),
        _ => Err(format!(
            "{}\n{}",
            String::from_utf8_lossy(&out.stderr).trim(),
            by_hand
        )),
    }
}

/// pkexec where a setuid copy is found: NixOS's wrapper first, then PATH,
/// then the usual place.
fn find_pkexec() -> Option<std::path::PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::iter::once(std::path::PathBuf::from("/run/wrappers/bin"))
        .chain(std::env::split_paths(&path))
        .chain([std::path::PathBuf::from("/usr/bin")])
        .map(|d| d.join("pkexec"))
        .find(|p| p.is_file())
}
