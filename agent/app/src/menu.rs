//! The icon and its small menu: how this computer stands (a click opens its
//! page), the window, the
//! switches, a check for updates, quit. The rest is in the window.
use std::sync::Mutex;

use daedalus_agent::core::status::StatusDocument;
use daedalus_agent::node::settings::{Key, View};
use daedalus_agent::util::LockExt;
use daedalus_agent::{DISPLAY_NAME, VERSION};
use tauri::image::Image;
use tauri::menu::{CheckMenuItem, IconMenuItem, IsMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{TrayIcon, TrayIconBuilder};
use tauri::{AppHandle, Manager, Wry};

use crate::backing::Ask;
use crate::model::{self, Dot, Header, Switch};
use crate::App;

const OK: &[u8] = include_bytes!("../../assets/tray-ok.png");
const WARN: &[u8] = include_bytes!("../../assets/tray-warn.png");
const OFF: &[u8] = include_bytes!("../../assets/tray-off.png");

const SWITCHES: &[Key] = if cfg!(unix) {
    &[Key::AwakeHold, Key::ClaudeRemoteControl, Key::Santree]
} else {
    &[Key::AwakeHold, Key::ClaudeRemoteControl]
};

pub struct Bar {
    icon: TrayIcon,
    menu: Menu<Wry>,
    header: IconMenuItem<Wry>,
    switches: Vec<(Key, CheckMenuItem<Wry>)>,
    /// Under the switches, in the menu only while it has something to say.
    note: MenuItem<Wry>,
    note_at: usize,
    updates: MenuItem<Wry>,
    drawn: Mutex<Drawn>,
}

#[derive(Default)]
struct Drawn {
    header: Option<Header>,
    note: bool,
    settings: Option<View>,
    /// The release a click on the updates row installs.
    ready: Option<String>,
}

impl Bar {
    pub fn build(app: &AppHandle, visible: bool) -> tauri::Result<Self> {
        let line =
            |id: &str, text: &str, on: bool| MenuItem::with_id(app, id, text, on, None::<&str>);
        let sep = || PredefinedMenuItem::separator(app);
        let header = IconMenuItem::with_id(app, "header", "…", true, None, None::<&str>)?;
        let about = line("about", &format!("{DISPLAY_NAME} {VERSION}"), false)?;
        let window = line("window", "Open Daedalus", true)?;
        let switches = SWITCHES
            .iter()
            .map(|k| {
                let id = id_of(*k);
                CheckMenuItem::with_id(app, id, k.label(), false, false, None::<&str>)
                    .map(|i| (*k, i))
            })
            .collect::<tauri::Result<Vec<_>>>()?;
        let note = line("note", "", false)?;
        let updates = line("updates", "Check for updates", true)?;
        let quit = line("quit", &format!("Quit {DISPLAY_NAME}"), true)?;
        let (a, b, c) = (sep()?, sep()?, sep()?);
        let mut rows: Vec<&dyn IsMenuItem<Wry>> = vec![&header, &about, &a, &window, &b];
        rows.extend(switches.iter().map(|(_, i)| i as &dyn IsMenuItem<Wry>));
        let note_at = rows.len();
        rows.extend([&c as &dyn IsMenuItem<Wry>, &updates, &quit]);
        let menu = Menu::with_items(app, &rows)?;
        let icon = TrayIconBuilder::with_id("agent")
            .menu(&menu)
            .tooltip(format!("{DISPLAY_NAME} {VERSION}"))
            .icon(Image::from_bytes(OFF)?)
            .build(app)?;
        icon.set_visible(visible)?;
        Ok(Self {
            icon,
            menu,
            header,
            switches,
            note,
            note_at,
            updates,
            drawn: Mutex::default(),
        })
    }

    pub fn set_visible(&self, visible: bool) {
        if let Err(e) = self.icon.set_visible(visible) {
            tracing::warn!(error = %e, visible, "the icon was not shown or hidden");
        }
    }

    /// Draw one read. Every switch is set each time: a click flips its
    /// check, and the service's word puts it back.
    pub fn show(&self, page: Option<&StatusDocument>, head: Header) -> tauri::Result<()> {
        let mut drawn = self.drawn.lock_ok();
        let settings = page.map(|p| p.settings.clone());
        let may = settings.as_ref().is_some_and(model::may_change_here);
        for (key, item) in &self.switches {
            let sw = settings.as_ref().map_or_else(
                || Switch {
                    text: key.label().into(),
                    checked: false,
                    enabled: false,
                },
                |s| model::switch(*key, s, may),
            );
            item.set_text(&sw.text)?;
            item.set_enabled(sw.enabled)?;
            item.set_checked(sw.checked)?;
        }
        match model::switches_note(settings.as_ref(), may) {
            Some(text) => {
                self.note.set_text(text)?;
                if !drawn.note {
                    self.menu.insert(&self.note, self.note_at)?;
                    drawn.note = true;
                }
            }
            None if drawn.note => {
                self.menu.remove(&self.note)?;
                drawn.note = false;
            }
            None => {}
        }
        drawn.settings = settings;
        drawn.ready = page.filter(|_| may).and_then(model::ready);
        self.updates.set_enabled(page.is_some())?;
        self.updates
            .set_text(page.map_or("Check for updates".into(), |p| model::update_line(p, may)))?;
        if drawn.header.as_ref() != Some(&head) {
            self.header.set_text(&head.text)?;
            self.dot(head.dot)?;
            let icon = match (page, head.dot) {
                (None, _) => OFF,
                (Some(_), Dot::Green) => OK,
                (Some(_), _) => WARN,
            };
            self.icon.set_icon(Some(Image::from_bytes(icon)?))?;
            self.icon
                .set_tooltip(Some(format!("{DISPLAY_NAME} {VERSION}\n{}", head.text)))?;
            drawn.header = Some(head);
        }
        Ok(())
    }

    #[cfg(target_os = "macos")]
    fn dot(&self, d: Dot) -> tauri::Result<()> {
        use tauri::menu::NativeIcon as N;
        self.header.set_native_icon(match d {
            Dot::Green => Some(N::StatusAvailable),
            Dot::Amber => Some(N::StatusPartiallyAvailable),
            Dot::Red => Some(N::StatusUnavailable),
            Dot::Grey => None,
        })
    }

    #[cfg(not(target_os = "macos"))]
    fn dot(&self, _: Dot) -> tauri::Result<()> {
        Ok(())
    }

    /// The value a click on `key` asks for, once the service has said its own.
    fn next(&self, key: Key) -> Option<bool> {
        let drawn = self.drawn.lock_ok();
        drawn.settings.as_ref().map(|s| model::next_value(key, s))
    }

    fn ready(&self) -> Option<String> {
        self.drawn.lock_ok().ready.clone()
    }

    fn login_items(&self) -> bool {
        self.drawn
            .lock_ok()
            .header
            .as_ref()
            .is_some_and(|h| h.login_items)
    }
}

pub fn clicked(app: &AppHandle, id: &str) {
    let state = app.state::<App>();
    match id {
        "header" if state.bar().is_some_and(Bar::login_items) => crate::os::open_login_items(),
        "header" => crate::window::show_computer(app),
        "window" => crate::window::show(app),
        "updates" => state.ask(match state.bar().and_then(Bar::ready) {
            Some(v) => Ask::Update(v),
            None => Ask::CheckUpdates,
        }),
        "quit" => crate::quit(app),
        id => {
            let Some(key) = SWITCHES.iter().find(|k| id_of(**k) == id) else {
                return;
            };
            if let Some(value) = state.bar().and_then(|b| b.next(*key)) {
                state.ask(Ask::Set(*key, value));
            }
        }
    }
}

fn id_of(k: Key) -> &'static str {
    match k {
        Key::AwakeHold => "awake_hold",
        Key::ClaudeRemoteControl => "claude_remote_control",
        Key::Santree => "santree",
    }
}
