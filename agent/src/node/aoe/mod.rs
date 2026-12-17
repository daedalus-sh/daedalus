//! Age of Empires II: Definitive Edition, read on the machine and pushed to
//! the box: the recorded game the game writes while it is played, as `aoe`
//! frames (link/wire.rs `AoeFrame`). The box keeps and shows it (the app's
//! Gaming › Age of Empires); this end only reads, decodes and queues.
//!
//! **The source.** The game has no API for the player. It records every
//! game into its `savegame` folder as it goes (source.rs finds the folder),
//! and that file is the whole source: the lobby in its header, then every
//! player's commands, the chat and a state checksum every few seconds
//! (rec.rs reads it as far as it is written). Nothing is asked of the game
//! and nothing is written anywhere near it.
//!
//! **When.** One pass every `TICK`. The newest recording in the folder is
//! the game: while it keeps growing it is being played (`live`), and its new
//! bytes are read each pass. A recording whose end was read, or that has not
//! grown for `QUIET`, is over. The recordings already there when the agent
//! starts are sent once, the newest `HISTORY` of them, one a pass.
//!
//! **What is pushed.** For each game: a `game` frame (the lobby), `ops`
//! frames (its operations in order, each with its own place, so a frame sent
//! twice changes nothing), and a `status` frame when its standing moved. A
//! `client` frame says where the reader looked and what it found. When the
//! link reconnects everything of the game being read is sent again
//! (`AoeHub::request_resync`), and the history after it.
//!
//! **A ranked game.** The recording holds every player's commands, the
//! opponents' included: read during a game, that is their build order as
//! they click it. In a ranked or matchmade game (the header says which) the
//! other players' commands and state are held back until the game is over
//! and sent then; in any other game everything goes as it is read.

use std::collections::{HashSet, VecDeque};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::core::shared::Shared;
use crate::link::wire::{self, name, AoeFrame, AoeKind};
use crate::util::Shutdown;

pub mod rec;
mod source;

/// One pass.
const TICK: Duration = Duration::from_secs(2);
/// How often the folders are looked for while there are none.
const LOOK_EVERY: Duration = Duration::from_secs(5 * 60);
/// A recording written this recently is a game being played, in seconds.
const FRESH: u64 = 20;
/// A game whose recording has not grown for this long is over, in seconds.
const QUIET: u64 = 90;
/// Recordings already on disk sent at the start of a run.
const HISTORY: usize = 20;
/// The most of a recording read in one pass.
const MAX_READ: u64 = 32 * 1024 * 1024;
/// A recording past this is not read.
const MAX_FILE: u64 = 256 * 1024 * 1024;
/// The most JSON one `ops` frame carries: well inside a link line.
const MAX_BATCH: usize = 256 * 1024;
/// Frames waiting for the link.
const MAX_QUEUE: usize = 1024;
/// Frames the link sends per pass of its loop.
pub const DRAIN: usize = 32;

/// The frames waiting for the link, shared between this reader and the link
/// (node/link.rs drains it).
#[derive(Default)]
pub struct AoeHub {
    /// What the reader looks at now (playing.rs).
    pub playing: crate::node::playing::PlayingCell,
    queue: Mutex<VecDeque<String>>,
    dropped: AtomicU64,
    resync: AtomicBool,
}

impl AoeHub {
    fn push(&self, line: String) {
        let mut q = self.queue.lock().unwrap_or_else(|e| e.into_inner());
        if q.len() >= MAX_QUEUE {
            q.pop_front();
            self.dropped.fetch_add(1, Ordering::Relaxed);
        }
        q.push_back(line);
    }

    fn waiting(&self) -> usize {
        self.queue.lock().unwrap_or_else(|e| e.into_inner()).len()
    }

    /// Up to `n` frames for the link, oldest first.
    pub fn drain(&self, n: usize) -> Vec<String> {
        let mut q = self.queue.lock().unwrap_or_else(|e| e.into_inner());
        let n = n.min(q.len());
        q.drain(..n).collect()
    }

