//! 6.3.4, dormant: the game loop once Rust owns the machines. Node's
//! ingests of the League and Age of Empires frames (core/league/ingest.ts,
//! core/aoe/ingest.ts) as one thread on the bus, writing the controller's
//! copy of the seven game tables (store history/own.rs `write_games`),
//! whose journal the machines owner sends on to Postgres
//! (decisions/exec/mirror/games.rs). While Node owns the family, or the
//! family is paused mid-handoff, a frame is left to Node and the memory of
//! the games is dropped, so the first frame after a handoff starts afresh
//! from the copy as Node would after a restart.
//!
//! Started only while the machines switch is set
//! (`DAEDALUS_MACHINES_OWNER`); without it nothing runs.
mod aoe;
mod diff;
pub(super) mod jsonb;
mod league;
mod stored;
mod summary;
#[cfg(test)]
mod tests;

use super::frames::{aoe_names, Names};
use super::reports::{number, parse, J};
use crate::ipc::rpc::Events;
use anyhow::{Context, Result};
use daedalus_store::history::{Change, Table};
use daedalus_store::ownership::{Executor, Fence};
use daedalus_store::Store;
use std::path::PathBuf;

pub(super) fn s16(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

/// A member, the last of a repeated one as JSON.parse keeps it.
pub(super) fn at<'a>(fields: &'a [(Vec<u16>, J)], key: &str) -> Option<&'a J> {
    let key = s16(key);
    fields.iter().rev().find(|(k, _)| *k == key).map(|(_, v)| v)
}

/// A column set on a row image.
pub(super) fn set(row: &mut J, key: &str, value: J) {
    let J::Obj(fields) = row else { return };
    let key = s16(key);
    match fields.iter_mut().find(|(k, _)| *k == key) {
        Some(slot) => slot.1 = value,
        None => fields.push((key, value)),
    }
}

/// One write of the game loop: a row's whole image, or a key to delete.
pub(super) struct Write {
    table: Table,
    row: J,
    delete: bool,
}

impl Write {
    pub(super) fn put(table: Table, row: J) -> Self {
        Self {
            table,
            row,
            delete: false,
        }
    }
    pub(super) fn delete(table: Table, key: J) -> Self {
        Self {
            table,
            row: key,
            delete: true,
        }
    }
}

/// What the ingests read and write of the game tables.
pub(super) trait Tables {
    /// A row by its key.
    fn row(&mut self, table: Table, key: &J) -> Result<Option<J>>;
    /// Writes, in order, as one transaction.
    fn write(&mut self, writes: Vec<Write>) -> Result<()>;
    /// `nextFrame(gameId)`: one past the game's last frame number.
    fn next_frame(&mut self, game: f64) -> Result<f64>;
    fn frame_exists(&mut self, game: f64, n: f64) -> Result<bool>;
    /// Every League game: id, `coalesce(started_at, updated_at)`, frames.
    fn league_games(&mut self) -> Result<Vec<(f64, String, f64)>>;
    /// Every League frame's key.
    fn league_frame_keys(&mut self) -> Result<Vec<(f64, f64)>>;
    /// An AoE game's operations in order (`opsOf`).
    fn aoe_ops(&mut self, key: &str) -> Result<Vec<J>>;
    /// The `first` of each of an AoE game's batches.
    fn aoe_ops_firsts(&mut self, key: &str) -> Result<Vec<f64>>;
    /// Every AoE game: key, `coalesce(started_at, updated_at)`.
    fn aoe_games(&mut self) -> Result<Vec<(String, String)>>;
    /// The names the analysis uses (`names()`).
    fn aoe_names(&mut self) -> Names;
}

/// The copy, written under the Rust owner's fence.
pub(super) struct Copy<'a> {
    pub store: &'a mut Store,
    pub fence: Fence<'a>,
    pub feeds: Option<PathBuf>,
}

fn json(text: Option<&String>) -> J {
    text.and_then(|t| parse(t)).unwrap_or(J::Null)
}
fn float(text: Option<&String>) -> Option<f64> {
    match json(text) {
        J::Num(x) => Some(x),
        _ => None,
    }
}
fn string(text: Option<&String>) -> Option<String> {
    match json(text) {
        J::Str(s) => String::from_utf16(&s).ok(),
        _ => None,
    }
}
fn order(started: Option<&String>, updated: Option<&String>) -> String {
    string(started)
        .or_else(|| string(updated))
        .unwrap_or_default()
}

