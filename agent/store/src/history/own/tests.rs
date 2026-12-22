use super::*;

const LEGACY: Fence = Fence {
    family: FAMILY,
    epoch: "external-1",
    executor: Executor::Legacy,
    generation: 1,
};
const GAME: &str = r#"{"game_id":7,"frames":1}"#;
const GAME2: &str = r#"{"game_id":7,"frames":2}"#;
const BOX: &str = r#"{"key": "providers.box", "value": {"subgen": {"offer": true, "models": {}}}, "updated_at": "2026-10-08T00:00:00+00:00"}"#;

/// The family handed to Rust, on a store that has no owner yet.
pub(in crate::history) fn rust(store: &mut Store) -> Result<Fence<'static>> {
    store.enroll_family(LEGACY)?;
    store.pause(LEGACY)?;
    store.transfer(LEGACY, Executor::Rust, &[1; 32], &[1; 32])?;
    let rust = Fence {
        executor: Executor::Rust,
        generation: 2,
        ..LEGACY
    };
    store.resume(rust, &[1; 32])?;
    Ok(rust)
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
/// Only the running Rust owner writes, and a fresh store gets its table with
/// the first write.
#[test]
fn only_the_running_owner_writes() -> Result<()> {
    let d = dir("own");
    let mut store = Store::open(&d.0.join("core.sqlite"))?;
    let owner = rust(&mut store)?;
    assert!(store
        .write_games(LEGACY, &[up(Table::LeagueGames, GAME)])
        .is_err());
    store.write_games(owner, &[up(Table::LeagueGames, GAME)])?;
    store.write_games(owner, &[up(Table::LeagueGames, GAME2)])?;
    // A row already gone is no error.
    store.write_games(
        owner,
        &[Change {
            table: Table::AoeOps,
            json: r#"{"key":"g9","first":0}"#,
            delete: true,
        }],
    )?;
    assert_eq!(store.game_images(Table::LeagueGames)?, [GAME2]);
    store.pause(owner)?;
    assert!(store
        .write_games(owner, &[up(Table::LeagueGames, GAME)])
        .is_err());
    assert_eq!(store.game_images(Table::LeagueGames)?, [GAME2]);
    Ok(())
}

/// What the follower left: its position's table, and the copy of the row.
fn followed(store: &mut Store, copy: Option<&str>) -> Result<()> {
    store.converge_history()?;
    store.0.execute_batch(
        "CREATE TABLE game_history_position(singleton INTEGER PRIMARY KEY, epoch BLOB, position INTEGER)",
    )?;
    if let Some(image) = copy {
        store.0.execute(
            "INSERT INTO game_history_rows VALUES('settings','[\"providers.box\"]',?)",
            [image],
        )?;
    }
    Ok(())
}

/// The live value carries over by itself, and only when the copy holds what
/// the app's row holds; until then no write.
#[test]
fn the_box_providers_are_taken_over_only_when_current() -> Result<()> {
    let d = dir("settings");
    let mut store = Store::open(&d.0.join("core.sqlite"))?;
    let owner = rust(&mut store)?;
    followed(&mut store, Some(BOX))?;
    let newer = BOX.replace("true", "false");
    // Not read yet, no row, another value: each refused, and nothing written.
    for behind in [None, Some(""), Some(newer.as_str())] {
        assert!(store.own_settings(behind).is_err());
        assert!(!store.settings_owned()?);
        assert!(store
            .write_games(owner, &[up(Table::Settings, &newer)])
            .is_err());
    }
    assert_eq!(store.game_images(Table::Settings)?, [BOX]);
    store.own_settings(Some(&format!("{BOX}\n")))?;
    assert_eq!(store.game_images(Table::Settings)?, [BOX]);
    store.write_games(owner, &[up(Table::Settings, &newer)])?;
    // Owned once: the app's old row is not looked at again.
    store.own_settings(Some(BOX))?;
    assert_eq!(store.game_images(Table::Settings)?, [newer]);
    Ok(())
}

/// A copy without the row is behind an app that has one, and current with
/// an app that has none; a store never fed has nothing to wait for.
#[test]
fn a_missing_row_and_a_fresh_host() -> Result<()> {
    let d = dir("fresh");
    let mut fed = Store::open(&d.0.join("fed.sqlite"))?;
    followed(&mut fed, None)?;
    assert!(fed.own_settings(Some(BOX)).is_err());
    fed.own_settings(Some("\n"))?;
    assert!(fed.settings_owned()?);
    let mut fresh = Store::open(&d.0.join("fresh.sqlite"))?;
    let owner = rust(&mut fresh)?;
    fresh.own_settings(None)?;
    fresh.write_games(owner, &[up(Table::Settings, BOX)])?;
    assert_eq!(fresh.game_images(Table::Settings)?, [BOX]);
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
    let owner = rust(&mut store)?;
    store.write_games(
        owner,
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
    assert_eq!(
        store.game_fields(Table::AoeOps, Some(("$.key", "g1")), &["$.first", "$.ops"])?,
        vec![vec![Some("0".to_owned()), Some(r#"[{"i":0}]"#.to_owned())]]
    );
    assert!(store
        .game_fields(Table::AoeOps, Some(("$.key", "g2")), &["$.first"])?
        .is_empty());
    Ok(())
}

/// The app's reads (`machines.rows`):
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
    let owner = rust(&mut store)?;
    store.write_games(
        owner,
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
    // Not a column, not a key: refused.
    assert!(store.game_rows(Table::LeagueGames, None, &["x'"]).is_err());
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
    store.enroll_family(LEGACY)?;
    store.pause(LEGACY)?;
    let rust = store.transfer(LEGACY, Executor::Rust, &[1; 32], &[1; 32])?;
    store.resume(rust, &[1; 32])?;
    assert_eq!(store.expire_game_detail(rust, "2026-09-01T00:00:00")?, 0);
    store.write_games(rust, &games.map(|(t, json)| up(t, json)))?;
    // Only the Rust owner.
    assert!(store
        .expire_game_detail(LEGACY, "2026-09-01T00:00:00")
        .is_err());
    assert_eq!(store.expire_game_detail(rust, "2026-09-01T00:00:00")?, 3);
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
    assert_eq!(store.expire_game_detail(rust, "2026-09-01T00:00:00")?, 0);
    Ok(())
}
