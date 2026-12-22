//! The link's traffic, counted by kind, for the machine's own window
//! (the app's This computer page): what this agent sent to the box and what came back,
//! each line counted once as it passed (link/tls.rs `Meter`).
//!
//! A line's kind is the first name in it: an event's `e`, a request's `m`;
//! a reply carries neither and is a `reply`. The counts run from the
//! service's start, across connections; the window turns two reads into a
//! rate.
//!
//! It also keeps the last ten minutes in five-second buckets (`history`),
//! so the window draws the whole picture the moment it opens, and draws
//! traffic that comes in bursts (a telemetry sample, a picture) as the rate
//! it is rather than as one spike a second.

use std::collections::{BTreeMap, VecDeque};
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

/// Bytes that passed in one bucket of `BUCKET_SECS`, from `start` (unix
/// seconds).
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Bucket {
    pub start: u64,
    pub sent: u64,
    pub received: u64,
    /// Of `sent`, what the games and integrations sent.
    pub games: u64,
}

/// The length of a bucket, and how many are kept: ten minutes.
pub const BUCKET_SECS: u64 = 5;
const BUCKETS: usize = 120;

/// The kinds League and the integrations send (node/league, integrations/).
const GAME_KINDS: [&str; 3] = ["league", "integration", "screen"];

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
    /// The last ten minutes, oldest first, every bucket up to now present
    /// (a quiet one is zero). The last is still filling.
    pub history: Vec<Bucket>,
    pub bucket_secs: u64,
}

#[derive(Default)]
struct Book {
    sent: Count,
    received: Count,
    kinds: BTreeMap<(&'static str, String), Count>,
    history: VecDeque<Bucket>,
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
        self.count_at(dir, line, unix_now());
    }

    fn count_at(&self, dir: &'static str, line: &[u8], now: u64) {
        let at = now_rfc3339();
        let kind = kind_of(line);
        let mut b = self.book.lock_ok();
        let n = line.len() as u64 + 1;
        let bucket = bucket_at(&mut b.history, now);
        if dir == "out" {
            bucket.sent += n;
            if GAME_KINDS.contains(&kind.as_str()) {
                bucket.games += n;
            }
        } else {
            bucket.received += n;
        }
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
        self.view_at(unix_now())
    }

    fn view_at(&self, now: u64) -> TrafficView {
        let mut b = self.book.lock_ok();
        bucket_at(&mut b.history, now);
        let history = b.history.iter().cloned().collect();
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
            history,
            bucket_secs: BUCKET_SECS,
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

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// The bucket `now` falls in, made with every quiet one before it since the
/// last; at most `BUCKETS` kept. After a long quiet, the whole ten minutes
/// again, quiet. A clock set back starts the history again.
fn bucket_at(h: &mut VecDeque<Bucket>, now: u64) -> &mut Bucket {
    let start = now - now % BUCKET_SECS;
    if h.back().is_some_and(|b| b.start > start) {
        h.clear();
    }
    let mut next = h.back().map_or(start, |b| b.start + BUCKET_SECS);
    if start.saturating_sub(next) > BUCKET_SECS * BUCKETS as u64 {
        h.clear();
        // Ten quiet minutes and more: the window still covers ten.
        next = start.saturating_sub(BUCKET_SECS * (BUCKETS as u64 - 1));
    }
    while next <= start {
        h.push_back(Bucket {
            start: next,
            ..Bucket::default()
        });
        next += BUCKET_SECS;
    }
    while h.len() > BUCKETS {
        h.pop_front();
    }
    h.back_mut().expect("a bucket was just made")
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

    #[test]
    fn the_history_buckets_by_five_seconds_fills_quiet_ones_and_keeps_ten_minutes() {
        let t = TrafficHub::default();
        t.count_at("out", br#"{"e":"league","p":{}}"#, 1_000);
        t.count_at("out", br#"{"e":"hb"}"#, 1_004);
        t.count_at("in", br#"{"e":"policy"}"#, 1_012);
        let v = t.view_at(1_021);
        let starts: Vec<u64> = v.history.iter().map(|b| b.start).collect();
        assert_eq!(starts, [1_000, 1_005, 1_010, 1_015, 1_020]);
        assert_eq!(v.history[0].sent, 22 + 11);
        assert_eq!(v.history[0].games, 22);
        assert_eq!(v.history[2].received, 15);
        assert_eq!(
            v.history[1],
            Bucket {
                start: 1_005,
                ..Bucket::default()
            }
        );
        let v = t.view_at(1_000 + 20 * 60);
        assert_eq!(v.history.len(), 120);
        assert!(v.history.iter().all(|b| b.sent == 0 && b.received == 0));
        assert_eq!(v.history.last().map(|b| b.start), Some(2_200));
    }
}
