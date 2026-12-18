//! `league.now` (`fetchLeagueLiveFn` → `readLive`, core/league/read.ts):
//! every machine that has pushed League frames, the one playing first, from
//! the frames kept here over the copy's `league_latest` (Node's memory over
//! the table it fills itself from), each live game summed by
//! `liveSummary` (lib/league/summary.ts) at Data Dragon's prices.
use super::super::machines::{iso, js_space, s16, with_reader};
use super::super::nodes::{all_rows, locale_cmp, prop, NodeRec};
use super::super::operations::{OpError, Reply};
use super::super::reports::{number, parse, stringify, J};
use super::{vendor, Latest, Screen};

mod game;
pub(in crate::service::web) mod mcp;
use daedalus_queries::release::wire::VendorQuery;
use daedalus_store::history::read::{Field, Reader};
use daedalus_store::history::Table;
pub(super) use game::{game_id, league_match};
use serde_json::value::RawValue;
use std::cmp::Ordering;
use std::collections::HashMap;
use std::path::Path;

/// `LIVE_KEY` and `PHASE_KEYS`, in the object's order.
const LIVE_KEY: &str = "/liveclientdata/allgamedata";
const PHASE_KEYS: [(&str, &str); 13] = [
    ("gameflow", "/lol-gameflow/v1/session"),
    ("champSelect", "/lol-champ-select/v1/session"),
    ("eog", "/lol-end-of-game/v1/eog-stats-block"),
    ("summoner", "/lol-summoner/v1/current-summoner"),
    ("ranked", "/lol-ranked/v1/current-ranked-stats"),
    ("lobby", "/lol-lobby/v2/lobby"),
    ("search", "/lol-matchmaking/v1/search"),
    (
        "history",
        "/lol-match-history/v1/products/lol/current-summoner/matches?begIndex=0&endIndex=19",
    ),
    ("builds", "/system/v1/builds"),
    ("honor", "/lol-honor-v2/v1/profile"),
    (
        "masteryScore",
        "/lol-champion-mastery/v1/local-player/champion-mastery-score",
    ),
    ("region", "/riotclient/region-locale"),
    (
        "challenges",
        "/lol-challenges/v1/summary-player-data/local-player",
    ),
];
const CHAMPIONS: &str = "/lol-champions/v1/owned-champions-minimal";
/// ingest.ts `FRAME_GAMES` and `GAMES_KEPT`.
const FRAME_GAMES: f64 = 3.0;
const GAMES_KEPT: f64 = 200.0;

/// What an item costs in full, by id (`Worth`).
pub(super) type Worth = HashMap<u64, J>;

/// `worthOf()`: Data Dragon's newest list in English; none when the reader
/// gave none, as Node goes on without its catalogue.
pub(super) async fn worth(feeds: Option<&Path>) -> Option<Worth> {
    let text = vendor(
        feeds,
        VendorQuery::League {
            patch: None,
            locale: "en_US".into(),
        },
    )
    .await?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    let mut out = Worth::new();
    for pair in v.get("totals")?.as_array()? {
        let (Some(id), Some(total)) = (pair.get(0)?.as_f64(), pair.get(1)?.as_f64()) else {
            return None;
        };
        out.insert(id.to_bits(), J::Num(total));
    }
    Some(out)
}

// ── liveSummary (lib/league/summary.ts) ─────────────────────────────────────

fn obj(fields: Vec<(&str, J)>) -> J {
    J::Obj(fields.into_iter().map(|(k, v)| (s16(k), v)).collect())
}
fn jstr(s: &str) -> J {
    J::Str(s16(s))
}
const EMPTY: &[(Vec<u16>, J)] = &[];
/// `o(v)`: an object's members, none for anything else.
fn o(v: Option<&J>) -> &[(Vec<u16>, J)] {
    match v {
        Some(J::Obj(f)) => f,
        _ => EMPTY,
    }
}
fn at<'a>(fields: &'a [(Vec<u16>, J)], key: &str) -> Option<&'a J> {
    let key = s16(key);
    // The last of a repeated member, as JSON.parse keeps it.
    fields.iter().rev().find(|(k, _)| *k == key).map(|(_, v)| v)
}
/// `a(v)`.
fn a(v: Option<&J>) -> &[J] {
    match v {
        Some(J::Arr(items)) => items,
        _ => &[],
    }
}
/// `n(v)`: a finite number.
fn n(v: Option<&J>) -> Option<f64> {
    match v {
        Some(J::Num(x)) if x.is_finite() => Some(*x),
        _ => None,
    }
}
/// `s(v)`: a string that is not empty.
fn s(v: Option<&J>) -> Option<&[u16]> {
    match v {
        Some(J::Str(t)) if !t.is_empty() => Some(t),
        _ => None,
    }
}
fn num_or_null(x: Option<f64>) -> J {
    x.map_or(J::Null, J::Num)
}
fn str_or_null(t: Option<&[u16]>) -> J {
    t.map_or(J::Null, |t| J::Str(t.to_vec()))
}

