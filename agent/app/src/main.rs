//! The Daedalus desktop app: the box's own screens in a window, and a small
//! menu. The background service is another process, and runs without it.
//!
//! The page holds no key. Its commands: what may be done here
//! (`bootstrap`), an action by its declared name (`act`), both also from what
//! was kept (keep.rs), this computer (`computer`, `ask_computer`, `report`, `inventory`),
//! joining a home (`join`), and that home's code for others (`code`). Rust
//! adds who this device is, and the home decides what it may do.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod backing;
mod device;
mod door;
mod doorbell;
mod elevate;
mod keep;
mod machine;
mod menu;
mod model;
mod os;
mod prefs;
mod report;
mod window;

use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use anyhow::{Context, Result};
use daedalus_agent::core::config::{self, Config};
use daedalus_agent::core::{logging, paths};
use daedalus_agent::util::LockExt;
use serde_json::Value;
use tauri::{AppHandle, Manager, RunEvent, State};

use backing::{Ask, Told, Worker};
use device::Device;
use door::{Answer, Question};

/// CI builds the menu and the window, waits for the page, and leaves.
const SMOKE: &str = "DAEDALUS_AGENT_SMOKE";

pub struct App {
    pub device: Device,
    worker: OnceLock<Worker>,
    /// None on a desktop without a place for icons.
    bar: OnceLock<menu::Bar>,
    prefs: Mutex<prefs::Prefs>,
    controller: bool,
    smoke: bool,
}

impl App {
    fn ask(&self, a: Ask) {
        if let Some(w) = self.worker.get() {
            w.ask(a);
        }
    }

    fn bar(&self) -> Option<&menu::Bar> {
        self.bar.get()
    }

    fn prefs(&self) -> prefs::Prefs {
        self.prefs.lock_ok().clone()
    }

    fn is_controller(&self) -> bool {
        self.controller
    }

    /// The box's address: this device's, or the one the machine joined.
    fn box_url(&self) -> Option<String> {
        let own = self.device.way().map(|w| w.origin.to_string());
        own.or_else(|| config::load_for_user().ok()?.app_url)
            .map(|u| u.trim_end_matches('/').to_string())
    }

    /// A page of the box, in the browser. Never another address.
    fn open_box(&self, path: &str) {
        if path.is_empty() || path.starts_with('/') {
            if let Some(b) = self.box_url() {
                os::open_web(&format!("{b}{path}"));
            }
        }
    }
}

