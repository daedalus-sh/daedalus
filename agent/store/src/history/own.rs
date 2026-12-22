//! The writes and reads of the machines' owner over the rows it keeps: the
//! game loop's (`nodes.league`, `nodes.aoe`), the runner pass's, and the
//! `providers.box` setting a decision writes. The names below say "game"
//! for all of them. Every write is a whole row image (or a key, for a
//! deletion), under the owner's fence.
use super::*;
use crate::ownership::{machines::FAMILY, require, Executor, Fence};
use anyhow::Context;
use rusqlite::OptionalExtension;

impl Table {
    /// The columns of the table's key.
    pub fn key_columns(self) -> &'static [&'static str] {
        self.spec().1
    }
}

/// The migration that says the store owns `providers.box`.
const OWNED_SETTINGS: &str = "box_settings";

fn settings_owned(tx: &Connection) -> Result<bool> {
    Ok(tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM migrations WHERE area=?)",
        [OWNED_SETTINGS],
        |r| r.get(0),
    )?)
}

/// The value of a `settings` row image.
fn setting_value(image: &str) -> Result<Value> {
    let mut row: Value = serde_json::from_str(image).context("a setting that is not JSON")?;
    Ok(row["value"].take())
}

impl Store {
    /// Whether the store owns `providers.box` (`own_settings`).
    pub fn settings_owned(&self) -> Result<bool> {
        settings_owned(&self.0)
    }