/// A member set by assignment: a repeated key keeps its first place.
fn put(fields: &mut Vec<(Vec<u16>, J)>, key: Vec<u16>, value: J) {
    match fields.iter_mut().find(|(k, _)| *k == key) {
        Some(slot) => slot.1 = value,
        None => fields.push((key, value)),
    }
}

/// A team's kills, item gold and players, as `liveSummary` sums them.
type Team = (f64, f64, Vec<J>);

struct Player {
    riot_id: Vec<u16>,
    team: Vec<u16>,
    kills: f64,
    item_gold: f64,
    value: J,
}

fn player(p: &[(Vec<u16>, J)], worth: Option<&Worth>) -> Player {
    let sc = o(at(p, "scores"));
    let mut item_gold = 0.0;
    let items: Vec<J> = a(at(p, "items"))
        .iter()
        .map(|x| {
            let i = o(Some(x));
            let id = n(at(i, "itemID")).unwrap_or(0.0);
            let count = n(at(i, "count")).unwrap_or(1.0);
            let price = match worth.and_then(|w| w.get(&id.to_bits())) {
                Some(J::Num(t)) => *t,
                _ => n(at(i, "price")).unwrap_or(0.0),
            };
            item_gold += price * count;
            obj(vec![
                ("id", J::Num(id)),
                (
                    "name",
                    J::Str(s(at(i, "displayName")).unwrap_or(&[]).to_vec()),
                ),
                ("count", J::Num(count)),
                ("price", J::Num(price)),
                ("slot", J::Num(n(at(i, "slot")).unwrap_or(0.0))),
            ])
        })
        .collect();
    let sp = o(at(p, "summonerSpells"));
    let spells: Vec<J> = ["summonerSpellOne", "summonerSpellTwo"]
        .iter()
        .filter_map(|k| match at(o(at(sp, k)), "displayName") {
            Some(J::Str(t)) => Some(J::Str(t.clone())),
            _ => None,
        })
        .collect();
    let riot_id = s(at(p, "riotId"))
        .or_else(|| s(at(p, "summonerName")))
        .map_or_else(|| s16("?"), <[u16]>::to_vec);
    let team = s(at(p, "team")).map_or_else(|| s16("?"), <[u16]>::to_vec);
    let kills = n(at(sc, "kills")).unwrap_or(0.0);
    let keystone = s(at(o(at(o(at(p, "runes")), "keystone")), "displayName"));
    let value = obj(vec![
        ("riotId", J::Str(riot_id.clone())),
        (
            "champion",
            J::Str(s(at(p, "championName")).map_or_else(|| s16("?"), <[u16]>::to_vec)),
        ),
        ("team", J::Str(team.clone())),
        ("position", str_or_null(s(at(p, "position")))),
        ("level", num_or_null(n(at(p, "level")))),
        ("kills", J::Num(kills)),
        ("deaths", J::Num(n(at(sc, "deaths")).unwrap_or(0.0))),
        ("assists", J::Num(n(at(sc, "assists")).unwrap_or(0.0))),
        ("cs", J::Num(n(at(sc, "creepScore")).unwrap_or(0.0))),
        ("wardScore", J::Num(n(at(sc, "wardScore")).unwrap_or(0.0))),
        ("isDead", J::Bool(at(p, "isDead") == Some(&J::Bool(true)))),
        ("respawn", num_or_null(n(at(p, "respawnTimer")))),
        ("items", J::Arr(items)),
        ("itemGold", J::Num(item_gold)),
        ("spells", J::Arr(spells)),
        ("keystone", str_or_null(keystone)),
        ("isBot", J::Bool(at(p, "isBot") == Some(&J::Bool(true)))),
    ]);
    Player {
        riot_id,
        team,
        kills,
        item_gold,
        value,
    }
}

