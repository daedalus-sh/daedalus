//! The window: the box's screens, carried inside the app. Closing it frees
//! it; the menu, a second start and the Dock open a new one. Nothing but the
//! app's own page is ever loaded in it.
use tauri::webview::NewWindowResponse;
use tauri::{AppHandle, Manager, Theme, Url, WebviewUrl, WebviewWindowBuilder};

use crate::{prefs, App};

pub const LABEL: &str = "main";

pub fn theme(t: prefs::Theme) -> Option<Theme> {
    match t {
        prefs::Theme::System => None,
        prefs::Theme::Light => Some(Theme::Light),
        prefs::Theme::Dark => Some(Theme::Dark),
    }
}

/// This computer's own page (`ui/src/routes/this-computer.tsx`).
const COMPUTER: &str = "/this-computer";

/// In front, on the page it was on.
pub fn show(app: &AppHandle) {
    front(app, None);
}

/// In front, on this computer's page.
pub fn show_computer(app: &AppHandle) {
    front(app, Some(COMPUTER));
}

/// In front, opened when there is none. From a thread: made inside an event
/// handler, WebView2 waits for the loop that waits for it.
fn front(app: &AppHandle, page: Option<&'static str>) {
    crate::os::has_window(app, !app.state::<App>().smoke);
    if let Some(w) = app.get_webview_window(LABEL) {
        if let Some(page) = page {
            // The page's router listens to `pushState`: it goes there
            // without a reload.
            let _ = w.eval(format!("history.pushState(null, '', '{page}')"));
        }
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        if let Err(e) = open(&app, page) {
            tracing::warn!(error = %e, "no window");
            crate::os::write_failure(&e.into());
        }
    });
}

fn open(app: &AppHandle, page: Option<&str>) -> tauri::Result<()> {
    let prefs = app.state::<App>().prefs();
    let (go, new) = (app.clone(), app.clone());
    let at = page.map_or_else(WebviewUrl::default, |p| {
        WebviewUrl::App(p.trim_start_matches('/').into())
    });
    let window = WebviewWindowBuilder::new(app, LABEL, at)
        .title("Daedalus")
        .inner_size(1180.0, 780.0)
        .min_inner_size(420.0, 520.0)
        .theme(theme(prefs.theme));
    // The page takes the whole window: the buttons stand in its own first
    // row (ui/src/app.css `lights`), which also moves the window.
    #[cfg(target_os = "macos")]
    let window = window
        .title_bar_style(tauri::TitleBarStyle::Overlay)
        .hidden_title(true)
        .traffic_light_position(tauri::LogicalPosition::new(LIGHTS.0, LIGHTS.1));
    #[cfg(target_os = "macos")]
    let window = if app.state::<App>().smoke {
        window
            .visible(false)
            .focused(false)
            .background_throttling(tauri::utils::config::BackgroundThrottlingPolicy::Disabled)
    } else {
        window
    };
    let window = window
        .on_navigation(move |url| {
            let stays = ours(url) && box_path(url).is_none();
            if !stays {
                out(&go, url);
            }
            stays
        })
        .on_new_window(move |url, _| {
            out(&new, &url);
            NewWindowResponse::Deny
        })
        .on_page_load(|w, p| {
            if p.event() == tauri::webview::PageLoadEvent::Finished {
                #[cfg(target_os = "macos")]
                tell_fullscreen(&w);
                crate::loaded(w.app_handle());
            }
        })
        .build()?;
    #[cfg(target_os = "macos")]
    if app.state::<App>().smoke {
        let w = window.clone();
        window.run_on_main_thread(move || {
            if let Err(e) = crate::os::unseen(&w) {
                crate::os::write_failure(&e);
                std::process::exit(1);
            }
        })?;
        return Ok(());
    }
    #[cfg(target_os = "macos")]
    {
        let w = window.clone();
        window.on_window_event(move |e| {
            if matches!(e, tauri::WindowEvent::Resized(_)) {
                tell_fullscreen(&w);
            }
        });
    }
    let _ = window.set_focus();
    Ok(())
}

/// Where the close button starts, as the window library counts it: from the
/// left, and what is left above the row of buttons.
#[cfg(target_os = "macos")]
const LIGHTS: (f64, f64) = (12.0, 30.0);

/// A full screen window has no buttons, so the page keeps no room for them.
#[cfg(target_os = "macos")]
fn tell_fullscreen(w: &tauri::WebviewWindow) {
    if let Ok(full) = w.is_fullscreen() {
        let _ = w.eval(format!(
            "document.documentElement.toggleAttribute('data-fullscreen', {full})"
        ));
    }
}

