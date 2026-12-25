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

/// In the browser: an https address, or an app of the home by its name
/// (node/front), and nothing else.
pub fn open_web(url: &str) {
    if url.starts_with("https://") || is_app(url) {
        open(url);
    }
}

/// `http://photos.localhost`, its first page only.
fn is_app(url: &str) -> bool {
    let Ok(url) = tauri::Url::parse(url) else {
        return false;
    };
    let app = url.host_str().and_then(|h| h.strip_suffix(".localhost"));
    url.scheme() == "http"
        && app.is_some_and(|a| !a.contains('.') && a != "tauri")
        && url.username().is_empty()
        && url.password().is_none()
        && (url.path(), url.query(), url.fragment()) == ("/", None, None)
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

#[cfg(test)]
mod tests {
    #[test]
    fn only_an_app_of_the_home_opens_without_tls() {
        for yes in [
            "http://photos.localhost/",
            "http://photos--desk.localhost:8480/",
        ] {
            assert!(super::is_app(yes), "{yes}");
        }
        for no in [
            "http://example.org/",
            "http://localhost/",
            "http://tauri.localhost/",
            "http://photos.localhost/remove?all=1",
            "http://me@photos.localhost/",
            "http://photos.localhost.example.org/",
            "file:///etc/passwd",
        ] {
            assert!(!super::is_app(no), "{no}");
        }
    }
}
