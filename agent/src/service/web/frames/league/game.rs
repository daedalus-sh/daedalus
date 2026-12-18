//! `readGame` (core/league/read.ts): one kept game from the copy's
//! league_games and league_frames, its live frames replayed through their
//! diffs (lib/league/diff.ts `apply`) into a series of `liveSummary` points,
//! its final scoreboard read from the match history's record
//! (lib/league/board.ts `scoreboard`) with the machine's own row marked.
use super::*;
use crate::service::web::reports::index_key;

/// read.ts `MAX_POINTS`.
const MAX_POINTS: usize = 360;

/// One league_games row's columns `readGame` answers with.
struct Game {
    node: Option<String>,
    started: Option<String>,
    ended: Option<String>,
    summary: J,
    /// champSelect, session, eog, detail, timeline, live.
    bodies: [J; 6],
}
const BODIES: [(&str, &str); 6] = [
    ("champSelect", "$.champ_select"),
    ("session", "$.session"),
    ("eog", "$.eog"),
    ("detail", "$.detail"),
    ("timeline", "$.timeline"),
    ("live", "$.live"),
];

/// A frame of the game: `n`, kind, key, `full`, the body (null when none)
/// and its stored size (`pg_column_size(body)`, the capture's `body_bytes`;
/// null for a frame without a body).
struct Frame {
    n: f64,
    kind: String,
    key: String,
    full: bool,
    body: J,
    bytes: Option<usize>,
}

type Read = (Option<Game>, Vec<Frame>, Vec<(String, Latest)>);

fn read(reader: &mut Reader, id: f64) -> Result<Read, OpError> {
    let read = reader.read(|view| {
        let bad = || anyhow::anyhow!("league_game");
        let json = |t: &Option<String>| t.as_deref().and_then(parse).unwrap_or(J::Null);
        let text = |t: &Option<String>| match t.as_deref().and_then(parse) {
            Some(J::Str(s)) => String::from_utf16(&s).ok(),
            _ => None,
        };
        let time = |t: &Option<String>| -> anyhow::Result<Option<String>> {
            match t.as_deref().and_then(parse) {
                None | Some(J::Null) => Ok(None),
                Some(J::Str(s)) => Ok(Some(
                    String::from_utf16(&s)
                        .ok()
                        .and_then(|s| iso(&s))
                        .ok_or_else(bad)?,
                )),
                Some(_) => Err(bad()),
            }
        };
        let mut fields = vec![
            Field::Json("$.game_id"),
            Field::Json("$.node_id"),
            Field::Json("$.started_at"),
            Field::Json("$.ended_at"),
            Field::Json("$.summary"),
        ];
        fields.extend(BODIES.iter().map(|(_, p)| Field::Json(p)));
        let mut game = None;
        view.rows(Table::LeagueGames, &fields, |v| {
            if !matches!(json(&v[0]), J::Num(g) if g == id) {
                return Ok(());
            }
            game = Some(Game {
                node: text(&v[1]),
                started: time(&v[2])?,
                ended: time(&v[3])?,
                summary: json(&v[4]),
                bodies: std::array::from_fn(|i| json(&v[5 + i])),
            });
            Ok(())
        })?;
        let mut frames = vec![];
        if game.is_some() {
            view.rows(
                Table::LeagueFrames,
                &[
                    Field::Json("$.game_id"),
                    Field::Json("$.n"),
                    Field::Json("$.kind"),
                    Field::Json("$.key"),
                    Field::Json("$.full"),
                    Field::Json("$.body"),
                    Field::Json("$.body_bytes"),
                ],
                |v| {
                    if !matches!(json(&v[0]), J::Num(g) if g == id) {
                        return Ok(());
                    }
                    let J::Num(n) = json(&v[1]) else {
                        return Err(bad());
                    };
                    let body = json(&v[5]);
                    frames.push(Frame {
                        n,
                        kind: text(&v[2]).ok_or_else(bad)?,
                        key: text(&v[3]).ok_or_else(bad)?,
                        full: json(&v[4]) == J::Bool(true),
                        bytes: match json(&v[6]) {
                            J::Num(b) if b >= 0.0 => Some(b as usize),
                            _ => None,
                        },
                        body,
                    });
                    Ok(())
                },
            )?;
        }
        Ok((game, frames))
    });
    let (game, mut frames) = match read {
        Ok(Some((_, r))) => r,
        _ => return Err(OpError::Failed),
    };
    frames.sort_by(|a, b| a.n.total_cmp(&b.n));
    // `latest()` for `puuidOf`: only when there is a game to mark.
    let copy = match game {
        Some(_) => copied(reader)?.0,
        None => vec![],
    };
    Ok((game, frames, copy))
}

