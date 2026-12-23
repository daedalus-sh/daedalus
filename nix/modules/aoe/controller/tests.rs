//! The recorded games answer as they did before this was a folder: the
//! fixtures were recorded from the app, and each is fed as the messages a
//! machine sends now.
use super::heard::MAX_GAMES;
use super::*;
use crate::api::wire::ApiRequest;
use crate::integrations::find;
use anyhow::Result;
use daedalus_queries::release::wire::{Request, VendorQuery};
use daedalus_store::history::Change;
use serde_json::value::RawValue;
use std::time::Instant;

const NODE: &str = "0123456789abcdef";

fn j(text: &str) -> J {
    parse(text).expect("json")
}
fn field(v: &J, k: &str) -> J {
    match v {
        J::Obj(f) => at(f, k).cloned().unwrap_or(J::Null),
        _ => J::Null,
    }
}
fn frame(kind: &str, key: &str, body: &str) -> String {
    format!(r#"{{"at":"2026-12-17T21:40:34Z","kind":"{kind}","key":"{key}","body":{body}}}"#)
}

/// A bus line of before (`nodes.aoe`, `{id, frame}`) as the line of now.
fn line(old: &str) -> String {
    let v: Value = serde_json::from_str(old).unwrap();
    if v["e"] != "nodes.aoe" {
        return old.to_owned();
    }
    json!({"e": "nodes.integration", "p": {
        "id": v["p"]["id"], "integration": "aoe", "body": v["p"]["frame"],
    }})
    .to_string()
}

/// fixtures/reads.json: the bus lines, the tables' rows, the datasets, and
/// what each read answered.
#[allow(clippy::await_holding_lock)]
#[tokio::test]
async fn the_recorded_games_read_as_they_did() {
    let f: Value = serde_json::from_str(include_str!("fixtures/reads.json")).unwrap();
    let texts = |v: &Value| -> Vec<String> {
        let list = v.as_array().unwrap().iter();
        list.map(|t| t.as_str().unwrap().to_owned()).collect()
    };
    let _one = reset();
    let dir = std::env::temp_dir().join(format!("aoe-reads-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("core.sqlite");
    let images: Vec<(Table, String)> = PART
        .tables
        .iter()
        .flat_map(|t| texts(&f["images"][t.name()]).into_iter().map(|i| (*t, i)))
        .collect();
    let changes: Vec<Change<'_>> = images
        .iter()
        .map(|(table, json)| Change {
            table: *table,
            json,
            delete: false,
        })
        .collect();
    let mut store = daedalus_store::Store::open(&file).unwrap();
    let nodes = texts(&f["images"]["nodes"]);
    let names: Vec<&str> = nodes.iter().map(String::as_str).collect();
    crate::controller::decisions::exec::upkeep::registry_for_tests(&mut store, &names).unwrap();
    crate::controller::decisions::exec::upkeep::history_for_tests(&mut store, &changes).unwrap();
    drop(store);
    for old in texts(&f["lines"]) {
        feed(&line(&old));
    }
    let nodes = texts(&f["connected"]).into_iter();
    let list = json!({ "nodes": nodes
        .map(|id| json!({ "id": id, "connected": true }))
        .collect::<Vec<_>>() })
    .to_string();
    let tables = f["tables"].to_string();
    let request = f["requestId"].as_str().unwrap();
    for case in f["cases"].as_array().unwrap() {
        let (op, name) = (case["op"].as_str().unwrap(), case["name"].as_str().unwrap());
        let (list, tables) = (list.clone(), tables.clone());
        let fake = Fake {
            answer: Box::new(move |r| match r {
                ApiRequest::NodesList => Ok(RawValue::from_string(list.clone()).unwrap()),
                other => panic!("an unexpected call: {other:?}"),
            }),
            vendor: Box::new(move |r| match r {
                Request::Vendor(VendorQuery::Datasets { integration, .. })
                    if integration == "aoe" =>
                {
                    Some(tables.clone())
                }
                other => panic!("an unexpected question: {other:?}"),
            }),
            store: file.clone(),
        };
        let input = case["input"].clone();
        let reply = FAKE
            .scope(fake, async {
                match op {
                    "aoe.now" => reads::aoe_now(None).await,
                    "aoe.history" => reads::aoe_history(None).await,
                    "aoe.match" => reads::aoe_match(None, game(&input)?).await,
                    other => panic!("{other}"),
                }
            })
            .await;
        let Some(before) = case["reply"].as_str() else {
            assert_eq!(reply.unwrap_err(), OpError::Invalid, "{op} {name}");
            continue;
        };
        let reply = reply.unwrap_or_else(|e| panic!("{op} {name}: {e:?}"));
        let now = envelope(request, &reply).unwrap();
        // `storage` is the store's own.
        if own_fields(op, &now, before.as_bytes()) {
            continue;
        }
        assert_eq!(String::from_utf8_lossy(&now), before, "{op} {name}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A reader and the games heard stay after their machine leaves, the
/// frame's `at` untouched, and go when the history is deleted.
#[tokio::test]
async fn what_was_heard_outlives_the_machine() {
    let _one = reset();
    let now = Instant::now();
    let hear = |f: &str| (PART.heard)(NODE, &serde_json::from_str(f).unwrap(), now);
    hear(&frame("client", "", r#"{"a":1}"#));
    for g in 0..=MAX_GAMES {
        hear(&frame("game", &format!("g{g}"), r#"{"map":{"a":1,"b":2}}"#));
    }
    let (at, body) = &heard::clients()[NODE];
    assert_eq!(
        (at.as_str(), body.as_str()),
        ("2026-12-17T21:40:34Z", r#"{"a":1}"#)
    );
    let games = heard::games();
    assert!(!games.contains_key("g0") && games.len() == MAX_GAMES);
    assert_eq!(
        games["g1"].lobby.as_deref(),
        Some(r#"{"map":{"a":1,"b":2}}"#)
    );
    (PART.forget)();
    assert!(heard::games().is_empty() && heard::clients().is_empty());
}

#[test]
fn batches_replace_from_zero_and_names_are_taught() -> Result<()> {
    let mut t = Memory::default();
    let mut keeper = (PART.keeper)();
    let mut take = |t: &mut Memory, kind: &str, body: &str| {
        let key = if kind == "client" { "" } else { "g1" };
        keeper.keep(t, NODE, &j(&frame(kind, key, body)), 0.0)
    };
    take(&mut t, "client", r#"{"dir":"x"}"#)?;
    assert_eq!(t.of(CLIENTS).len(), 1);
    take(&mut t, "ops", r#"{"first":0,"ops":[{"i":0},{"i":1}]}"#)?;
    take(&mut t, "ops", r#"{"first":2,"ops":[{"i":2},{"i":5}]}"#)?;
    assert_eq!(keep::ops_of(&mut t, "g1")?.len(), 4);
    // Invalid batches change nothing.
    take(&mut t, "ops", r#"{"first":6,"ops":[{"i":7}]}"#)?;
    take(&mut t, "ops", r#"{"first":6,"ops":[{"i":6},{"i":6}]}"#)?;
    assert_eq!(keep::ops_of(&mut t, "g1")?.len(), 4);
    // The game again from 0, in other batches: nothing stale stays.
    take(&mut t, "ops", r#"{"first":0,"ops":[{"i":0}]}"#)?;
    assert_eq!(keep::firsts_of(&mut t, "g1")?, vec![0.0]);
    assert_eq!(field(t.of(GAMES)[0], "node_id"), j(&format!("\"{NODE}\"")));
    // A status without a lobby: the count, no summary.
    take(&mut t, "status", r#"{"live":true,"ended":false}"#)?;
    assert_eq!(field(t.of(GAMES)[0], "ops"), J::Num(1.0));

    let (_, op) = &PART.writes[0];
    let teach = |t: &mut Memory, name: &str| {
        let input = (op.check)(&json!({"kind": "tech", "id": 906, "name": name})).unwrap();
        (op.run)(t, &input)
    };
    teach(&mut t, "Thing")?;
    assert_eq!(field(t.of(NAMES)[0], "name"), j(r#""Thing""#));
    teach(&mut t, "")?;
    assert!(t.of(NAMES).is_empty());
    Ok(())
}

/// A ranked game hides the other players' operations and keeps the numbers
/// of the rest: a batch may skip, and never goes back.
#[test]
fn a_batch_may_skip_but_never_rewind() {
    for (first, indices, valid) in [
        (0.0, "[0,2]", true),
        (6.0, "[6,9,10]", true),
        (0.0, "[]", false),
        (0.0, "[1]", false),
        (0.0, "[0,0]", false),
        (0.0, "[0,2,1]", false),
        (0.0, "[0,0.5]", false),
        (0.0, "[0,2147483647]", false),
        (-1.0, "[-1]", false),
    ] {
        let J::Arr(ops) = j(indices) else { panic!() };
        let ops: Vec<J> = ops
            .into_iter()
            .map(|i| J::Obj(vec![(s16("i"), i)]))
            .collect();
        assert_eq!(keep::valid_batch(first, &ops), valid, "{first} {indices}");
    }
}

/// fixtures/names.json: `aoe.name` inputs, as the app's validator read them.
#[test]
fn a_taught_name_is_checked_as_it_was() {
    let cases: Vec<Value> = serde_json::from_str(include_str!("fixtures/names.json")).unwrap();
    assert_eq!(cases.len(), 16);
    for case in cases {
        let text = case["text"].as_str().unwrap();
        let got = name(&serde_json::from_str(text).unwrap());
        match case["ok"].as_bool().unwrap() {
            true => assert_eq!(got.as_ref(), Ok(&case["value"]), "{text}"),
            false => assert!(got.is_err(), "{text}"),
        }
    }
}

/// fixtures/door.json: every request recorded at `/mcp/aoe`, answered byte
/// for byte.
#[tokio::test]
async fn the_door_answers_as_it_did() {
    let cases = serde_json::from_str(include_str!("fixtures/door.json")).unwrap();
    let on = vec![find("aoe").unwrap()];
    assert_eq!(ON.scope(on, answered(cases)).await, (102, 1));
}

/// fixtures/actions.json: who may use each action, where, and the tool list's
/// every byte.
#[tokio::test]
async fn every_client_may_do_what_it_could_before() {
    let was = include_str!("fixtures/actions.json");
    assert_eq!(allowed(Some("aoe")).await, was);
}

#[test]
fn only_a_reading_of_a_game_is_taken() {
    let check = find("aoe").unwrap().controller.check;
    let mut f = json!({"seq": 1, "at": "x", "kind": "ops", "key": "g1", "body": {}});
    assert!(check(&f).is_ok());
    f["kind"] = json!("chat");
    assert!(check(&f).is_err());
    f["kind"] = json!("ops");
    f["key"] = json!("a key");
    assert!(check(&f).is_err());
    assert!(check(&json!({"x": 1})).is_err());
}