fn main() {
    if let Err(e) = run() {
        eprintln!("daedalus-agent-tray: {e:#}");
        os::write_failure(&e);
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let smoke = std::env::var_os(SMOKE).is_some();
    let show = if smoke {
        true
    } else {
        match os::begin()? {
            Some(show) => show,
            None => return Ok(()),
        }
    };
    let cfg = config::load_for_user()?;
    let owns = backing::owns_session(&cfg);
    // Where this app runs the session nothing else logs for it.
    let _log = (owns && !smoke)
        .then(|| logging::init_logging_to(&cfg, &paths::user_log_dir(), "tray.log", false).ok());
    let app = App {
        device: Device::load(),
        worker: OnceLock::new(),
        bar: OnceLock::new(),
        prefs: Mutex::new(prefs::load()),
        controller: !cfg.role().tray,
        smoke,
    };
    let builder = tauri::Builder::default();
    // The smoke run is on somebody's own Mac: it takes nothing in front.
    #[cfg(target_os = "macos")]
    let builder = builder.activate_ignoring_other_apps(!smoke);
    builder
        .manage(app)
        .invoke_handler(tauri::generate_handler![
            bootstrap,
            act,
            computer,
            ask_computer,
            join,
            code,
            report,
            inventory,
            removal
        ])
        .register_asynchronous_uri_scheme_protocol("box", |ctx, req, answer| {
            let way = ctx.app_handle().state::<App>().device.way();
            std::thread::spawn(move || answer.respond(picture(way, req.uri().path())));
        })
        .menu(os::app_menu)
        .on_menu_event(|app, e| menu::clicked(app, e.id().as_ref()))
        .setup(move |app| {
            begin(app.handle(), &cfg, show)?;
            Ok(())
        })
        .build(tauri::generate_context!())
        .context("the app did not start")?
        .run(|app, event| match event {
            // The last window closed: the menu stays, unless there is none.
            RunEvent::ExitRequested {
                code: None, api, ..
            } => {
                if app.state::<App>().bar().is_some() {
                    api.prevent_exit();
                }
                os::has_window(app, false);
            }
            RunEvent::Exit => {
                if let Some(w) = app.state::<App>().worker.get() {
                    w.leave();
                }
            }
            #[cfg(target_os = "macos")]
            RunEvent::Reopen { .. } => window::show(app),
            #[cfg(target_os = "macos")]
            RunEvent::Opened { urls } => {
                let state = app.state::<App>();
                if let Some(link) = urls.iter().find(|u| u.scheme() == "daedalus") {
                    state
                        .device
                        .opened(link.as_str(), state.box_url().as_deref());
                }
                window::show(app);
            }
            _ => {}
        });
    Ok(())
}

fn begin(app: &AppHandle, cfg: &Config, show: bool) -> Result<()> {
    let state = app.state::<App>();
    os::has_window(app, show && !state.smoke);
    if os::has_tray() {
        let bar = menu::Bar::build(app, state.prefs().menu_bar_icon && !state.smoke)
            .context("the menu")?;
        let _ = state.bar.set(bar);
    } else if !show {
        // Nothing to click and nothing asked for: the session runs anyway.
        anyhow::bail!("no AppIndicator library (install libayatana-appindicator3), so no icon; `--window` opens the app");
    }
    if state.smoke {
        std::thread::spawn(|| {
            std::thread::sleep(Duration::from_secs(90));
            os::write_failure(&anyhow::anyhow!("the pages did not load"));
            std::process::exit(1);
        });
        window::show(app);
        return Ok(());
    }
    let to = app.clone();
    let worker = Worker::start(cfg, move |told| {
        let on = to.clone();
        // Never waited for: the main thread may be waiting for this one.
        let _ = to.run_on_main_thread(move || hear(&on, told));
    })?;
    let _ = state.worker.set(worker);
    ring(app.clone());
    screens(cfg);
    if show {
        window::show(app);
    }
    Ok(())
}

fn hear(app: &AppHandle, told: Told) {
    match told {
        Told::Polled(poll, wanted) => {
            let page = poll.page.as_ref();
            let off = page.is_none() && os::service_switched_off();
            let head = model::header(page, off, &poll.report, wanted);
            if let Some(Err(e)) = app.state::<App>().bar().map(|b| b.show(page, head)) {
                tracing::warn!(error = %e, "the menu was not drawn");
            }
        }
        Told::Replaced => {
            os::relaunch();
            app.exit(0);
        }
    }
}

/// A second start of the app asks for the window.
fn ring(app: AppHandle) {
    std::thread::spawn(move || {
        let Some(bell) = doorbell::Doorbell::listen() else {
            return;
        };
        loop {
            std::thread::sleep(Duration::from_millis(250));
            if bell.rang() {
                let on = app.clone();
                let _ = app.run_on_main_thread(move || window::show(&on));
            }
        }
    });
}

/// Pictures of a game's window: only a process in the user's session sees it.
fn screens(cfg: &Config) {
    #[cfg(any(windows, target_os = "macos"))]
    {
        use daedalus_agent::core::config::TelemetryLevel;
        if cfg.telemetry != TelemetryLevel::Off {
            let _ = std::thread::Builder::new()
                .name("game-screen".into())
                .spawn(daedalus_agent::integrations::screen::run_taker);
        }
    }
    #[cfg(target_os = "linux")]
    let _ = cfg;
}

/// The page is up: the smoke run goes through this computer's pages.
fn loaded(app: &AppHandle) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    if !app.state::<App>().smoke {
        return;
    }
    if let Err(e) = os::check_window(app) {
        os::write_failure(&e);
        std::process::exit(1);
    }
    let app = app.clone();
    ONCE.call_once(|| {
        std::thread::spawn(move || {
            if let Err(e) = window::walk(&app) {
                eprintln!("{e:#}");
                os::write_failure(&e);
                std::process::exit(1);
            }
            app.exit(0);
        });
    });
}

