//! The game loop against an in-memory copy: the spelling of the images,
//! the diff, the summary, and League's and AoE's ingest as Node runs them.
use super::super::reports::{parse, J};
use super::*;
use std::collections::BTreeMap;

fn j(text: &str) -> J {
    parse(text).expect("json")
}

#[test]
fn images_are_spelled_as_jsonb_prints_them() {
    assert_eq!(
        jsonb::text(&j(
            r#"{"key":"a","n":1,"body":{"zz":[1,2.5,null],"b":true},"at":"x"}"#
        )),
        r#"{"n": 1, "at": "x", "key": "a", "body": {"b": true, "zz": [1, 2.5, null]}}"#
    );
    assert_eq!(jsonb::numeric("1e+21"), "1000000000000000000000");
    assert_eq!(jsonb::numeric("1.5e-7"), "0.00000015");
    assert_eq!(jsonb::numeric("-2.5e+3"), "-2500");
    assert_eq!(jsonb::text(&j("1e21")), "1000000000000000000000");
    assert_eq!(jsonb::text(&j(r#""a\"\n\u0001é""#)), "\"a\\\"\\n\\u0001é\"");
    assert_eq!(
        jsonb::timestamp_micros(1_766_007_634_123_000).unwrap(),
        "2025-12-17T21:40:34.123+00:00"
    );
    assert_eq!(
        jsonb::timestamp_micros(1_766_007_634_000_000).unwrap(),
        "2025-12-17T21:40:34+00:00"
    );
    assert_eq!(
        jsonb::timestamp(1_766_007_634_120.9),
        Some(J::Str(s16("2025-12-17T21:40:34.12+00:00")))
    );
    // `real`: the float's shortest digits.
    assert_eq!(jsonb::text(&jsonb::real(123.456_789_01)), "123.45679");
    assert_eq!(jsonb::text(&jsonb::real(60.0)), "60");
}

#[test]
fn a_diff_is_what_node_stores() {
    let a = j(r#"{"x":1,"gone":2,"list":[1,2],"same":{"k":1},"2":"a","1":"b"}"#);
    let b = j(r#"{"x":3,"list":[1,5],"same":{"k":1},"new":[9],"2":"a","1":"c"}"#);
    let d = diff::diff(&a, &b);
    assert_eq!(
        jsonb::text(&d.to_j()),
        jsonb::text(&j(
            r#"{"set":[[["1"],"c"],[["x"],3],[["list",1],5],[["new"],[9]]],"del":[["gone"]]}"#
        ))
    );
    assert!(diff::diff(&a, &a).is_empty());
    // Arrays of another length are replaced whole.
    let d = diff::diff(&j("[1]"), &j("[1,2]"));
    assert_eq!(
        jsonb::text(&d.to_j()),
        r#"{"del": [], "set": [[[], [1, 2]]]}"#
    );
}

#[test]
fn the_summary_fills_from_each_source() {
    let eog = j(r#"{"gameId":7,"gameLength":1500,"gameMode":"CLASSIC",
        "queueType":"RANKED_SOLO_5x5","localPlayer":{"championName":"Ahri","championId":103,
        "isWinningTeam":true,"stats":{"CHAMPIONS_KILLED":5,"NUM_DEATHS":2,"ASSISTS":9,
        "MINIONS_KILLED":180,"NEUTRAL_MINIONS_KILLED":12,"GOLD_EARNED":12000}}}"#);
    let s = summary::game_summary(
        &j(r#"{"extra":1}"#),
        summary::Sources {
            eog: Some(&eog),
            ..Default::default()
        },
    );
    assert_eq!(
        jsonb::text(&s),
        jsonb::text(&j(r#"{"champion":"Ahri","championId":103,"mode":"CLASSIC",
            "queue":"RANKED_SOLO_5x5","result":"win","kills":5,"deaths":2,"assists":9,"cs":192,
            "gold":12000,"durationSecs":1500,"startedAt":null,"extra":1}"#))
    );
    let session = j(r#"{"gameData":{"gameId":7,"queue":{"id":420,"gameMode":"CLASSIC"}}}"#);
    let s = summary::game_summary(
        &J::Obj(vec![]),
        summary::Sources {
            session: Some(&session),
            ..Default::default()
        },
    );
    assert_eq!(get(&s, "queue"), j(r#""Ranked Solo/Duo""#));
    assert_eq!(summary::game_id_of(summary::GAMEFLOW, &session), Some(7.0));
    assert_eq!(
        summary::queue_name(Some(9999.0)),
        Some(j(r#""Queue 9999""#))
    );
}

fn get(v: &J, k: &str) -> J {
    match v {
        J::Obj(f) => at(f, k).cloned().unwrap_or(J::Null),
        _ => J::Null,
    }
}

/// The copy as maps of images by key, written as the store would.
#[derive(Default)]
struct Memory {
    tables: BTreeMap<&'static str, BTreeMap<String, J>>,
    writes: usize,
}

fn key_of(table: Table, row: &J) -> String {
    table
        .key_columns()
        .iter()
        .map(|k| jsonb::text(&get(row, k)))
        .collect::<Vec<_>>()
        .join(",")
}

impl Memory {
    fn of(&self, table: Table) -> Vec<&J> {
        self.tables
            .get(table.name())
            .map(|t| t.values().collect())
            .unwrap_or_default()
    }
}

impl Tables for Memory {
    fn row(&mut self, table: Table, key: &J) -> Result<Option<J>> {
        Ok(self
            .tables
            .get(table.name())
            .and_then(|t| t.get(&key_of(table, key)))
            .cloned())
    }
    fn write(&mut self, writes: Vec<Write>) -> Result<()> {
        for w in writes {
            // As the store takes them: each image as jsonb text.
            let row = parse(&jsonb::text(&w.row)).unwrap();
            let t = self.tables.entry(w.table.name()).or_default();
            if w.delete {
                t.remove(&key_of(w.table, &row));
            } else {
                t.insert(key_of(w.table, &row), row);
            }
            self.writes += 1;
        }
        Ok(())
    }
    fn next_frame(&mut self, game: f64) -> Result<f64> {
        Ok(self
            .of(Table::LeagueFrames)
            .iter()
            .filter(|f| get(f, "game_id") == J::Num(game))
            .filter_map(|f| match get(f, "n") {
                J::Num(n) => Some(n),
                _ => None,
            })
            .fold(-1.0, f64::max)
            + 1.0)
    }
    fn frame_exists(&mut self, game: f64, n: f64) -> Result<bool> {
        let key = j(&format!(r#"{{"game_id":{game},"n":{n}}}"#));
        Ok(self.row(Table::LeagueFrames, &key)?.is_some())
    }
    fn league_games(&mut self) -> Result<Vec<(f64, String, f64)>> {
        Ok(self
            .of(Table::LeagueGames)
            .iter()
            .map(|g| {
                let text = |k| match get(g, k) {
                    J::Str(s) => Some(String::from_utf16_lossy(&s)),
                    _ => None,
                };
                let J::Num(id) = get(g, "game_id") else {
                    panic!()
                };
                let J::Num(frames) = get(g, "frames") else {
                    panic!()
                };
                (
                    id,
                    text("started_at")
                        .or(text("updated_at"))
                        .unwrap_or_default(),
                    frames,
                )
            })
            .collect())
    }
    fn league_frame_keys(&mut self) -> Result<Vec<(f64, f64)>> {
        Ok(self
            .of(Table::LeagueFrames)
            .iter()
            .map(|f| match (get(f, "game_id"), get(f, "n")) {
                (J::Num(g), J::Num(n)) => (g, n),
                _ => panic!(),
            })
            .collect())
    }
    fn aoe_ops(&mut self, key: &str) -> Result<Vec<J>> {
        let mut rows: Vec<(f64, J)> = self
            .of(Table::AoeOps)
            .iter()
            .filter(|r| get(r, "key") == J::Str(s16(key)))
            .map(|r| match get(r, "first") {
                J::Num(f) => (f, get(r, "ops")),
                _ => panic!(),
            })
            .collect();
        rows.sort_by(|a, b| a.0.total_cmp(&b.0));
        Ok(rows
            .into_iter()
            .flat_map(|(_, o)| match o {
                J::Arr(i) => i,
                _ => vec![],
            })
            .collect())
    }
    fn aoe_ops_firsts(&mut self, key: &str) -> Result<Vec<f64>> {
        Ok(self
            .of(Table::AoeOps)
            .iter()
            .filter(|r| get(r, "key") == J::Str(s16(key)))
            .filter_map(|r| match get(r, "first") {
                J::Num(f) => Some(f),
                _ => None,
            })
            .collect())
    }
    fn aoe_games(&mut self) -> Result<Vec<(String, String)>> {
        Ok(self
            .of(Table::AoeGames)
            .iter()
            .map(|g| {
                let text = |k| match get(g, k) {
                    J::Str(s) => Some(String::from_utf16_lossy(&s)),
                    _ => None,
                };
                (
                    text("key").unwrap(),
                    text("started_at")
                        .or(text("updated_at"))
                        .unwrap_or_default(),
                )
            })
            .collect())
    }
    fn aoe_names(&mut self) -> Names {
        Names::default()
    }
}

fn league(seq: u32, at: &str, kind: &str, key: &str, body: &str) -> String {
    format!(
        r#"{{"e":"nodes.league","p":{{"id":"0123456789abcdef","frame":{{"seq":{seq},"at":"{at}","kind":"{kind}","key":"{key}","body":{body}}}}}}}"#
    )
}

#[test]
fn a_league_game_is_kept_as_node_keeps_it() -> Result<()> {
    let mut t = Memory::default();
    let mut ingest = Ingest::default();
    let mut now = 1_000_000.0;
    let mut take = |t: &mut Memory, line: String, now: f64| ingest.take(t, &line, now);
    take(
        &mut t,
        league(
            1,
            "2026-12-17T21:00:00Z",
            "client",
            "",
            r#"{"phase":"ChampSelect"}"#,
        ),
        now,
    )?;
    take(
        &mut t,
        league(
            2,
            "2026-12-17T21:00:01Z",
            "lcu",
            summary::CHAMP_SELECT,
            r#"{"gameId":42,"x":1}"#,
        ),
        now,
    )?;
    // The game's row, made at its first naming, and its first frame, full.
    let games = t.of(Table::LeagueGames);
    assert_eq!(games.len(), 1);
    assert_eq!(
        get(games[0], "started_at"),
        j(r#""2026-12-17T21:00:01+00:00""#)
    );
    assert_eq!(get(games[0], "frames"), J::Num(1.0));
    assert_eq!(
        jsonb::text(&get(games[0], "champ_select")),
        jsonb::text(&j(r#"{"gameId":42,"x":1}"#))
    );
    // The same body again is no new frame; a change is a diff.
    take(
        &mut t,
        league(
            3,
            "2026-12-17T21:00:02Z",
            "lcu",
            summary::CHAMP_SELECT,
            r#"{"gameId":42,"x":1}"#,
        ),
        now,
    )?;
    assert_eq!(t.of(Table::LeagueFrames).len(), 1);
    take(
        &mut t,
        league(
            4,
            "2026-12-17T21:00:03Z",
            "lcu",
            summary::CHAMP_SELECT,
            r#"{"gameId":42,"x":2}"#,
        ),
        now,
    )?;
    let frames = t.of(Table::LeagueFrames);
    assert_eq!(frames.len(), 2);
    let second = frames.iter().find(|f| get(f, "n") == J::Num(1.0)).unwrap();
    assert_eq!(get(second, "full"), J::Bool(false));
    assert_eq!(
        jsonb::text(&get(second, "body")),
        r#"{"del": [], "set": [[["x"], 2]]}"#
    );
    // The live game: its time, written into the row at most every ten
    // seconds, and league_latest likewise.
    take(
        &mut t,
        league(
            5,
            "2026-12-17T21:01:00Z",
            "client",
            "",
            r#"{"phase":"InProgress"}"#,
        ),
        now,
    )?;
    let live = r#"{"gameData":{"gameTime":30.5,"gameMode":"CLASSIC"},"activePlayer":{"riotId":"me#1"},
        "allPlayers":[{"riotId":"me#1","championName":"Ahri","team":"ORDER","scores":{"kills":1}}]}"#;
    take(
        &mut t,
        league(
            6,
            "2026-12-17T21:01:30.500Z",
            "live",
            summary::LIVE_KEY,
            live,
        ),
        now,
    )?;
    let row = t
        .row(Table::LeagueGames, &league::key_of_game(42.0))?
        .unwrap();
    assert_eq!(get(&get(&row, "summary"), "champion"), j(r#""Ahri""#));
    assert_eq!(get(&get(&row, "summary"), "durationSecs"), J::Num(31.0));
    assert_eq!(get(&row, "started_at"), j(r#""2026-12-17T21:01:00+00:00""#));
    let frame = t
        .of(Table::LeagueFrames)
        .into_iter()
        .find(|f| get(f, "kind") == j(r#""live""#))
        .cloned()
        .unwrap();
    assert_eq!(get(&frame, "game_time"), J::Num(30.5));
    now += 1_000.0;
    let latest_before = t.writes;
    take(
        &mut t,
        league(7, "2026-12-17T21:01:31Z", "live", summary::LIVE_KEY, live),
        now,
    )?;
    // Within ten seconds: a frame (an empty diff of a key heard: none),
    // no league_latest row, no live column.
    assert_eq!(t.writes, latest_before);
    // The end: the last body is the game's final state.
    take(
        &mut t,
        league(8, "2026-12-17T21:30:00Z", "live", summary::LIVE_KEY, "null"),
        now,
    )?;
    let row = t
        .row(Table::LeagueGames, &league::key_of_game(42.0))?
        .unwrap();
    assert_eq!(get(&row, "ended_at"), j(r#""2026-12-17T21:30:00+00:00""#));
    Ok(())
}

#[test]
fn league_keeps_three_games_of_frames() -> Result<()> {
    let mut t = Memory::default();
    let mut ingest = Ingest::default();
    ingest.take(
        &mut t,
        &league(
            1,
            "2026-12-17T21:00:00Z",
            "client",
            "",
            r#"{"phase":"ChampSelect"}"#,
        ),
        0.0,
    )?;
    for g in 1..=5 {
        ingest.take(
            &mut t,
            &league(
                g,
                &format!("2026-12-17T1{g}:00:00Z"),
                "lcu",
                summary::CHAMP_SELECT,
                &format!(r#"{{"gameId":{g}}}"#),
            ),
            0.0,
        )?;
    }
    // Each switch pruned: frames only for the newest three that had any.
    let mut with: Vec<f64> = t.league_frame_keys()?.into_iter().map(|(g, _)| g).collect();
    with.sort_by(f64::total_cmp);
    with.dedup();
    // (The fifth is pruned for before its own first frame, as in Node.)
    assert_eq!(with, vec![2.0, 3.0, 4.0, 5.0]);
    assert_eq!(t.of(Table::LeagueGames).len(), 5);
    assert_eq!(league::prune(&mut t, 3, 2)?, (1, 3));
    assert_eq!(t.of(Table::LeagueGames).len(), 2);
    Ok(())
}

fn aoe(kind: &str, key: &str, body: &str) -> String {
    format!(
        r#"{{"e":"nodes.aoe","p":{{"id":"0123456789abcdef","frame":{{"at":"2026-12-17T21:40:34Z","kind":"{kind}","key":"{key}","body":{body}}}}}}}"#
    )
}

#[test]
fn aoe_batches_replace_from_zero_and_names_are_taught() -> Result<()> {
    let mut t = Memory::default();
    let mut ingest = Ingest::default();
    ingest.take(&mut t, &aoe("client", "", r#"{"dir":"x"}"#), 0.0)?;
    assert_eq!(t.of(Table::AoeClients).len(), 1);
    ingest.take(
        &mut t,
        &aoe("ops", "g1", r#"{"first":0,"ops":[{"i":0},{"i":1}]}"#),
        0.0,
    )?;
    ingest.take(
        &mut t,
        &aoe("ops", "g1", r#"{"first":2,"ops":[{"i":2},{"i":5}]}"#),
        0.0,
    )?;
    assert_eq!(t.aoe_ops("g1")?.len(), 4);
    // Invalid batches change nothing.
    ingest.take(
        &mut t,
        &aoe("ops", "g1", r#"{"first":6,"ops":[{"i":7}]}"#),
        0.0,
    )?;
    ingest.take(
        &mut t,
        &aoe("ops", "g1", r#"{"first":6,"ops":[{"i":6},{"i":6}]}"#),
        0.0,
    )?;
    assert_eq!(t.aoe_ops("g1")?.len(), 4);
    // The game again from 0, in other batches: nothing stale stays.
    ingest.take(
        &mut t,
        &aoe("ops", "g1", r#"{"first":0,"ops":[{"i":0}]}"#),
        0.0,
    )?;
    assert_eq!(t.aoe_ops_firsts("g1")?, vec![0.0]);
    assert_eq!(
        get(t.of(Table::AoeGames)[0], "node_id"),
        j(r#""0123456789abcdef""#)
    );
    // A status without a lobby: the count, no summary.
    ingest.take(
        &mut t,
        &aoe("status", "g1", r#"{"live":true,"ended":false}"#),
        0.0,
    )?;
    assert_eq!(get(t.of(Table::AoeGames)[0], "ops"), J::Num(1.0));
    aoe::teach(&mut t, "tech", 906.0, "Thing")?;
    assert_eq!(get(t.of(Table::AoeNames)[0], "name"), j(r#""Thing""#));
    aoe::teach(&mut t, "tech", 906.0, "")?;
    assert!(t.of(Table::AoeNames).is_empty());
    assert!(aoe::valid_batch(3.0, &[j(r#"{"i":3}"#), j(r#"{"i":9}"#)]));
    assert!(!aoe::valid_batch(3.0, &[j(r#"{"i":4}"#)]));
    Ok(())
}
