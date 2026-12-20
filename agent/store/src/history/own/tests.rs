use super::super::follow::{Batch, Next, Progress, Snapshot, Source};
use super::*;
use crate::ownership::Executor;

const LEGACY: Fence = Fence {
    family: FAMILY,
    epoch: "external-1",
    executor: Executor::Legacy,
    generation: 1,
};
const AT: Checkpoint = Checkpoint {
    epoch: [5; 16],
    position: 1,
};
const NODE: &str = r#"{"id":"n1","state":"approved"}"#;
const NODE2: &str = r#"{"id":"n1","state":"revoked"}"#;
const GAME: &str = r#"{"game_id":7,"frames":1}"#;
const GAME2: &str = r#"{"game_id":7,"frames":2}"#;
const GAME_OLD: &str = r#"{"game_id":7,"frames":0}"#;
const AOE: &str = r#"{"key":"g1","ops":3}"#;

struct Dir(std::path::PathBuf);
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn dir(name: &str) -> Dir {
    let p = std::env::temp_dir()
        .canonicalize()
        .unwrap()
        .join(format!("games-{name}-{}", std::process::id()));
    std::fs::create_dir(&p).unwrap();
    Dir(p)
}
fn up(table: Table, json: &str) -> Change<'_> {
    Change {
        table,
        json,
        delete: false,
    }
}
fn rows(store: &mut Store) -> Vec<(String, String)> {
    let mut out = vec![];
    store
        .history_scan(|s, i| out.push((s.to_owned(), i.to_owned())))
        .unwrap();
    out.sort();
    out
}

