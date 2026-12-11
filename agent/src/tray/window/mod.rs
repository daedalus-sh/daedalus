//! The dashboard: the menu bar app's window, a page in the OS's own web
//! view (WKWebView on macOS, WebView2 on Windows, through wry) that shows
//! everything the agent does and changes every setting the menu does, and
//! the app's own (prefs.rs). The item's menu is the glance; this is the
//! whole picture.
//!
//! **Opened** from the menu ("Dashboard…"), by opening the app while it
//! runs (doorbell.rs; macOS's reopen event), and on Windows by the Start
//! menu entry. Closing it hides it: the app runs on in the menu bar, or
//! with the item hidden, unseen (prefs.rs).
//!
//! **The page** is three files compiled into the binary (assets/), served
//! over a scheme of the app's own (`agent://localhost/` on macOS,
//! `http://agent.localhost/` on Windows) and nothing else: no navigation
//! away from it, no new windows, no network. dev/ holds a preview of it on
//! a mock feed, for working on the page in a browser.
//!
//! **What it shows** comes from the feed, a thread that runs while the
//! window is open: once a second the service's `dashboard` (core/dashboard.rs
//! — status, telemetry, the link's traffic, the games, the providers, the
//! service's own use and its new log lines), with this process's own use
//! and log lines beside it, the preferences and the app's address, handed
//! to the page as `window.agent.update(payload)`. The page keeps the
//! history its charts draw.
//!
//! **What it asks** arrives as one JSON line per ask (`Action`), and the
//! tray answers it the way it answers the same click in the menu
//! (tray.rs `window_action`): nothing here talks to the service except the
//! feed's read.

use std::borrow::Cow;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Deserialize;
use serde_json::{json, Value};

use crate::core::dashboard::DashboardParams;
use crate::ipc::local::LocalRequest;
use crate::node::settings::Key;
use crate::os::window::View;
use crate::tray::doorbell::{Doorbell, Ring};
use crate::tray::prefs::{self, Change, Prefs};
use crate::tray::{Flow, Tray, Want};
use crate::util::LockExt;

const INDEX: &str = include_str!("assets/index.html");
const CSS: &str = include_str!("assets/app.css");
const JS: &str = include_str!("assets/app.js");

/// The page's own scheme.
pub const SCHEME: &str = "agent";

/// Where the page starts: the scheme's root, as each web view spells it.
pub const START: &str = if cfg!(windows) {
    "http://agent.localhost/"
} else {
    "agent://localhost/"
};

/// What the page is told it runs on.
pub const PLATFORM: &str = if cfg!(windows) { "windows" } else { "macos" };

/// The window's first size and the least it may be, in points.
pub const SIZE: (f64, f64) = (1100.0, 720.0);
pub const MIN_SIZE: (f64, f64) = (860.0, 560.0);

/// The page's background before it paints, per appearance (the page's
/// canvas colour), so opening the window never flashes white.
pub const BACKGROUND_DARK: (u8, u8, u8) = (0x0f, 0x10, 0x12);
pub const BACKGROUND_LIGHT: (u8, u8, u8) = (0xf5, 0xf6, 0xf7);

/// How often the feed reads.
const EVERY: Duration = Duration::from_secs(1);

/// Whether a navigation stays on the page: its own scheme alone.
pub fn stays(url: &str) -> bool {
    url.starts_with(START)
}

/// The scheme's answer: the three files, and 404 for anything else.
pub fn respond(req: &wry::http::Request<Vec<u8>>) -> wry::http::Response<Cow<'static, [u8]>> {
    let (body, kind): (&'static str, &str) = match req.uri().path() {
        "/" | "/index.html" => (INDEX, "text/html; charset=utf-8"),
        "/app.css" => (CSS, "text/css; charset=utf-8"),
        "/app.js" => (JS, "text/javascript; charset=utf-8"),
        _ => {
            return wry::http::Response::builder()
                .status(404)
                .body(Cow::Borrowed(&b""[..]))
                .unwrap_or_default()
        }
    };
    wry::http::Response::builder()
        .header("Content-Type", kind)
        .header("Cache-Control", "no-store")
        .header(
            "Content-Security-Policy",
            "default-src 'self'; img-src 'self' data:; style-src 'self' 'unsafe-inline'; \
             script-src 'self'",
        )
        .body(Cow::Borrowed(body.as_bytes()))
        .unwrap_or_default()
}

