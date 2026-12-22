//! core/aoe/ingest.ts: a machine's reader into `aoe_clients`, a game's
//! lobby, batches of operations and status into `aoe_games` and `aoe_ops`,
//! and the list's summary every `SUMMARY_EVERY_MS` and at the end. Every game
//! is kept (decision 13).
use super::reads::{summary_of, Names};
use super::{CLIENTS, GAMES, NAMES, OPS};
use crate::service::web::integrations::*;
use anyhow::{Context as _, Result};

const IN_MEMORY: usize = 4;
const SUMMARY_EVERY_MS: f64 = 15_000.0;

struct Frame {
    kind: String,
    key: String,
    at: String,
    body: J,
}

struct Held {
    key: String,
    lobby: J,
    ops: Vec<J>,
    summarised_at: f64,
}

#[derive(Default)]
pub(super) struct Aoe {
    games: Vec<Held>,
}

fn num(x: f64) -> J {
    J::Num(x)
}
fn member<'a>(v: &'a J, k: &str) -> Option<&'a J> {
    match v {
        J::Obj(f) => at(f, k),
        _ => None,
    }
}

/// `validBatch(first, ops)`: indices strictly rising from `first`, each
/// an integer below 2^31-1.
pub(super) fn valid_batch(first: f64, ops: &[J]) -> bool {
    let index = |op: &J| match member(op, "i") {
        Some(J::Num(i)) if i.fract() == 0.0 => Some(*i),
        _ => None,
    };
    if ops.first().and_then(index) != Some(first) || first < 0.0 || first.fract() != 0.0 {
        return false;
    }
    let mut prior = -1.0;
    for op in ops {
        match index(op) {
            Some(i) if i > prior && i < 2_147_483_647.0 => prior = i,
            _ => return false,
        }
    }
    true
}

fn game_key(key: &str) -> J {
    J::Obj(vec![(s16("key"), J::Str(s16(key)))])
}

impl Keeper for Aoe {
    fn keep(&mut self, t: &mut dyn Tables, id: &str, body: &J, now: f64) -> Result<()> {
        let word = |k: &str| match member(body, k) {
            Some(J::Str(s)) => String::from_utf16_lossy(s),
            _ => String::new(),
        };
        let f = Frame {
            kind: word("kind"),
            key: word("key"),
            at: word("at"),
            body: member(body, "body").cloned().unwrap_or(J::Null),
        };
        let body = match f.body {
            b @ J::Obj(_) => Some(b),
            _ => None,
        };
        if f.kind == "client" {
            let at_ms = date_parse(&f.at).context("a frame's time")?;
            let row = J::Obj(vec![
                (s16("node_id"), J::Str(s16(id))),
                (
                    s16("at"),
                    jsonb::timestamp(at_ms).context("a frame's time")?,
                ),
                (s16("body"), body.unwrap_or(J::Null)),
            ]);
            return t.write(vec![Write::put(CLIENTS, row)]);
        }
        let Some(body) = body.filter(|_| !f.key.is_empty()) else {
            return Ok(());
        };
        let key = f.key;

        match f.kind.as_str() {
            "game" => {
                let mut cols = vec![("node_id", J::Str(s16(id))), ("lobby", body.clone())];
                if let Some(J::Num(s)) = member(&body, "startedAt") {
                    if let Some(ts) = jsonb::timestamp(s * 1000.0) {
                        cols.push(("started_at", ts));
                    }
                }
                put_game(t, &key, cols)?;
                if let Some(g) = self.held(t, &key)? {
                    g.lobby = body;
                }
            }
            "ops" => {
                let first = match member(&body, "first") {
                    Some(J::Num(x)) => *x,
                    _ => return Ok(()),
                };
                let Some(J::Arr(ops)) = member(&body, "ops") else {
                    return Ok(());
                };
                if !valid_batch(first, ops) {
                    return Ok(());
                }
                let ops = ops.clone();
                if t.row(GAMES, &game_key(&key))?.is_none() {
                    put_game(t, &key, vec![("node_id", J::Str(s16(id)))])?;
                }
                let found = self.held(t, &key)?.is_some();
                put_ops(t, &key, first, &ops)?;
                if !found {
                    return Ok(());
                }
                let last = {
                    let g = self.held(t, &key)?.expect("held above");
                    g.ops.last().and_then(|op| match member(op, "i") {
                        Some(J::Num(i)) => Some(*i),
                        _ => None,
                    })
                };
                let reread = if first == 0.0 {
                    None
                } else if last.unwrap_or(-1.0) >= first {
                    Some(ops_of(t, &key)?)
                } else {
                    None
                };
                let g = self.held(t, &key)?.expect("held above");
                match reread {
                    _ if first == 0.0 => g.ops = ops,
                    Some(all) => g.ops = all,
                    None => g.ops.extend(ops),
                }
            }
            "status" => {
                let Some(g) = self.held(t, &key)? else {
                    return Ok(());
                };
                let status = body;
                let flag = |k: &str| member(&status, k) == Some(&J::Bool(true));
                let over = flag("ended") || !flag("live");
                let mut cols = vec![("status", status.clone()), ("ops", num(g.ops.len() as f64))];
                if g.lobby != J::Null && (over || now - g.summarised_at >= SUMMARY_EVERY_MS) {
                    g.summarised_at = now;
                    let names = names(t);
                    let (summary, clock) =
                        summary_of(&g.lobby, &g.ops, &names).context("the game's analysis")?;
                    cols.push(("summary", summary));
                    if over {
                        if let Some(J::Num(started)) = member(&g.lobby, "startedAt") {
                            // The game's own clock runs at its speed.
                            let speed = member(&g.lobby, "settings")
                                .and_then(|s| member(s, "speed"))
                                .map(js_number)
                                .filter(|s| *s != 0.0 && !s.is_nan())
                                .unwrap_or(1.0);
                            if let Some(ts) = jsonb::timestamp(started * 1000.0 + clock / speed) {
                                cols.push(("ended_at", ts));
                            }
                        }
                    }
                }
                put_game(t, &key, cols)?;
            }
            _ => {}
        }
        Ok(())
    }
}