    /// Frames that waited while the link was down are dropped and everything
    /// is read again: the box may have missed any of them.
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

/// The game's key: its lobby's id, with the clock it starts at when it was
/// restored from a save (the same lobby, another recording).
fn key_of(h: &rec::Header) -> String {
    if h.start == 0 {
        h.game_id.clone()
    } else {
        format!("{}-{}", h.game_id, h.start)
    }
}

/// Whether another player's part of `op` is held back in a ranked game.
/// Chat, the view and the end are the recording player's own screen.
fn held(op: &Value, owner: u8) -> bool {
    match op["k"].as_str() {
        Some("chat" | "view" | "end" | "state") => false,
        _ => op["p"].as_u64() != Some(owner.into()),
    }
}

/// `op` as the recording player alone may see it mid-game: a `state` keeps
/// only their own values.
fn own(mut op: Value, owner: u8) -> Value {
    if op["k"] == "state" {
        if let Some(players) = op["players"].as_array_mut() {
            players.retain(|p| p["p"].as_u64() == Some(owner.into()));
        }
    }
    op
}

/// One recording being read.
struct Game {
    path: PathBuf,
    key: String,
    header: rec::Header,
    body: rec::Body,
    /// The file offset read up to.
    offset: u64,
    /// Read but not whole yet: the start of an operation still being written.
    rest: Vec<u8>,
    /// Being played now: its recording was still growing when found.
    live: bool,
    ended: bool,
    /// Other players' operations are being held back (module doc).
    holding: bool,
    lost: Option<String>,
    grew: Instant,
    status: Option<Value>,
}

impl Game {
    /// Open `path` and read its header. `Ok(None)`: the header is not all
    /// written yet.
    fn open(path: &Path, live: bool) -> Result<Option<Self>, String> {
        let mut file = std::fs::File::open(path).map_err(|e| e.to_string())?;
        let size = file.metadata().map_err(|e| e.to_string())?.len();
        if size > MAX_FILE {
            return Err(format!("{size} bytes is too large a recording"));
        }
        let mut head = [0u8; 4];
        if file.read_exact(&mut head).is_err() {
            return Ok(None);
        }
        let end = u64::from(u32::from_le_bytes(head));
        if size < end {
            return Ok(None);
        }
        let mut bytes = vec![0u8; end as usize];
        file.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
        file.read_exact(&mut bytes).map_err(|e| e.to_string())?;
        let Some(header) = rec::header(&bytes)? else {
            return Ok(None);
        };
        let ranked = ["ranked", "matchmaking"]
            .iter()
            .any(|k| header.summary["settings"][k] == json!(true));
        Ok(Some(Self {
            path: path.to_path_buf(),
            key: key_of(&header),
            body: rec::Body::starting(header.start),
            offset: header.end as u64,
            rest: Vec::new(),
            live,
            ended: false,
            holding: live && ranked && header.other_humans,
            lost: None,
            grew: Instant::now(),
            status: None,
            header,
        }))
    }

    /// What the file holds past what was read, as operations.
    fn advance(&mut self) -> Result<Vec<Value>, String> {
        if self.ended || self.lost.is_some() {
            return Ok(Vec::new());
        }
        let mut file = std::fs::File::open(&self.path).map_err(|e| e.to_string())?;
        let size = file.metadata().map_err(|e| e.to_string())?.len();
        if size <= self.offset {
            return Ok(Vec::new());
        }
        let n = (size - self.offset).min(MAX_READ);
        file.seek(SeekFrom::Start(self.offset))
            .map_err(|e| e.to_string())?;
        let at = self.offset as usize - self.rest.len();
        let before = self.rest.len();
        self.rest.resize(before + n as usize, 0);
        file.read_exact(&mut self.rest[before..])
            .map_err(|e| e.to_string())?;
        self.offset += n;
        self.grew = Instant::now();
        let (read, ops, stop) = self.body.read(&self.rest, at);
        self.rest.drain(..read);
        match stop {
            rec::Stop::More => {}
            rec::Stop::Ended => self.ended = true,
            rec::Stop::Lost(why) => self.lost = Some(why),
        }
        Ok(ops)
    }

    /// Every operation of the file from its first, for a game that is over.
    fn whole(&self) -> Result<Vec<Value>, String> {
        let bytes = std::fs::read(&self.path).map_err(|e| e.to_string())?;
        let from = self.header.end.min(bytes.len());
        let mut body = rec::Body::starting(self.header.start);
        Ok(body.read(&bytes[from..], from).1)
    }

