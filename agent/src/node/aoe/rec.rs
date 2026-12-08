//! An Age of Empires II: Definitive Edition recorded game (`.aoe2record`),
//! read as far as it has been written: the header once, then the body
//! operation by operation as the file grows.
//!
//! **The file.** `[header_end u32][next_chapter u32][deflated header]` and
//! then the body, a run of operations with no index and no end marker until
//! the game is over. The header holds the lobby (settings, players, the
//! map's tiles); the `aoe2rec` crate parses it, since its layout moves with
//! every patch. The body is framed here, because a file still being written
//! ends in the middle of an operation and a whole-file parser refuses it:
//!
//! | op | what | bytes after the op word |
//! |---|---|---|
//! | 5 | start | 28 |
//! | 1 | a player's command | `len u32`, `len` bytes, `world_time u32` |
//! | 2 | sync | `increment u32`; when the next word is 0, a checksum (28 bytes, or 360 with the per-player values) |
//! | 3 | where the recording player looks | `x f32, y f32, player u32` |
//! | 4 | chat and the game's own notices | `-1 i32, len u32, text` |
//! | 6 | the end | to the end of the file |
//! | else | a saved chapter: the word is the file offset its header ends at | |
//!
//! **What comes out.** One JSON object per operation worth keeping, each
//! with its place `i`, the game clock `t` in milliseconds and a kind `k`:
//! every command of every player, decoded by the layouts the game has used
//! since build 71094 (the community's aoc-mgz documents them) or kept as
//! hex when the layout is not known; chat; the checksum's per-player values
//! (`state`: the stockpile's total and the object count, every few
//! seconds); the view, sampled every `VIEW_EVERY`; the end. Syncs without a
//! checksum only move the clock.
//!
//! A recording holds commands, not outcomes: a unit queued may be cancelled,
//! a building placed may never stand. `state` and the notices in the chat
//! ("--Villager Created--", written for the recording player) are the only
//! outcomes in it.

use base64::Engine as _;
use serde_json::{json, Map, Value};

/// The view is kept this often, in game milliseconds.
const VIEW_EVERY: u64 = 2000;
/// A header past this is not a header.
const MAX_HEADER: usize = 64 * 1024 * 1024;
/// A command or a chat line past this is a lost place in the file.
const MAX_OP: usize = 1024 * 1024;
/// The bytes that close a finished recording.
const END_MAGIC: [u8; 8] = [0xce, 0xa4, 0x59, 0xb1, 0x05, 0xdb, 0x7b, 0x43];

/// The lobby, as the header tells it.
pub struct Header {
    /// Where the body starts in the file.
    pub end: usize,
    /// The match's id (the lobby's GUID), hex.
    pub game_id: String,
    /// The player number the recording belongs to.
    pub owner: u8,
    /// Whether another human plays (a game against people, not the computer).
    pub other_humans: bool,
    /// The game clock the body starts at, in milliseconds: past zero for a
    /// game restored from a save.
    pub start: u64,
    pub summary: Value,
}

fn u32_at(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(o..o + 4)?.try_into().ok()?))
}

/// The header, once the file holds all of it. `Ok(None)`: not yet.
pub fn header(file: &[u8]) -> Result<Option<Header>, String> {
    let Some(end) = u32_at(file, 0) else {
        return Ok(None);
    };
    let end = end as usize;
    if !(16..=MAX_HEADER).contains(&end) {
        return Err(format!("a header of {end} bytes is not a recording's"));
    }
    if file.len() < end {
        return Ok(None);
    }
    let packed = file[8..end].to_vec();
    // aoe2rec unwraps on a layout it does not know (a newer game): that is
    // a recording this agent cannot read, not a reason to stop the worker.
    let parsed = std::panic::catch_unwind(|| aoe2rec::header::decompress(packed))
        .map_err(|_| "the header is of a game version this agent cannot read".to_string())?;
    let v = serde_json::to_value(&parsed).map_err(|e| e.to_string())?;
    Ok(Some(summarise(end, &v)))
}

/// Keys of the parser's that say nothing: its own placeholders.
fn noise(key: &str) -> bool {
    key.starts_with("unknown") || key.starts_with("unk") || key == "ai"
}