/// One ask of the page (the module doc). Each names what it does as `do`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "do")]
pub enum Action {
    /// The page has loaded and defined `window.agent`.
    #[serde(rename = "ready")]
    Ready,
    #[serde(rename = "settings.set")]
    SettingsSet { key: Key, value: bool },
    #[serde(rename = "updates.check")]
    CheckUpdates,
    #[serde(rename = "claude.restart")]
    RestartClaude,
    #[serde(rename = "claude.update")]
    UpdateClaude,
    #[serde(rename = "status.show")]
    ShowStatus,
    #[serde(rename = "open.logs")]
    OpenLogs,
    #[serde(rename = "open.claude_log")]
    OpenClaudeLog,
    /// A page of the Daedalus app this machine logged in to.
    #[serde(rename = "open.app")]
    OpenApp {
        #[serde(default)]
        path: String,
    },
    /// This machine's page in the app.
    #[serde(rename = "open.machine")]
    OpenMachine,
    /// An https address in the browser.
    #[serde(rename = "open.url")]
    OpenUrl { url: String },
    #[serde(rename = "copy")]
    Copy { text: String },
    #[serde(rename = "prefs.set")]
    PrefsSet(Change),
    #[serde(rename = "account.log_in")]
    LogIn,
    #[serde(rename = "account.log_out")]
    LogOut,
    #[serde(rename = "account.pair")]
    Pair,
    #[serde(rename = "uninstall")]
    Uninstall,
    /// Quit the menu bar app (the service and Claude run on).
    #[serde(rename = "quit")]
    Quit,
    /// macOS: the page's title strip was pressed or double-clicked; the
    /// web view answers these itself (os/macos/window.rs), at once.
    #[serde(rename = "window.drag")]
    Drag,
    #[serde(rename = "window.zoom")]
    Zoom,
}

/// The dashboard: the window, its page's asks, and the feed while open.
pub struct Dash {
    view: View,
    page: Receiver<String>,
    feed: Option<Feed>,
    /// The page has said it is ready; until then nothing is handed to it.
    ready: bool,
    /// What waits for the page to be ready.
    queued: Vec<String>,
    prefs: Arc<Mutex<Prefs>>,
    /// A second start of the app asking for the window (doorbell.rs).
    doorbell: Option<Doorbell>,
}

impl Dash {
    /// The window, built hidden, its page loading; `page` is where the web
    /// view sends each ask.
    pub fn new(view: View, page: Receiver<String>, prefs: Arc<Mutex<Prefs>>) -> Self {
        Self {
            view,
            page,
            feed: None,
            ready: false,
            queued: Vec::new(),
            prefs,
            doorbell: Doorbell::listen(),
        }
    }

    pub fn view(&self) -> &View {
        &self.view
    }

    pub fn visible(&self) -> bool {
        self.view.visible()
    }

    /// Show it in front, and start reading for it.
    pub fn show(&mut self) {
        self.view.show();
        if self.feed.is_none() {
            self.feed = Feed::start(self.prefs.clone());
        }
    }

    /// Hide it, and stop reading.
    pub fn hide(&mut self) {
        self.view.hide();
        self.feed = None;
    }

    /// Show it at one of its sections ("settings").
    pub fn navigate(&mut self, section: &str) {
        self.show();
        self.run(format!("window.agent.navigate({})", json!(section)));
    }

    fn run(&mut self, js: String) {
        if self.ready {
            self.view.eval(&js);
        } else {
            self.queued.push(js);
        }
    }

    /// Everything since the last look: the tray's asks for the window (its
    /// menu row) and the doorbell's, the page's asks, answered (by the tray,
    /// `window_action`), the window closed by its own button, and the feed's
    /// newest read handed to the page. Quit means the app leaves.
    pub fn tick(&mut self, tray: &mut Tray) -> Flow {
        for w in tray.take_wants() {
            match w {
                Want::Show => self.show(),
                Want::Settings => self.navigate("settings"),
            }
        }
        if self.doorbell.as_ref().and_then(Doorbell::rang) == Some(Ring::Show) {
            self.show();
        }
        if self.feed.is_some() && self.view.take_closed() {
            self.feed = None;
        }
        while let Ok(line) = self.page.try_recv() {
            let action = match serde_json::from_str::<Action>(&line) {
                Ok(a) => a,
                Err(e) => {
                    tracing::debug!(error = %e, "window: an ask that does not read");
                    continue;
                }
            };
            match action {
                Action::Ready => {
                    self.ready = true;
                    for js in std::mem::take(&mut self.queued) {
                        self.view.eval(&js);
                    }
                }
                Action::PrefsSet(c) => self.set_prefs(tray, &c),
                Action::Drag | Action::Zoom => {}
                a => {
                    if tray.window_action(a) == Flow::Quit {
                        return Flow::Quit;
                    }
                }
            }
        }
        if self.ready {
            if let Some(p) = self.feed.as_ref().and_then(Feed::latest) {
                self.view.eval(&format!("window.agent.update({p})"));
            }
        }
        Flow::Continue
    }

