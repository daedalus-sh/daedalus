//! macOS: one app per user (a file lock), `open`, the administrator prompt
//! through osascript, and leaving through launchd.
//!
//! The same executable is Daedalus Agent.app's main one, so opening the app
//! from Finder runs it outside its launchd job. Then it is an opener: with this
//! version or a newer one installed it asks the running app for its window
//! (or starts it, then asks), and leaves; otherwise one administrator prompt
//! runs this bundle's `install`, which puts it in place and starts both jobs.
use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result};
use daedalus_agent::core::paths;
use daedalus_agent::os::mac::{self, bundle};
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::{ActivationPolicy, AppHandle, Manager, Wry};

use crate::doorbell;

const NAME: &str = daedalus_agent::DISPLAY_NAME;
const TITLE: &str = "Daedalus";

/// Whether to go on; the window is asked for through the doorbell.
pub fn begin() -> Result<Option<bool>> {
    if let Some(app) = opened_by_hand() {
        first_open(&app);
        return Ok(None);
    }
    let dir = paths::user_log_dir();
    let _ = std::fs::create_dir_all(&dir);
    let Some(lock) = daedalus_agent::os::lock_exclusive(&dir.join("tray.lock")) else {
        return Ok(None);
    };
    // Held for the life of the process.
    std::mem::forget(lock);
    refresh_dragged_copy();
    Ok(Some(false))
}

/// The middle of the page's first row, from the window's top
/// (ui/src/components/shell/bar.tsx).
const ROW: f64 = 28.0;

/// The smoke run's look at the window: the buttons stand in the middle of the
/// page's first row, and clear of the name beside them.
pub fn check_window(app: &AppHandle) -> Result<()> {
    use objc2_app_kit::{NSView, NSWindow, NSWindowButton};
    let window = app
        .get_webview_window(crate::window::LABEL)
        .context("no window")?;
    // SAFETY: the page's load is told on the main thread, and the window
    // outlives this call.
    let ns: &NSWindow = unsafe { &*window.ns_window()?.cast() };
    let place = |b: NSWindowButton| {
        let b = ns.standardWindowButton(b).context("no window button")?;
        let view: &NSView = &b;
        let r = view.convertRect_toView(view.bounds(), None);
        let middle = ns.frame().size.height - r.origin.y - r.size.height / 2.0;
        anyhow::Ok((r.origin.x, r.origin.x + r.size.width, middle))
    };
    let (left, _, middle) = place(NSWindowButton::CloseButton)?;
    let (_, right, _) = place(NSWindowButton::ZoomButton)?;
    println!("window buttons: {left} to {right}, middle at {middle}");
    anyhow::ensure!(
        (middle - ROW).abs() <= 2.0 && left >= 8.0 && right <= 76.0,
        "the window's buttons are not in the page's first row"
    );
    Ok(())
}

/// The smoke run's window: drawn like any other, but clear, behind everything
/// and out of the pointer's way. It runs on somebody's own Mac.
pub fn unseen(window: &tauri::WebviewWindow) -> Result<()> {
    use objc2_app_kit::NSWindow;
    // SAFETY: called on the main thread, and the window outlives this call.
    let ns: &NSWindow = unsafe { &*window.ns_window()?.cast() };
    ns.setAlphaValue(0.0);
    ns.setIgnoresMouseEvents(true);
    ns.orderBack(None);
    Ok(())
}

pub fn has_tray() -> bool {
    true
}

/// A Dock icon and a menu bar only while the window is open.
pub fn has_window(app: &AppHandle, open: bool) {
    let _ = app.set_activation_policy(if open {
        ActivationPolicy::Regular
    } else {
        ActivationPolicy::Accessory
    });
}

pub fn open(target: &str) {
    if let Ok(mut child) = std::process::Command::new("/usr/bin/open")
        .arg(target)
        .spawn()
    {
        std::thread::spawn(move || child.wait());
    }
}

/// Under launchd, leaving is enough: KeepAlive starts the new one.
pub fn relaunch() {}

/// Quit means quit: launchd would start the app again within seconds, so its
/// job leaves this login (it returns at the next).
pub fn quitting() {
    // SAFETY: no arguments.
    let uid = unsafe { libc::getuid() };
    let _ = std::process::Command::new("/bin/launchctl")
        .args(["bootout", &format!("gui/{uid}/{}", mac::TRAY_LABEL)])
        .spawn();
}

