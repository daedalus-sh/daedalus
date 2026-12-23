//! What the machines said last, in memory: the newest frame of each key, and
//! each machine's game as `tracks.rs` follows it. Neither goes with the
//! machine; what is not here a read finds in `league_latest`.
use super::tracks::{self, Change, Track};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};

/// The keys one machine pushes: the client, the phases' bodies, the live
/// game and the match history's records, which come and go. The oldest
/// heard goes first.
pub(super) const MAX_KEYS: usize = 256;

/// What the client says of itself once its machine is no longer read.
pub(super) const CLOSED: &str = r#"{"running":false,"phase":null,"errors":{},"dropped":0}"#;

/// One key's newest frame, its body as it came.
#[derive(Clone, Debug)]
pub(super) struct Latest {
    pub(super) kind: String,
    pub(super) key: String,
    pub(super) seq: f64,
    pub(super) at: String,
    pub(super) body: String,
}

#[derive(Default)]
struct Memory {
    /// By machine, in arrival order of each key's last frame.
    latest: HashMap<String, Vec<Latest>>,
    tracks: HashMap<String, Track>,
}

fn memory() -> MutexGuard<'static, Memory> {
    static MEMORY: LazyLock<Mutex<Memory>> = LazyLock::new(Mutex::default);
    MEMORY.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(super) fn latest() -> HashMap<String, Vec<Latest>> {
    memory().latest.clone()
}
/// What was logged of a machine's current game, oldest first.
pub(super) fn changes(id: &str) -> Vec<Change> {
    memory().tracks.get(id).map_or(vec![], Track::log)
}
pub(super) fn forget() {
    *memory() = Memory::default();
}

/// One frame of machine `id`, or null: it is no longer read.
pub(super) fn take(id: &str, f: &Value) {
    let mut m = memory();
    if f.is_null() {
        for l in m.latest.get_mut(id).into_iter().flatten() {
            l.at = now();
            l.body = gone(&l.kind).to_owned();
        }
        return;
    }
    let text = |k: &str| f.get(k).and_then(Value::as_str).map(str::to_owned);
    let (Some(kind), Some(key), Some(at), Some(seq)) = (
        text("kind"),
        text("key"),
        text("at"),
        f.get("seq").and_then(Value::as_f64),
    ) else {
        return;
    };
    let body = f.get("body").map_or("null".into(), Value::to_string);
    if kind == "live" {
        tracks::observe(&mut m.tracks, id, &body);
    }
    let keys = m.latest.entry(id.to_owned()).or_default();
    keys.retain(|l| !(l.kind == kind && l.key == key));
    keys.push(Latest {
        kind,
        key,
        seq,
        at,
        body,
    });
    if keys.len() > MAX_KEYS {
        keys.remove(0);
    }
}

/// A frame's clock, as its reader writes it.
pub(super) fn now() -> String {
    crate::time::now_rfc3339()
}

/// The body of a key of `kind` whose machine is no longer read.
pub(super) fn gone(kind: &str) -> &'static str {
    match kind {
        "client" => CLOSED,
        _ => "null",
    }
}
