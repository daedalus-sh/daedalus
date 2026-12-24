//! `league.history` (`readGames`, core/league/read.ts): the kept games, the
//! newest first, each named by the champion lists the machines sent and Riot's own, and
//! what the three tables take.
use super::reads::Known;
use super::{FRAMES, GAMES, LATEST};
use crate::service::web::integrations::*;
use daedalus_store::history::read::{Field, Reader};
use serde_json::value::RawValue;

/// `readGames`'s default: the newest fifty.
const LISTED: usize = 50;
/// The champion list whose names fill a game named by id alone.
const CHAMPIONS: &str = "/lol-champions/v1/owned-champions-minimal";

/// A JavaScript object built by assignment: integer-index keys iterate
/// first, ascending, the rest in insertion order.
struct JsObject(Vec<(String, String)>);
impl JsObject {
    fn set(&mut self, key: String, value: String) {
        match self.0.iter_mut().find(|(k, _)| *k == key) {
            Some(slot) => slot.1 = value,
            None => self.0.push((key, value)),
        }
    }
    fn get(&self, key: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }
    fn entries(&self) -> impl Iterator<Item = &(String, String)> {
        let index = |k: &str| {
            k.parse::<u32>()
                .ok()
                .filter(|n| *n != u32::MAX && n.to_string() == k)
        };
        let mut indices: Vec<_> = self
            .0
            .iter()
            .filter_map(|e| index(&e.0).map(|n| (n, e)))
            .collect();
        indices.sort_by_key(|(n, _)| *n);
        indices
            .into_iter()
            .map(|(_, e)| e)
            .chain(self.0.iter().filter(move |e| index(&e.0).is_none()))
    }
}