impl Tables for Copy<'_> {
    fn row(&mut self, table: Table, key: &J) -> Result<Option<J>> {
        let image = self.store.game_row(table, &jsonb::text(key))?;
        image
            .map(|t| parse(&t).context("a row of the copy"))
            .transpose()
    }
    fn write(&mut self, writes: Vec<Write>) -> Result<()> {
        let texts: Vec<(Table, String, bool)> = writes
            .into_iter()
            .map(|w| (w.table, jsonb::text(&w.row), w.delete))
            .collect();
        let changes: Vec<Change<'_>> = texts
            .iter()
            .map(|(table, json, delete)| Change {
                table: *table,
                json,
                delete: *delete,
            })
            .collect();
        self.store.write_games(self.fence, &changes)
    }
    fn next_frame(&mut self, game: f64) -> Result<f64> {
        let rows = self
            .store
            .game_fields(Table::LeagueFrames, None, &["$.game_id", "$.n"])?;
        let mut last = -1.0f64;
        for r in &rows {
            if float(r[0].as_ref()) == Some(game) {
                last = last.max(float(r[1].as_ref()).unwrap_or(-1.0));
            }
        }
        Ok(last + 1.0)
    }
    fn frame_exists(&mut self, game: f64, n: f64) -> Result<bool> {
        let key = J::Obj(vec![(s16("game_id"), J::Num(game)), (s16("n"), J::Num(n))]);
        Ok(self
            .store
            .game_row(Table::LeagueFrames, &jsonb::text(&key))?
            .is_some())
    }
    fn league_games(&mut self) -> Result<Vec<(f64, String, f64)>> {
        let rows = self.store.game_fields(
            Table::LeagueGames,
            None,
            &["$.game_id", "$.started_at", "$.updated_at", "$.frames"],
        )?;
        rows.iter()
            .map(|r| {
                Ok((
                    float(r[0].as_ref()).context("a game without its id")?,
                    order(r[1].as_ref(), r[2].as_ref()),
                    float(r[3].as_ref()).unwrap_or(0.0),
                ))
            })
            .collect()
    }
    fn league_frame_keys(&mut self) -> Result<Vec<(f64, f64)>> {
        let rows = self
            .store
            .game_fields(Table::LeagueFrames, None, &["$.game_id", "$.n"])?;
        rows.iter()
            .map(|r| {
                Ok((
                    float(r[0].as_ref()).context("a frame without its game")?,
                    float(r[1].as_ref()).context("a frame without its number")?,
                ))
            })
            .collect()
    }
    fn aoe_ops(&mut self, key: &str) -> Result<Vec<J>> {
        let mut rows: Vec<(f64, J)> = self
            .store
            .game_fields(Table::AoeOps, Some(("$.key", key)), &["$.first", "$.ops"])?
            .iter()
            .map(|r| (float(r[0].as_ref()).unwrap_or(0.0), json(r[1].as_ref())))
            .collect();
        rows.sort_by(|a, b| a.0.total_cmp(&b.0));
        Ok(rows
            .into_iter()
            .flat_map(|(_, ops)| match ops {
                J::Arr(items) => items,
                _ => vec![],
            })
            .collect())
    }
    fn aoe_ops_firsts(&mut self, key: &str) -> Result<Vec<f64>> {
        Ok(self
            .store
            .game_fields(Table::AoeOps, Some(("$.key", key)), &["$.first"])?
            .iter()
            .filter_map(|r| float(r[0].as_ref()))
            .collect())
    }
    fn aoe_games(&mut self) -> Result<Vec<(String, String)>> {
        let rows = self.store.game_fields(
            Table::AoeGames,
            None,
            &["$.key", "$.started_at", "$.updated_at"],
        )?;
        rows.iter()
            .map(|r| {
                Ok((
                    string(r[0].as_ref()).context("a game without its key")?,
                    order(r[1].as_ref(), r[2].as_ref()),
                ))
            })
            .collect()
    }
    fn aoe_names(&mut self) -> Names {
        let taught: Vec<(String, String)> = self
            .store
            .game_fields(Table::AoeNames, None, &["$.kind", "$.id", "$.name"])
            .unwrap_or_default()
            .iter()
            .filter_map(|r| {
                Some((
                    format!(
                        "{} {}",
                        string(r[0].as_ref())?,
                        number(float(r[1].as_ref())?)
                    ),
                    string(r[2].as_ref())?,
                ))
            })
            .collect();
        let feeds = self.feeds.clone();
        // The datasets come from the feed reader, asked on a runtime of
        // this thread's own.
        match tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        {
            Ok(rt) => rt.block_on(aoe_names(feeds.as_deref(), taught)),
            Err(_) => Names::default(),
        }
    }
}