    /// Take `providers.box` over from the app's `settings` table, once. A
    /// store the follower fed owns the row only when its copy holds what the
    /// app's row holds: `app` is that row's image, empty when there is none,
    /// and None (not read yet) refuses. A store no follower ever fed (a
    /// fresh host) has nothing to compare.
    pub fn own_settings(&mut self, app: Option<&str>) -> Result<()> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        if settings_owned(&tx)? {
            return Ok(());
        }
        ensure_rows(&tx)?;
        let followed: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='game_history_position')",
            [],
            |r| r.get(0),
        )?;
        if followed {
            let app = app
                .context("the app's providers.box was not read yet")?
                .trim();
            let copy: Option<String> = tx
                .query_row(
                    "SELECT image FROM game_history_rows WHERE source='settings' AND identity='[\"providers.box\"]'",
                    [],
                    |r| r.get(0),
                )
                .optional()?;
            let app = (!app.is_empty()).then(|| setting_value(app)).transpose()?;
            let copy = copy.as_deref().map(setting_value).transpose()?;
            ensure!(
                app == copy,
                "the store's providers.box is behind the app's row: not taken over"
            );
        }
        tx.execute(
            "INSERT INTO migrations(area,version) VALUES(?,1)",
            [OWNED_SETTINGS],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// The game loop's writes under the Rust owner, in one transaction:
    /// each image replaces its row, each deletion removes one (a row
    /// already gone is no error: a prune may race a game's end). A
    /// fenced-off worker or a paused family changes nothing.
    pub fn write_games(&mut self, f: Fence, changes: &[Change<'_>]) -> Result<()> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        Self::write_games_in(&tx, f, changes)?;
        tx.commit()?;
        Ok(())
    }

    /// The deploy writer already holds the immediate transaction. Check
    /// both owners here, then plan the monotonic runner update from its
    /// current rows and write it before the delivery receipt commits.
    pub fn webhook_runner_in(
        tx: &Connection,
        deploy: Fence,
        plan: impl FnOnce(Vec<String>, Vec<String>) -> Result<Vec<(Table, String)>>,
    ) -> Result<()> {
        ensure!(
            !tx.is_autocommit() && deploy.family == "deploy" && deploy.executor == Executor::Rust,
            "owned webhook transaction required"
        );
        require(tx, deploy, false)?;
        let (epoch,generation):(String,i64)=tx.query_row(
            "SELECT epoch,generation FROM owners WHERE family=? AND executor='rust' AND paused=0 AND checkpoint IS NOT NULL",
            [FAMILY],|r|Ok((r.get(0)?,r.get(1)?)))?;
        let machines = Fence {
            family: FAMILY,
            epoch: &epoch,
            generation,
            executor: Executor::Rust,
        };
        let rows = |table: Table| -> Result<Vec<String>> {
            let mut stmt = tx.prepare("SELECT image FROM game_history_rows WHERE source=?")?;
            let result = stmt.query_map([table.name()], |r| r.get(0))?;
            Ok(result.collect::<rusqlite::Result<_>>()?)
        };
        let puts = plan(rows(Table::RunnerJobs)?, rows(Table::Runners)?)?;
        ensure!(
            puts.iter()
                .all(|(t, _)| matches!(t, Table::RunnerJobs | Table::Runners)),
            "not a runner update"
        );
        let changes = puts
            .iter()
            .map(|(table, json)| Change {
                table: *table,
                json,
                delete: false,
            })
            .collect::<Vec<_>>();
        Self::write_games_in(tx, machines, &changes)
    }

    fn write_games_in(tx: &Connection, f: Fence, changes: &[Change<'_>]) -> Result<()> {
        ensure!(
            f.family == FAMILY && f.executor == Executor::Rust,
            "only the Rust owner writes the games"
        );
        ensure!(changes.len() <= 100_000, "oversized game write");
        let mut left = CAP;
        let mut items = Vec::with_capacity(changes.len());
        for c in changes {
            let (source, key) = c.identity(&mut left)?;
            items.push((source, key, c));
        }
        require(tx, f, false)?;
        ensure_rows(tx)?;
        ensure!(
            changes.iter().all(|c| c.table != Table::Settings) || settings_owned(tx)?,
            "providers.box is not the store's yet: its carry-over was not confirmed"
        );
        {
            let mut put = tx.prepare(
                "INSERT INTO game_history_rows VALUES(?,?,?)
                 ON CONFLICT(source,identity) DO UPDATE SET image=excluded.image",
            )?;
            let mut delete =
                tx.prepare("DELETE FROM game_history_rows WHERE source=? AND identity=?")?;
            for (source, key, c) in items {
                if c.delete {
                    delete.execute(params![source, key])?;
                } else {
                    put.execute(params![source, key, c.json])?;
                }
            }
        }
        Ok(())
    }

    /// Decision 13: the second-by-second detail (`league_frames`,
    /// `aoe_ops`) of every game that started before `before` (a UTC
    /// timestamp as the images spell it) goes; the games' own rows, their
    /// summaries among them, stay. Under the Rust owner's fence, not
    /// journalled: nothing is fed from the journal. Answers how many rows
    /// went.
    pub fn expire_game_detail(&mut self, f: Fence, before: &str) -> Result<usize> {
        ensure!(
            f.family == FAMILY && f.executor == Executor::Rust,
            "only the Rust owner writes the games"
        );
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        require(&tx, f, false)?;
        let seeded: Option<i64> = tx.query_row(
            "SELECT max(version) FROM migrations WHERE area='game_history'",
            [],
            |r| r.get(0),
        )?;
        if seeded.is_none() {
            return Ok(0);
        }
        let mut gone = 0;
        for (detail, games, key) in [
            ("league_frames", "league_games", "$.game_id"),
            ("aoe_ops", "aoe_games", "$.key"),
        ] {
            gone += tx.execute(
                "DELETE FROM game_history_rows WHERE source=?1 AND image->>?3 IN (
                    SELECT image->>?3 FROM game_history_rows WHERE source=?2
                    AND coalesce(image->>'$.started_at',image->>'$.updated_at')<?4)",
                params![detail, games, key, before],
            )?;
        }
        // What the list reads as a game with nothing kept second by second,
        // as the newest-games prune leaves it.
        tx.execute(
            "UPDATE game_history_rows SET image=json_set(image,'$.frames',0)
             WHERE source='league_games' AND image->>'$.frames'>0
             AND coalesce(image->>'$.started_at',image->>'$.updated_at')<?1",
            [before],
        )?;
        tx.commit()?;
        Ok(gone)
    }

    /// One row of a game table by its key (an image holding at least the
    /// key's columns), as its image's text; None when there is none.
    pub fn game_row(&self, table: Table, key: &str) -> Result<Option<String>> {
        let value: Value = serde_json::from_str(key).context("an invalid key")?;
        let identity = table.key(&value)?;
        Ok(self
            .0
            .query_row(
                "SELECT image FROM game_history_rows WHERE source=? AND identity=?",
                params![table.name(), identity],
                |r| r.get(0),
            )
            .optional()?)
    }

    /// The JSON text at each of `paths` of every row of a game table, or
    /// only of the rows whose text at `only.0` is `only.1`.
    pub fn game_fields(
        &self,
        table: Table,
        only: Option<(&str, &str)>,
        paths: &[&str],
    ) -> Result<Vec<Vec<Option<String>>>> {
        ensure!(!paths.is_empty() && paths.len() <= 16, "invalid fields");
        let columns: Vec<String> = (0..paths.len())
            .map(|i| format!("image->?{}", i + 4))
            .collect();
        let sql = format!(
            "SELECT {} FROM game_history_rows WHERE source=?1 AND (?2 IS NULL OR image->>?2=?3)",
            columns.join(",")
        );
        let mut stmt = self.0.prepare(&sql)?;
        let name = table.name();
        let (path, value) = (only.map(|o| o.0), only.map(|o| o.1));
        let mut bound: Vec<&dyn rusqlite::ToSql> = vec![&name, &path, &value];
        for p in paths {
            bound.push(p);
        }
        let mut rows = stmt.query(bound.as_slice())?;
        let mut out = vec![];
        while let Some(row) = rows.next()? {
            out.push(
                (0..paths.len())
                    .map(|i| row.get::<_, Option<String>>(i))
                    .collect::<rusqlite::Result<Vec<_>>>()?,
            );
        }
        Ok(out)
    }

    /// Every image of a game table.
    pub fn game_images(&self, table: Table) -> Result<Vec<String>> {
        // A store that never had one holds no row.
        let seeded: Option<i64> = self.0.query_row(
            "SELECT max(version) FROM migrations WHERE area='game_history'",
            [],
            |r| r.get(0),
        )?;
        if seeded.is_none() {
            return Ok(vec![]);
        }
        let mut stmt = self
            .0
            .prepare("SELECT image FROM game_history_rows WHERE source=?")?;
        let rows = stmt.query_map([table.name()], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The images of a game table for the app's reads while Rust owns the
    /// machines (6.3.5, the controller's `machines.rows`): every row, or
    /// only those whose column `only.0` holds `only.1` (a string or a
    /// number). Each column named in `omit` (a game's large
    /// bodies) is answered as `true` when the row holds a value there and
    /// `null` when not, in its place; the rest of the image is its own
    /// text, member order kept.
    pub fn game_rows(
        &self,
        table: Table,
        only: Option<(&str, &Value)>,
        omit: &[&str],
    ) -> Result<Vec<String>> {
        ensure!(omit.len() <= 16, "too many columns left out");
        let column = |c: &str| {
            ensure!(
                !c.is_empty() && c.bytes().all(|b| b.is_ascii_lowercase() || b == b'_'),
                "not a column: {c}"
            );
            Ok(format!("$.{c}"))
        };
        let only = only
            .map(|(c, v)| {
                let v = match v {
                    Value::String(s) => rusqlite::types::Value::Text(s.clone()),
                    Value::Number(n) if n.is_i64() => {
                        rusqlite::types::Value::Integer(n.as_i64().unwrap_or_default())
                    }
                    Value::Number(n) => {
                        rusqlite::types::Value::Real(n.as_f64().unwrap_or_default())
                    }
                    _ => anyhow::bail!("a row is picked by a string or a number"),
                };
                column(c).map(|p| (p, v))
            })
            .transpose()?;
        let omit = omit.iter().map(|c| column(c)).collect::<Result<Vec<_>>>()?;
        let mut image = "image".to_owned();
        for (i, _) in omit.iter().enumerate() {
            let p = format!("?{}", i + 4);
            image = format!(
                "json_replace({image},{p},CASE WHEN coalesce(json_type(image,{p}),'null')='null' \
                 THEN json('null') ELSE json('true') END)"
            );
        }
        let sql = format!(
            "SELECT {image} FROM game_history_rows WHERE source=?1 AND (?2 IS NULL OR image->>?2=?3)"
        );
        let mut stmt = self.0.prepare(&sql)?;
        let name = table.name();
        let (path, value) = match &only {
            Some((p, v)) => (Some(p.as_str()), Some(v.clone())),
            None => (None, None),
        };
        let mut bound: Vec<&dyn rusqlite::ToSql> = vec![&name, &path, &value];
        for p in &omit {
            bound.push(p);
        }
        let rows = stmt.query_map(bound.as_slice(), |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// A game table's rows and the bytes of their images, as the copy's
    /// readers report its storage (history/read.rs `size`).
    pub fn game_size(&self, table: Table) -> Result<(u64, u64)> {
        Ok(self.0.query_row(
            "SELECT count(*),coalesce(sum(length(CAST(image AS BLOB))),0)
             FROM game_history_rows WHERE source=?",
            [table.name()],
            |r| Ok((r.get::<_, i64>(0)? as u64, r.get::<_, i64>(1)? as u64)),
        )?)
    }

    /// The rows' table, made where there is none (a fresh host): the
    /// owner's thread asks before anything reads it.
    pub fn converge_history(&mut self) -> Result<()> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        ensure_rows(&tx)?;
        tx.commit()?;
        Ok(())
    }
}

#[cfg(test)]
pub(super) mod tests;