/// `int`: a safe integer, -0 read as 0.
pub(in super::super) fn game_id(v: &serde_json::Value) -> Option<f64> {
    let x = v.as_f64()?;
    (x.fract() == 0.0 && x.abs() <= 9_007_199_254_740_991.0).then_some(x + 0.0)
}

pub(in super::super) async fn league_match(feeds: Option<&Path>, id: f64) -> Reply {
    let worth = worth(feeds).await;
    let seen = super::super::seen().await;
    let (game, frames, copy) = with_reader(move |r| read(r, id)).await?;
    let Some(g) = game else {
        return RawValue::from_string("null".into()).map_err(|_| OpError::Failed);
    };
    // Replay the live key's frames, each a whole body or a diff of the last.
    let mut points = vec![];
    let mut body = J::Null;
    for f in frames
        .iter()
        .filter(|f| f.kind == "live" && f.key == LIVE_KEY)
    {
        body = if f.full {
            f.body.clone()
        } else {
            apply(body, &f.body)?
        };
        if body == J::Null {
            continue;
        }
        if let Some(s) = live_summary(&body, worth.as_ref()) {
            points.push(point(&s));
        }
    }
    let step = points.len().div_ceil(MAX_POINTS).max(1);
    let last = points.len().saturating_sub(1);
    let series: Vec<J> = points
        .into_iter()
        .enumerate()
        .filter(|(i, _)| i % step == 0 || *i == last)
        .map(|(_, p)| p)
        .collect();
    let [champ_select, session, eog, detail, timeline, live] = g.bodies;
    let last_of = |f: &J| -> J { live_summary(f, worth.as_ref()).unwrap_or(J::Null) };
    let fin = if live == J::Null {
        J::Null
    } else {
        last_of(&live)
    };
    let puuid = g.node.as_ref().and_then(|node| {
        let summoner = PHASE_KEYS.iter().find(|(k, _)| *k == "summoner")?.1;
        let (_, latest) = machines(&seen.league, copy)
            .into_iter()
            .find(|(id, _)| id == node)?;
        let l = latest
            .iter()
            .find(|l| l.kind == "lcu" && l.key == summoner)?;
        match parse(&l.body)? {
            J::Obj(b) => match at(&b, "puuid") {
                Some(J::Str(p)) => Some(p.clone()),
                _ => None,
            },
            _ => None,
        }
    });
    let board = scoreboard(&detail, puuid.as_deref());
    let value = obj(vec![
        ("gameId", J::Num(id)),
        ("summary", g.summary),
        ("startedAt", g.started.map_or(J::Null, |t| jstr(&t))),
        ("endedAt", g.ended.map_or(J::Null, |t| jstr(&t))),
        ("series", J::Arr(series)),
        ("final", fin),
        ("board", board),
        ("keys", J::Arr(keys(&frames))),
        (
            "bodies",
            J::Obj(
                BODIES
                    .iter()
                    .map(|(k, _)| s16(k))
                    .zip([champ_select, session, eog, detail, timeline, live])
                    .collect(),
            ),
        ),
    ]);
    RawValue::from_string(stringify(Some(&value))).map_err(|_| OpError::Failed)
}

/// `frameKeys`: each key's frames and the bytes of their bodies (null when
/// none has one). PostgreSQL groups in no order; these go by kind and key.
fn keys(frames: &[Frame]) -> Vec<J> {
    let mut groups: Vec<((&str, &str), f64, Option<usize>)> = vec![];
    for f in frames {
        let k = (f.kind.as_str(), f.key.as_str());
        let i = match groups.iter().position(|g| g.0 == k) {
            Some(i) => i,
            None => {
                groups.push((k, 0.0, None));
                groups.len() - 1
            }
        };
        groups[i].1 += 1.0;
        if let Some(b) = f.bytes {
            groups[i].2 = Some(groups[i].2.unwrap_or(0) + b);
        }
    }
    groups.sort_by(|a, b| a.0.cmp(&b.0));
    groups
        .into_iter()
        .map(|((kind, key), count, bytes)| {
            obj(vec![
                ("kind", jstr(kind)),
                ("key", jstr(key)),
                ("count", J::Num(count)),
                ("bytes", bytes.map_or(J::Null, |b| J::Num(b as f64))),
            ])
        })
        .collect()
}