/// The menu bar: Edit is what makes copy and paste work in the page, and
/// Quit is ours, because the system's own would only have launchd restart it.
pub fn app_menu(app: &AppHandle) -> tauri::Result<Menu<Wry>> {
    use PredefinedMenuItem as P;
    let quit = MenuItem::with_id(app, "quit", format!("Quit {NAME}"), true, Some("Cmd+Q"))?;
    let own = Submenu::with_items(
        app,
        NAME,
        true,
        &[
            &P::hide(app, None)?,
            &P::hide_others(app, None)?,
            &P::show_all(app, None)?,
            &P::separator(app)?,
            &quit,
        ],
    )?;
    let edit = Submenu::with_items(
        app,
        "Edit",
        true,
        &[
            &P::undo(app, None)?,
            &P::redo(app, None)?,
            &P::separator(app)?,
            &P::cut(app, None)?,
            &P::copy(app, None)?,
            &P::paste(app, None)?,
            &P::select_all(app, None)?,
        ],
    )?;
    let window = Submenu::with_items(
        app,
        "Window",
        true,
        &[
            &P::minimize(app, None)?,
            &P::maximize(app, None)?,
            &P::separator(app)?,
            &P::close_window(app, None)?,
        ],
    )?;
    Menu::with_items(app, &[&own, &edit, &window])
}

// ── the first open ────────────────────────────────────────────────────────

/// The copy in /Applications brought up to this version, on a thread of
/// its own (bundle.rs `refresh_dragged`): only by the menu bar app launchd
/// runs from the canonical bundle, which every update replaces, so the
/// next open from Spotlight or Finder is one that can ask for the
/// window.
fn refresh_dragged_copy() {
    let Some(running) = bundle::running_app() else {
        return;
    };
    if std::fs::canonicalize(bundle::canonical()).ok().as_deref() != Some(running.as_path()) {
        return;
    }
    std::thread::spawn(move || match bundle::refresh_dragged(&running) {
        Ok(true) => tracing::info!(app = bundle::APPLICATIONS_COPY, "copy brought up to date"),
        Ok(false) => {}
        Err(e) => tracing::warn!(error = %format!("{e:#}"), "the copy in /Applications stays old"),
    });
}

/// The bundle this runs from, when it was opened by hand rather than by its
/// launchd job; None for the job, and for a development build outside any
/// bundle.
fn opened_by_hand() -> Option<std::path::PathBuf> {
    let job = std::env::var("XPC_SERVICE_NAME").is_ok_and(|v| v == mac::TRAY_LABEL);
    if job {
        return None;
    }
    bundle::running_app()
}

/// What opening the app does: start the installed menu
/// bar app, or install this one behind the administrator prompt.
fn first_open(app: &Path) {
    let mine = match bundle::info(app) {
        Ok(i) => i.version,
        Err(e) => {
            return tell(
                &format!("This copy of Daedalus Agent is damaged: {e:#}"),
                false,
            )
        }
    };
    // SAFETY: no arguments.
    let uid = unsafe { libc::getuid() };
    if bundle::installed().is_some_and(|v| v >= mine) {
        // The running menu bar app opens its window; one that does not
        // run is started, and asked once it listens.
        if doorbell::ring() {
            return;
        }
        if let Err(e) = mac::start_tray(uid) {
            tell(
                &format!("Daedalus Agent is installed, but its menu bar item did not start: {e:#}"),
                false,
            );
        } else {
            ring_when_up();
        }
        return;
    }
    let user = mac::account_of_uid(uid)
        .map(|(name, _)| name)
        .unwrap_or_else(|| format!("uid {uid}"));
    let args = [
        "install".to_string(),
        "--installer-uid".to_string(),
        uid.to_string(),
    ];
    match elevated(&bundle::service_exe(app), &args, &install_prompt(&user)) {
        Elevated::Done(_) | Elevated::Cancelled => {}
        Elevated::Failed(e) => tell(&format!("Daedalus Agent was not installed: {e}"), false),
    }
}

