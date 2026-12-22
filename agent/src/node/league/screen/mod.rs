//! Pictures of the League of Legends game window, every `EVERY` while a
//! game runs: a cheap stand-in for a stream, shown on Gaming › League.
//!
//! The same taker serves the integrations that name a window (`window` says
//! whose a picture is), and on macOS those alone (capture_mac.rs).
//!
//! **Who takes them.** The service runs in session 0 on Windows, which sees
//! no desktop, and as a daemon outside the user's session on macOS, so the
//! tray takes them (`run_taker`): it is the
//! process in the user's session. It finds the game's window by its title
//! (the game alone, never the client, whose social panel carries chat, and
//! never the desktop), skips it while minimised, and takes one frame of it
//! through Windows.Graphics.Capture (capture.rs) — the API OBS and Discord
//! use, which sees a DirectX window where BitBlt sees black. The picture
//! is a JPEG at the window's own size (an ultrawide stays ultrawide),
//! base64, cut into parts of at most `MAX_SCREEN_DATA` so each fits a line,
//! and posted to the service part by part (`screen.post`, ipc/local/).
//!
//! **What the service does with them** (`ScreenHub`): gathers one
//! picture's parts and keeps the newest whole one until the link takes it,
//! so a picture taken while the link is down is replaced by the next and
//! never queued. The link sends its parts together, as `screen` lines for
//! League and as the integration's messages for its own window; the
//! controller hands each on as `nodes.screen` and the app keeps only the
//! newest whole picture, in memory.

use std::sync::Mutex;

use crate::link::wire::ScreenPart;

#[cfg(windows)]
mod capture;
#[cfg(target_os = "macos")]
#[path = "capture_mac.rs"]
mod capture;

/// One picture of a game's window.
#[cfg(any(windows, target_os = "macos"))]
pub struct Shot {
    pub width: u32,
    pub height: u32,
    /// Whose window: "game" is League of Legends (the first, so the plain
    /// word), else an integration's id.
    pub window: &'static str,
    pub jpeg: Vec<u8>,
}

/// A JPEG's width and height, from its frame header.
#[cfg(any(test, target_os = "macos"))]
pub(crate) fn jpeg_size(jpeg: &[u8]) -> Option<(u32, u32)> {
    if jpeg.get(..2)? != [0xff, 0xd8] {
        return None;
    }
    let mut at = 2;
    loop {
        let marker = *jpeg.get(at + 1)?;
        if *jpeg.get(at)? != 0xff {
            return None;
        }
        let len = u16::from_be_bytes([*jpeg.get(at + 2)?, *jpeg.get(at + 3)?]) as usize;
        // A start of frame (any but the tables that share the range).
        if (0xc0..=0xcf).contains(&marker) && !matches!(marker, 0xc4 | 0xc8 | 0xcc) {
            let h = u16::from_be_bytes([*jpeg.get(at + 5)?, *jpeg.get(at + 6)?]);
            let w = u16::from_be_bytes([*jpeg.get(at + 7)?, *jpeg.get(at + 8)?]);
            return Some((u32::from(w), u32::from(h)));
        }
        at += 2 + len;
    }
}

/// How often a picture is taken while a game runs.
#[cfg(any(windows, target_os = "macos"))]
const EVERY: std::time::Duration = std::time::Duration::from_secs(5);

/// The service's half: one picture being gathered, the newest whole one.
#[derive(Default)]
pub struct ScreenHub {
    inner: Mutex<Inner>,
}

#[derive(Default)]
struct Inner {
    gathering: Vec<ScreenPart>,
    ready: Option<Vec<ScreenPart>>,
}

impl ScreenHub {
    /// One part, in order: the first part of a picture starts it again;
    /// the last makes it the one the link sends next.
    pub fn post(&self, part: ScreenPart) -> Result<(), String> {
        part.check()?;
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let same = g
            .gathering
            .first()
            .is_some_and(|p| p.id == part.id && p.parts == part.parts);
        if part.part == 0 || !same {
            g.gathering.clear();
        }
        if part.part as usize != g.gathering.len() {
            g.gathering.clear();
            return Err("a picture's parts come in order, from the first".into());
        }
        let whole = part.part + 1 == part.parts;
        g.gathering.push(part);
        if whole {
            g.ready = Some(std::mem::take(&mut g.gathering));
        }
        Ok(())
    }

    /// The newest whole picture, once.
    pub fn take(&self) -> Option<Vec<ScreenPart>> {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .ready
            .take()
    }
}

