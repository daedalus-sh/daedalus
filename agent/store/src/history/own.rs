//! The writes and reads of the rows the machines family keeps: the
//! game loop's (League's and the integrations'), the runner pass's, and the
//! `providers.box` setting a decision writes. The names below say "game"
//! for all of them. Every write is a whole row image (or a key, for a
//! deletion), and needs the family started.
use super::*;
use crate::ownership::{machines::FAMILY, require};
use anyhow::Context;
use rusqlite::OptionalExtension;

impl Table {
    /// The columns of the table's key.
    pub fn key_columns(self) -> &'static [&'static str] {
        self.spec().1
    }
}

impl Store {
    /// The game loop's writes, in one transaction:
    /// each image replaces its row, each deletion removes one (a row
    /// already gone is no error: a prune may race a game's end).
    pub fn write_games(&mut self, changes: &[Change<'_>]) -> Result<()> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        Self::write_games_in(&tx, changes)?;
        tx.commit()?;
        Ok(())
    }

    /// The deploy writer already holds the immediate transaction. Check
    /// both families here, then plan the monotonic runner update from its
    /// current rows and write it before the delivery receipt commits.
    pub fn webhook_runner_in(
        tx: &Connection,
        plan: impl FnOnce(Vec<String>, Vec<String>) -> Result<Vec<(Table, String)>>,
    ) -> Result<()> {
        ensure!(!tx.is_autocommit(), "a webhook transaction required");
        require(tx, "deploy")?;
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
        Self::write_games_in(tx, &changes)
    }

    fn write_games_in(tx: &Connection, changes: &[Change<'_>]) -> Result<()> {
        ensure!(changes.len() <= 100_000, "oversized game write");
        let mut left = CAP;
        let mut items = Vec::with_capacity(changes.len());
        for c in changes {
            let (source, key) = c.identity(&mut left)?;
            items.push((source, key, c));
        }
        require(tx, FAMILY)?;
        ensure_rows(tx)?;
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

    /// Decision 13: League's second-by-second detail (`league_frames`) of
    /// every game that started before `before` (a UTC timestamp as the
    /// images spell it) goes; the games' own rows, their summaries among
    /// them, stay. Answers how many rows went.
    pub fn expire_game_detail(&mut self, before: &str) -> Result<usize> {
        self.expire(before, "league_frames", "league_games", "game_id", |tx| {
            // What the list reads as a game with nothing kept second by
            // second, as the newest-games prune leaves it.
            tx.execute(
                "UPDATE game_history_rows SET image=json_set(image,'$.frames',0)
                 WHERE source='league_games' AND image->>'$.frames'>0
                 AND coalesce(image->>'$.started_at',image->>'$.updated_at')<?1",
                [before],
            )?;
            Ok(())
        })
    }

    /// The same for one integration's table of detail: the rows of `detail`
    /// whose field `by` names a row of `of` that started before `before`.
    pub fn expire_kept(&mut self, before: &str, detail: &str, of: &str, by: &str) -> Result<usize> {
        self.expire(before, detail, of, by, |_| Ok(()))
    }

    fn expire(
        &mut self,
        before: &str,
        detail: &str,
        of: &str,
        by: &str,
        after: impl FnOnce(&Connection) -> Result<()>,
    ) -> Result<usize> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        require(&tx, FAMILY)?;
        let seeded: Option<i64> = tx.query_row(
            "SELECT max(version) FROM migrations WHERE area='game_history'",
            [],
            |r| r.get(0),
        )?;
        if seeded.is_none() {
            return Ok(0);
        }
        let gone = tx.execute(
            "DELETE FROM game_history_rows WHERE source=?1 AND image->>?3 IN (
                SELECT image->>?3 FROM game_history_rows WHERE source=?2
                AND coalesce(image->>'$.started_at',image->>'$.updated_at')<?4)",
            params![detail, of, format!("$.{by}"), before],
        )?;
        after(&tx)?;
        tx.commit()?;
        Ok(gone)
    }

    /// Everything kept in `tables`, an integration's, deleted in one
    /// transaction: the owner's own word, and nothing else's.
    pub fn forget_kept(&mut self, tables: &[Table]) -> Result<usize> {
        ensure!(
            tables.iter().all(|t| matches!(t, Table::Kept(..))),
            "only an integration's tables are forgotten"
        );
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        require(&tx, FAMILY)?;
        ensure_rows(&tx)?;
        let mut gone = 0;
        for t in tables {
            gone += tx.execute("DELETE FROM game_history_rows WHERE source=?", [t.name()])?;
        }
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