    /// A preference changed on the page: saved, and applied at once — the
    /// item shown or hidden, the window's appearance.
    fn set_prefs(&mut self, tray: &mut Tray, c: &Change) {
        let p = {
            let mut p = self.prefs.lock_ok();
            p.apply(c);
            p.clone()
        };
        if let Err(e) = prefs::save(&p) {
            tracing::warn!(error = %format!("{e:#}"), "window: the preferences were not saved");
            self.run(format!(
                "window.agent.toast({}, 'bad')",
                json!(format!("Not saved: {e:#}"))
            ));
        }
        tray.set_icon_visible(p.menu_bar_icon);
        self.view.set_theme(p.theme);
    }
}

/// The feed's thread (module doc), while the window is open: dropped, it
/// ends at its next look.
struct Feed {
    newest: Receiver<String>,
    _stop: Sender<()>,
}

impl Feed {
    fn start(prefs: Arc<Mutex<Prefs>>) -> Option<Self> {
        let (tell, newest) = std::sync::mpsc::channel();
        let (stop, stopped) = std::sync::mpsc::channel::<()>();
        std::thread::Builder::new()
            .name("window-feed".into())
            .spawn(move || {
                let mut read = Reads::default();
                loop {
                    let p = prefs.lock_ok().clone();
                    if tell.send(read.payload(&p)).is_err() {
                        return;
                    }
                    match stopped.recv_timeout(EVERY) {
                        Err(RecvTimeoutError::Timeout) => {}
                        _ => return,
                    }
                }
            })
            .ok()?;
        Some(Self {
            newest,
            _stop: stop,
        })
    }

    /// The newest read since the last look; older ones are skipped.
    fn latest(&self) -> Option<String> {
        self.newest.try_iter().last()
    }
}

/// Where the last reads left off: the service's log (and which service
/// process it was), this process's own.
#[derive(Default)]
struct Reads {
    service_pid: u32,
    service_after: u64,
    own_after: u64,
}

impl Reads {
    /// One payload for the page (the contract in assets/app.js).
    fn payload(&mut self, prefs: &Prefs) -> String {
        let asked = LocalRequest::Dashboard(DashboardParams {
            log_after: self.service_after,
        });
        let (ok, error, dashboard) = match crate::ipc::local::call::<Value>(&asked) {
            Ok(mut d) => {
                // A service that restarted counts its lines from 1 again.
                let pid = d["service"]["pid"].as_u64().unwrap_or(0) as u32;
                if pid != self.service_pid {
                    self.service_pid = pid;
                    if self.service_after > 0 {
                        self.service_after = 0;
                        if let Ok(again) = crate::ipc::local::call::<Value>(
                            &LocalRequest::Dashboard(DashboardParams { log_after: 0 }),
                        ) {
                            d = again;
                        }
                    }
                }
                if let Some(seq) = d["log"]
                    .as_array()
                    .and_then(|l| l.iter().filter_map(|x| x["seq"].as_u64()).max())
                {
                    self.service_after = seq;
                }
                (true, None, d)
            }
            Err(e) => (false, Some(e.to_string()), Value::Null),
        };
        let own = crate::core::logring::after(self.own_after, crate::core::logring::KEPT);
        if let Some(l) = own.last() {
            self.own_after = l.seq;
        }
        let app_url = crate::core::config::load_for_user()
            .ok()
            .and_then(|c| c.app_url);
        json!({
            "ok": ok,
            "error": error,
            "platform": PLATFORM,
            "dashboard": dashboard,
            "tray": {
                "version": crate::VERSION,
                "usage": crate::core::usage::now(),
                "log": own,
            },
            "prefs": prefs,
            "app_url": app_url,
        })
        .to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_asks_read_as_actions() {
        let a: Action =
            serde_json::from_str(r#"{"do":"settings.set","key":"awake_hold","value":true}"#)
                .unwrap();
        assert_eq!(
            a,
            Action::SettingsSet {
                key: Key::AwakeHold,
                value: true
            }
        );
        let a: Action =
            serde_json::from_str(r#"{"do":"prefs.set","menu_bar_icon":false}"#).unwrap();
        assert_eq!(
            a,
            Action::PrefsSet(Change {
                menu_bar_icon: Some(false),
                theme: None
            })
        );
        let a: Action = serde_json::from_str(r#"{"do":"open.app"}"#).unwrap();
        assert_eq!(
            a,
            Action::OpenApp {
                path: String::new()
            }
        );
        assert!(serde_json::from_str::<Action>(r#"{"do":"rm -rf"}"#).is_err());
    }

    #[test]
    fn only_the_three_files_are_served_and_nothing_leaves_the_page() {
        let get = |p: &str| {
            wry::http::Request::builder()
                .uri(format!("{START}{}", p.trim_start_matches('/')))
                .body(Vec::new())
                .unwrap()
        };
        assert_eq!(respond(&get("/")).status(), 200);
        assert_eq!(respond(&get("/app.js")).status(), 200);
        assert_eq!(respond(&get("/../config.toml")).status(), 404);
        assert!(stays(START));
        assert!(!stays("https://example.org/"));
    }
}