/// What Postgres answers: one transaction or a whole snapshot.
struct Postgres {
    next: Option<Next>,
    snapshot: Vec<(Table, &'static str)>,
    head: Checkpoint,
}
impl Source for Postgres {
    fn next(&mut self, _: Checkpoint) -> Result<Next> {
        self.next.take().context("offline")
    }
    fn snapshot(&mut self, sink: &mut Snapshot<'_>) -> Result<()> {
        let bytes = self.snapshot.iter().map(|r| r.1.len()).sum();
        sink.begin(self.head, self.snapshot.len(), bytes)?;
        for (i, (t, json)) in self.snapshot.iter().enumerate() {
            sink.push(i, *t, json)?;
        }
        Ok(())
    }
}
fn batch(at: Checkpoint, rows: &[(Table, &str)]) -> Batch {
    let bytes = rows.iter().map(|r| r.1.len()).sum();
    let mut b = Batch::new(at, rows.len(), bytes).unwrap();
    for (i, (t, json)) in rows.iter().enumerate() {
        b.push(i, *t, false, (*json).to_owned()).unwrap();
    }
    b
}

/// Node → Rust: the game loop writes the copy, the journal feeds Postgres in
/// order, the follower keeps the rest and leaves the games alone, and the
/// way back waits for the mirror.
#[test]
fn rust_writes_the_games_and_the_follower_keeps_the_rest() -> Result<()> {
    let d = dir("own");
    let mut store = Store::open(&d.0.join("core.sqlite"))?;
    store.seed_history(AT, &[up(Table::Nodes, NODE), up(Table::LeagueGames, GAME)])?;
    store.enroll_family(LEGACY)?;
    // Not while Node owns the games.
    assert!(store
        .write_games(LEGACY, &[up(Table::LeagueGames, GAME2)])
        .is_err());
    store.pause(LEGACY)?;
    let rust = store.transfer(LEGACY, Executor::Rust, &[1; 32], &[1; 32])?;
    // Nor while the family is paused.
    assert!(store
        .write_games(rust, &[up(Table::LeagueGames, GAME2)])
        .is_err());
    store.resume(rust, &[1; 32])?;
    // Only game tables.
    assert!(store.write_games(rust, &[up(Table::Nodes, NODE2)]).is_err());
    store.write_games(
        rust,
        &[up(Table::LeagueGames, GAME2), up(Table::AoeGames, AOE)],
    )?;
    // A row already gone is no error.
    store.write_games(
        rust,
        &[Change {
            table: Table::AoeOps,
            json: r#"{"key":"g9","first":0}"#,
            delete: true,
        }],
    )?;

    // The journal, in order; the checkpoint takes the next batch alone.
    let j = store.game_journal(0, 64)?;
    assert_eq!(
        j.iter()
            .map(|e| (e.seq, e.table, e.delete))
            .collect::<Vec<_>>(),
        [
            (1, Table::LeagueGames, false),
            (2, Table::AoeGames, false),
            (3, Table::AoeOps, true)
        ]
    );
    assert_eq!(j[0].json, GAME2);
    assert!(store.ack_game_mirror(2, 2).is_err());
    assert!(store.ack_game_mirror(1, 4).is_err());
    store.ack_game_mirror(1, 2)?;
    assert!(store.ack_game_mirror(1, 2).is_err());
    assert_eq!(store.game_mirror_position()?, (2, 3));
    assert_eq!(store.game_journal(0, 64)?.len(), 1);

    // The follower: Node's revocation lands, the echo of an older game image
    // does not move the game back.
    let next = Checkpoint { position: 2, ..AT };
    let mut pg = Postgres {
        next: Some(Next::Transaction(batch(
            next,
            &[(Table::Nodes, NODE2), (Table::LeagueGames, GAME_OLD)],
        ))),
        snapshot: vec![],
        head: next,
    };
    assert_eq!(store.follow_history(&mut pg)?, Progress::Advanced(next));
    let held = rows(&mut store);
    assert!(held.contains(&("nodes".into(), NODE2.into())));
    assert!(held.contains(&("league_games".into(), GAME2.into())));

    // A comparison leaves the games out: Postgres's trail behind.
    let mut pg = Postgres {
        next: None,
        snapshot: vec![(Table::Nodes, NODE2), (Table::LeagueGames, GAME_OLD)],
        head: next,
    };
    assert!(store.verify_history(&mut pg)?);
    let mut pg = Postgres {
        next: None,
        snapshot: vec![(Table::Nodes, NODE)],
        head: next,
    };
    assert!(!store.verify_history(&mut pg)?);

    // A replacement replaces the rest and keeps the games.
    let head = Checkpoint {
        epoch: [6; 16],
        position: 0,
    };
    let mut pg = Postgres {
        next: Some(Next::Gap(head)),
        snapshot: vec![(Table::Nodes, NODE), (Table::LeagueGames, GAME_OLD)],
        head,
    };
    assert_eq!(store.follow_history(&mut pg)?, Progress::Replaced(head));
    let held = rows(&mut store);
    assert!(held.contains(&("nodes".into(), NODE.into())));
    assert!(held.contains(&("league_games".into(), GAME2.into())));
    assert!(held.contains(&("aoe_games".into(), AOE.into())));

    // The way back: paused, and only once Postgres holds every write.
    assert!(store.games_handback(rust).is_err());
    store.pause(rust)?;
    assert!(store.games_handback(rust).is_err());
    store.ack_game_mirror(3, 3)?;
    store.games_handback(rust)?;
    assert_eq!(store.game_journal(0, 64)?, vec![]);
    Ok(())
}

/// Back at Node, the follower brings the games again.
#[test]
fn at_node_the_follower_writes_the_games() -> Result<()> {
    let d = dir("node");
    let mut store = Store::open(&d.0.join("core.sqlite"))?;
    store.seed_history(AT, &[up(Table::LeagueGames, GAME)])?;
    store.enroll_family(LEGACY)?;
    let next = Checkpoint { position: 2, ..AT };
    let mut pg = Postgres {
        next: Some(Next::Transaction(batch(
            next,
            &[(Table::LeagueGames, GAME2)],
        ))),
        snapshot: vec![],
        head: next,
    };
    store.follow_history(&mut pg)?;
    assert_eq!(
        rows(&mut store),
        [("league_games".to_owned(), GAME2.to_owned())]
    );
    Ok(())
}

/// The game loop's reads, and a frame's stored size laid on after the
/// mirror sent it, in the image's own spelling.
#[test]
fn reads_by_key_and_field_and_a_frame_size() -> Result<()> {
    let d = dir("reads");
    let mut store = Store::open(&d.0.join("core.sqlite"))?;
    // Unseeded: no image to compare.
    assert_eq!(store.game_images(Table::LeagueGames)?, Vec::<String>::new());
    const FRAME: &str =
        r#"{"n": 0, "at": "2026-12-17T21:00:00+00:00", "body": {"x": 1}, "game_id": 7}"#;
    const OPS: &str = r#"{"key": "g1", "ops": [{"i": 0}], "count": 1, "first": 0}"#;
    store.seed_history(
        AT,
        &[
            up(Table::LeagueGames, GAME),
            up(Table::LeagueFrames, FRAME),
            up(Table::AoeOps, OPS),
        ],
    )?;
    assert_eq!(
        store.game_row(Table::LeagueGames, r#"{"game_id": 7}"#)?,
        Some(GAME.to_owned())
    );
    assert_eq!(
        store.game_row(Table::LeagueGames, r#"{"game_id": 8}"#)?,
        None
    );
    assert!(store.game_row(Table::Nodes, r#"{"id": "n1"}"#).is_err());
    assert_eq!(
        store.game_fields(Table::AoeOps, Some(("$.key", "g1")), &["$.first", "$.ops"])?,
        vec![vec![Some("0".to_owned()), Some(r#"[{"i":0}]"#.to_owned())]]
    );
    assert!(store
        .game_fields(Table::AoeOps, Some(("$.key", "g2")), &["$.first"])?
        .is_empty());
    store.frame_bytes(7, 0, 31)?;
    let annotated = r#"{"n": 0, "at": "2026-12-17T21:00:00+00:00", "body": {"x": 1}, "game_id": 7, "body_bytes": 31}"#;
    assert_eq!(
        store.game_images(Table::LeagueFrames)?,
        vec![annotated.to_owned()]
    );
    // Postgres's size replaces one reckoned before (the game loop's,
    // 6.3.5); the same size again changes nothing, and a frame that is
    // gone is no error.
    store.frame_bytes(7, 0, 99)?;
    let replaced = annotated.replace("31}", "99}");
    assert_eq!(
        store.game_images(Table::LeagueFrames)?,
        vec![replaced.clone()]
    );
    store.frame_bytes(7, 0, 99)?;
    store.frame_bytes(7, 1, 99)?;
    assert_eq!(store.game_images(Table::LeagueFrames)?, vec![replaced]);
    Ok(())
}

/// The app's reads while replication is stopped (6.3.5, `machines.rows`):
/// a game's rows by a number or a string, a large body answered as whether
/// it is there, the image's own member order and spelling otherwise, and
/// the table's size as the copy's readers count it.
#[test]
fn rows_for_the_app_by_key_with_bodies_left_out() -> Result<()> {
    let d = dir("app-rows");
    let mut store = Store::open(&d.0.join("core.sqlite"))?;
    const G7: &str = r#"{"live": null, "detail": {"a": 1.50}, "frames": 2, "game_id": 7, "summary": {"z": 1, "a": 2}}"#;
    const G8: &str =
        r#"{"live": {"b": 2}, "detail": null, "frames": 0, "game_id": 8, "summary": {}}"#;
    const OPS: &str = r#"{"key": "g1", "ops": [{"i": 0}], "count": 1, "first": 0}"#;
    store.seed_history(
        AT,
        &[
            up(Table::LeagueGames, G7),
            up(Table::LeagueGames, G8),
            up(Table::AoeOps, OPS),
        ],
    )?;
    let mut all = store.game_rows(Table::LeagueGames, None, &[])?;
    all.sort();
    assert_eq!(all, vec![G7.to_owned(), G8.to_owned()]);
    let seven = serde_json::json!(7);
    assert_eq!(
        store.game_rows(
            Table::LeagueGames,
            Some(("game_id", &seven)),
            &["detail", "live"]
        )?,
        vec![
            r#"{"live":null,"detail":true,"frames":2,"game_id":7,"summary":{"z":1,"a":2}}"#
                .to_owned()
        ]
    );
    let g1 = serde_json::json!("g1");
    assert_eq!(
        store.game_rows(Table::AoeOps, Some(("key", &g1)), &[])?,
        vec![OPS.to_owned()]
    );
    let g2 = serde_json::json!("g2");
    assert!(store
        .game_rows(Table::AoeOps, Some(("key", &g2)), &[])?
        .is_empty());
    // Not a column, not a game table, not a key: refused.
    assert!(store.game_rows(Table::LeagueGames, None, &["x'"]).is_err());
    assert!(store.game_rows(Table::Nodes, None, &[]).is_err());
    assert!(store
        .game_rows(
            Table::LeagueGames,
            Some(("game_id", &serde_json::json!(true))),
            &[]
        )
        .is_err());
    assert_eq!(
        store.game_size(Table::LeagueGames)?,
        (2, (G7.len() + G8.len()) as u64)
    );
    assert_eq!(store.game_size(Table::AoeNames)?, (0, 0));
    Ok(())
}