fn summarise(end: usize, v: &Value) -> Header {
    let gs = &v["game_settings"];
    let mut settings = Map::new();
    for (k, val) in gs.as_object().into_iter().flatten() {
        let skip = matches!(
            k.as_str(),
            "players" | "empty_player_slots" | "ai_files" | "strategic_numbers" | "guid"
        );
        if !skip && !noise(k) {
            settings.insert(k.clone(), val.clone());
        }
    }
    let players: Vec<Value> = gs["players"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|p| {
            Value::Object(
                p.as_object()
                    .into_iter()
                    .flatten()
                    .filter(|(k, _)| !noise(k))
                    .map(|(k, val)| (k.clone(), val.clone()))
                    .collect(),
            )
        })
        .collect();
    let game_id: String = gs["guid"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|b| format!("{:02x}", b.as_u64().unwrap_or(0) as u8))
        .collect();
    let owner = v["replay"]["rec_player"].as_u64().unwrap_or(0) as u8;
    // player_type 2 is a person; the computer is 4.
    let other_humans = players.iter().any(|p| {
        p["player_type"].as_u64() == Some(2) && p["player_number"].as_u64() != Some(owner.into())
    });
    let tiles = v["map_info"]["tiles"].as_array();
    let plane = |field: &str| -> String {
        let bytes: Vec<u8> = tiles
            .into_iter()
            .flatten()
            .map(|t| t[field].as_u64().unwrap_or(0) as u8)
            .collect();
        base64::engine::general_purpose::STANDARD.encode(bytes)
    };
    let summary = json!({
        "gameId": game_id,
        "build": v["build"],
        "version": format!("{}.{}", v["version_major"], v["version_minor"]),
        "save": v["save"],
        "startedAt": v["timestamp"],
        "owner": owner,
        "otherHumans": other_humans,
        "settings": settings,
        "players": players,
        "replay": v["replay"],
        "map": {
            "width": v["map_info"]["size_x"],
            "height": v["map_info"]["size_y"],
            // One byte a tile, row by row: the terrain's id and its height.
            "terrain": plane("terrain_type"),
            "elevation": plane("elevation"),
        },
    });
    Header {
        end,
        start: v["replay"]["world_time"].as_u64().unwrap_or(0),
        game_id,
        owner,
        other_humans,
        summary,
    }
}

/// How a pass over the body ended.
#[derive(Debug, PartialEq)]
pub enum Stop {
    /// The bytes ran out inside an operation, or exactly after one: more
    /// will come while the game runs.
    More,
    /// The end operation was read: the recording is whole.
    Ended,
    /// The framing no longer makes sense at this file offset.
    Lost(String),
}

/// The body's reader: the clock and the place, between passes.
#[derive(Default)]
pub struct Body {
    /// The game clock, in milliseconds.
    pub time: u64,
    /// Operations given out so far.
    pub index: u64,
    viewed: Option<u64>,
    lost: Option<String>,
}

impl Body {
    /// A reader for a body whose clock starts at `start`.
    pub fn starting(start: u64) -> Self {
        Self {
            time: start,
            ..Self::default()
        }
    }

    /// Every whole operation in `buf`, which starts at file offset `at`.
    /// Answers how many bytes were read, what they held, and why it stopped.
    pub fn read(&mut self, buf: &[u8], at: usize) -> (usize, Vec<Value>, Stop) {
        let mut o = 0;
        let mut out = Vec::new();
        loop {
            let Some(op) = u32_at(buf, o) else {
                return (o, out, Stop::More);
            };
            let step = match op {
                5 => Some(32),
                1 => self.action(buf, o, &mut out),
                2 => self.sync(buf, o, &mut out),
                3 => self.view(buf, o, &mut out),
                4 => self.chat(buf, o, &mut out),
                6 => {
                    return match postgame(&buf[o + 4..]) {
                        Some(mut end) => {
                            end["t"] = json!(self.time);
                            self.emit(&mut out, end);
                            (buf.len(), out, Stop::Ended)
                        }
                        // The end is written in one piece, but may be seen
                        // before its last bytes are.
                        None => (o, out, Stop::More),
                    };
                }
                // A saved chapter: another header, which ends at this offset.
                end => {
                    let (end, here) = (end as usize, at + o);
                    if end <= here + 8 || end - here > MAX_HEADER {
                        return (o, out, Stop::Lost(format!("operation {op} at byte {here}")));
                    }
                    Some(end - here)
                }
            };
            match step {
                Some(n) if o + n <= buf.len() => o += n,
                Some(_) | None => {
                    let stop = match self.lost.take() {
                        Some(why) => Stop::Lost(format!("{why} at byte {}", at + o)),
                        None => Stop::More,
                    };
                    return (o, out, stop);
                }
            }
        }
    }