/// An object's members in JavaScript's order: array indices first.
fn js_order(fields: &[(Vec<u16>, J)]) -> Vec<&(Vec<u16>, J)> {
    let mut indices: Vec<_> = fields
        .iter()
        .filter_map(|f| index_key(&f.0).map(|n| (n, f)))
        .collect();
    indices.sort_by_key(|(n, _)| *n);
    indices
        .into_iter()
        .map(|(_, f)| f)
        .chain(fields.iter().filter(|f| index_key(&f.0).is_none()))
        .collect()
}

/// One `GamePoint` of a summary.
fn point(s: &J) -> J {
    let J::Obj(s) = s else { return J::Null };
    let teams = js_order(o(at(s, "teams")));
    let players: Vec<&[(Vec<u16>, J)]> = teams
        .iter()
        .flat_map(|(_, t)| a(at(o(Some(t)), "players")).iter().map(|p| o(Some(p))))
        .collect();
    let me = o(at(s, "me"));
    let my_id = at(me, "riotId").cloned().unwrap_or(J::Null);
    let mine = players.iter().find(|p| at(p, "riotId") == Some(&my_id));
    let get = |p: &[(Vec<u16>, J)], k: &str| at(p, k).cloned().unwrap_or(J::Null);
    obj(vec![
        ("t", get(s, "gameTime")),
        (
            "teams",
            J::Obj(
                teams
                    .iter()
                    .map(|(k, t)| {
                        let t = o(Some(t));
                        (
                            k.clone(),
                            obj(vec![
                                ("kills", get(t, "kills")),
                                ("itemGold", get(t, "itemGold")),
                            ]),
                        )
                    })
                    .collect(),
            ),
        ),
        (
            "me",
            obj(vec![
                ("gold", get(me, "gold")),
                ("level", get(me, "level")),
                ("cs", mine.map_or(J::Null, |p| get(p, "cs"))),
            ]),
        ),
        (
            "players",
            J::Arr(
                players
                    .iter()
                    .map(|p| {
                        obj([
                            "champion", "team", "level", "cs", "kills", "deaths", "assists",
                            "itemGold",
                        ]
                        .iter()
                        .map(|k| (*k, get(p, k)))
                        .collect())
                    })
                    .collect(),
            ),
        ),
    ])
}

// ── lib/league/diff.ts `apply` ──────────────────────────────────────────────

/// A path step: an array index or an object key.
enum Step<'a> {
    Index(f64),
    Key(&'a [u16]),
    Other,
}
fn step(k: &J) -> Step<'_> {
    match k {
        J::Num(i) => Step::Index(*i),
        J::Str(s) => Step::Key(s),
        _ => Step::Other,
    }
}
/// The array slot `Object.hasOwn(array, i)` finds.
fn slot(items: &[J], i: f64) -> Option<usize> {
    (i >= 0.0 && i.fract() == 0.0 && i < items.len() as f64).then_some(i as usize)
}

/// `reach(root, path)`: the object or array at `path`, if every step is
/// an own member of its kind (indices into arrays, keys into objects).
fn reach<'a>(root: &'a mut J, path: &[J]) -> Option<&'a mut J> {
    let mut at = root;
    for k in path {
        at = match (at, step(k)) {
            (J::Arr(items), Step::Index(i)) => {
                let i = slot(items, i)?;
                &mut items[i]
            }
            (J::Obj(fields), Step::Key(key)) => {
                // The last of a repeated member, as JSON.parse keeps it.
                &mut fields.iter_mut().rev().find(|(k, _)| k == key)?.1
            }
            _ => return None,
        };
    }
    matches!(at, J::Arr(_) | J::Obj(_)).then_some(at)
}

