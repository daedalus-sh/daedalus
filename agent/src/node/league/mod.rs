//! League of Legends, read on the machine and pushed to the box: everything
//! the client and the game will say on loopback, as `league` frames
//! (link/wire.rs `LeagueFrame`). The box keeps and shows it (the app's
//! Gaming › League); this end only reads, compares and queues.
//!
//! **Two sources, both on 127.0.0.1 and nowhere else.**
//! - The client's own API, the LCU: its port and password are in the
//!   `lockfile` the client writes into its install directory while it runs
//!   (source.rs finds the directory). Basic auth as `riot`. Read by path,
//!   on the schedule below; the password never leaves this module.
//! - The game's Live Client Data API on port 2999, which exists only while a
//!   game runs: `/liveclientdata/allgamedata`, every endpoint of it in one
//!   answer (the active player's stats, abilities and runes; all ten players'
//!   items, scores, spells and runes; every event; the clock).
//!
//! **Read only.** Every request is a GET of a path in the tables below; the
//! client is never written to, nothing is automated, chat is not read.
//!
//! **When.** One tick a second. The client's phase
//! (`/lol-gameflow/v1/gameflow-phase`) is read every tick and chooses what
//! else is: champion select's session every tick while in it, the game every
//! tick while one runs, the end-of-game block every two seconds after one,
//! the `BASE` set every five seconds, the `SLOW` set every minute, match
//! history every five minutes and once a game has ended, with the full
//! record and timeline of each game it lists that was not read yet. With no
//! client, a look for one every five seconds.
//!
//! **What is pushed.** A frame when its body changed since the last push of
//! that key, and every key again every `RESEND` (or at once when the link
//! reconnects: `LeagueHub::request_resync`), so the box can rebuild the
//! whole picture from any point. A key that stops answering (404, the
//! client gone) is pushed once as null. A body past `MAX_BODY` is pushed as
//! `{"too_large": <bytes>}` rather than not at all. The frames wait in a
//! bounded queue the link drains (`MAX_QUEUE`; the oldest go first when it
//! is full, counted in the client frame).

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::core::shared::Shared;
use crate::link::wire::{self, name, LeagueFrame, LeagueKind};
use crate::util::Shutdown;

pub mod screen;
mod source;

/// One tick.
const TICK: Duration = Duration::from_secs(1);
/// How often to look for a client while there is none.
const LOOK_EVERY: Duration = Duration::from_secs(5);
const BASE_EVERY: Duration = Duration::from_secs(5);
const SLOW_EVERY: Duration = Duration::from_secs(60);
const EOG_EVERY: Duration = Duration::from_secs(2);
const HISTORY_EVERY: Duration = Duration::from_secs(5 * 60);
/// Every key is pushed again this often, changed or not.
const RESEND: Duration = Duration::from_secs(5 * 60);
/// The largest body pushed as itself: well inside a link line.
pub const MAX_BODY: usize = 900 * 1024;
/// Frames waiting for the link.
const MAX_QUEUE: usize = 512;
/// Frames the link sends per pass of its loop.
pub const DRAIN: usize = 64;
/// Game records and timelines read per pass of the history.
const DETAIL_PER_PASS: usize = 4;

/// Read whatever the phase: who, where, the lobby and the queue.
const BASE: &[&str] = &[
    "/lol-gameflow/v1/session",
    "/lol-gameflow/v1/availability",
    "/lol-lobby/v2/lobby",
    "/lol-lobby/v2/lobby/members",
    "/lol-matchmaking/v1/search",
    "/lol-matchmaking/v1/ready-check",
    "/lol-summoner/v1/current-summoner",
    "/lol-ranked/v1/current-ranked-stats",
    "/lol-chat/v1/me",
    "/lol-pre-end-of-game/v1/currentSequenceEvent",
];

/// Read every minute: the account's slower facts and the client's settings.
const SLOW: &[&str] = &[
    "/riotclient/region-locale",
    "/system/v1/builds",
    "/lol-summoner/v1/current-summoner/summoner-profile",
    "/lol-ranked/v1/current-lp-change-notification",
    "/lol-champion-mastery/v1/local-player/champion-mastery",
    "/lol-champion-mastery/v1/local-player/champion-mastery-score",
    "/lol-challenges/v1/summary-player-data/local-player",
    "/lol-honor-v2/v1/profile",
    "/lol-perks/v1/pages",
    "/lol-perks/v1/currentpage",
    "/lol-champions/v1/owned-champions-minimal",
    "/lol-game-settings/v1/game-settings",
    "/lol-game-settings/v1/input-settings",
];

