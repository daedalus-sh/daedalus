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
    crate::os::has_window(app, true);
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
        .theme(theme(prefs.theme))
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
                crate::loaded(w.app_handle());
            }
        })
        .build()?;
    let _ = window.set_focus();
    Ok(())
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