/// `apply(base, d)`: a diff that is not `{ set: [[path, value]…], del:
/// [path…] }` throws in Node.
fn apply(mut root: J, d: &J) -> Result<J, OpError> {
    let J::Obj(d) = d else {
        return Err(OpError::Failed);
    };
    let (Some(J::Arr(set)), Some(J::Arr(del))) = (at(d, "set"), at(d, "del")) else {
        return Err(OpError::Failed);
    };
    for pair in set {
        let J::Arr(pair) = pair else {
            return Err(OpError::Failed);
        };
        let (Some(J::Arr(path)), value) = (pair.first(), pair.get(1)) else {
            return Err(OpError::Failed);
        };
        // A missing value is `undefined`, which JSON never holds: null.
        let value = value.cloned().unwrap_or(J::Null);
        let Some((last, parent)) = path.split_last() else {
            root = value;
            continue;
        };
        match (reach(&mut root, parent), step(last)) {
            (Some(J::Arr(items)), Step::Index(i)) => {
                if let Some(i) = slot(items, i) {
                    items[i] = value;
                }
            }
            (Some(J::Obj(fields)), Step::Key(key)) => put(fields, key.to_vec(), value),
            _ => {}
        }
    }
    for path in del {
        let J::Arr(path) = path else {
            return Err(OpError::Failed);
        };
        let Some((last, parent)) = path.split_last() else {
            continue;
        };
        if let (Some(J::Obj(fields)), Step::Key(key)) = (reach(&mut root, parent), step(last)) {
            fields.retain(|(k, _)| k != key);
        }
    }
    Ok(root)
}

// ── lib/league/board.ts `scoreboard` ────────────────────────────────────────

/// An object's members.
type Members = [(Vec<u16>, J)];

struct BoardTeam {
    id: f64,
    win: Option<bool>,
    kills: f64,
    gold: f64,
    towers: Option<f64>,
    dragons: Option<f64>,
    barons: Option<f64>,
    players: Vec<(bool, J)>,
}