/// Ring the menu bar app just started, once it listens: it opens the
/// window. Up to ten seconds; past that the item is there to click.
fn ring_when_up() {
    for _ in 0..40 {
        std::thread::sleep(Duration::from_millis(250));
        if doorbell::ring() {
            return;
        }
    }
}

/// The administrator prompt's words for an install: what it puts on the
/// Mac, and the one account it serves (review S3).
fn install_prompt(user: &str) -> String {
    format!(
        "Daedalus Agent is installing a background service that runs as root, and a menu \
         bar item. It serves {user}: only that account can change its settings, log it \
         out of your box and reach it through santree."
    )
}

/// How a run behind the administrator prompt ended.
enum Elevated {
    Done(String),
    Cancelled,
    Failed(String),
}

/// `exe args…` as root behind the administrator prompt, which says
/// `prompt`.
fn elevated(exe: &Path, args: &[String], prompt: &str) -> Elevated {
    let out = match std::process::Command::new("/usr/bin/osascript")
        .args(crate::elevate::osascript_argv(exe, args, prompt))
        .output()
    {
        Ok(o) => o,
        Err(e) => return Elevated::Failed(format!("could not start osascript: {e}")),
    };
    if out.status.success() {
        return Elevated::Done(String::from_utf8_lossy(&out.stdout).trim().to_string());
    }
    let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
    if err.contains("-128") {
        Elevated::Cancelled
    } else {
        Elevated::Failed(err)
    }
}

// ── this computer's page ──────────────────────────────────────────────────

/// The installed service's `uninstall --app` behind the administrator prompt;
/// the page asked first. The data directory stays.
pub fn uninstall() -> Result<Option<String>, String> {
    match elevated(
        &bundle::service_exe(&bundle::canonical()),
        &["uninstall".into(), "--app".into()],
        "Daedalus Agent is removing its background service, its menu bar item and the app.",
    ) {
        Elevated::Done(said) => Ok(Some(said)),
        Elevated::Cancelled => Ok(None),
        Elevated::Failed(e) => Err(format!("Not uninstalled: {e}")),
    }
}

/// Whether the user switched the service off in System Settings › Login
/// Items: Background Task Management's status for the daemon's plist
/// (`SMAppService.statusForLegacyURL`).
pub fn service_switched_off() -> bool {
    use objc2_service_management::{SMAppService, SMAppServiceStatus};
    let path = mac::daemon_plist();
    let url = objc2_foundation::NSURL::fileURLWithPath(&objc2_foundation::NSString::from_str(
        &path.to_string_lossy(),
    ));
    // SAFETY: a file URL, read by a class method with no other input.
    let status = unsafe { SMAppService::statusForLegacyURL(&url) };
    status == SMAppServiceStatus::RequiresApproval
}

/// System Settings, at Login Items.
pub fn open_login_items() {
    // SAFETY: no arguments; it opens a pane.
    unsafe { objc2_service_management::SMAppService::openSystemSettingsLoginItems() }
}

/// Run `pair` as root behind the administrator prompt.
pub fn pair_elevated(
    exe: &Path,
    args: &[String],
    p: &daedalus_agent::node::pair::Pairing,
) -> Result<String, String> {
    match elevated(
        exe,
        args,
        "Daedalus Agent is pairing this Mac with your home.",
    ) {
        Elevated::Done(said) => Ok(said),
        Elevated::Cancelled => Err("the administrator prompt was dismissed.".into()),
        Elevated::Failed(e) => Err(format!(
            "{e}\nIn a terminal:\n  {}",
            daedalus_agent::node::pair::command_line(&p.pin, p.controller.as_deref())
        )),
    }
}

/// osascript with a fixed script and its words as `argv`, never spliced in;
/// None on Cancel (error -128) or any failure.
fn osascript(script: &str, args: &[&str]) -> Option<String> {
    let out = std::process::Command::new("/usr/bin/osascript")
        .args(["-e", "on run argv", "-e", script, "-e", "end run"])
        .args(args)
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn tell(text: &str, ok: bool) {
    let icon = if ok { "note" } else { "caution" };
    let _ = osascript(
        &format!(
            "display dialog (item 1 of argv) with title (item 2 of argv) buttons {{\"OK\"}} \
             default button \"OK\" with icon {icon}"
        ),
        &[text, TITLE],
    );
}