/// This computer's pages, as the smoke run opens them.
const PAGES: [&str; 11] = [
    "",
    "?tab=work",
    "?tab=machine",
    "?tab=machine&part=memory",
    "?tab=machine&part=storage",
    "?tab=machine&part=hardware",
    "?tab=machine&part=graphics",
    "?tab=machine&part=software",
    "?tab=log",
    "?tab=settings",
    "",
];

/// Every page of this computer, drawn from the sample document in the real
/// web view (`core::dashboard::sample`): each has its title, and none says
/// that it broke, or a number nobody rounded.
pub fn walk(app: &AppHandle) -> anyhow::Result<()> {
    let w = app
        .get_webview_window(LABEL)
        .ok_or_else(|| anyhow::anyhow!("no window"))?;
    for page in PAGES {
        w.eval(format!("history.pushState(null, '', '{COMPUTER}{page}')"))?;
        let mut last = String::new();
        // Twice the same and drawn: a page that breaks does so a moment
        // after its first picture.
        let mut good = 0;
        for _ in 0..50 {
            std::thread::sleep(std::time::Duration::from_millis(200));
            last = look(&w)?;
            anyhow::ensure!(
                !last.starts_with("BROKE") && !last.starts_with("RAW"),
                "{COMPUTER}{page}: {last}"
            );
            good = if last.starts_with("SHOWN") {
                good + 1
            } else {
                0
            };
            if good == 5 {
                break;
            }
        }
        anyhow::ensure!(good == 5, "{COMPUTER}{page} was not shown: {last}");
        println!("{COMPUTER}{page}: {last}");
    }
    Ok(())
}

/// What the page shows, in a word and its title.
fn look(w: &tauri::WebviewWindow) -> anyhow::Result<String> {
    const LOOK: &str = "(() => { const broke = document.querySelector('[data-broke]'); \
        const title = document.querySelector('main h1')?.textContent ?? ''; \
        const here = location.pathname === '/this-computer' && document.querySelector('[data-place^=\"device/\"]') !== null; \
        const raw = document.body.innerText.match(/(?:^|[^.\\d])\\d+\\.\\d{9,}(?![.\\d])[^\\n]*|\\bNaN\\b|\\[object Object\\]/); \
        return broke ? 'BROKE ' + broke.textContent : raw ? 'RAW ' + raw[0] : (here ? 'SHOWN ' : 'WAITS ') + location.href + ' ' + title })()";
    let (tell, told) = std::sync::mpsc::channel();
    w.eval_with_callback(LOOK, move |s| {
        let _ = tell.send(s);
    })?;
    let s = told.recv_timeout(std::time::Duration::from_secs(10))?;
    Ok(serde_json::from_str(&s).unwrap_or(s))
}

/// The app's own origin, as each web view spells it.
fn ours(url: &Url) -> bool {
    match url.scheme() {
        "tauri" => url.host_str() == Some("localhost"),
        "http" | "https" => url.host_str() == Some("tauri.localhost"),
        _ => false,
    }
}

/// A link that leaves the page: the box's own pages at the box, any other
/// https address as it is, both in the browser.
fn out(app: &AppHandle, url: &Url) {
    if !ours(url) {
        return crate::os::open_web(url.as_str());
    }
    let path = box_path(url).unwrap_or_else(|| path_of(url));
    app.state::<App>().open_box(&path);
}

/// What only the box serves, under the app's own origin.
fn box_path(url: &Url) -> Option<String> {
    let p = url.path();
    (p.starts_with("/api/") || p.starts_with("/access/") || p.starts_with("/auth/"))
        .then(|| path_of(url))
}

fn path_of(url: &Url) -> String {
    let query = url.query().map(|q| format!("?{q}")).unwrap_or_default();
    format!("{}{query}", url.path())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_apps_own_pages_are_ours() {
        let u = |s: &str| Url::parse(s).unwrap();
        assert!(ours(&u("tauri://localhost/apps/iris")));
        assert!(ours(&u("http://tauri.localhost/")));
        assert!(!ours(&u("https://box.example/")));
        assert!(!ours(&u("file:///etc/passwd")));
        assert_eq!(
            box_path(&u("tauri://localhost/api/shot-run/a/b.png?x=1")).as_deref(),
            Some("/api/shot-run/a/b.png?x=1")
        );
        assert_eq!(box_path(&u("tauri://localhost/apps/api/")), None);
    }
}
