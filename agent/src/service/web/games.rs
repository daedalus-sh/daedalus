//! The game loop: League's ingest (core/league/ingest.ts) and each
//! integration's keeper as one thread on the bus, writing their tables of the
//! controller's store (store history/own.rs `write_games`).
mod diff;
pub(crate) mod jsonb;
mod league;
mod stored;
mod summary;
#[cfg(test)]
pub(crate) mod tests;

use super::integrations::{self, Keeper};
use super::reports::{parse, J};
use crate::ipc::rpc::Events;
use anyhow::{Context, Result};
use daedalus_queries::release::wire::VendorQuery;
use daedalus_store::history::{Change, Table};
use daedalus_store::ownership::machines::FAMILY;
use daedalus_store::Store;
use std::collections::BTreeMap;
use std::path::PathBuf;

pub(crate) fn s16(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

/// A member, the last of a repeated one as JSON.parse keeps it.
pub(crate) fn at<'a>(fields: &'a [(Vec<u16>, J)], key: &str) -> Option<&'a J> {
    let key = s16(key);
    fields.iter().rev().find(|(k, _)| *k == key).map(|(_, v)| v)
}

/// A column set on a row image.
pub(crate) fn set(row: &mut J, key: &str, value: J) {
    let J::Obj(fields) = row else { return };
    let key = s16(key);
    match fields.iter_mut().find(|(k, _)| *k == key) {
        Some(slot) => slot.1 = value,
        None => fields.push((key, value)),
    }
}

/// One write of the game loop: a row's whole image, or a key to delete.
pub(crate) struct Write {
    table: Table,
    row: J,
    delete: bool,
}

impl Write {
    pub(crate) fn put(table: Table, row: J) -> Self {
        Self {
            table,
            row,
            delete: false,
        }
    }
    pub(crate) fn delete(table: Table, key: J) -> Self {
        Self {
            table,
            row: key,
            delete: true,
        }
    }
}

/// Rows of `fields`: each path's text, none where the row has no such member.
pub(crate) type Rows = Vec<Vec<Option<String>>>;

/// What the ingests read and write of the game tables.
pub(crate) trait Tables {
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
    /// The JSON text at each of `paths` of every row of a table, or only of
    /// the rows whose text at `only.0` is `only.1`.
    fn fields(&mut self, table: Table, only: Option<(&str, &str)>, paths: &[&str]) -> Result<Rows>;
    /// The feed reader's answer to one vendor query.
    fn vendor(&mut self, query: VendorQuery) -> Option<String>;
}

/// The store's copy.
pub(crate) struct Copy<'a> {
    pub store: &'a mut Store,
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
        self.store.write_games(&changes)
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
    fn fields(&mut self, table: Table, only: Option<(&str, &str)>, paths: &[&str]) -> Result<Rows> {
        self.store.game_fields(table, only, paths)
    }
    fn vendor(&mut self, query: VendorQuery) -> Option<String> {
        // Asked on a runtime of this thread's own.
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .ok()?;
        rt.block_on(super::frames::vendor(self.feeds.as_deref(), query))
    }
}

/// The ingests' memory; dropped whenever Rust stops owning the games.
#[derive(Default)]
struct Ingest {
    league: league::League,
    /// Each integration's keeper, made at its first message.
    kept: BTreeMap<&'static str, Box<dyn Keeper>>,
    /// `integrations::forgotten` when the keepers were made.
    forgotten: u64,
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
        let Some(J::Str(id)) = at(p, "id") else {
            return Ok(());
        };
        let id = String::from_utf16_lossy(id);
        let e = String::from_utf16_lossy(e);
        if e == "nodes.integration" {
            let (Some(J::Str(named)), Some(body)) = (at(p, "integration"), at(p, "body")) else {
                return Ok(());
            };
            let Some(i) = crate::integrations::find(&String::from_utf16_lossy(named)) else {
                return Ok(());
            };
            let forgotten = integrations::forgotten();
            if self.forgotten != forgotten {
                self.kept.clear();
                self.forgotten = forgotten;
            }
            let keeper = self
                .kept
                .entry(i.id)
                .or_insert_with(|| (i.controller.keeper)());
            return keeper.keep(t, &id, body, now);
        }
        let Some(J::Obj(f)) = at(p, "frame") else {
            return Ok(());
        };
        let text = |k: &str| match at(f, k) {
            Some(J::Str(s)) => String::from_utf16_lossy(s),
            _ => String::new(),
        };
        let body = at(f, "body").cloned().unwrap_or(J::Null);
        match e.as_str() {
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
            _ => Ok(()),
        }
    }
}

/// Whether a bus line is a game's or an integration's, before it is parsed whole.
fn is_game(line: &str) -> bool {
    line.starts_with(r#"{"e":"nodes.league""#) || line.starts_with(r#"{"e":"nodes.integration""#)
}

/// A `settings` row's image, spelled as the app's table gave it.
pub(in crate::service) fn setting_row(key: &str, value: &serde_json::Value) -> Result<String> {
    let at = jsonb::timestamp_micros(chrono::Utc::now().timestamp_micros()).context("the time")?;
    let row = serde_json::json!({"key": key, "value": value, "updated_at": at}).to_string();
    Ok(jsonb::text(
        &parse(&row).context("a setting that is not JSON")?,
    ))
}

/// Called once by the controller beside the frames reader: the game loop's
/// thread.
pub(in crate::service) fn start(events: &Events) {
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
                    if !s.has_family(FAMILY)? {
                        ingest = Ingest::default();
                        return Ok(());
                    }
                    let mut copy = Copy {
                        store: s,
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