    fn standing(&self) -> Value {
        json!({
            "live": self.live && !self.ended,
            "ended": self.ended,
            "clock": self.body.time,
            "ops": self.body.index,
            "bytes": self.offset,
            "holding": self.holding,
            "lost": self.lost,
        })
    }
}

/// The reader's memory between passes.
struct Reader {
    seq: u64,
    dirs: Vec<PathBuf>,
    roots: Vec<String>,
    looked: Option<Instant>,
    looked_wide: bool,
    game: Option<Game>,
    /// Recordings sent whole this run, and those that could not be read.
    sent: HashSet<PathBuf>,
    refused: HashSet<PathBuf>,
    error: Option<String>,
    client: Option<Value>,
}

impl Reader {
    fn new() -> Self {
        Self {
            seq: 0,
            dirs: Vec::new(),
            roots: Vec::new(),
            looked: None,
            looked_wide: false,
            game: None,
            sent: HashSet::new(),
            refused: HashSet::new(),
            error: None,
            client: None,
        }
    }

    fn push(&mut self, hub: &AoeHub, kind: AoeKind, key: &str, body: Value) {
        self.seq += 1;
        let frame = AoeFrame {
            seq: self.seq,
            at: crate::time::now_rfc3339(),
            kind,
            key: key.to_string(),
            body,
        };
        hub.push(wire::event(name::AOE, &frame));
    }

    /// `ops` as frames of at most `MAX_BATCH` each.
    fn push_ops(&mut self, hub: &AoeHub, key: &str, ops: Vec<Value>) {
        let mut batch: Vec<Value> = Vec::new();
        let mut bytes = 0;
        for op in ops {
            let n = op.to_string().len();
            if !batch.is_empty() && bytes + n > MAX_BATCH {
                let first = batch[0]["i"].clone();
                let body = json!({ "first": first, "ops": std::mem::take(&mut batch) });
                self.push(hub, AoeKind::Ops, key, body);
                bytes = 0;
            }
            bytes += n;
            batch.push(op);
        }
        if !batch.is_empty() {
            let first = batch[0]["i"].clone();
            self.push(
                hub,
                AoeKind::Ops,
                key,
                json!({ "first": first, "ops": batch }),
            );
        }
    }

    fn push_game(&mut self, hub: &AoeHub, g: &Game) {
        let mut body = g.header.summary.clone();
        body["file"] = json!(g.path.file_name().map(|n| n.to_string_lossy().into_owned()));
        self.push(hub, AoeKind::Game, &g.key, body);
    }

    /// The folders, looked for when there are none (and not too often).
    fn look(&mut self) {
        self.dirs.retain(|d| d.is_dir());
        if !self.dirs.is_empty() || self.looked.is_some_and(|at| at.elapsed() < LOOK_EVERY) {
            return;
        }
        self.looked = Some(Instant::now());
        let mut found = source::look(false);
        if found.dirs.is_empty() && !self.looked_wide {
            self.looked_wide = true;
            found = source::look(true);
        }
        if !found.dirs.is_empty() {
            tracing::info!(dirs = ?found.dirs, "aoe: the game's recordings are here");
        }
        self.dirs = found.dirs;
        self.roots = found.roots;
    }

    /// A recording that is over, sent whole: its lobby, every operation,
    /// where it stands.
    fn send_whole(&mut self, hub: &AoeHub, g: &mut Game) {
        match g.whole() {
            Ok(ops) => {
                g.holding = false;
                self.push_game(hub, g);
                let key = g.key.clone();
                self.push_ops(hub, &key, ops);
                let standing = g.standing();
                self.push(hub, AoeKind::Status, &key, standing.clone());
                g.status = Some(standing);
            }
            Err(e) => self.error = Some(format!("{}: {e}", g.path.display())),
        }
    }