    fn emit(&mut self, out: &mut Vec<Value>, mut op: Value) {
        op["i"] = json!(self.index);
        self.index += 1;
        out.push(op);
    }

    fn action(&mut self, buf: &[u8], o: usize, out: &mut Vec<Value>) -> Option<usize> {
        let len = u32_at(buf, o + 4)? as usize;
        if len > MAX_OP {
            self.lost = Some(format!("a command of {len} bytes"));
            return None;
        }
        let total = 8 + len + 4;
        let data = buf.get(o + 8..o + 8 + len)?;
        u32_at(buf, o + 8 + len)?;
        if let Some(mut op) = command(data) {
            op["t"] = json!(self.time);
            self.emit(out, op);
        }
        Some(total)
    }

    fn sync(&mut self, buf: &[u8], o: usize, out: &mut Vec<Value>) -> Option<usize> {
        let increment = u32_at(buf, o + 4)?;
        // The word after the increment: the next operation, or a checksum's
        // leading zero.
        let Some(next) = u32_at(buf, o + 8) else {
            // The file may end exactly here; without the word there is no
            // telling, so wait for it (the end operation follows a sync).
            return None;
        };
        if next != 0 {
            self.time += u64::from(increment);
            return Some(8);
        }
        let sequence = u32_at(buf, o + 8 + 16)?;
        let size = if sequence > 0 { 360 } else { 28 };
        let sum = buf.get(o + 8..o + 8 + size)?;
        self.time += u64::from(increment);
        if size == 360 {
            // Eight players of eleven values after the zero, then the clock.
            let word = |i: usize| u32_at(sum, 4 + i * 4).unwrap_or(0);
            let players: Vec<Value> = (0..8)
                .filter(|p| word(p * 11 + 8) != 0)
                .map(|p| {
                    let v: Vec<u32> = (0..11).map(|i| word(p * 11 + i)).collect();
                    json!({ "p": v[8], "resources": v[1], "objects": v[6], "shown": v[3], "v": v })
                })
                .collect();
            if !players.is_empty() {
                let op = json!({ "k": "state", "t": self.time, "players": players });
                self.emit(out, op);
            }
        }
        Some(8 + size)
    }

    fn view(&mut self, buf: &[u8], o: usize, out: &mut Vec<Value>) -> Option<usize> {
        let b = buf.get(o + 4..o + 16)?;
        if self.viewed.is_none_or(|t| self.time >= t + VIEW_EVERY) {
            self.viewed = Some(self.time);
            let x = f32::from_le_bytes(b[0..4].try_into().ok()?);
            let y = f32::from_le_bytes(b[4..8].try_into().ok()?);
            let op = json!({ "k": "view", "t": self.time, "x": round(x), "y": round(y) });
            self.emit(out, op);
        }
        Some(16)
    }

    fn chat(&mut self, buf: &[u8], o: usize, out: &mut Vec<Value>) -> Option<usize> {
        let len = u32_at(buf, o + 8)? as usize;
        if len > MAX_OP {
            self.lost = Some(format!("a chat line of {len} bytes"));
            return None;
        }
        let text = buf.get(o + 12..o + 12 + len)?;
        let text = String::from_utf8_lossy(text);
        let text = text.trim_end_matches('\0');
        let op = json!({ "k": "chat", "t": self.time, "text": text });
        self.emit(out, op);
        Some(12 + len)
    }
}

fn round(v: f32) -> f64 {
    (f64::from(v) * 100.0).round() / 100.0
}