/// Read every tick in champion select.
const CHAMP_SELECT: &[&str] = &[
    "/lol-champ-select/v1/session",
    "/lol-champ-select/v1/current-champion",
];

/// Read every five seconds in champion select.
const CHAMP_SELECT_SLOW: &[&str] = &[
    "/lol-champ-select/v1/pickable-champion-ids",
    "/lol-champ-select/v1/bannable-champion-ids",
    "/lol-champ-select/v1/pickable-skin-ids",
    "/lol-champ-select/v1/all-grid-champions",
];

/// Read every two seconds once a game has ended.
const END_OF_GAME: &[&str] = &[
    "/lol-end-of-game/v1/eog-stats-block",
    "/lol-end-of-game/v1/champion-mastery-updates",
    "/lol-end-of-game/v1/reported-players",
    "/lol-honor-v2/v1/ballot",
    "/lol-honor-v2/v1/recognition",
];

/// The game itself, every tick while one runs.
const LIVE: &[&str] = &["/liveclientdata/allgamedata"];

/// The match history list; each game it names is read once more in full.
const HISTORY: &str =
    "/lol-match-history/v1/products/lol/current-summoner/matches?begIndex=0&endIndex=19";

/// The phases in which a game is running.
fn in_game(phase: &str) -> bool {
    matches!(phase, "GameStart" | "InProgress" | "Reconnect")
}

fn after_game(phase: &str) -> bool {
    matches!(phase, "WaitingForStats" | "PreEndOfGame" | "EndOfGame")
}

/// The frames waiting for the link, shared between this reader and the link
/// (node/link.rs drains it).
#[derive(Default)]
pub struct LeagueHub {
    /// What the reader looks at now (playing.rs).
    pub playing: crate::node::playing::PlayingCell,
    queue: Mutex<VecDeque<String>>,
    dropped: AtomicU64,
    resync: AtomicBool,
}

impl LeagueHub {
    fn push(&self, line: String) {
        let mut q = self.queue.lock().unwrap_or_else(|e| e.into_inner());
        if q.len() >= MAX_QUEUE {
            q.pop_front();
            self.dropped.fetch_add(1, Ordering::Relaxed);
        }
        q.push_back(line);
    }

    /// Up to `n` frames for the link, oldest first.
    pub fn drain(&self, n: usize) -> Vec<String> {
        let mut q = self.queue.lock().unwrap_or_else(|e| e.into_inner());
        let n = n.min(q.len());
        q.drain(..n).collect()
    }

    /// Frames that waited while the link was down describe a past the box can
    /// do without; what it needs is the present, all of it.
    pub fn request_resync(&self) {
        self.queue.lock().unwrap_or_else(|e| e.into_inner()).clear();
        self.resync.store(true, Ordering::Relaxed);
    }

    fn take_resync(&self) -> bool {
        self.resync.swap(false, Ordering::Relaxed)
    }

    fn dropped(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }
}

/// What was pushed last of one key.
struct Sent {
    digest: u64,
    at: Instant,
}

/// The reader's memory between ticks.
struct Reader {
    seq: u64,
    sent: HashMap<(LeagueKind, String), Sent>,
    due: HashMap<&'static str, Instant>,
    phase: Option<String>,
    /// Games whose record and timeline were read.
    detailed: HashSet<u64>,
    /// Read the history at the next chance (a game just ended).
    history_now: bool,
    errors: HashMap<String, String>,
}

fn digest(v: &Value) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    v.to_string().hash(&mut h);
    h.finish()
}

impl Reader {
    fn new() -> Self {
        Self {
            seq: 0,
            sent: HashMap::new(),
            due: HashMap::new(),
            phase: None,
            detailed: HashSet::new(),
            history_now: true,
            errors: HashMap::new(),
        }
    }

    /// Whether the clock named `what` has run `every` since it last fired;
    /// fires it when so.
    fn due(&mut self, what: &'static str, every: Duration) -> bool {
        let now = Instant::now();
        match self.due.get(what) {
            Some(at) if now.duration_since(*at) < every => false,
            _ => {
                self.due.insert(what, now);
                true
            }
        }
    }