impl Aoe {
    /// `held(key)`: the game from memory or the copy, the newest last.
    fn held(&mut self, t: &mut dyn Tables, key: &str) -> Result<Option<&mut Held>> {
        let g = match self.games.iter().position(|g| g.key == key) {
            Some(i) => self.games.remove(i),
            None => {
                let Some(row) = t.row(GAMES, &game_key(key))? else {
                    return Ok(None);
                };
                Held {
                    key: key.to_owned(),
                    lobby: member(&row, "lobby").cloned().unwrap_or(J::Null),
                    ops: ops_of(t, key)?,
                    summarised_at: 0.0,
                }
            }
        };
        self.games.push(g);
        while self.games.len() > IN_MEMORY {
            self.games.remove(0);
        }
        Ok(self.games.last_mut())
    }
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
fn word(text: Option<&String>) -> Option<String> {
    match json(text) {
        J::Str(s) => String::from_utf16(&s).ok(),
        _ => None,
    }
}

/// A game's operations in order (`opsOf`).
pub(super) fn ops_of(t: &mut dyn Tables, key: &str) -> Result<Vec<J>> {
    let mut rows: Vec<(f64, J)> = t
        .fields(OPS, Some(("$.key", key)), &["$.first", "$.ops"])?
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

/// The `first` of each of a game's batches.
pub(super) fn firsts_of(t: &mut dyn Tables, key: &str) -> Result<Vec<f64>> {
    Ok(t.fields(OPS, Some(("$.key", key)), &["$.first"])?
        .iter()
        .filter_map(|r| float(r[0].as_ref()))
        .collect())
}

/// The names the analysis uses (`names()`).
fn names(t: &mut dyn Tables) -> Names {
    let taught = t
        .fields(NAMES, None, &["$.kind", "$.id", "$.name"])
        .unwrap_or_default()
        .iter()
        .filter_map(|r| {
            let id = number(float(r[1].as_ref())?);
            Some((
                format!("{} {id}", word(r[0].as_ref())?),
                word(r[2].as_ref())?,
            ))
        })
        .collect();
    let tables = t.vendor(super::datasets());
    Names::new(tables, taught)
}

/// `Number(v)` for what a lobby's speed can be.
fn js_number(v: &J) -> f64 {
    match v {
        J::Num(x) => *x,
        J::Bool(b) => f64::from(u8::from(*b)),
        J::Null => 0.0,
        J::Str(s) => {
            let s = String::from_utf16_lossy(s);
            let s = s.trim();
            if s.is_empty() {
                0.0
            } else {
                s.parse().unwrap_or(f64::NAN)
            }
        }
        _ => f64::NAN,
    }
}

/// `putGame(key, cols)`: the row made with `cols` (the table's defaults
/// for the rest), or `cols` and `updated_at` set on the one there.
fn put_game(t: &mut dyn Tables, key: &str, cols: Vec<(&str, J)>) -> Result<()> {
    let mut row = match t.row(GAMES, &game_key(key))? {
        Some(mut row) => {
            set(&mut row, "updated_at", jsonb::now());
            row
        }
        None => J::Obj(vec![
            (s16("key"), J::Str(s16(key))),
            (s16("node_id"), J::Null),
            (s16("started_at"), J::Null),
            (s16("ended_at"), J::Null),
            (s16("updated_at"), jsonb::now()),
            (s16("lobby"), J::Null),
            (s16("status"), J::Null),
            (s16("summary"), J::Obj(vec![])),
            (s16("ops"), num(0.0)),
        ]),
    };
    for (k, v) in cols {
        set(&mut row, k, v);
    }
    t.write(vec![Write::put(GAMES, row)])
}

fn ops_key(key: &str, first: f64) -> J {
    J::Obj(vec![
        (s16("key"), J::Str(s16(key))),
        (s16("first"), num(first)),
    ])
}

/// `putOps`: a batch from 0 replaces what was kept of the game.
fn put_ops(t: &mut dyn Tables, key: &str, first: f64, ops: &[J]) -> Result<()> {
    let mut writes = vec![];
    if first == 0.0 {
        for f in firsts_of(t, key)? {
            writes.push(Write::delete(OPS, ops_key(key, f)));
        }
    }
    writes.push(Write::put(
        OPS,
        J::Obj(vec![
            (s16("key"), J::Str(s16(key))),
            (s16("first"), num(first)),
            (s16("count"), num(ops.len() as f64)),
            (s16("ops"), J::Arr(ops.to_vec())),
        ]),
    ));
    t.write(writes)
}

/// `putName(kind, id, name)`: an empty name forgets it.
pub(super) fn teach(t: &mut dyn Tables, kind: &str, id: f64, name: &str) -> Result<()> {
    let key = J::Obj(vec![(s16("kind"), J::Str(s16(kind))), (s16("id"), num(id))]);
    if name.is_empty() {
        return t.write(vec![Write::delete(NAMES, key)]);
    }
    let row = J::Obj(vec![
        (s16("kind"), J::Str(s16(kind))),
        (s16("id"), num(id)),
        (s16("name"), J::Str(s16(name))),
        (s16("at"), jsonb::now()),
    ]);
    t.write(vec![Write::put(NAMES, row)])
}