/// The ingests' memory; dropped whenever Rust stops owning the games.
#[derive(Default)]
struct Ingest {
    league: league::League,
    aoe: aoe::Aoe,
}

fn millis_now() -> f64 {
    chrono::Utc::now().timestamp_millis() as f64
}

impl Ingest {
    /// One bus line. What is not a game's frame is ignored.
    fn take(&mut self, t: &mut dyn Tables, line: &str, now: f64) -> Result<()> {
        // `JSON.parse`, as Node's client reads the line.
        let Some(J::Obj(v)) = parse(line) else {
            return Ok(());
        };
        let (Some(J::Str(e)), Some(J::Obj(p))) = (at(&v, "e"), at(&v, "p")) else {
            return Ok(());
        };
        let (Some(J::Str(id)), Some(J::Obj(f))) = (at(p, "id"), at(p, "frame")) else {
            return Ok(());
        };
        let id = String::from_utf16_lossy(id);
        let text = |k: &str| match at(f, k) {
            Some(J::Str(s)) => String::from_utf16_lossy(s),
            _ => String::new(),
        };
        let body = at(f, "body").cloned().unwrap_or(J::Null);
        match String::from_utf16_lossy(e).as_str() {
            "nodes.league" => {
                let seq = match at(f, "seq") {
                    Some(J::Num(x)) => *x,
                    _ => return Ok(()),
                };
                let frame = league::Frame {
                    kind: text("kind"),
                    key: text("key"),
                    seq,
                    at: text("at"),
                    body,
                };
                self.league.handle(t, &id, frame, now)
            }
            "nodes.aoe" => {
                let frame = aoe::Frame {
                    kind: text("kind"),
                    key: text("key"),
                    at: text("at"),
                    body,
                };
                self.aoe.handle(t, &id, frame, now)
            }
            _ => Ok(()),
        }
    }
}

/// Whether a bus line is a game's frame, before it is parsed whole.
fn is_game(line: &str) -> bool {
    line.starts_with(r#"{"e":"nodes.league""#) || line.starts_with(r#"{"e":"nodes.aoe""#)
}

/// Called once by the controller beside the frames reader: the game loop's
/// thread, only while the machines switch is set.
pub(in crate::service) fn start(events: &Events) {
    if std::env::var_os("DAEDALUS_MACHINES_OWNER").is_none_or(|v| v.is_empty()) {
        return;
    }
    let Some(file) = std::env::var_os("DAEDALUS_CONTROLLER_STORE").filter(|v| !v.is_empty()) else {
        return;
    };
    let feeds = std::env::var_os("DAEDALUS_FEED_SOCKET").map(PathBuf::from);
    let rx = events.subscribe();
    let spawned = std::thread::Builder::new()
        .name("game-history".into())
        .spawn(move || {
            let mut store: Option<Store> = None;
            let mut ingest = Ingest::default();
            let mut last: Option<String> = None;
            for line in rx {
                if !is_game(&line) {
                    continue;
                }
                let turn = (|| -> Result<()> {
                    if store.is_none() {
                        store = Some(Store::open(std::path::Path::new(&file))?);
                    }
                    let s = store.as_mut().expect("opened above");
                    let Some(owner) = s.machines_owner()? else {
                        ingest = Ingest::default();
                        return Ok(());
                    };
                    if owner.executor != Executor::Rust || owner.paused {
                        ingest = Ingest::default();
                        return Ok(());
                    }
                    let fence = owner.fence();
                    let mut copy = Copy {
                        store: s,
                        fence,
                        feeds: feeds.clone(),
                    };
                    ingest.take(&mut copy, &line, millis_now())
                })();
                match turn {
                    Ok(()) => {
                        if last.take().is_some() {
                            tracing::info!("game history: frames kept again");
                        }
                    }
                    Err(error) => {
                        // A frame not kept, as Node logs one and goes on.
                        let text = format!("{error:#}");
                        if last.as_deref() != Some(&text) {
                            tracing::warn!(error = %text, "game history: a frame was not kept");
                            last = Some(text);
                        }
                    }
                }
            }
        });
    if let Err(err) = spawned {
        tracing::error!(%err, "game history: the writer did not start");
    }
}

/// `putName` under the Rust owner (the `TeachAoeName` step).
pub(in crate::service) fn teach(
    store: &mut Store,
    fence: Fence<'_>,
    kind: &str,
    id: u64,
    name: &str,
) -> Result<()> {
    let mut copy = Copy {
        store,
        fence,
        feeds: None,
    };
    aoe::teach(&mut copy, kind, id as f64, name)
}