/// `liveSummary(body, worth)`: None when the body names no game time.
pub(in crate::service::web) fn live_summary(body: &J, worth: Option<&Worth>) -> Option<J> {
    let b = o(Some(body));
    let gd = o(at(b, "gameData"));
    let time = n(at(gd, "gameTime"))?;
    let ap = o(at(b, "activePlayer"));
    let players: Vec<Player> = a(at(b, "allPlayers"))
        .iter()
        .map(|p| player(o(Some(p)), worth))
        .collect();
    let me = s(at(ap, "riotId")).or_else(|| s(at(ap, "summonerName")));
    // Teams by name, in JavaScript's property order (stringify applies it).
    let mut teams: Vec<(Vec<u16>, Team)> = vec![];
    for p in &players {
        let i = match teams.iter().position(|(k, _)| *k == p.team) {
            Some(i) => i,
            None => {
                teams.push((p.team.clone(), (0.0, 0.0, vec![])));
                teams.len() - 1
            }
        };
        let t = &mut teams[i].1;
        t.0 += p.kills;
        t.1 += p.item_gold;
        t.2.push(p.value.clone());
    }
    let my_team = me
        .and_then(|m| players.iter().find(|p| p.riot_id == m))
        .map_or(J::Null, |p| J::Str(p.team.clone()));
    let stats = J::Obj(o(at(ap, "championStats")).to_vec());
    let events: Vec<J> = a(at(o(at(b, "events")), "Events"))
        .iter()
        .map(|e| {
            let ev = o(Some(e));
            let mut detail = vec![];
            for (k, v) in ev {
                let name = String::from_utf16_lossy(k);
                if !matches!(name.as_str(), "EventID" | "EventName" | "EventTime") {
                    put(&mut detail, k.clone(), v.clone());
                }
            }
            obj(vec![
                ("id", J::Num(n(at(ev, "EventID")).unwrap_or(0.0))),
                (
                    "name",
                    J::Str(s(at(ev, "EventName")).map_or_else(|| s16("?"), <[u16]>::to_vec)),
                ),
                ("time", J::Num(n(at(ev, "EventTime")).unwrap_or(0.0))),
                ("detail", J::Obj(detail)),
            ])
        })
        .collect();
    Some(obj(vec![
        ("gameTime", J::Num(time)),
        ("mode", str_or_null(s(at(gd, "gameMode")))),
        ("map", str_or_null(s(at(gd, "mapName")))),
        (
            "me",
            obj(vec![
                ("riotId", str_or_null(me)),
                ("gold", num_or_null(n(at(ap, "currentGold")))),
                ("level", num_or_null(n(at(ap, "level")))),
                ("stats", stats),
                ("team", my_team),
            ]),
        ),
        (
            "teams",
            J::Obj(
                teams
                    .into_iter()
                    .map(|(k, (kills, gold, players))| {
                        (
                            k,
                            obj(vec![
                                ("kills", J::Num(kills)),
                                ("itemGold", J::Num(gold)),
                                ("players", J::Arr(players)),
                            ]),
                        )
                    })
                    .collect(),
            ),
        ),
        ("events", J::Arr(events)),
    ]))
}

// ── readLive ────────────────────────────────────────────────────────────────

/// `championNames(body)`: id → name, by assignment.
pub(super) fn champion_names(body: Option<&J>) -> J {
    let mut out = vec![];
    for c in a(body) {
        let c = o(Some(c));
        if let (Some(J::Num(id)), Some(J::Str(name))) = (at(c, "id"), at(c, "name")) {
            put(&mut out, s16(&number(*id)), J::Str(name.clone()));
        }
    }
    J::Obj(out)
}

/// The copy's `league_latest` rows and its machines' names.
type Copied = (Vec<(String, Latest)>, HashMap<String, String>);

fn copied(reader: &mut Reader) -> Result<Copied, OpError> {
    let read = reader.read(|view| {
        let mut rows = vec![];
        view.rows(
            Table::LeagueLatest,
            &[
                Field::Json("$.node_id"),
                Field::Json("$.kind"),
                Field::Json("$.key"),
                Field::Json("$.seq"),
                Field::Json("$.at"),
                Field::Json("$.body"),
            ],
            |v| {
                let text = |i: usize| match v[i].as_deref().and_then(parse) {
                    Some(J::Str(s)) => String::from_utf16(&s).ok(),
                    _ => None,
                };
                let bad = || anyhow::anyhow!("league_latest");
                let at = text(4).and_then(|t| iso(&t)).ok_or_else(bad)?;
                let seq = match v[3].as_deref().and_then(parse) {
                    Some(J::Num(n)) => n,
                    _ => return Err(bad()),
                };
                rows.push((
                    text(0).ok_or_else(bad)?,
                    Latest {
                        kind: text(1).ok_or_else(bad)?,
                        key: text(2).ok_or_else(bad)?,
                        seq,
                        at,
                        body: v[5].clone().unwrap_or_else(|| "null".into()),
                    },
                ));
                Ok(())
            },
        )?;
        Ok(rows)
    });
    let rows = match read {
        Ok(Some((_, rows))) => rows,
        _ => return Err(OpError::Failed),
    };
    let mut names = HashMap::new();
    for n in all_rows(reader)? {
        names.insert(n.id.clone(), display_name(&n)?);
    }
    Ok((rows, names))
}

