//! One picture of the Age of Empires II window on macOS, as a JPEG.
//!
//! The window is found by the name of the application that owns it (which
//! needs no permission; a window's title would), and the picture is taken by
//! `screencapture -l <window>`, the system's own tool: that window alone,
//! without its shadow, whatever is in front of it. Taking it needs the
//! Screen Recording permission (System Settings › Privacy & Security), which
//! macOS asks for the first time; until it is given the tool fails and the
//! taker logs why, once.
//!
//! A Retina window can come out past what a picture's parts carry; `sips`
//! then makes it smaller in place.

use std::path::Path;
use std::process::Command;

use anyhow::{bail, Context, Result};
use core_foundation::base::{CFType, TCFType};
use core_foundation::dictionary::{CFDictionary, CFDictionaryRef};
use core_foundation::number::CFNumber;
use core_foundation::string::{CFString, CFStringRef};
use core_graphics::window::{
    copy_window_info, kCGNullWindowID, kCGWindowLayer, kCGWindowListExcludeDesktopElements,
    kCGWindowListOptionOnScreenOnly, kCGWindowNumber, kCGWindowOwnerName,
};

use super::{jpeg_size, Shot};

/// The longest side a picture is made to fit when it came out too large.
const SMALLER: &str = "2560";

/// A picture of the game's window; None while the game shows none.
pub fn game_window() -> Result<Option<Shot>> {
    let Some(id) = find() else {
        return Ok(None);
    };
    let path = std::env::temp_dir().join(format!("daedalus-screen-{}.jpg", std::process::id()));
    let shot = take(id, &path);
    let _ = std::fs::remove_file(&path);
    shot.map(Some)
}

fn take(id: i64, path: &Path) -> Result<Shot> {
    let out = Command::new("/usr/sbin/screencapture")
        .args(["-x", "-o", "-t", "jpg", "-l", &id.to_string()])
        .arg(path)
        .output()
        .context("screencapture did not start")?;
    if !out.status.success() || !path.is_file() {
        bail!(
            "screencapture took no picture (Screen Recording allowed for the agent in System Settings?): {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    let carried =
        crate::link::wire::MAX_SCREEN_DATA * crate::link::wire::MAX_SCREEN_PARTS as usize / 4 * 3;
    if std::fs::metadata(path)?.len() as usize > carried {
        let _ = Command::new("/usr/bin/sips")
            .args(["-Z", SMALLER, "-s", "formatOptions", "70"])
            .arg(path)
            .output();
    }
    let jpeg = std::fs::read(path)?;
    let (width, height) = jpeg_size(&jpeg).context("not a JPEG")?;
    Ok(Shot {
        width,
        height,
        window: "aoe",
        jpeg,
    })
}

/// The game's window: an ordinary window (layer 0) of an application whose
/// name is the game's.
fn find() -> Option<i64> {
    let windows = copy_window_info(
        kCGWindowListOptionOnScreenOnly | kCGWindowListExcludeDesktopElements,
        kCGNullWindowID,
    )?;
    for item in windows.iter() {
        // SAFETY: the list holds dictionaries, as CGWindowListCopyWindowInfo
        // documents; it keeps them alive while `windows` lives.
        let dict: CFDictionary<CFString, CFType> =
            unsafe { CFDictionary::wrap_under_get_rule(*item as CFDictionaryRef) };
        let owner = text(&dict, unsafe { kCGWindowOwnerName });
        let layer = number(&dict, unsafe { kCGWindowLayer });
        if layer == Some(0) && owner.is_some_and(|o| is_the_game(&o)) {
            if let Some(id) = number(&dict, unsafe { kCGWindowNumber }) {
                return Some(id);
            }
        }
    }
    None
}

fn is_the_game(owner: &str) -> bool {
    let o = owner.to_lowercase();
    o.contains("age of empires") || o.contains("aoe2")
}

fn value(dict: &CFDictionary<CFString, CFType>, key: CFStringRef) -> Option<CFType> {
    // SAFETY: `key` is one of CoreGraphics' own constant strings.
    let key = unsafe { CFString::wrap_under_get_rule(key) };
    dict.find(&key).map(|v| v.clone())
}

fn text(dict: &CFDictionary<CFString, CFType>, key: CFStringRef) -> Option<String> {
    value(dict, key)?
        .downcast::<CFString>()
        .map(|s| s.to_string())
}

fn number(dict: &CFDictionary<CFString, CFType>, key: CFStringRef) -> Option<i64> {
    value(dict, key)?.downcast::<CFNumber>()?.to_i64()
}
