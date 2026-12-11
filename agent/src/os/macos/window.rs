//! The dashboard's window on macOS (tray/window/): a tao window in the menu
//! bar app's event loop, its title bar transparent over the page (the page
//! draws its own, with the traffic lights in its corner), and WKWebView in
//! it through wry.
//!
//! The page's title strip asks for a drag or a zoom (`Action::Drag`,
//! `Action::Zoom`); those are answered here, at once, inside the press
//! that asked, since AppKit drags only from the event in hand.
//!
//! While the window is open the app is a regular one, with a Dock icon, ⌘-Tab
//! and its own menu bar (`AppMenu`: ⌘, for Settings, ⌘W, ⌘Q and the Edit
//! menu, which is what makes ⌘C and ⌘V work in the page); closed, it is an
//! accessory again, the menu bar item alone.

use std::rc::Rc;
use std::sync::mpsc::Receiver;

use anyhow::{Context, Result};
use tao::dpi::{LogicalSize, PhysicalPosition};
use tao::event_loop::EventLoopWindowTarget;
use tao::platform::macos::WindowBuilderExtMacOS;
use tao::window::{Window, WindowBuilder, WindowId};
use tray_icon::menu::accelerator::{Accelerator, Code, Modifiers};
use tray_icon::menu::{Menu, MenuId, MenuItem, PredefinedMenuItem, Submenu};
use wry::{NewWindowResponse, WebView, WebViewBuilder};

use crate::tray::prefs::{Prefs, Theme};
use crate::tray::window::{
    respond, stays, Action, BACKGROUND_DARK, BACKGROUND_LIGHT, MIN_SIZE, SCHEME, SIZE, START,
};
use crate::DISPLAY_NAME;

/// The window and its page. The web view drops before the window it is in.
pub struct View {
    webview: WebView,
    window: Rc<Window>,
}

fn theme(t: Theme) -> Option<tao::window::Theme> {
    match t {
        Theme::System => None,
        Theme::Light => Some(tao::window::Theme::Light),
        Theme::Dark => Some(tao::window::Theme::Dark),
    }
}

impl View {
    /// The window, hidden, its page loading; the page's asks arrive on the
    /// receiver.
    pub fn build(
        target: &EventLoopWindowTarget<()>,
        prefs: &Prefs,
    ) -> Result<(Self, Receiver<String>)> {
        let window = WindowBuilder::new()
            .with_title(DISPLAY_NAME)
            .with_inner_size(LogicalSize::new(SIZE.0, SIZE.1))
            .with_min_inner_size(LogicalSize::new(MIN_SIZE.0, MIN_SIZE.1))
            .with_visible(false)
            .with_titlebar_transparent(true)
            .with_title_hidden(true)
            .with_fullsize_content_view(true)
            .with_theme(theme(prefs.theme))
            .build(target)
            .context("creating the dashboard's window")?;
        center(&window);
        let dark = window.theme() == tao::window::Theme::Dark;
        let (r, g, b) = if dark {
            BACKGROUND_DARK
        } else {
            BACKGROUND_LIGHT
        };
        let window = Rc::new(window);
        let (tell, asks) = std::sync::mpsc::channel();
        let held = Rc::clone(&window);
        let webview = WebViewBuilder::new()
            .with_custom_protocol(SCHEME.into(), |_, req| respond(&req))
            .with_url(START)
            .with_navigation_handler(|url| stays(&url))
            .with_new_window_req_handler(|url, _| {
                if url.starts_with("https://") {
                    super::tray::open(&url);
                }
                NewWindowResponse::Deny
            })
            .with_ipc_handler(move |req| {
                let body = req.into_body();
                match serde_json::from_str::<Action>(&body) {
                    Ok(Action::Drag) => {
                        let _ = held.drag_window();
                    }
                    Ok(Action::Zoom) => held.set_maximized(!held.is_maximized()),
                    _ => {
                        let _ = tell.send(body);
                    }
                }
            })
            .with_background_color((r, g, b, 255))
            .with_accept_first_mouse(true)
            .with_back_forward_navigation_gestures(false)
            .with_devtools(cfg!(debug_assertions))
            .build(&*window)
            .context("creating the dashboard's web view")?;
        Ok((Self { webview, window }, asks))
    }

    pub fn id(&self) -> WindowId {
        self.window.id()
    }

    pub fn visible(&self) -> bool {
        self.window.is_visible()
    }

    pub fn show(&self) {
        if self.window.is_minimized() {
            self.window.set_minimized(false);
        }
        self.window.set_visible(true);
        self.window.set_focus();
    }

    pub fn hide(&self) {
        self.window.set_visible(false);
    }

    pub fn eval(&self, js: &str) {
        let _ = self.webview.evaluate_script(js);
    }

    pub fn set_theme(&self, t: Theme) {
        self.window.set_theme(theme(t));
    }

    /// Closing is an event of the loop here (os/macos/tray.rs), never a
    /// flag to read.
    pub fn take_closed(&self) -> bool {
        false
    }
}

/// The window in the middle of the screen it opens on.
fn center(window: &Window) {
    let Some(m) = window.current_monitor() else {
        return;
    };
    let (ms, mp, ws) = (m.size(), m.position(), window.outer_size());
    window.set_outer_position(PhysicalPosition::new(
        mp.x + (ms.width as i32 - ws.width as i32) / 2,
        mp.y + (ms.height as i32 - ws.height as i32) / 2,
    ));
}

/// The app's own menu bar while the window is open (module doc). Its two
/// rows of our own come back as the tray's unclaimed menu clicks.
pub struct AppMenu {
    _menu: Menu,
    pub settings: MenuItem,
    pub quit: MenuItem,
}

impl AppMenu {
    pub fn install() -> Result<Self> {
        let cmd = |code| Some(Accelerator::new(Modifiers::META, code));
        let settings = MenuItem::new("Settings…", true, cmd(Code::Comma));
        let quit = MenuItem::new(format!("Quit {DISPLAY_NAME}"), true, cmd(Code::KeyQ));
        let sep = PredefinedMenuItem::separator;
        let app = Submenu::new(DISPLAY_NAME, true);
        app.append_items(&[
            &settings,
            &sep(),
            &PredefinedMenuItem::hide(None),
            &PredefinedMenuItem::hide_others(None),
            &PredefinedMenuItem::show_all(None),
            &sep(),
            &quit,
        ])
        .context("building the app menu")?;
        let edit = Submenu::new("Edit", true);
        edit.append_items(&[
            &PredefinedMenuItem::undo(None),
            &PredefinedMenuItem::redo(None),
            &sep(),
            &PredefinedMenuItem::cut(None),
            &PredefinedMenuItem::copy(None),
            &PredefinedMenuItem::paste(None),
            &PredefinedMenuItem::select_all(None),
        ])
        .context("building the app menu")?;
        let window = Submenu::new("Window", true);
        window
            .append_items(&[
                &PredefinedMenuItem::minimize(None),
                &PredefinedMenuItem::maximize(None),
                &sep(),
                &PredefinedMenuItem::close_window(None),
            ])
            .context("building the app menu")?;
        let menu = Menu::new();
        menu.append_items(&[&app, &edit, &window])
            .context("building the app menu")?;
        menu.init_for_nsapp();
        Ok(Self {
            _menu: menu,
            settings,
            quit,
        })
    }

    pub fn is_settings(&self, id: &MenuId) -> bool {
        id == self.settings.id()
    }

    pub fn is_quit(&self, id: &MenuId) -> bool {
        id == self.quit.id()
    }
}