/// `r.policy?.displayName?.trim() || r.hostname` (read.ts `names()`).
pub(super) fn display_name(n: &NodeRec) -> Result<String, OpError> {
    Ok(match prop(Some(&n.policy), "displayName") {
        None | Some(J::Null) => n.hostname.clone(),
        Some(J::Str(d)) => {
            let d = String::from_utf16(d).map_err(|_| OpError::Failed)?;
            match d.trim_matches(js_space) {
                "" => n.hostname.clone(),
                t => t.to_owned(),
            }
        }
        // `displayName?.trim()` of anything else throws.
        Some(_) => return Err(OpError::Failed),
    })
}

/// Every machine's frames: memory's first, then what the copy holds that
/// memory has not (`latest()`'s fill from the table).
fn machines(
    memory: &HashMap<String, Vec<Latest>>,
    copy: Vec<(String, Latest)>,
) -> Vec<(String, Vec<Latest>)> {
    let mut ids: Vec<&String> = memory.keys().collect();
    ids.sort();
    let mut out: Vec<(String, Vec<Latest>)> = ids
        .into_iter()
        .map(|id| (id.clone(), memory[id].clone()))
        .collect();
    for (node, l) in copy {
        let i = match out.iter().position(|(id, _)| *id == node) {
            Some(i) => i,
            None => {
                out.push((node, vec![]));
                out.len() - 1
            }
        };
        let frames = &mut out[i].1;
        if !frames.iter().any(|f| f.kind == l.kind && f.key == l.key) {
            frames.push(l);
        }
    }
    out
}

/// `screenMeta(id, 'game')`, its `window` included.
pub(super) fn screen_meta(s: Option<&Screen>, game: &str, window: bool) -> J {
    match s.filter(|s| s.window == game) {
        None => J::Null,
        Some(s) => {
            let mut f = vec![
                ("at", jstr(&s.at)),
                ("width", J::Num(s.width)),
                ("height", J::Num(s.height)),
            ];
            if window {
                f.push(("window", jstr(&s.window)));
            }
            obj(f)
        }
    }
}

fn machine(
    id: &str,
    name: &str,
    frames: &[Latest],
    screen: Option<&Screen>,
    worth: Option<&Worth>,
) -> Result<(J, bool, String), OpError> {
    let get = |kind: &str, key: &str| frames.iter().find(|f| f.kind == kind && f.key == key);
    let body = |f: &Latest| parse(&f.body).ok_or(OpError::Failed);
    let c = get("client", "");
    let cb = c.map(body).transpose()?.unwrap_or(J::Null);
    let (client, running, client_at) = if cb == J::Null {
        (J::Null, false, String::new())
    } else {
        let cf = o(Some(&cb));
        let text = |k: &str| match at(cf, k) {
            Some(J::Str(t)) => J::Str(t.clone()),
            _ => J::Null,
        };
        let running = at(cf, "running") == Some(&J::Bool(true));
        let errors = match at(cf, "errors") {
            Some(e @ (J::Obj(_) | J::Arr(_))) => e.clone(),
            _ => J::Obj(vec![]),
        };
        let at_ = c.map_or(String::new(), |c| c.at.clone());
        (
            obj(vec![
                ("running", J::Bool(running)),
                ("phase", text("phase")),
                ("tls", text("tls")),
                ("install", text("install")),
                ("errors", errors),
                (
                    "dropped",
                    J::Num(match at(cf, "dropped") {
                        Some(J::Num(x)) => *x,
                        _ => 0.0,
                    }),
                ),
                ("at", jstr(&at_)),
            ]),
            running,
            at_,
        )
    };
    let mut bodies = vec![];
    for (name, key) in PHASE_KEYS {
        if name == "history" {
            continue;
        }
        if let Some(f) = get("lcu", key) {
            let b = body(f)?;
            if b != J::Null {
                bodies.push((s16(name), b));
            }
        }
    }
    let lf = get("live", LIVE_KEY);
    let live_body = lf.map(body).transpose()?.filter(|b| *b != J::Null);
    let (live, live_at) = match (&live_body, lf) {
        (Some(b), Some(f)) => (live_summary(b, worth).unwrap_or(J::Null), jstr(&f.at)),
        _ => (J::Null, J::Null),
    };
    let champions = champion_names(get("lcu", CHAMPIONS).map(body).transpose()?.as_ref());
    let mut keys = vec![];
    for f in frames {
        let b = body(f)?;
        let absent = b == J::Null;
        let bytes = if absent {
            0
        } else {
            stringify(Some(&b)).encode_utf16().count()
        };
        keys.push((f, bytes, absent));
    }
    keys.sort_by(|(a, ..), (b, ..)| {
        locale_cmp(&a.kind, &b.kind).then_with(|| locale_cmp(&a.key, &b.key))
    });
    let keys = keys
        .into_iter()
        .map(|(f, bytes, absent)| {
            obj(vec![
                ("kind", jstr(&f.kind)),
                ("key", jstr(&f.key)),
                ("at", jstr(&f.at)),
                ("seq", J::Num(f.seq)),
                ("bytes", J::Num(bytes as f64)),
                ("absent", J::Bool(absent)),
            ])
        })
        .collect();
    let value = obj(vec![
        ("id", jstr(id)),
        ("name", jstr(name)),
        ("client", client),
        ("bodies", J::Obj(bodies)),
        ("live", live),
        ("liveAt", live_at),
        ("screen", screen_meta(screen, "game", true)),
        ("champions", champions),
        ("keys", J::Arr(keys)),
    ]);
    Ok((value, running, client_at))
}