    /// Queue `body` under `kind`/`key` if it moved or is due again.
    fn offer(&mut self, hub: &LeagueHub, kind: LeagueKind, key: &str, body: Value, force: bool) {
        let body = bounded(body);
        let d = digest(&body);
        let slot = (kind, key.to_string());
        let moved = self
            .sent
            .get(&slot)
            .is_none_or(|s| s.digest != d || s.at.elapsed() >= RESEND);
        if !moved && !force {
            return;
        }
        self.seq += 1;
        let frame = LeagueFrame {
            seq: self.seq,
            at: crate::time::now_rfc3339(),
            kind,
            key: key.to_string(),
            body,
        };
        hub.push(wire::event(name::LEAGUE, &frame));
        self.sent.insert(
            slot,
            Sent {
                digest: d,
                at: Instant::now(),
            },
        );
    }

    /// Every key pushed so far, pushed again as null: the source is gone.
    fn all_gone(&mut self, hub: &LeagueHub, kinds: &[LeagueKind]) {
        let keys: Vec<(LeagueKind, String)> = self
            .sent
            .keys()
            .filter(|(k, _)| kinds.contains(k))
            .cloned()
            .collect();
        for (kind, key) in keys {
            self.offer(hub, kind, &key, Value::Null, false);
        }
    }

    fn read_lcu(&mut self, hub: &LeagueHub, lcu: &source::Lcu, path: &str, force: bool) {
        match lcu.get(path) {
            Ok(body) => {
                self.errors.remove(path);
                self.offer(hub, LeagueKind::Lcu, path, body, force);
            }
            Err(source::Miss::Absent) => {
                self.errors.remove(path);
                self.offer(hub, LeagueKind::Lcu, path, Value::Null, force);
            }
            Err(source::Miss::Failed(e)) => {
                self.errors.insert(path.to_string(), e);
            }
        }
    }

    fn read_set(&mut self, hub: &LeagueHub, lcu: &source::Lcu, set: &[&str], force: bool) {
        for p in set {
            self.read_lcu(hub, lcu, p, force);
        }
    }

    /// The match history, and the full record and timeline of the games in
    /// it not read yet (a few per pass).
    fn read_history(&mut self, hub: &LeagueHub, lcu: &source::Lcu, force: bool) {
        let list = match lcu.get(HISTORY) {
            Ok(v) => v,
            Err(source::Miss::Absent) => return,
            Err(source::Miss::Failed(e)) => {
                self.errors.insert(HISTORY.to_string(), e);
                return;
            }
        };
        self.errors.remove(HISTORY);
        let ids: Vec<u64> = list
            .pointer("/games/games")
            .and_then(Value::as_array)
            .map(|games| {
                games
                    .iter()
                    .filter_map(|g| g.get("gameId").and_then(Value::as_u64))
                    .collect()
            })
            .unwrap_or_default();
        self.offer(hub, LeagueKind::Lcu, HISTORY, list, force);
        let mut read = 0;
        for id in ids {
            if read >= DETAIL_PER_PASS {
                // The rest at the next pass, soon.
                self.due.remove("history");
                break;
            }
            if self.detailed.contains(&id) {
                continue;
            }
            for path in [
                format!("/lol-match-history/v1/games/{id}"),
                format!("/lol-match-history/v1/game-timelines/{id}"),
            ] {
                self.read_lcu(hub, lcu, &path, false);
            }
            self.detailed.insert(id);
            read += 1;
        }
    }

