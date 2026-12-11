//! The menu bar app's own preferences: the user's, not the machine's, so
//! nothing of them goes to the box. Whether the item shows in the menu bar
//! (or the taskbar's corner), and the dashboard's theme. Kept as
//! `prefs.json` in the user's state directory (paths.rs `user_state_dir`),
//! changed from the dashboard's Settings (window/).
//!
//! With the item hidden the dashboard is the way back: opening the app
//! (macOS) or its Start menu entry (Windows) opens it.

use std::path::PathBuf;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

/// The dashboard's colours.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    /// The OS's light or dark appearance.
    #[default]
    System,
    Light,
    Dark,
}

/// The preferences (module doc).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    /// The item in the menu bar (the taskbar's corner on Windows).
    pub menu_bar_icon: bool,
    pub theme: Theme,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            menu_bar_icon: true,
            theme: Theme::System,
        }
    }
}

/// What the dashboard may change at once: each field given replaces it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct Change {
    pub menu_bar_icon: Option<bool>,
    pub theme: Option<Theme>,
}

impl Prefs {
    pub fn apply(&mut self, c: &Change) {
        if let Some(v) = c.menu_bar_icon {
            self.menu_bar_icon = v;
        }
        if let Some(t) = c.theme {
            self.theme = t;
        }
    }
}

fn path() -> PathBuf {
    crate::core::paths::user_state_dir().join("prefs.json")
}

/// The saved preferences; the defaults when there are none or they do not
/// read.
pub fn load() -> Prefs {
    std::fs::read(path())
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

pub fn save(p: &Prefs) -> Result<()> {
    let path = path();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).context("creating the state directory")?;
    }
    let text = serde_json::to_vec_pretty(p).context("writing the preferences")?;
    crate::util::write_atomic(&path, &text, crate::util::Access::Inherit)
        .context("saving the preferences")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_fields_read_as_the_defaults_and_a_change_replaces_only_what_it_names() {
        let p: Prefs = serde_json::from_str(r#"{"theme":"dark"}"#).unwrap();
        assert!(p.menu_bar_icon);
        assert_eq!(p.theme, Theme::Dark);
        let mut p = p;
        p.apply(&Change {
            menu_bar_icon: Some(false),
            theme: None,
        });
        assert_eq!(
            p,
            Prefs {
                menu_bar_icon: false,
                theme: Theme::Dark
            }
        );
    }
}
