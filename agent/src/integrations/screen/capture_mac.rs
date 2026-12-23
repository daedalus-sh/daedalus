//! One picture of an integration's window on macOS, as a JPEG.
//!
//! The window is found by the name of the application that owns it (which
//! needs no permission; a window's title would), and the picture is taken by
//! `screencapture -l <window>`, the system's own tool: that window alone,
//! without its shadow, whatever is in front of it.
//!
//! Taking it needs the Screen Recording permission (System Settings ›
//! Privacy & Security › Screen & System Audio Recording), and a child tool
//! never makes macOS ask for it: the app must. So the first time the game's
//! window is found and the app has no grant, it asks
//! (CGRequestScreenCaptureAccess), once in its life: macOS shows its prompt
//! and puts Daedalus Agent in that list, switched off. Until it is switched
//! on, the tool fails and the taker logs why, once. macOS applies a new
//! grant when the app starts again ("Quit & Reopen"; launchd restarts it).
//!
//! The game owns a dozen windows, most of them strips 30 points high; the
//! picture is of the largest.
//!
//! A Retina window can come out past what a picture's parts carry; `sips`
//! then makes it smaller in place.

use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{bail, Context, Result};
use core_foundation::base::{CFType, TCFType};
use core_foundation::dictionary::{CFDictionary, CFDictionaryRef};
use core_foundation::number::CFNumber;
use core_foundation::string::{CFString, CFStringRef};
use core_graphics::access::ScreenCaptureAccess;
use core_graphics::window::{
    copy_window_info, kCGNullWindowID, kCGWindowBounds, kCGWindowLayer,
    kCGWindowListExcludeDesktopElements, kCGWindowListOptionOnScreenOnly, kCGWindowNumber,
    kCGWindowOwnerName,
};

use super::{jpeg_size, Shot};

/// The longest side a picture is made to fit when it came out too large.
const SMALLER: &str = "2560";

/// A picture of the game's window; None while the game shows none.
pub fn game_window(wanted: &dyn Fn(&str) -> bool) -> Result<Option<Shot>> {
    let Some((id, window)) = find(wanted) else {
        return Ok(None);
    };
    ask_once();
    let path = std::env::temp_dir().join(format!("daedalus-screen-{}.jpg", std::process::id()));
    let shot = take(id, window, &path);
    let _ = std::fs::remove_file(&path);
    shot.map(Some)
}

fn take(id: i64, window: &'static str, path: &Path) -> Result<Shot> {
    let out = Command::new("/usr/sbin/screencapture")
        .args(["-x", "-o", "-t", "jpg", "-l", &id.to_string()])
        .arg(path)
        .output()
        .context("screencapture did not start")?;
    if !out.status.success() || !path.is_file() {
        let allowed = if ScreenCaptureAccess.preflight() {
            "Screen Recording is allowed"
        } else {
            "Screen Recording is not allowed for Daedalus Agent (System Settings › Privacy & Security › Screen & System Audio Recording)"
        };
        bail!(
            "screencapture took no picture; {allowed}: {}",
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
        window,
        jpeg,
    })
}

/// Asked already in this process (module doc).
static ASKED: AtomicBool = AtomicBool::new(false);

/// Without the grant, ask macOS for it, once in the app's life.
fn ask_once() {
    if ScreenCaptureAccess.preflight() || ASKED.swap(true, Ordering::Relaxed) {
        return;
    }
    tracing::info!("screen: asking macOS for the Screen Recording permission");
    ScreenCaptureAccess.request();
}

/// The game's window: the largest ordinary window (layer 0) on screen of an
/// application a wanted integration names, and whose it is.
fn find(wanted: &dyn Fn(&str) -> bool) -> Option<(i64, &'static str)> {
    let windows = copy_window_info(
        kCGWindowListOptionOnScreenOnly | kCGWindowListExcludeDesktopElements,
        kCGNullWindowID,
    )?;
    let mut best: Option<(f64, i64, &'static str)> = None;
    for item in windows.iter() {
        // SAFETY: the list holds dictionaries, as CGWindowListCopyWindowInfo
        // documents; it keeps them alive while `windows` lives.
        let dict: CFDictionary<CFString, CFType> =
            unsafe { CFDictionary::wrap_under_get_rule(*item as CFDictionaryRef) };
        let owner = text(&dict, unsafe { kCGWindowOwnerName });
        let layer = number(&dict, unsafe { kCGWindowLayer });
        if layer != Some(0) {
            continue;
        }
        let Some(whose) = owner.and_then(|o| whose(&o.to_lowercase(), wanted)) else {
            continue;
        };
        let Some(id) = number(&dict, unsafe { kCGWindowNumber }) else {
            continue;
        };
        let area = area(&dict).unwrap_or(0.0);
        if best.is_none_or(|(a, ..)| area > a) {
            best = Some((area, id, whose));
        }
    }
    best.map(|(_, id, whose)| (id, whose))
}

/// A window's width times height, from its bounds (a dictionary of X, Y,
/// Width and Height).
fn area(dict: &CFDictionary<CFString, CFType>) -> Option<f64> {
    let bounds = value(dict, unsafe { kCGWindowBounds })?.downcast::<CFDictionary>()?;
    // SAFETY: the bounds dictionary's keys are strings and its values numbers.
    let bounds: CFDictionary<CFString, CFType> =
        unsafe { CFDictionary::wrap_under_get_rule(bounds.as_concrete_TypeRef()) };
    let side = |k: &str| {
        bounds
            .find(CFString::new(k))
            .and_then(|v| v.downcast::<CFNumber>())
            .and_then(|n| n.to_f64())
    };
    Some(side("Width")? * side("Height")?)
}

/// The wanted integration whose window an application named `owner` (in lower
/// case) draws.
fn whose(owner: &str, wanted: &dyn Fn(&str) -> bool) -> Option<&'static str> {
    crate::integrations::ALL
        .iter()
        .filter(|i| wanted(i.id))
        .find(|i| i.reader.window.as_ref().is_some_and(|w| (w.owner)(owner)))
        .map(|i| i.id)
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