/// `String(v)` for what a property lookup does with a key.
fn property_key(v: &J) -> Option<String> {
    match v {
        J::Num(n) => Some(number(*n)),
        J::Str(s) => String::from_utf16(s).ok(),
        J::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}
fn timestamp(field: &Option<String>) -> Result<Option<String>, OpError> {
    match field.as_deref().map(parse) {
        None | Some(Some(J::Null)) => Ok(None),
        Some(Some(J::Str(s))) => String::from_utf16(&s)
            .ok()
            .as_deref()
            .and_then(iso)
            .map(Some)
            .ok_or(OpError::Failed),
        Some(_) => Err(OpError::Failed),
    }
}

pub(super) async fn listed(known: Known) -> Reply {
    up_to(LISTED, known).await
}

/// `readGames(limit)`: the tools read 200 where the page reads 50.
pub(super) async fn up_to(limit: usize, known: Known) -> Reply {
    with_reader(move |r| read(r, limit, known)).await
}

fn read(reader: &mut Reader, limit: usize, known: Known) -> Reply {
    struct Row {
        at: i64,
        game_id: J,
        started: Option<String>,
        ended: Option<String>,
        summary: Vec<(Vec<u16>, J)>,
        frames: J,
        has: [bool; 3],
    }
    let read = reader.read(|view| {
        let mut games: Vec<Row> = vec![];
        let fail = || anyhow::anyhow!("league_games");
        view.rows(
            GAMES,
            &[
                Field::Json("$.game_id"),
                Field::Json("$.started_at"),
                Field::Json("$.ended_at"),
                Field::Json("$.updated_at"),
                Field::Json("$.summary"),
                Field::Json("$.frames"),
                Field::Present("$.detail"),
                Field::Present("$.timeline"),
                Field::Present("$.eog"),
            ],
            |v| {
                let text = |i: usize| match v[i].as_deref().map(parse) {
                    Some(Some(J::Str(s))) => String::from_utf16(&s).ok(),
                    _ => None,
                };
                // coalesce(started_at, updated_at): the order of the list.
                let at = text(1)
                    .or_else(|| text(3))
                    .as_deref()
                    .and_then(micros)
                    .ok_or_else(fail)?;
                let Some(J::Obj(summary)) = v[4].as_deref().and_then(parse) else {
                    return Err(fail());
                };
                games.push(Row {
                    at,
                    game_id: v[0].as_deref().and_then(parse).ok_or_else(fail)?,
                    started: timestamp(&v[1]).map_err(|_| fail())?,
                    ended: timestamp(&v[2]).map_err(|_| fail())?,
                    summary,
                    frames: v[5].as_deref().and_then(parse).ok_or_else(fail)?,
                    has: [v[6].is_some(), v[7].is_some(), v[8].is_some()],
                });
                Ok(())
            },
        )?;
        // championNames over every machine's newest champion list, merged
        // in the order the machines come (Object.assign).
        let mut names = JsObject(known);
        view.rows(
            LATEST,
            &[
                Field::Json("$.kind"),
                Field::Json("$.key"),
                Field::Json("$.body"),
            ],
            |v| {
                let is = |i: usize, want: &str| {
                    matches!(v[i].as_deref().map(parse), Some(Some(J::Str(s))) if s == s16(want))
                };
                if !(is(0, "lcu") && is(1, CHAMPIONS)) {
                    return Ok(());
                }
                if let Some(J::Arr(items)) = v[2].as_deref().and_then(parse) {
                    for item in &items {
                        // `c.id` on null throws in Node: a failed read.
                        let J::Obj(c) = item else {
                            if matches!(item, J::Null) {
                                return Err(fail());
                            }
                            continue;
                        };
                        if let (Some(J::Num(id)), Some(J::Str(name))) =
                            (member(c, "id"), member(c, "name"))
                        {
                            names.set(
                                number(*id),
                                String::from_utf16(name).map_err(|_| fail())?,
                            );
                        }
                    }
                }
                Ok(())
            },
        )?;
        let mut storage = vec![];
        for table in [LATEST, GAMES, FRAMES] {
            let (rows, bytes) = view.size(table)?;
            storage.push((table.name(), bytes, rows));
        }
        Ok((games, names, storage))
    });
    let Ok(Some((mut games, names, storage))) = read else {
        return Err(OpError::Failed);
    };
    // The lowest id for a name: special modes add copies (Warwick 60019).
    let mut ids: Vec<(&str, f64)> = vec![];
    for (k, v) in names.entries() {
        if !ids.iter().any(|(name, _)| *name == v.as_str()) {
            ids.push((v.as_str(), k.parse().map_err(|_| OpError::Failed)?));
        }
    }
    games.sort_by_key(|g| std::cmp::Reverse(g.at));
    games.truncate(limit);
    let key = |k: &str| (s16(k), J::Null);
    let text = |s: &Option<String>| s.as_deref().map_or(J::Null, |s| J::Str(s16(s)));
    let list = games
        .into_iter()
        .map(|mut g| {
            let id = member(&g.summary, "championId")
                .cloned()
                .filter(|v| !matches!(v, J::Null));
            let champion = member(&g.summary, "champion")
                .cloned()
                .filter(|v| !matches!(v, J::Null));
            let name = champion.clone().unwrap_or_else(|| {
                id.as_ref()
                    .and_then(property_key)
                    .and_then(|k| names.get(&k))
                    .map_or(J::Null, |n| J::Str(s16(n)))
            });
            let found = id.unwrap_or_else(|| match &champion {
                Some(J::Str(c)) => ids
                    .iter()
                    .find(|(n, _)| s16(n) == *c)
                    .map_or(J::Null, |(_, k)| J::Num(*k)),
                _ => J::Null,
            });
            assign(&mut g.summary, "champion", name);
            assign(&mut g.summary, "championId", found);
            let mut fields = vec![
                key("gameId"),
                key("startedAt"),
                key("endedAt"),
                key("summary"),
                key("frames"),
                key("has"),
            ];
            fields[0].1 = g.game_id;
            fields[1].1 = text(&g.started);
            fields[2].1 = text(&g.ended);
            fields[3].1 = J::Obj(g.summary);
            fields[4].1 = g.frames;
            fields[5].1 = J::Obj(
                ["detail", "timeline", "eog"]
                    .iter()
                    .zip(g.has)
                    .map(|(k, b)| (s16(k), J::Bool(b)))
                    .collect(),
            );
            J::Obj(fields)
        })
        .collect();
    let storage = storage
        .into_iter()
        .map(|(table, bytes, rows)| {
            J::Obj(vec![
                (s16("table"), J::Str(s16(table))),
                (s16("bytes"), J::Num(bytes as f64)),
                (s16("rows"), J::Num(rows as f64)),
            ])
        })
        .collect();
    let value = J::Obj(vec![
        (s16("games"), J::Arr(list)),
        (s16("storage"), J::Arr(storage)),
    ]);
    RawValue::from_string(stringify(Some(&value))).map_err(|_| OpError::Failed)
}
