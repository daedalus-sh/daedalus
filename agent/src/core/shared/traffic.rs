//! The link's traffic, counted by kind, for the machine's own window
//! (tray/window/): what this agent sent to the box and what came back,
//! each line counted once as it passed (link/tls.rs `Meter`).
//!
//! A line's kind is the first name in it: an event's `e`, a request's `m`;
//! a reply carries neither and is a `reply`. The counts run from the
//! service's start, across connections; the window turns two reads into a
//! rate.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use serde::Serialize;

use crate::core::state::now_rfc3339;
use crate::util::LockExt;

/// Lines and bytes, and when the last one passed.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Count {
    pub lines: u64,
    pub bytes: u64,
    pub last_at: Option<String>,
}

impl Count {
    fn add(&mut self, bytes: usize, at: &str) {
        self.lines += 1;
        // The newline went too.
        self.bytes += bytes as u64 + 1;
        self.last_at = Some(at.to_string());
    }
}

/// One kind of line, one way.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct KindCount {
    pub kind: String,
    /// `out` (to the box) or `in`.
    pub dir: &'static str,
    #[serde(flatten)]
    pub count: Count,
}

/// The traffic as the window reads it.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct TrafficView {
    pub sent: Count,
    pub received: Count,
    /// Connections opened since the service started.
    pub connections: u64,
    /// Every kind seen, most bytes first.
    pub kinds: Vec<KindCount>,
}

#[derive(Default)]
struct Book {
    sent: Count,
    received: Count,
    kinds: BTreeMap<(&'static str, String), Count>,
}

/// The counts (module doc).
#[derive(Default)]
pub struct TrafficHub {
    book: Mutex<Book>,
    connections: AtomicU64,
}

/// Most kinds kept: a peer that invents names cannot grow the book.
const MAX_KINDS: usize = 64;

impl TrafficHub {
    /// A connection opened.
    pub fn connected(&self) {
        self.connections.fetch_add(1, Ordering::Relaxed);
    }

    fn count(&self, dir: &'static str, line: &[u8]) {
        let at = now_rfc3339();
        let kind = kind_of(line);
        let mut b = self.book.lock_ok();
        if dir == "out" {
            b.sent.add(line.len(), &at);
        } else {
            b.received.add(line.len(), &at);
        }
        let key = (dir, kind);
        if b.kinds.contains_key(&key) || b.kinds.len() < MAX_KINDS {
            b.kinds.entry(key).or_default().add(line.len(), &at);
        }
    }

    pub fn view(&self) -> TrafficView {
        let b = self.book.lock_ok();
        let mut kinds: Vec<KindCount> = b
            .kinds
            .iter()
            .map(|((dir, kind), count)| KindCount {
                kind: kind.clone(),
                dir,
                count: count.clone(),
            })
            .collect();
        kinds.sort_by_key(|k| std::cmp::Reverse(k.count.bytes));
        TrafficView {
            sent: b.sent.clone(),
            received: b.received.clone(),
            connections: self.connections.load(Ordering::Relaxed),
            kinds,
        }
    }
}

impl crate::link::tls::Meter for TrafficHub {
    fn sent(&self, line: &[u8]) {
        self.count("out", line);
    }
    fn received(&self, line: &[u8]) {
        self.count("in", line);
    }
}

/// The first `"e":"…"` or `"m":"…"` near the start of a line, else `reply`.
fn kind_of(line: &[u8]) -> String {
    let head = &line[..line.len().min(64)];
    for key in [&b"\"e\":\""[..], &b"\"m\":\""[..]] {
        if let Some(at) = head.windows(key.len()).position(|w| w == key) {
            let rest = &head[at + key.len()..];
            if let Some(end) = rest.iter().position(|&c| c == b'"') {
                let name = &rest[..end];
                if !name.is_empty()
                    && name.len() <= 32
                    && name
                        .iter()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'.' | b'-'))
                {
                    return String::from_utf8_lossy(name).into_owned();
                }
            }
            return "other".into();
        }
    }
    "reply".into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::link::tls::Meter;

    #[test]
    fn a_line_is_counted_under_its_first_name() {
        assert_eq!(kind_of(br#"{"e":"telemetry","p":{}}"#), "telemetry");
        assert_eq!(
            kind_of(br#"{"id":4,"m":"policy_request","p":{}}"#),
            "policy_request"
        );
        assert_eq!(kind_of(br#"{"id":4,"ok":null}"#), "reply");
        assert_eq!(kind_of(br#"{"e":"a b","p":{}}"#), "other");
    }

    #[test]
    fn the_view_adds_each_line_with_its_newline_and_sorts_by_bytes() {
        let t = TrafficHub::default();
        t.connected();
        t.sent(br#"{"e":"hb"}"#);
        t.sent(br#"{"e":"telemetry","p":{"long":"enough"}}"#);
        t.received(br#"{"e":"policy","p":{}}"#);
        let v = t.view();
        assert_eq!(v.connections, 1);
        assert_eq!(v.sent.lines, 2);
        assert_eq!(v.sent.bytes, 11 + 40);
        assert_eq!(v.received.lines, 1);
        assert_eq!(v.kinds[0].kind, "telemetry");
        assert_eq!(v.kinds[0].dir, "out");
        assert!(v.kinds.iter().any(|k| k.kind == "policy" && k.dir == "in"));
    }
}