    /// One tick with a client: its phase, then what the phase calls for.
    fn tick(&mut self, hub: &LeagueHub, lcu: &source::Lcu, live: &source::Live, resync: bool) {
        let phase = match lcu.get("/lol-gameflow/v1/gameflow-phase") {
            Ok(Value::String(p)) => p,
            Ok(_) => "None".to_string(),
            Err(e) => {
                let why = match e {
                    source::Miss::Absent => "the client has no gameflow".to_string(),
                    source::Miss::Failed(e) => e,
                };
                self.errors.insert("phase".into(), why);
                return;
            }
        };
        self.errors.remove("phase");
        let moved = self.phase.as_deref() != Some(phase.as_str());
        if moved {
            if self.phase.as_deref().is_some_and(after_game) && !after_game(&phase) {
                self.history_now = true;
            }
            if self.phase.as_deref().is_some_and(in_game) && !in_game(&phase) {
                // The game is over: whatever it said last stands, then null.
                self.all_gone(hub, &[LeagueKind::Live]);
            }
            self.phase = Some(phase.clone());
        }

        if moved || resync || self.due("base", BASE_EVERY) {
            self.read_set(hub, lcu, BASE, resync);
        }
        if resync || self.due("slow", SLOW_EVERY) {
            self.read_set(hub, lcu, SLOW, resync);
        }
        if phase == "ChampSelect" {
            self.read_set(hub, lcu, CHAMP_SELECT, resync);
            if moved || resync || self.due("champ-select-slow", BASE_EVERY) {
                self.read_set(hub, lcu, CHAMP_SELECT_SLOW, resync);
            }
        }
        if in_game(&phase) {
            self.read_live(hub, live, resync);
        }
        if after_game(&phase) && (moved || resync || self.due("eog", EOG_EVERY)) {
            self.read_set(hub, lcu, END_OF_GAME, resync);
        }
        if !in_game(&phase) && (self.history_now || resync || self.due("history", HISTORY_EVERY)) {
            self.history_now = false;
            self.read_history(hub, lcu, resync);
        }
    }

    fn read_live(&mut self, hub: &LeagueHub, live: &source::Live, resync: bool) {
        for path in LIVE {
            match live.get(path) {
                Ok(body) => {
                    self.errors.remove(*path);
                    self.offer(hub, LeagueKind::Live, path, body, resync);
                }
                // Loading, or a spectated game's missing player: not yet.
                Err(source::Miss::Absent) => {}
                Err(source::Miss::Failed(e)) => {
                    self.errors.insert(path.to_string(), e);
                }
            }
        }
    }

    /// The client frame: whether it runs, its phase, and how it was reached.
    fn client(&mut self, hub: &LeagueHub, found: Option<&source::Found>, resync: bool) {
        let mut errors: Vec<(&String, &String)> = self.errors.iter().collect();
        errors.sort();
        let errors: serde_json::Map<String, Value> = errors
            .into_iter()
            .take(32)
            .map(|(k, v)| (k.clone(), Value::String(v.clone())))
            .collect();
        let body = match found {
            Some(f) => json!({
                "running": true,
                "phase": self.phase,
                "pid": f.pid,
                "port": f.port,
                "install": f.install,
                "tls": f.tls_mode(),
                "errors": errors,
                "dropped": hub.dropped(),
            }),
            None => json!({
                "running": false,
                "phase": Value::Null,
                "errors": errors,
                "dropped": hub.dropped(),
            }),
        };
        self.offer(hub, LeagueKind::Client, "", body, resync);
    }
}

/// A body past `MAX_BODY`, replaced by its size.
fn bounded(body: Value) -> Value {
    let n = body.to_string().len();
    if n > MAX_BODY {
        json!({ "too_large": n })
    } else {
        body
    }
}

