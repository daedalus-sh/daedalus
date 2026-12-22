//! The log's last lines, kept in memory as well as written: what the
//! machine's own window shows live (the app's This computer page). The service hands its
//! lines over the local socket (`dashboard`), the menu bar app reads its own
//! here. The same lines the file gets, at the level config.toml sets.

use std::collections::VecDeque;
use std::fmt::Write as _;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use serde::{Deserialize, Serialize};
use tracing::field::{Field, Visit};
use tracing::{Event, Subscriber};
use tracing_subscriber::layer::{Context, Layer};

use crate::util::LockExt;

/// Lines kept.
pub const KEPT: usize = 500;
/// The longest line kept, in bytes; the rest is cut.
const MAX_TEXT: usize = 600;

/// One line of the log.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogLine {
    /// Counts up from 1 in this process; ask for the lines after one.
    pub seq: u64,
    pub at: String,
    /// `error`, `warn`, `info`, `debug` or `trace`.
    pub level: String,
    pub text: String,
}

#[derive(Default)]
struct Ring {
    lines: Mutex<VecDeque<LogLine>>,
    seq: AtomicU64,
}

static RING: OnceLock<Ring> = OnceLock::new();

fn ring() -> &'static Ring {
    RING.get_or_init(Ring::default)
}

/// The lines after `seq`, oldest first, at most `max` (the newest of them).
pub fn after(seq: u64, max: usize) -> Vec<LogLine> {
    let lines = ring().lines.lock_ok();
    let newer: Vec<&LogLine> = lines.iter().filter(|l| l.seq > seq).collect();
    let skip = newer.len().saturating_sub(max);
    newer.into_iter().skip(skip).cloned().collect()
}

fn keep(level: &str, text: String) {
    let r = ring();
    let seq = r.seq.fetch_add(1, Ordering::Relaxed) + 1;
    let mut lines = r.lines.lock_ok();
    if lines.len() >= KEPT {
        lines.pop_front();
    }
    lines.push_back(LogLine {
        seq,
        at: crate::core::state::now_rfc3339(),
        level: level.to_string(),
        text,
    });
}

/// The layer that keeps them; added beside the file's (logging.rs).
pub struct RingLayer;

impl<S: Subscriber> Layer<S> for RingLayer {
    fn on_event(&self, event: &Event<'_>, _: Context<'_, S>) {
        let mut v = Text::default();
        event.record(&mut v);
        let mut text = v.message;
        if !v.fields.is_empty() {
            if !text.is_empty() {
                text.push(' ');
            }
            text.push_str(v.fields.trim_start());
        }
        if text.len() > MAX_TEXT {
            let mut end = MAX_TEXT;
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            text.truncate(end);
            text.push('…');
        }
        keep(
            &event.metadata().level().as_str().to_ascii_lowercase(),
            text,
        );
    }
}

#[derive(Default)]
struct Text {
    message: String,
    fields: String,
}

impl Visit for Text {
    fn record_str(&mut self, field: &Field, value: &str) {
        if field.name() == "message" {
            self.message = value.to_string();
        } else {
            let _ = write!(self.fields, " {}={}", field.name(), value);
        }
    }

    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" {
            self.message = format!("{value:?}");
        } else {
            let _ = write!(self.fields, " {}={value:?}", field.name());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracing_subscriber::layer::SubscriberExt;

    #[test]
    fn an_event_is_kept_with_its_fields_and_read_after_a_seq() {
        let sub = tracing_subscriber::registry().with(RingLayer);
        let before = ring().seq.load(Ordering::Relaxed);
        tracing::subscriber::with_default(sub, || {
            tracing::info!(port = 7, name = "x", "the client is running");
            tracing::warn!("second");
        });
        let got = after(before, 10);
        let ours: Vec<&LogLine> = got
            .iter()
            .filter(|l| l.text.contains("the client is running") || l.text == "second")
            .collect();
        assert_eq!(ours.len(), 2);
        assert_eq!(ours[0].text, "the client is running port=7 name=x");
        assert_eq!(ours[0].level, "info");
        assert_eq!(ours[1].level, "warn");
        assert!(after(ours[1].seq, 10).iter().all(|l| l.seq > ours[1].seq));
    }
}