    /// One pass (module doc).
    fn tick(&mut self, hub: &AoeHub, resync: bool) {
        self.look();
        let recs = source::recordings(&self.dirs);
        if resync {
            self.sent.clear();
            self.client = None;
            if let Some(mut g) = self.game.take() {
                // Everything of the game being read, again from its first
                // byte: reopened, so nothing the box holds is assumed.
                match Game::open(&g.path, g.live && !g.ended) {
                    Ok(Some(fresh)) => g = fresh,
                    _ => g.status = None,
                }
                self.push_game(hub, &g);
                self.game = Some(g);
            }
        }

        // The newest recording is the game, when it is being written.
        if let Some(newest) = recs.first() {
            let reading = self.game.as_ref().is_some_and(|g| g.path == newest.path);
            if !reading && newest.idle <= FRESH && !self.refused.contains(&newest.path) {
                // The game before it is over, whatever its recording says.
                if let Some(mut old) = self.game.take() {
                    old.ended = true;
                    self.finish(hub, old);
                }
                match Game::open(&newest.path, true) {
                    Ok(Some(g)) => {
                        tracing::info!(key = %g.key, holding = g.holding, "aoe: a game is being recorded");
                        self.push_game(hub, &g);
                        self.game = Some(g);
                    }
                    Ok(None) => {}
                    Err(e) => {
                        self.refused.insert(newest.path.clone());
                        self.error = Some(format!("{}: {e}", newest.path.display()));
                    }
                }
            }
        }

        if let Some(mut g) = self.game.take() {
            match g.advance() {
                Ok(ops) => {
                    let ops: Vec<Value> = if g.holding {
                        let owner = g.header.owner;
                        ops.into_iter()
                            .filter(|op| !held(op, owner))
                            .map(|op| own(op, owner))
                            .collect()
                    } else {
                        ops
                    };
                    let key = g.key.clone();
                    self.push_ops(hub, &key, ops);
                }
                Err(e) => self.error = Some(format!("{}: {e}", g.path.display())),
            }
            // Over: its end was read, its place was lost, the file is gone
            // (renamed at the end of the game) or it stopped growing.
            let gone = !g.path.exists();
            let over = g.ended || g.lost.is_some() || gone || g.grew.elapsed().as_secs() >= QUIET;
            if over {
                g.ended = true;
                if gone {
                    // Its final name is among the recordings; the history
                    // pass sends it whole.
                    let standing = g.standing();
                    self.push(hub, AoeKind::Status, &g.key, standing);
                } else {
                    self.finish(hub, g);
                }
            } else {
                let standing = g.standing();
                if g.status.as_ref() != Some(&standing) {
                    self.push(hub, AoeKind::Status, &g.key, standing.clone());
                    g.status = Some(standing);
                }
                self.game = Some(g);
            }
        }

        // The recordings already there, one a pass, while the link keeps up.
        if hub.waiting() < MAX_QUEUE / 4 {
            let playing = self.game.as_ref().map(|g| g.path.clone());
            let next = recs
                .iter()
                .take(HISTORY)
                .filter(|r| r.idle > FRESH)
                .find(|r| {
                    !self.sent.contains(&r.path)
                        && !self.refused.contains(&r.path)
                        && playing.as_ref() != Some(&r.path)
                })
                .cloned();
            if let Some(r) = next {
                match Game::open(&r.path, false) {
                    Ok(Some(mut g)) => {
                        self.send_whole(hub, &mut g);
                        self.sent.insert(r.path);
                    }
                    // A file with no whole header that nothing writes: not one.
                    Ok(None) => {
                        self.refused.insert(r.path);
                    }
                    Err(e) => {
                        self.error = Some(format!("{}: {e}", r.path.display()));
                        self.refused.insert(r.path);
                    }
                }
            }
        }

        let playing = self.game.as_ref().map(|g| {
            json!({ "key": g.key, "file": g.path.file_name().map(|n| n.to_string_lossy().into_owned()) })
        });
        let client = json!({
            "found": !self.dirs.is_empty(),
            "dirs": self.dirs.iter().map(|d| d.to_string_lossy().into_owned()).collect::<Vec<_>>(),
            "looked": self.roots,
            "recordings": recs.len(),
            "playing": playing,
            "error": self.error,
            "dropped": hub.dropped(),
        });
        if self.client.as_ref() != Some(&client) {
            self.push(hub, AoeKind::Client, "", client.clone());
            self.client = Some(client);
        }
    }