/// The reader: one tick a second until stopped (module doc).
pub fn run_loop(shared: Arc<Shared>, stop: Shutdown) {
    let hub = shared.league.clone();
    let mut r = Reader::new();
    let mut client: Option<source::Found> = None;
    let mut looked: Option<Instant> = None;
    loop {
        // The box turned the game readers off on this machine (6.3.7): let
        // go of the client, say nothing is running, look for nothing.
        if !shared.settings.policy().game_readers {
            if client.take().is_some() {
                tracing::info!("league: the box turned the readers off");
                r.phase = None;
                r.all_gone(&hub, &[LeagueKind::Lcu, LeagueKind::Live]);
            }
            looked = None;
            hub.playing.set(false, None, None, None);
            if stop.wait(TICK) {
                return;
            }
            continue;
        }
        let resync = hub.take_resync();
        if client.is_none() && looked.is_none_or(|at| at.elapsed() >= LOOK_EVERY) {
            looked = Some(Instant::now());
            client = source::find();
            if let Some(f) = &client {
                tracing::info!(port = f.port, install = %f.install, "league: the client is running");
                r.history_now = true;
            }
        }
        let closed = client.as_ref().is_some_and(|found| {
            let (lcu, live) = (found.lcu(), found.live());
            r.tick(&hub, &lcu, &live, resync);
            r.errors.contains_key("phase") && !found.alive()
        });
        if closed {
            tracing::info!("league: the client closed");
            client = None;
            r.phase = None;
            r.all_gone(&hub, &[LeagueKind::Lcu, LeagueKind::Live]);
        }
        r.client(&hub, client.as_ref(), resync);
        hub.playing.set(
            client.is_some(),
            r.phase.clone(),
            None,
            // The reader's errors are mostly a key the client does not
            // serve right now (a 404 between games): not the window's news.
            None,
        );
        if stop.wait(TICK) {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frames(hub: &LeagueHub) -> Vec<LeagueFrame> {
        hub.drain(usize::MAX)
            .into_iter()
            .map(|l| {
                let v: Value = serde_json::from_str(&l).unwrap();
                assert_eq!(v["e"], "league");
                serde_json::from_value(v["p"].clone()).unwrap()
            })
            .collect()
    }

    #[test]
    fn only_what_moved_is_pushed() {
        let hub = LeagueHub::default();
        let mut r = Reader::new();
        r.offer(&hub, LeagueKind::Lcu, "/a", json!({"x": 1}), false);
        r.offer(&hub, LeagueKind::Lcu, "/a", json!({"x": 1}), false);
        r.offer(&hub, LeagueKind::Lcu, "/a", json!({"x": 2}), false);
        r.offer(&hub, LeagueKind::Lcu, "/a", json!({"x": 2}), true);
        let f = frames(&hub);
        assert_eq!(f.len(), 3);
        assert_eq!(f[1].body, json!({"x": 2}));
        assert!(f.windows(2).all(|w| w[0].seq < w[1].seq));
        assert!(f.iter().all(|f| f.check().is_ok()));
    }

    #[test]
    fn a_gone_source_is_pushed_as_null_once() {
        let hub = LeagueHub::default();
        let mut r = Reader::new();
        r.offer(
            &hub,
            LeagueKind::Live,
            LIVE[0],
            json!({"gameData": {}}),
            false,
        );
        r.offer(&hub, LeagueKind::Lcu, "/b", json!(1), false);
        r.all_gone(&hub, &[LeagueKind::Live]);
        r.all_gone(&hub, &[LeagueKind::Live]);
        let f = frames(&hub);
        assert_eq!(f.len(), 3);
        assert_eq!(f[2].kind, LeagueKind::Live);
        assert_eq!(f[2].body, Value::Null);
    }

    #[test]
    fn a_body_past_the_bound_is_its_size() {
        let big = Value::String("x".repeat(MAX_BODY + 1));
        assert_eq!(bounded(big)["too_large"], json!(MAX_BODY + 3));
        let line = wire::event(
            name::LEAGUE,
            &LeagueFrame {
                seq: 1,
                at: crate::time::now_rfc3339(),
                kind: LeagueKind::Live,
                key: LIVE[0].into(),
                body: Value::String("x".repeat(MAX_BODY - 16)),
            },
        );
        assert!(line.len() < crate::ipc::door::MAX_LINE);
    }

    #[test]
    fn the_queue_is_bounded_and_a_resync_empties_it() {
        let hub = LeagueHub::default();
        for i in 0..(MAX_QUEUE + 5) {
            hub.push(i.to_string());
        }
        assert_eq!(hub.dropped(), 5);
        assert_eq!(hub.drain(1), vec!["5".to_string()]);
        hub.request_resync();
        assert!(hub.drain(10).is_empty());
        assert!(hub.take_resync());
        assert!(!hub.take_resync());
    }

    #[test]
    fn every_path_is_a_key_the_controller_takes() {
        for p in BASE
            .iter()
            .chain(SLOW)
            .chain(CHAMP_SELECT)
            .chain(CHAMP_SELECT_SLOW)
            .chain(END_OF_GAME)
            .chain(LIVE)
            .chain([&HISTORY])
        {
            let f = LeagueFrame {
                seq: 1,
                at: "2026-12-08T00:00:00Z".into(),
                kind: LeagueKind::Lcu,
                key: (*p).to_string(),
                body: Value::Null,
            };
            assert!(f.check().is_ok(), "{p}");
        }
    }
}