/// The end operation, read from the file's last byte backwards: blocks of
/// `[payload][length][id]`, then how many, a version and the magic.
fn postgame(tail: &[u8]) -> Option<Value> {
    if tail.len() < 16 || tail[tail.len() - 8..] != END_MAGIC {
        return None;
    }
    let mut end = tail.len() - 8;
    let mut back = |n: usize| -> Option<&[u8]> {
        let start = end.checked_sub(n)?;
        let s = &tail[start..end];
        end = start;
        Some(s)
    };
    let word = |s: &[u8]| u32::from_le_bytes(s.try_into().unwrap_or([0; 4]));
    let version = word(back(4)?);
    let blocks = word(back(4)?);
    let mut out = json!({ "k": "end", "version": version });
    for _ in 0..blocks.min(16) {
        let id = word(back(4)?);
        let length = word(back(4)?) as usize;
        let block = back(length)?;
        match id {
            1 => out["worldTime"] = json!(u32_at(block, 0)?),
            2 => {
                let mut o = 4;
                let mut boards = Vec::new();
                for _ in 0..u32_at(block, 0)?.min(16) {
                    let board = u32_at(block, o)?;
                    let n = u32_at(block, o + 6)?;
                    o += 10;
                    let mut players = Vec::new();
                    for _ in 0..n.min(8) {
                        let int = |at: usize| u32_at(block, at).map(|v| v as i32);
                        players.push(json!({
                            "p": int(o)?, "rank": int(o + 4)?, "rating": int(o + 8)?,
                        }));
                        o += 12;
                    }
                    boards.push(json!({ "id": board, "players": players }));
                }
                out["leaderboards"] = json!(boards);
            }
            _ => {}
        }
    }
    Some(out)
}

/// A cursor over one command's bytes; every read is `None` past the end.
struct Cur<'a> {
    b: &'a [u8],
    o: usize,
}

impl Cur<'_> {
    fn take(&mut self, n: usize) -> Option<&[u8]> {
        let s = self.b.get(self.o..self.o + n)?;
        self.o += n;
        Some(s)
    }
    fn skip(&mut self, n: usize) -> Option<()> {
        self.take(n).map(|_| ())
    }
    fn u8(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }
    fn i16(&mut self) -> Option<i16> {
        Some(i16::from_le_bytes(self.take(2)?.try_into().ok()?))
    }
    fn u16(&mut self) -> Option<u16> {
        Some(u16::from_le_bytes(self.take(2)?.try_into().ok()?))
    }
    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
    fn i32(&mut self) -> Option<i32> {
        self.u32().map(|v| v as i32)
    }
    fn f32(&mut self) -> Option<f64> {
        Some(round(f32::from_le_bytes(self.take(4)?.try_into().ok()?)))
    }
    /// `n` object ids; a count that is not one (-1: the last selection) is none.
    fn ids(&mut self, n: i64) -> Option<Vec<u32>> {
        let n = usize::try_from(n).unwrap_or(0);
        if n > 4096 {
            return None;
        }
        (0..n).map(|_| self.u32()).collect()
    }
}

/// One command: `[type u8][player u8][length u16][payload]`.
fn command(data: &[u8]) -> Option<Value> {
    let (id, player) = (*data.first()?, *data.get(1)?);
    let payload = data.get(4..)?;
    let mut op = decode(id, payload)
        .unwrap_or_else(|| json!({ "k": "command", "raw": hex::encode(payload) }));
    op["p"] = json!(player);
    op["id"] = json!(id);
    Some(op)
}