fn quit(app: &AppHandle) {
    os::quitting();
    app.exit(0);
}

fn set_prefs(app: &AppHandle, state: &App, c: &prefs::Change) -> Result<(), String> {
    let p = {
        let mut p = state.prefs.lock_ok();
        p.apply(c);
        p.clone()
    };
    if let Some(b) = state.bar() {
        b.set_visible(p.menu_bar_icon);
    }
    if let Some(w) = app.get_webview_window(window::LABEL) {
        let _ = w.set_theme(window::theme(p.theme));
    }
    prefs::save(&p).map_err(|e| format!("Not saved: {e:#}"))
}

// ── the page's commands ─────────────────────────────────────────────

/// Off the event loop: each of these waits on a socket or a person.
async fn apart<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| e.to_string())?
}

const NOT_JOINED: &str = "this app has not been let in yet";

#[tauri::command]
async fn report() -> Result<Vec<report::File>, String> {
    apart(|| Ok(report::files())).await
}

#[tauri::command]
async fn bootstrap(app: State<'_, App>, kept: Option<bool>) -> Result<Option<Answer>, String> {
    let answers = app.device.kept.clone();
    let recall = kept == Some(true);
    let Some(way) = app.device.way() else {
        return Ok((!recall).then(Answer::removed));
    };
    apart(move || {
        Ok(if recall {
            way.recall(&answers, None)
        } else {
            Some(way.bootstrap(&answers))
        })
    })
    .await
}

#[tauri::command]
async fn act(
    app: State<'_, App>,
    question: Question,
    kept: Option<bool>,
) -> Result<Option<Answer>, String> {
    let answers = app.device.kept.clone();
    let recall = kept == Some(true);
    let Some(way) = app.device.way() else {
        return Ok((!recall).then(Answer::removed));
    };
    apart(move || {
        if recall {
            Ok(way.recall(&answers, Some(&question)))
        } else {
            way.act(&question, &answers).map(Some)
        }
    })
    .await
}

#[tauri::command]
async fn computer(app: AppHandle, after: machine::After) -> Result<Value, String> {
    apart(move || Ok(machine::read(&app.state(), &after))).await
}

#[tauri::command]
async fn ask_computer(app: AppHandle, what: machine::Asked) -> Result<Option<String>, String> {
    apart(move || machine::ask(&app, &app.state(), what)).await
}

#[tauri::command]
async fn join(app: AppHandle, text: String, tunnel: bool) -> Result<Option<String>, String> {
    apart(move || machine::join(&app.state(), &text, tunnel)).await
}

#[tauri::command]
async fn removal(app: AppHandle) -> Result<Value, String> {
    apart(move || machine::removal(&app.state())).await
}

#[tauri::command]
async fn code(show: bool) -> Result<Value, String> {
    apart(move || machine::code(show)).await
}

#[tauri::command]
async fn inventory() -> Result<Value, String> {
    apart(machine::inventory).await
}

/// `box://localhost/<route, encoded once>`: one of the box's pictures.
fn picture(way: Option<door::Way>, path: &str) -> tauri::http::Response<Vec<u8>> {
    let route = percent_encoding::percent_decode_str(path.trim_start_matches('/'));
    let got = route
        .decode_utf8()
        .map_err(|e| e.to_string())
        .and_then(|r| way.ok_or(NOT_JOINED)?.picture(&r));
    let response = tauri::http::Response::builder().header("Cache-Control", "private, max-age=300");
    match got {
        Ok(p) => response
            .status(p.status)
            .header("Content-Type", p.kind)
            .body(p.bytes),
        Err(e) => {
            tracing::debug!(error = %e, "no picture");
            response.status(502).body(Vec::new())
        }
    }
    .unwrap_or_default()
}
