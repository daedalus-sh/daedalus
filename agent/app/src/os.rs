//! What each desktop does its own way: one app at a time, opening things,
//! the administrator's prompt, leaving. The same names on every OS.
use daedalus_agent::core::paths;
use daedalus_agent::util::{write_atomic, Access};

#[cfg(target_os = "linux")]
#[path = "os/linux.rs"]
mod imp;
#[cfg(target_os = "macos")]
#[path = "os/macos.rs"]
mod imp;
#[cfg(windows)]
#[path = "os/windows.rs"]
mod imp;

#[cfg(windows)]
pub use imp::run_elevated;
#[cfg(target_os = "macos")]
pub use imp::unseen;
pub use imp::{
    app_menu, begin, check_window, has_tray, has_window, open, open_login_items, pair_elevated,
    quitting, relaunch, service_switched_off, uninstall,
};

/// The dashboard asked for: the Start menu's and the desktop entry's.
#[cfg(not(target_os = "macos"))]
const WINDOW_ARG: &str = "--window";

/// An https address in the browser, and nothing else.
pub fn open_web(url: &str) {
    if url.starts_with("https://") {
        open(url);
    }
}

/// Why the app could not run, where a program without a terminal is read.
pub fn write_failure(e: &anyhow::Error) {
    let dir = paths::user_log_dir();
    let _ = std::fs::create_dir_all(&dir);
    let _ = write_atomic(
        &dir.join("tray.err"),
        format!("{e:#}\n").as_bytes(),
        Access::Inherit,
    );
}