pub(super) async fn league_now(feeds: Option<&Path>) -> Reply {
    let worth = worth(feeds).await;
    let seen = super::seen().await;
    let (copy, names) = with_reader(copied).await?;
    let mut out = vec![];
    for (id, frames) in machines(&seen.league, copy) {
        let name = names.get(&id).cloned().unwrap_or_else(|| id.clone());
        out.push(machine(
            &id,
            &name,
            &frames,
            seen.screens.get(&id),
            worth.as_ref(),
        )?);
    }
    // Playing first, then the newest client; a stable sort.
    out.sort_by(|a, b| {
        b.1.cmp(&a.1).then_with(|| match locale_cmp(&b.2, &a.2) {
            Ordering::Equal => Ordering::Equal,
            o => o,
        })
    });
    let value = obj(vec![
        ("machines", J::Arr(out.into_iter().map(|m| m.0).collect())),
        (
            "policy",
            obj(vec![
                ("frameGames", J::Num(FRAME_GAMES)),
                ("gamesKept", J::Num(GAMES_KEPT)),
            ]),
        ),
    ]);
    RawValue::from_string(stringify(Some(&value))).map_err(|_| OpError::Failed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_live_game_is_summed_at_full_prices() {
        let body = parse(
            r#"{"activePlayer":{"riotId":"Me#1","currentGold":512.5,"level":7},
            "allPlayers":[
              {"riotId":"Me#1","championName":"Ahri","team":"ORDER","scores":{"kills":2},
               "items":[{"itemID":3020,"displayName":"Boots","count":1,"price":350,"slot":0},
                        {"itemID":2003,"displayName":"Potion","count":2,"price":50,"slot":1}],
               "summonerSpells":{"summonerSpellOne":{"displayName":"Flash"},"summonerSpellTwo":{"displayName":""}}},
              {"summonerName":"Bot","team":"CHAOS","isBot":true,"scores":{"kills":1}}],
            "events":{"Events":[{"EventID":0,"EventName":"GameStart","EventTime":0.05,"Extra":1}]},
            "gameData":{"gameTime":61.2,"gameMode":"CLASSIC","mapName":""}}"#,
        )
        .unwrap();
        let worth: Worth = [(3020f64.to_bits(), J::Num(1100.0))].into_iter().collect();
        let s = stringify(live_summary(&body, Some(&worth)).as_ref());
        assert!(s.contains(r#""price":1100"#), "{s}");
        assert!(s.contains(r#""itemGold":1200"#), "{s}");
        assert!(s.contains(r#""spells":["Flash",""]"#), "{s}");
        assert!(s.contains(r#""map":null"#), "{s}");
        assert!(s.contains(r#""detail":{"Extra":1}"#), "{s}");
        assert!(s.contains(r#""team":"ORDER"}"#), "{s}");
        assert_eq!(live_summary(&parse("{}").unwrap(), None), None);
    }
}