/// `scoreboard(detail, puuid)`: null when the record has no participants.
fn scoreboard(detail: &J, puuid: Option<&[u16]>) -> J {
    let d = o(Some(detail));
    let parts = a(at(d, "participants"));
    if parts.is_empty() {
        return J::Null;
    }
    let mut who: Vec<(f64, &Members)> = vec![];
    for pi in a(at(d, "participantIdentities")) {
        let pi = o(Some(pi));
        if let Some(id) = n(at(pi, "participantId")) {
            let player = o(at(pi, "player"));
            match who.iter_mut().find(|w| w.0 == id) {
                Some(w) => w.1 = player,
                None => who.push((id, player)),
            }
        }
    }
    let mut teams: Vec<BoardTeam> = vec![];
    let new = |id: f64| BoardTeam {
        id,
        win: None,
        kills: 0.0,
        gold: 0.0,
        towers: None,
        dragons: None,
        barons: None,
        players: vec![],
    };
    for t in a(at(d, "teams")) {
        let t = o(Some(t));
        let Some(id) = n(at(t, "teamId")) else {
            continue;
        };
        let win = match s(at(t, "win")) {
            Some(w) if w == s16("Win") => Some(true),
            Some(w) if w == s16("Fail") => Some(false),
            _ => None,
        };
        let team = BoardTeam {
            win,
            towers: n(at(t, "towerKills")),
            dragons: n(at(t, "dragonKills")),
            barons: n(at(t, "baronKills")),
            ..new(id)
        };
        // Map.set: a repeated id keeps its place, with the newer team.
        match teams.iter_mut().find(|x| x.id == id) {
            Some(x) => *x = team,
            None => teams.push(team),
        }
    }
    for p in parts {
        let p = o(Some(p));
        let st = o(at(p, "stats"));
        let team_id = n(at(p, "teamId")).unwrap_or(0.0);
        let i = match teams.iter().position(|t| t.id == team_id) {
            Some(i) => i,
            None => {
                teams.push(new(team_id));
                teams.len() - 1
            }
        };
        let pid = n(at(p, "participantId")).unwrap_or(-1.0);
        let pl = who.iter().find(|w| w.0 == pid).map_or(EMPTY, |w| w.1);
        let name = match s(at(pl, "gameName")) {
            None => J::Str(s(at(pl, "summonerName")).map_or_else(|| s16("—"), <[u16]>::to_vec)),
            Some(game) => {
                let mut name = game.to_vec();
                name.push(b'#' as u16);
                name.extend_from_slice(s(at(pl, "tagLine")).unwrap_or(&[]));
                J::Str(name)
            }
        };
        let me = puuid.is_some() && s(at(pl, "puuid")) == puuid;
        let num = |k: &str| n(at(st, k)).unwrap_or(0.0);
        let kills = num("kills");
        let gold = num("goldEarned");
        let row = obj(vec![
            ("championId", num_or_null(n(at(p, "championId")))),
            ("name", name),
            ("me", J::Bool(me)),
            ("level", num_or_null(n(at(st, "champLevel")))),
            ("kills", J::Num(kills)),
            ("deaths", J::Num(num("deaths"))),
            ("assists", J::Num(num("assists"))),
            (
                "cs",
                J::Num(num("totalMinionsKilled") + num("neutralMinionsKilled")),
            ),
            ("gold", J::Num(gold)),
            ("damage", J::Num(num("totalDamageDealtToChampions"))),
            ("vision", J::Num(num("visionScore"))),
            (
                "items",
                J::Arr((0..7).map(|i| J::Num(num(&format!("item{i}")))).collect()),
            ),
        ]);
        let team = &mut teams[i];
        if team.win.is_none() {
            if let Some(J::Bool(w)) = at(st, "win") {
                team.win = Some(*w);
            }
        }
        team.kills += kills;
        team.gold += gold;
        team.players.push((me, row));
    }
    // The viewer's team first; a stable sort.
    teams.sort_by_key(|t| !t.players.iter().any(|p| p.0));
    let list = teams
        .into_iter()
        .map(|t| {
            obj(vec![
                ("teamId", J::Num(t.id)),
                ("win", t.win.map_or(J::Null, J::Bool)),
                ("kills", J::Num(t.kills)),
                ("gold", J::Num(t.gold)),
                ("towers", num_or_null(t.towers)),
                ("dragons", num_or_null(t.dragons)),
                ("barons", num_or_null(t.barons)),
                (
                    "players",
                    J::Arr(t.players.into_iter().map(|p| p.1).collect()),
                ),
            ])
        })
        .collect();
    obj(vec![
        ("teams", J::Arr(list)),
        (
            "patch",
            str_or_null(patch_of(s(at(d, "gameVersion"))).as_deref()),
        ),
    ])
}

/// `patchOf`: "16.23.843.1362" → "16.23" (`/^(\d+)\.(\d+)/`).
fn patch_of(version: Option<&[u16]>) -> Option<Vec<u16>> {
    let v = version?;
    let digits = |from: usize| {
        v[from..]
            .iter()
            .take_while(|c| (0x30..=0x39).contains(*c))
            .count()
    };
    let major = digits(0);
    if major == 0 || v.get(major) != Some(&(b'.' as u16)) {
        return None;
    }
    let minor = digits(major + 1);
    (minor > 0).then(|| v[..major + 1 + minor].to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_diff_applies_where_its_path_reaches() {
        let base = parse(r#"{"a":[1,{"b":2}],"c":{"d":1,"e":2}}"#).unwrap();
        let d = parse(
            r#"{"set":[[["a",1,"b"],3],[["a",5],9],[["a","0"],9],[["c","f"],[1]],[["x","y"],1]],
               "del":[["c","d"],["a",0]]}"#,
        )
        .unwrap();
        assert_eq!(
            stringify(Some(&apply(base, &d).unwrap())),
            r#"{"a":[1,{"b":3}],"c":{"e":2,"f":[1]}}"#
        );
        let whole = parse(r#"{"set":[[[],{"z":1}]],"del":[]}"#).unwrap();
        assert_eq!(
            stringify(Some(&apply(J::Null, &whole).unwrap())),
            r#"{"z":1}"#
        );
        assert!(apply(J::Null, &J::Null).is_err());
        assert_eq!(patch_of(Some(&s16("16.23.843.1362"))), Some(s16("16.23")));
        assert_eq!(patch_of(Some(&s16("16."))), None);
    }
}
