//! What the machines said last, in memory: each reader's description of
//! itself, and the newest games. Neither goes with the machine: a game heard
//! outlives the connection it came on, with the lobby and status as the bus
//! carried them (core/aoe/ingest.ts `clients` and `games`).
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

/// ingest.ts `IN_MEMORY`.
pub(super) const MAX_GAMES: usize = 4;

/// A game a machine sent a frame of: when, and its lobby and status, once a
/// `game` or `status` frame came. Its operations are in the tables.
#[derive(Clone, Debug)]
pub(super) struct Heard {
    pub(super) key: String,
    /// The machine whose `game` frame this is, once one came.
    pub(super) node: Option<String>,
    pub(super) at: Instant,
    pub(super) lobby: Option<String>,
    pub(super) status: Option<String>,
}

#[derive(Default)]
struct Memory {
    /// By machine: when, as the frame wrote it, and the body.
    clients: HashMap<String, (String, String)>,
    /// The newest last.
    games: Vec<Heard>,
}

fn memory() -> MutexGuard<'static, Memory> {
    static MEMORY: LazyLock<Mutex<Memory>> = LazyLock::new(Mutex::default);
    MEMORY.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(super) fn clients() -> HashMap<String, (String, String)> {
    memory().clients.clone()
}
pub(super) fn games() -> HashMap<String, Heard> {
    let m = memory();
    m.games.iter().map(|h| (h.key.clone(), h.clone())).collect()
}
pub(super) fn forget() {
    *memory() = Memory::default();
}

/// One frame of machine `id`.
pub(super) fn take(id: &str, f: &Value, now: Instant) {
    let word = |k: &str| f.get(k).and_then(Value::as_str).unwrap_or("");
    let (kind, key) = (word("kind"), word("key"));
    // A body that is not an object is no body.
    let body = f
        .get("body")
        .filter(|b| b.is_object() || b.is_array())
        .map(Value::to_string);
    let mut m = memory();
    if kind == "client" {
        let said = (word("at").to_owned(), body.unwrap_or_else(|| "null".into()));
        m.clients.insert(id.to_owned(), said);
        return;
    }
    let Some(body) = body.filter(|_| !key.is_empty()) else {
        return;
    };
    let mut h = match m.games.iter().position(|h| h.key == key) {
        Some(i) => m.games.remove(i),
        None => Heard {
            key: key.to_owned(),
            node: None,
            at: now,
            lobby: None,
            status: None,
        },
    };
    h.at = now;
    match kind {
        "game" => {
            h.lobby = Some(body);
            h.node = Some(id.to_owned());
        }
        "status" => h.status = Some(body),
        _ => {}
    }
    m.games.push(h);
    if m.games.len() > MAX_GAMES {
        m.games.remove(0);
    }
}