/// One picture as parts: `jpeg` base64 encoded, cut at `MAX_SCREEN_DATA`.
/// None when it would take more than `MAX_SCREEN_PARTS`.
pub fn parts_of(
    id: u64,
    at: &str,
    width: u32,
    height: u32,
    window: &str,
    jpeg: &[u8],
) -> Option<Vec<ScreenPart>> {
    use crate::link::wire::{MAX_SCREEN_DATA, MAX_SCREEN_PARTS};
    use base64::Engine as _;
    let b64 = base64::engine::general_purpose::STANDARD.encode(jpeg);
    // base64 is ASCII, so cutting at any byte keeps each part whole.
    let chunks: Vec<&str> = b64
        .as_bytes()
        .chunks(MAX_SCREEN_DATA)
        .map(|c| std::str::from_utf8(c).unwrap_or_default())
        .collect();
    let parts = u32::try_from(chunks.len()).ok()?;
    if parts == 0 || parts > MAX_SCREEN_PARTS {
        return None;
    }
    Some(
        chunks
            .into_iter()
            .enumerate()
            .map(|(i, data)| ScreenPart {
                id,
                part: i as u32,
                parts,
                at: at.to_string(),
                width,
                height,
                window: window.to_string(),
                data: data.to_string(),
            })
            .collect(),
    )
}

/// Whether the box wants pictures of `window` ("game", or an integration's
/// id) from this machine.
pub fn wanted(p: &crate::link::wire::Policy, window: &str) -> bool {
    match window {
        "game" => p.game_readers,
        id => p.integrations.iter().any(|w| w == id),
    }
}

/// This machine's policy as the service holds it. A service that does not
/// answer could take no picture either.
#[cfg(any(windows, target_os = "macos"))]
fn policy() -> Option<crate::link::wire::Policy> {
    crate::ipc::local::call::<serde_json::Value>(&crate::ipc::local::LocalRequest::Status)
        .ok()
        .and_then(|mut s| serde_json::from_value(s["policy"].take()).ok())
}

/// The tray's taker (module doc), for the life of the tray.
#[cfg(any(windows, target_os = "macos"))]
pub fn run_taker() {
    use crate::ipc::local::LocalRequest;
    let mut id: u64 = 0;
    let mut last_error: Option<String> = None;
    loop {
        std::thread::sleep(EVERY);
        // Only of a window whose reader the box wants here: no picture of
        // another is taken at all.
        let Some(policy) = policy() else {
            continue;
        };
        let shot = match capture::game_window(&|window| wanted(&policy, window)) {
            Ok(Some(shot)) => shot,
            Ok(None) => continue,
            Err(e) => {
                let e = format!("{e:#}");
                if last_error.as_deref() != Some(&e) {
                    tracing::warn!(error = %e, "screen: no picture");
                    last_error = Some(e);
                }
                continue;
            }
        };
        last_error = None;
        id += 1;
        let at = crate::time::now_rfc3339();
        let Some(parts) = parts_of(id, &at, shot.width, shot.height, shot.window, &shot.jpeg)
        else {
            tracing::warn!(
                bytes = shot.jpeg.len(),
                "league screen: a picture too large to send"
            );
            continue;
        };
        for part in parts {
            let req = LocalRequest::ScreenPost(Box::new(part));
            if let Err(e) = crate::ipc::local::call::<serde_json::Value>(&req) {
                tracing::debug!(error = ?e, "league screen: the service did not take a part");
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_goes_in_parts_and_comes_out_whole_once() {
        let jpeg = vec![7u8; 1_200_000];
        let parts = parts_of(1, "2026-12-08T04:00:00Z", 3440, 1440, "game", &jpeg).unwrap();
        assert_eq!(parts.len(), 3);
        let hub = ScreenHub::default();
        for p in parts.clone() {
            assert!(hub.take().is_none());
            hub.post(p).unwrap();
        }
        let got = hub.take().unwrap();
        assert_eq!(got, parts);
        assert!(hub.take().is_none());
    }

    #[test]
    fn parts_out_of_order_are_refused_and_a_new_picture_replaces_the_old() {
        let a = parts_of(1, "t", 10, 10, "game", &vec![1u8; 1_000_000]).unwrap();
        let b = parts_of(2, "t", 10, 10, "game", &[2u8; 10]).unwrap();
        let hub = ScreenHub::default();
        assert!(hub.post(a[1].clone()).is_err());
        hub.post(a[0].clone()).unwrap();
        hub.post(b[0].clone()).unwrap();
        assert_eq!(hub.take().unwrap(), b);
    }

    #[test]
    fn a_jpeg_says_its_size() {
        // SOI, an APP0 of 4 bytes, a baseline frame 1440 high and 3440 wide.
        let jpeg = [
            0xff, 0xd8, 0xff, 0xe0, 0, 4, 1, 2, 0xff, 0xc0, 0, 11, 8, 0x05, 0xa0, 0x0d, 0x70, 3,
        ];
        assert_eq!(jpeg_size(&jpeg), Some((3440, 1440)));
        assert_eq!(jpeg_size(&[0, 1, 2]), None);
        assert_eq!(jpeg_size(&jpeg[..10]), None);
    }

    #[test]
    fn a_picture_past_the_parts_is_not_sent() {
        let huge = vec![0u8; 8 * 700 * 1024];
        assert!(parts_of(1, "t", 10, 10, "game", &huge).is_none());
    }
}