    /// A game that is over: what was held back goes now, and it is not sent
    /// again as history.
    fn finish(&mut self, hub: &AoeHub, mut g: Game) {
        if g.holding {
            self.send_whole(hub, &mut g);
        } else {
            let standing = g.standing();
            self.push(hub, AoeKind::Status, &g.key, standing);
        }
        self.sent.insert(g.path);
    }
}

/// The reader: one pass every `TICK` until stopped (module doc).
pub fn run_loop(shared: Arc<Shared>, stop: Shutdown) {
    let hub = shared.aoe.clone();
    let mut r = Reader::new();
    loop {
        // The box turned the game readers off on this machine (6.3.7): let
        // go of the recording, say nothing is running, read nothing.
        if !shared.settings.policy().game_readers {
            if r.game.take().is_some() {
                tracing::info!("aoe: the box turned the readers off");
            }
            hub.playing.set(false, None, None, None);
            if stop.wait(TICK) {
                return;
            }
            continue;
        }
        let resync = hub.take_resync();
        r.tick(&hub, resync);
        let (running, phase, detail) = match &r.game {
            Some(g) => (
                !g.ended,
                Some(
                    if g.ended {
                        "ended"
                    } else if g.live {
                        "playing"
                    } else {
                        "reading"
                    }
                    .to_string(),
                ),
                g.path.file_name().map(|n| n.to_string_lossy().into_owned()),
            ),
            None => (false, None, None),
        };
        hub.playing.set(running, phase, detail, r.error.clone());
        if stop.wait(TICK) {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ranked_game_holds_back_what_the_others_do() {
        let theirs = json!({ "k": "queue", "p": 2, "unit": 83 });
        let mine = json!({ "k": "queue", "p": 1, "unit": 83 });
        assert!(held(&theirs, 1));
        assert!(!held(&mine, 1));
        assert!(!held(&json!({ "k": "chat", "text": "gl hf" }), 1));
        let state = json!({ "k": "state", "players": [{ "p": 1, "resources": 700 }, { "p": 2, "resources": 800 }] });
        assert!(!held(&state, 1));
        assert_eq!(
            own(state, 1)["players"],
            json!([{ "p": 1, "resources": 700 }])
        );
    }

    #[test]
    fn operations_go_in_frames_that_fit_a_line() {
        let hub = AoeHub::default();
        let mut r = Reader::new();
        let ops: Vec<Value> = (0..3000)
            .map(|i| json!({ "i": i, "k": "move", "units": vec![1u32; 60] }))
            .collect();
        r.push_ops(&hub, "abc", ops);
        let lines = hub.drain(usize::MAX);
        assert!(lines.len() > 1);
        let mut next = 0;
        for line in lines {
            assert!(line.len() < crate::ipc::door::MAX_LINE);
            let v: Value = serde_json::from_str(&line).unwrap();
            let frame: AoeFrame = serde_json::from_value(v["p"].clone()).unwrap();
            assert!(frame.check().is_ok());
            assert_eq!(frame.body["first"], next);
            next += frame.body["ops"].as_array().unwrap().len() as u64;
        }
        assert_eq!(next, 3000);
    }

    /// With `AOE_DUMP` naming a directory too, every recording in `AOE_RECS`
    /// is written there as the frames the box would get: the app's fixtures.
    #[test]
    fn recordings_can_be_dumped_as_their_frames() {
        let (Ok(dir), Ok(out)) = (std::env::var("AOE_RECS"), std::env::var("AOE_DUMP")) else {
            return;
        };
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let hub = AoeHub::default();
            let mut r = Reader::new();
            let mut g = Game::open(&entry.path(), false).unwrap().unwrap();
            r.send_whole(&hub, &mut g);
            let frames: Vec<Value> = hub
                .drain(usize::MAX)
                .iter()
                .map(|l| serde_json::from_str::<Value>(l).unwrap()["p"].clone())
                .collect();
            let path = std::path::Path::new(&out).join(format!("{}.json", g.key));
            std::fs::write(path, serde_json::to_vec(&frames).unwrap()).unwrap();
        }
    }

    /// A real recording, when `AOE_RECS` names a directory of them, written
    /// out a piece at a time as the game would: the passes give every
    /// operation the whole file holds, once and in order.
    #[test]
    fn a_recording_growing_on_disk_is_read_as_it_grows() {
        let Ok(dir) = std::env::var("AOE_RECS") else {
            return;
        };
        let Some(entry) = std::fs::read_dir(dir).unwrap().flatten().next() else {
            return;
        };
        let whole = std::fs::read(entry.path()).unwrap();
        let tmp = std::env::temp_dir().join(format!("aoe-grow-{}.aoe2record", std::process::id()));
        let mut got: Vec<Value> = Vec::new();
        let mut game: Option<Game> = None;
        let step = whole.len() / 37 + 1;
        let mut written = 0;
        while written < whole.len() {
            written = (written + step).min(whole.len());
            std::fs::write(&tmp, &whole[..written]).unwrap();
            if game.is_none() {
                game = Game::open(&tmp, true).unwrap();
            }
            if let Some(g) = game.as_mut() {
                got.extend(g.advance().unwrap());
            }
        }
        let g = game.unwrap();
        assert!(g.ended && g.lost.is_none());
        assert_eq!(got, g.whole().unwrap());
        assert!(got.iter().enumerate().all(|(n, op)| op["i"] == n as u64));
        std::fs::remove_file(&tmp).unwrap();
    }
}