/// The payload of command `id`, by the layouts of build 71094 and later.
/// `None`: too short for its layout, kept raw by the caller.
fn decode(id: u8, payload: &[u8]) -> Option<Value> {
    let mut c = Cur { b: payload, o: 0 };
    Some(match id {
        0 => {
            let (target, x, y, n) = (c.u32()?, c.f32()?, c.f32()?, c.i16()?);
            c.skip(6)?;
            json!({ "k": "order", "target": target, "x": x, "y": y, "units": c.ids(n.into())? })
        }
        1 => {
            let n = c.u32()?;
            json!({ "k": "stop", "units": c.ids(n.into())? })
        }
        3 => {
            c.skip(4)?;
            let (x, y, n) = (c.f32()?, c.f32()?, c.i16()?);
            c.skip(6)?;
            json!({ "k": "move", "x": x, "y": y, "units": c.ids(n.into())? })
        }
        10 => {
            c.skip(4)?;
            let unit = c.u32()?;
            c.skip(4)?;
            c.skip(4)?;
            json!({ "k": "scout", "units": [unit], "x": c.f32()?, "y": c.f32()? })
        }
        11 => json!({ "k": "resign" }),
        18 | 23 => {
            let (n, value) = (c.u32()?, c.u32()?);
            let k = if id == 18 { "stance" } else { "formation" };
            json!({ "k": k, "value": value, "units": c.ids(n.into())? })
        }
        19 | 20 => {
            let (n, target) = (c.u32()?, c.u32()?);
            let k = if id == 19 { "guard" } else { "follow" };
            json!({ "k": k, "target": target, "units": c.ids(n.into())? })
        }
        21 | 33 => {
            let n = c.u32()?;
            c.skip(4)?;
            let x = c.f32()?;
            c.skip(36)?;
            let y = c.f32()?;
            c.skip(36)?;
            let k = if id == 21 { "patrol" } else { "attackMove" };
            json!({ "k": k, "x": x, "y": y, "units": c.ids(n.into())? })
        }
        38 | 43 => {
            let n = c.u32()?;
            let k = if id == 38 { "autoScout" } else { "ability" };
            json!({ "k": k, "units": c.ids(n.into())? })
        }
        41 => json!({ "k": "transform", "units": [c.u32()?] }),
        45 => json!({ "k": "rallyMany", "target": c.i32()?, "x": c.f32()?, "y": c.f32()? }),
        100 => {
            let building = c.u16()?;
            c.skip(6)?;
            json!({ "k": "make", "building": building, "unit": c.i16()? })
        }
        101 => {
            let (building, n, tech) = (c.u32()?, c.i16()?, c.i16()?);
            c.skip(5)?;
            let from = c.ids(n.into()).unwrap_or_else(|| vec![building]);
            json!({ "k": "research", "tech": tech, "from": from })
        }
        102 => {
            let n = c.i16()?;
            c.skip(2)?;
            let (x, y, building) = (c.f32()?, c.f32()?, c.u32()?);
            c.skip(12)?;
            json!({ "k": "build", "building": building, "x": x, "y": y, "units": c.ids(n.into())? })
        }
        103 => {
            let cmd = c.i16()?;
            let mut op = json!({ "k": "game", "command": cmd });
            match cmd {
                0 => {
                    c.skip(2)?;
                    let (_source, target) = (c.i16()?, c.i16()?);
                    c.skip(4)?;
                    op["target"] = json!(target);
                    op["stance"] = json!(c.u8()?);
                }
                1 => {
                    c.skip(6)?;
                    op["speed"] = json!(c.f32()?);
                }
                13 | 14 | 17 | 18 => {
                    c.skip(4)?;
                    op["number"] = json!(c.i16()?);
                }
                _ => {}
            }
            op
        }
        105 => {
            let n = c.u32()?;
            let (x, y, x2, y2) = (c.u16()?, c.u16()?, c.u16()?, c.u16()?);
            let building = c.u32()?;
            c.skip(8)?;
            json!({
                "k": "wall", "building": building, "x": x, "y": y, "x2": x2, "y2": y2,
                "units": c.ids(n.into())?,
            })
        }
        106 | 128 | 114 | 126 => {
            let k = match id {
                106 => "delete",
                128 => "backToWork",
                114 => "gate",
                _ => "dropRelic",
            };
            json!({ "k": k, "units": [c.u32()?] })
        }
        107 => {
            let (n, x, y) = (c.u32()?, c.f32()?, c.f32()?);
            c.skip(4)?;
            json!({ "k": "attackGround", "x": x, "y": y, "units": c.ids(n.into())? })
        }
        110 => {
            let (n, target) = (c.u32()?, c.u32()?);
            c.skip(4)?;
            json!({ "k": "repair", "target": target, "units": c.ids(n.into())? })
        }
        111 => {
            let (n, x, y, target) = (c.u32()?, c.f32()?, c.f32()?, c.i32()?);
            c.skip(4)?;
            json!({ "k": "ungarrison", "x": x, "y": y, "target": target, "units": c.ids(n.into())? })
        }
        115 => {
            c.skip(4)?;
            json!({ "k": "flare", "x": c.f32()?, "y": c.f32()? })
        }
        117 => {
            let (n, target, x, y) = (c.u32()?, c.i32()?, c.f32()?, c.f32()?);
            c.skip(4)?;
            let slot = c.i16()?;
            c.skip(2)?;
            let order = c.i16()?;
            c.skip(2)?;
            json!({
                "k": "special", "order": order, "slot": slot, "target": target, "x": x, "y": y,
                "units": c.ids(n.into())?,
            })
        }
        120 => {
            let n = c.i16()?;
            c.skip(2)?;
            let (x, y, target, kind) = (c.f32()?, c.f32()?, c.i32()?, c.i32()?);
            c.skip(1)?;
            json!({
                "k": "rally", "x": x, "y": y, "target": target, "targetType": kind,
                "from": c.ids(n.into())?,
            })
        }
        122 | 123 => {
            let (resource, amount, market) = (c.i16()?, c.i16()?, c.u32()?);
            let k = if id == 122 { "sell" } else { "buy" };
            // The market trades in hundreds.
            json!({ "k": k, "resource": resource, "amount": i32::from(amount) * 100, "from": [market] })
        }
        127 => json!({ "k": "townBell", "from": [c.u32()?], "on": c.u8()? }),
        129 => {
            let n = c.i16()?;
            c.skip(4)?;
            let (kind, unit, amount) = (c.i16()?, c.i16()?, c.i16()?);
            c.skip(4)?;
            json!({
                "k": "queue", "unit": unit, "amount": amount, "buildingType": kind,
                "from": c.ids(n.into())?,
            })
        }
        196 => {
            let (wood, food, gold, stone) = (c.f32()?, c.f32()?, c.f32()?, c.f32()?);
            c.skip(24)?;
            json!({
                "k": "tribute", "to": c.u8()?, "wood": wood, "food": food, "gold": gold, "stone": stone,
            })
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(v: u32) -> [u8; 4] {
        v.to_le_bytes()
    }

    fn sync(increment: u32) -> Vec<u8> {
        [word(2), word(increment)].concat()
    }

    /// A queue command: one town centre (type 109) makes a villager (83).
    fn queue(player: u8) -> Vec<u8> {
        let mut payload = vec![];
        payload.extend(1i16.to_le_bytes());
        payload.extend([0; 4]);
        payload.extend(109i16.to_le_bytes());
        payload.extend(83i16.to_le_bytes());
        payload.extend(1i16.to_le_bytes());
        payload.extend([0; 4]);
        payload.extend(word(3203));
        let mut data = vec![129, player];
        data.extend((payload.len() as u16).to_le_bytes());
        data.extend(payload);
        let mut op = [word(1), word(data.len() as u32)].concat();
        op.extend(data);
        op.extend(word(0));
        op
    }

    fn chat(text: &str) -> Vec<u8> {
        let mut op = [word(4), word(u32::MAX), word(text.len() as u32)].concat();
        op.extend(text.as_bytes());
        op
    }

    fn start() -> Vec<u8> {
        let mut op = word(5).to_vec();
        op.extend([0; 28]);
        op
    }

    #[test]
    fn a_body_is_read_as_far_as_it_is_written() {
        let whole = [
            start(),
            sync(40),
            queue(1),
            chat("--Villager Created--"),
            sync(40),
            queue(2),
        ]
        .concat();
        // Every cut of the file gives a prefix of the same operations, and
        // reading on from where a pass stopped gives the rest.
        let mut all = Body::default();
        let (n, ops, stop) = all.read(&whole, 100);
        assert_eq!((n, stop), (whole.len(), Stop::More));
        assert_eq!(ops.len(), 3);
        assert_eq!(ops[0]["k"], "queue");
        assert_eq!(
            (ops[0]["unit"].clone(), ops[0]["p"].clone()),
            (json!(83), json!(1))
        );
        assert_eq!(ops[0]["t"], 40);
        assert_eq!(ops[1]["text"], "--Villager Created--");
        assert_eq!(ops[2]["t"], 80);
        for cut in 0..whole.len() {
            let mut b = Body::default();
            let (n1, mut got, stop) = b.read(&whole[..cut], 100);
            assert_eq!(stop, Stop::More, "cut at {cut}");
            assert!(n1 <= cut);
            let (n2, rest, _) = b.read(&whole[n1..], 100 + n1);
            got.extend(rest);
            assert_eq!(n1 + n2, whole.len(), "cut at {cut}");
            assert_eq!(got, ops, "cut at {cut}");
        }
    }

    #[test]
    fn a_checksum_gives_each_players_state() {
        let mut sum = vec![0u8; 360];
        // The second player's block: values 11..22 after the leading zero.
        let at = |i: usize| 4 + i * 4;
        sum[at(1)..at(1) + 4].copy_from_slice(&word(700));
        sum[at(3)..at(3) + 4].copy_from_slice(&word(20));
        sum[at(6)..at(6) + 4].copy_from_slice(&word(12));
        sum[at(8)..at(8) + 4].copy_from_slice(&word(1));
        let body = [sync(500), sum, sync(40)].concat();
        let mut b = Body::default();
        let (_, ops, _) = b.read(&body, 0);
        assert_eq!(ops.len(), 1);
        assert_eq!(ops[0]["k"], "state");
        assert_eq!(ops[0]["players"][0]["resources"], 700);
        assert_eq!(ops[0]["players"][0]["objects"], 12);
        // The last sync waits for the word after it.
        assert_eq!(b.time, 500);
    }

    #[test]
    fn the_end_is_read_backwards_and_only_when_whole() {
        // One block: the world time.
        let mut end = word(6).to_vec();
        end.extend(word(949_692));
        end.extend(word(4));
        end.extend(word(1));
        end.extend(word(1));
        end.extend(word(1));
        end.extend(END_MAGIC);
        let body = [sync(40), queue(1), end].concat();
        let mut b = Body::default();
        let (n, ops, stop) = b.read(&body[..body.len() - 3], 0);
        assert_eq!(stop, Stop::More);
        let (_, rest, stop) = b.read(&body[n..], n);
        assert_eq!(stop, Stop::Ended);
        let all: Vec<Value> = ops.into_iter().chain(rest).collect();
        assert_eq!(all.last().unwrap()["k"], "end");
        assert_eq!(all.last().unwrap()["worldTime"], 949_692);
    }

    #[test]
    fn a_command_of_no_known_layout_is_kept_raw() {
        let op = command(&[250, 2, 2, 0, 0xab, 0xcd]).unwrap();
        assert_eq!(op["k"], "command");
        assert_eq!((op["id"].clone(), op["p"].clone()), (json!(250), json!(2)));
        assert_eq!(op["raw"], "abcd");
    }

    #[test]
    fn nonsense_is_a_lost_place_not_a_wait() {
        let body = [sync(40), word(9).to_vec(), vec![0; 64]].concat();
        let (_, _, stop) = Body::default().read(&body, 5000);
        assert!(matches!(stop, Stop::Lost(_)));
    }

    /// Real recordings, when `AOE_RECS` names a directory of them: each is
    /// read whole and in two halves, and both ways agree.
    #[test]
    fn real_recordings_read_the_same_whole_and_cut() {
        let Ok(dir) = std::env::var("AOE_RECS") else {
            return;
        };
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let file = std::fs::read(entry.path()).unwrap();
            let h = header(&file).unwrap().unwrap();
            let mut whole = Body::default();
            let (n, ops, stop) = whole.read(&file[h.end..], h.end);
            assert_eq!(stop, Stop::Ended, "{:?}", entry.path());
            assert_eq!(n, file.len() - h.end);
            let cut = h.end + (file.len() - h.end) / 2;
            let mut b = Body::default();
            let (n1, mut got, _) = b.read(&file[h.end..cut], h.end);
            let (_, rest, _) = b.read(&file[h.end + n1..], h.end + n1);
            got.extend(rest);
            assert_eq!(got.len(), ops.len());
            assert!(got == ops);
            let mut kinds = std::collections::BTreeMap::<String, usize>::new();
            for op in &ops {
                *kinds
                    .entry(op["k"].as_str().unwrap().to_string())
                    .or_default() += 1;
            }
            let bytes: usize = ops.iter().map(|o| o.to_string().len()).sum();
            println!(
                "{:?}: game {} owner {} humans {} ops {} ({} KB) {}s {:?}",
                entry.file_name(),
                h.game_id,
                h.owner,
                h.other_humans,
                ops.len(),
                bytes / 1024,
                whole.time / 1000,
                kinds
            );
            println!("  summary {} KB", h.summary.to_string().len() / 1024);
        }
    }
}
