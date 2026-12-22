use super::*;

const GAME: &str = r#"{"game_id":7,"frames":1}"#;
const GAME2: &str = r#"{"game_id":7,"frames":2}"#;

pub(in crate::history) fn started(store: &mut Store) -> Result<()> {
    store.begin_machines()
}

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
/// Nothing is written before the family started, and a fresh store gets its
/// table with the first write.
#[test]
fn only_a_started_family_writes() -> Result<()> {
    let d = dir("own");
    let mut store = Store::open(&d.0.join("core.sqlite"))?;
    assert!(store.write_games(&[up(Table::LeagueGames, GAME)]).is_err());
    started(&mut store)?;
    store.write_games(&[up(Table::LeagueGames, GAME)])?;
    store.write_games(&[up(Table::LeagueGames, GAME2)])?;
    // A row already gone is no error.
    store.write_games(&[Change {
        table: Table::AoeOps,
        json: r#"{"key":"g9","first":0}"#,
        delete: true,
    }])?;
    assert_eq!(store.game_images(Table::LeagueGames)?, [GAME2]);
    Ok(())
}

/// The game loop's reads.
#[test]
fn reads_by_key_and_field() -> Result<()> {
    let d = dir("reads");
    let mut store = Store::open(&d.0.join("core.sqlite"))?;
    // No table yet: no image.
    assert_eq!(store.game_images(Table::LeagueGames)?, Vec::<String>::new());
    const FRAME: &str =
        r#"{"n": 0, "at": "2026-12-17T21:00:00+00:00", "body": {"x": 1}, "game_id": 7}"#;
    const OPS: &str = r#"{"key": "g1", "ops": [{"i": 0}], "count": 1, "first": 0}"#;
    started(&mut store)?;
    store.write_games(&[
        up(Table::LeagueGames, GAME),
        up(Table::LeagueFrames, FRAME),
        up(Table::AoeOps, OPS),
    ])?;
    assert_eq!(
        store.game_row(Table::LeagueGames, r#"{"game_id": 7}"#)?,
        Some(GAME.to_owned())
    );
    assert_eq!(
        store.game_row(Table::LeagueGames, r#"{"game_id": 8}"#)?,
        None
    );
    assert_eq!(
        store.game_fields(Table::AoeOps, Some(("$.key", "g1")), &["$.first", "$.ops"])?,
        vec![vec![Some("0".to_owned()), Some(r#"[{"i":0}]"#.to_owned())]]
    );
    assert!(store
        .game_fields(Table::AoeOps, Some(("$.key", "g2")), &["$.first"])?
        .is_empty());
    Ok(())
}

/// Decision 13: past the cutoff a game keeps its row and loses its detail;
/// a newer game, and one with no start yet, keep both.
#[test]
fn old_games_keep_their_summary_and_lose_their_detail() -> Result<()> {
    let d = dir("expire");
    let mut store = Store::open(&d.0.join("core.sqlite"))?;
    let games = [
        (
            Table::LeagueGames,
            r#"{"game_id":1,"started_at":"2026-01-01T10:00:00+00:00","updated_at":"2026-12-01T10:00:00+00:00","summary":{"win":true},"frames":2}"#,
        ),
        (Table::LeagueFrames, r#"{"game_id":1,"n":0}"#),
        (Table::LeagueFrames, r#"{"game_id":1,"n":1}"#),
        (
            Table::LeagueGames,
            r#"{"game_id":2,"started_at":null,"updated_at":"2026-12-01T10:00:00+00:00","frames":1}"#,
        ),
        (Table::LeagueFrames, r#"{"game_id":2,"n":0}"#),
        (
            Table::AoeGames,
            r#"{"key":"old","started_at":null,"updated_at":"2026-08-31T23:59:59.5+00:00","summary":{"won":1},"ops":1}"#,
        ),
        (Table::AoeOps, r#"{"key":"old","first":0}"#),
        (
            Table::AoeGames,
            r#"{"key":"new","started_at":"2026-09-01T00:00:00+00:00","updated_at":"2026-09-01T01:00:00+00:00","ops":1}"#,
        ),
        (Table::AoeOps, r#"{"key":"new","first":0}"#),
    ];
    // No rows yet: nothing to delete.
    started(&mut store)?;
    assert_eq!(store.expire_game_detail("2026-09-01T00:00:00")?, 0);
    store.write_games(&games.map(|(t, json)| up(t, json)))?;
    assert_eq!(store.expire_game_detail("2026-09-01T00:00:00")?, 3);
    assert_eq!(store.game_images(Table::LeagueGames)?.len(), 2);
    assert_eq!(store.game_images(Table::AoeGames)?.len(), 2);
    assert_eq!(store.game_images(Table::LeagueFrames)?.len(), 1);
    assert_eq!(store.game_images(Table::AoeOps)?.len(), 1);
    let old = store
        .game_row(Table::LeagueGames, r#"{"game_id":1}"#)?
        .unwrap();
    let old: Value = serde_json::from_str(&old)?;
    assert_eq!(old["frames"], 0);
    assert_eq!(old["summary"]["win"], true);
    assert_eq!(store.expire_game_detail("2026-09-01T00:00:00")?, 0);
    Ok(())
}
