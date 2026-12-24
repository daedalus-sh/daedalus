//! League's ingest against an in-memory copy, as Node ran it, and the
//! recorded reads: the fixtures were recorded from the app, and each is fed
//! as the messages a machine sends now.
use super::heard::MAX_KEYS;
use super::*;
use crate::api::wire::ApiRequest;
use crate::integrations::find;
use anyhow::Result;
use daedalus_queries::release::wire::Request;
use daedalus_store::history::Change;
use serde_json::json;
use std::path::PathBuf;
use std::time::Instant;

const NODE: &str = "0123456789abcdef";

fn j(text: &str) -> J {
    parse(text).expect("json")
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

/// One frame, as its message's body.
fn league(seq: u32, at: &str, kind: &str, key: &str, body: &str) -> J {
    j(&format!(
        r#"{{"seq":{seq},"at":"{at}","kind":"{kind}","key":"{key}","body":{body}}}"#
    ))
}

#[test]
fn a_league_game_is_kept_as_node_keeps_it() -> Result<()> {
    let mut t = Memory::default();
    let mut keeper = (PART.keeper)();
    let mut now = 1_000_000.0;
    let mut take = |t: &mut Memory, frame: J, now: f64| keeper.keep(t, NODE, &frame, now);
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
    let games = t.of(GAMES);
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
    assert_eq!(t.of(FRAMES).len(), 1);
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
    let frames = t.of(FRAMES);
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
    let row = t.row(GAMES, &keep::key_of_game(42.0))?.unwrap();
    assert_eq!(get(&get(&row, "summary"), "champion"), j(r#""Ahri""#));
    assert_eq!(get(&get(&row, "summary"), "durationSecs"), J::Num(31.0));
    assert_eq!(get(&row, "started_at"), j(r#""2026-12-17T21:01:00+00:00""#));
    let frame = t
        .of(FRAMES)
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
    let row = t.row(GAMES, &keep::key_of_game(42.0))?.unwrap();
    assert_eq!(get(&row, "ended_at"), j(r#""2026-12-17T21:30:00+00:00""#));
    Ok(())
}

#[test]
fn league_keeps_three_games_of_frames() -> Result<()> {
    let mut t = Memory::default();
    let mut keeper = (PART.keeper)();
    keeper.keep(
        &mut t,
        NODE,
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
        keeper.keep(
            &mut t,
            NODE,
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
    let mut with: Vec<f64> = keep::frame_keys(&mut t)?
        .into_iter()
        .map(|(g, _)| g)
        .collect();
    with.sort_by(f64::total_cmp);
    with.dedup();
    // (The fifth is pruned for before its own first frame, as in Node.)
    assert_eq!(with, vec![2.0, 3.0, 4.0, 5.0]);
    assert_eq!(t.of(GAMES).len(), 5);
    assert_eq!(keep::prune(&mut t, 3)?, 1);
    // Every game's own row stays (decision 13).
    assert_eq!(t.of(GAMES).len(), 5);
    Ok(())
}

/// The box stops asking the machine mid-game: what it said last becomes the
/// game's end, and nothing says a game or a client runs.
#[test]
fn a_machine_no_longer_read_ends_its_game() -> Result<()> {
    let _one = reset();
    let mut t = Memory::default();
    let mut keeper = (PART.keeper)();
    let live = r#"{"gameData":{"gameTime":30.5,"gameMode":"CLASSIC"}}"#;
    for (kind, key, body) in [
        ("client", "", r#"{"running":true,"phase":"InProgress"}"#),
        ("lcu", summary::CHAMP_SELECT, r#"{"gameId":42}"#),
        ("live", summary::LIVE_KEY, live),
    ] {
        let frame = league(1, "2026-12-17T21:00:00Z", kind, key, body);
        keeper.keep(&mut t, NODE, &frame, 1_000_000.0)?;
        let frame = serde_json::from_str(&stringify(Some(&frame))).unwrap();
        heard::take(NODE, &frame);
    }
    keeper.keep(&mut t, NODE, &J::Null, 1_001_000.0)?;
    heard::take(NODE, &Value::Null);
    let row = t.row(GAMES, &keep::key_of_game(42.0))?.unwrap();
    assert_ne!(get(&row, "ended_at"), J::Null);
    let closed = j(heard::CLOSED);
    for row in t.of(LATEST) {
        let client = get(row, "kind") == j(r#""client""#);
        let want = if client { &closed } else { &J::Null };
        assert_eq!(stringify(Some(&get(row, "running"))), "null");
        let body = get(row, "body");
        assert_eq!(jsonb::text(&body), jsonb::text(want));
    }
    assert_eq!(t.of(LATEST).len(), 3);
    let held = &heard::latest()[NODE];
    assert!(held.len() == 3 && held.iter().all(|l| l.body == heard::gone(&l.kind)));
    Ok(())
}

/// One frame a key, the oldest heard gone first; it outlives the machine
/// and goes when the history is deleted.
#[test]
fn a_key_keeps_its_newest_frame_and_the_keys_are_bounded() {
    let _one = reset();
    let hear = |seq: usize, key: &str, body: &str| {
        let f = json!({"seq": seq, "at": "x", "kind": "lcu", "key": key,
            "body": serde_json::from_str::<Value>(body).unwrap()});
        (PART.heard)(NODE, &f, Instant::now());
    };
    hear(1, "/k", r#"{"b":1,"a":2}"#);
    hear(2, "/k", "null");
    let l = &heard::latest()[NODE];
    assert_eq!((l.len(), l[0].seq, l[0].body.as_str()), (1, 2.0, "null"));
    for i in 0..MAX_KEYS + 2 {
        hear(i, &format!("/k{i}"), "null");
    }
    let l = &heard::latest()[NODE];
    assert_eq!((l.len(), l[0].key.as_str()), (MAX_KEYS, "/k2"));
    (PART.forget)();
    assert!(heard::latest().is_empty());
}

#[test]
fn only_a_reading_of_the_client_or_the_game_is_taken() {
    let check = find("league").unwrap().controller.check;
    let mut f = json!({"seq": 1, "at": "x", "kind": "lcu", "key": "/k", "body": null});
    assert!(check(&f).is_ok());
    f["kind"] = json!("chat");
    assert!(check(&f).is_err());
    f["kind"] = json!("lcu");
    f["key"] = json!("a key");
    assert!(check(&f).is_err());
    assert!(check(&json!({"x": 1})).is_err());
}

// ── the recorded reads ──────────────────────────────────────────────────────

/// A bus line of before (`nodes.league`, `{id, frame}`; a picture's window
/// `game`) as the line of now.
fn line(old: &str) -> String {
    let mut v: Value = serde_json::from_str(old).unwrap();
    if v["e"] == "nodes.screen" && v["p"]["part"]["window"] == "game" {
        v["p"]["part"]["window"] = json!("league");
        return v.to_string();
    }
    if v["e"] != "nodes.league" {
        return old.to_owned();
    }
    json!({"e": "nodes.integration", "p": {
        "id": v["p"]["id"], "integration": "league", "body": v["p"]["frame"],
    }})
    .to_string()
}

fn texts(v: &Value) -> Vec<String> {
    let list = v.as_array().unwrap().iter();
    list.map(|t| t.as_str().unwrap().to_owned()).collect()
}

/// A store holding `rows` and the machines `nodes`.
fn store(name: &str, nodes: &[String], rows: &[(Table, Vec<String>)]) -> PathBuf {
    use crate::controller::decisions::exec::upkeep;
    let dir = std::env::temp_dir().join(format!("league-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("core.sqlite");
    let changes: Vec<Change<'_>> = rows
        .iter()
        .flat_map(|(table, images)| images.iter().map(move |json| (*table, json)))
        .map(|(table, json)| Change {
            table,
            json,
            delete: false,
        })
        .collect();
    let mut store = daedalus_store::Store::open(&file).unwrap();
    let names: Vec<&str> = nodes.iter().map(String::as_str).collect();
    upkeep::registry_for_tests(&mut store, &names).unwrap();
    upkeep::history_for_tests(&mut store, &changes).unwrap();
    file
}

/// fixtures/reads.json: the bus lines, the tables' rows, the item list, and
/// what each read answered.
#[allow(clippy::await_holding_lock)]
#[tokio::test]
async fn the_recorded_games_read_as_they_did() {
    let f: Value = serde_json::from_str(include_str!("fixtures/reads.json")).unwrap();
    let _one = reset();
    let file = store(
        "reads",
        &texts(&f["nodes"]),
        &[
            (LATEST, texts(&f["images"])),
            (GAMES, texts(&f["gameImages"])),
            (FRAMES, texts(&f["frameImages"])),
        ],
    );
    for old in texts(&f["lines"]) {
        feed(&line(&old));
    }
    let nodes = texts(&f["connected"]).into_iter();
    let list = json!({ "nodes": nodes
        .map(|id| json!({ "id": id, "connected": true }))
        .collect::<Vec<_>>() })
    .to_string();
    let items = f["vendor"].as_str().unwrap().to_owned();
    let request = f["requestId"].as_str().unwrap();
    let ctx = Context::configured();
    for case in f["cases"].as_array().unwrap() {
        let (op, name) = (case["op"].as_str().unwrap(), case["name"].as_str().unwrap());
        let (list, items) = (list.clone(), items.clone());
        let fake = Fake {
            answer: Box::new(move |r| match r {
                ApiRequest::NodesList => Ok(RawValue::from_string(list.clone()).unwrap()),
                other => panic!("an unexpected call: {other:?}"),
            }),
            vendor: Box::new(move |r| match r {
                Request::Vendor(q) if *q == datasets(None, "en_US") => Some(items.clone()),
                other => panic!("an unexpected question: {other:?}"),
            }),
            store: file.clone(),
        };
        let mut input = case["input"].clone();
        // The page's picture is every integration's own read now.
        let op = match op {
            "league.screen" => {
                if let Some(o) = input.as_object_mut() {
                    if let Some(game) = o.remove("game") {
                        let ours = game == "game";
                        o.insert(
                            "integration".into(),
                            if ours { json!("league") } else { game },
                        );
                    }
                }
                "integrations.screen"
            }
            op => op,
        };
        let run = handler(op).unwrap();
        let reply = FAKE.scope(fake, run(&ctx, input)).await;
        let Some(before) = case["reply"].as_str() else {
            assert_eq!(reply.unwrap_err(), OpError::Invalid, "{op} {name}");
            continue;
        };
        let reply = reply.unwrap_or_else(|e| panic!("{op} {name}: {e:?}"));
        let now = envelope(request, &reply).unwrap();
        let now = String::from_utf8_lossy(&now);
        if op == "league.match" && same_but_key_sizes(&now, before) {
            continue;
        }
        // The window's name is the integration's id.
        let before = before.replace(r#""window":"game""#, r#""window":"league""#);
        assert_eq!(now, before, "{op} {name}");
    }
    let _ = std::fs::remove_dir_all(file.parent().unwrap());
}

/// `league.match`'s `keys`: how many frames each key of the game has, and
/// their bytes. PostgreSQL grouped them in no order and sized each body as
/// it stored it. Every other byte is compared, and the keys and counts.
fn same_but_key_sizes(now: &str, before: &str) -> bool {
    let split = |text: &str| {
        let mut v = parse(text)?;
        // Only a reply this model writes back as it came is compared.
        if stringify(Some(&v)) != text {
            return None;
        }
        let mut keys = vec![];
        let J::Obj(fields) = &mut v else { return None };
        let (_, J::Obj(value)) = fields.iter_mut().find(|(k, _)| *k == s16("value"))? else {
            return None;
        };
        let (_, J::Arr(items)) = value.iter_mut().find(|(k, _)| *k == s16("keys"))? else {
            return None;
        };
        for item in std::mem::take(items) {
            let J::Obj(m) = item else { return None };
            let names: Vec<String> = m.iter().map(|(k, _)| String::from_utf16_lossy(k)).collect();
            if names != ["kind", "key", "count", "bytes"] {
                return None;
            }
            keys.push(stringify(Some(&J::Arr(
                m[..3].iter().map(|(_, v)| v.clone()).collect(),
            ))));
        }
        keys.sort();
        Some((stringify(Some(&v)), keys))
    };
    let (now, before) = (split(now), split(before));
    now.is_some() && now == before
}

/// fixtures/history.json: the kept games as the app listed them.
#[allow(clippy::await_holding_lock)]
#[tokio::test]
async fn the_kept_games_are_listed_as_they_were() {
    let f: Value = serde_json::from_str(include_str!("fixtures/history.json")).unwrap();
    let rows = [(GAMES, texts(&f["games"])), (LATEST, texts(&f["latest"]))];
    let file = store("history", &[], &rows);
    let fake = Fake {
        answer: Box::new(|_| panic!()),
        vendor: Box::new(|_| panic!()),
        store: file.clone(),
    };
    let reply = FAKE.scope(fake, history::listed(vec![])).await.unwrap();
    let before = f["reply"].as_str().unwrap();
    let request = serde_json::from_str::<Value>(before).unwrap();
    let now = envelope(request["requestId"].as_str().unwrap(), &reply).unwrap();
    // `storage` is the store's own.
    assert!(own_fields("league.history", &now, before.as_bytes()));
    let altered = before.replacen("Annie", "Annie2", 1);
    assert!(!own_fields("league.history", &now, altered.as_bytes()));
    let _ = std::fs::remove_dir_all(file.parent().unwrap());
}

/// fixtures/door.json: every request recorded at `/mcp/league`, answered
/// byte for byte.
#[tokio::test]
async fn the_door_answers_as_it_did() {
    let cases = serde_json::from_str(include_str!("fixtures/door.json")).unwrap();
    let on = vec![find("league").unwrap()];
    assert_eq!(ON.scope(on, answered(cases)).await, (94, 1));
}

/// fixtures/actions.json: who may use each action, where, and the tool list's
/// every byte.
#[tokio::test]
async fn every_client_may_do_what_it_could_before() {
    let was = include_str!("fixtures/actions.json");
    assert_eq!(allowed(Some("league")).await, was);
}
