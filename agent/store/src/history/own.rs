//! 6.3.4, dormant: the seven game tables and the two runner tables once
//! Rust owns the machines. The game loop (the controller's ingest of
//! `nodes.league` and `nodes.aoe`) and the runner pass then write the copy
//! themselves, and an ordered journal feeds Postgres's tables as a passive
//! copy until 6.3.5, so the way back hands Node tables that hold every game
//! and every runner. The names below say "game" for all nine.
//!
//! The follower (history/follow.rs) keeps the copy of `nodes` and the
//! allowlisted `settings` rows from Postgres as before, but while Rust owns
//! the family it leaves the nine alone: what it would bring of them
//! is the mirror's echo of Rust's own writes, older than the copy, and
//! applying it would move a game back until the next echo. A comparison
//! leaves them out for the same reason.
//!
//! Every write is a whole row image (or a key, for a deletion), journalled
//! in order: a repeated mirror batch is harmless, a missing one is a gap
//! the checkpoint refuses. Entries Postgres holds are dropped from the
//! journal once acknowledged, so a long game does not grow it.
use super::*;
use crate::ownership::{machines::FAMILY, require, Executor, Fence};
use anyhow::Context;
use rusqlite::OptionalExtension;

/// The tables the controller writes while it owns the machines, by
/// source name, for SQL.
pub(super) const OWNED_SOURCES: &str = "('league_latest','league_games','league_frames',\
'aoe_clients','aoe_games','aoe_ops','aoe_names','runner_jobs','runners')";

impl Table {
    /// One of the tables the controller writes while it owns the machines:
    /// the seven game tables (the game loop) and the two runner tables
    /// (the runner pass).
    pub fn owned(self) -> bool {
        !matches!(self, Self::Nodes | Self::Settings)
    }
    /// The columns of the table's key.
    pub fn key_columns(self) -> &'static [&'static str] {
        self.spec().1
    }
    /// The seven game tables and the two runner tables.
    pub const OWNED: [Table; 9] = [
        Self::LeagueGames,
        Self::LeagueFrames,
        Self::LeagueLatest,
        Self::AoeClients,
        Self::AoeGames,
        Self::AoeOps,
        Self::AoeNames,
        Self::RunnerJobs,
        Self::Runners,
    ];
}

/// One journalled write: its sequence, the table, a deletion or not, and
/// the row's image (its key, for a deletion), as written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GameEntry {
    pub seq: i64,
    pub table: Table,
    pub delete: bool,
    pub json: String,
}

/// Whether Rust owns the machines, paused or not: the follower keeps off
/// the game tables from the first step of the handoff to the last of the
/// way back.
pub(super) fn rust_owns(tx: &Connection) -> Result<bool> {
    let enrolled: Option<i64> = tx.query_row(
        "SELECT max(version) FROM migrations WHERE area='ownership'",
        [],
        |r| r.get(0),
    )?;
    if enrolled.is_none() {
        return Ok(false);
    }
    let executor: Option<String> = tx
        .query_row(
            "SELECT executor FROM owners WHERE family=?",
            [FAMILY],
            |r| r.get(0),
        )
        .optional()?;
    Ok(executor.as_deref() == Some("rust"))
}

fn journal(tx: &Connection) -> Result<()> {
    let v: Option<i64> = tx.query_row(
        "SELECT max(version) FROM migrations WHERE area='game_journal'",
        [],
        |r| r.get(0),
    )?;
    match v {
        Some(1) => Ok(()),
        None => {
            tx.execute_batch(
                "CREATE TABLE game_journal(
                    seq INTEGER PRIMARY KEY AUTOINCREMENT,
                    generation INTEGER NOT NULL,
                    source TEXT NOT NULL,
                    deleted INTEGER NOT NULL CHECK(deleted IN (0,1)),
                    image TEXT NOT NULL
                 ) STRICT;
                 CREATE TABLE game_mirror(
                    singleton INTEGER PRIMARY KEY CHECK(singleton=1),
                    acked INTEGER NOT NULL CHECK(acked>=0)
                 ) STRICT;
                 INSERT INTO game_mirror VALUES(1,0);
                 INSERT INTO migrations(area,version) VALUES('game_journal',1);",
            )?;
            Ok(())
        }
        Some(_) => anyhow::bail!("incompatible game journal"),
    }
}

fn position(tx: &Connection) -> Result<(i64, i64)> {
    // The last sequence handed out, kept by AUTOINCREMENT even once the
    // acknowledged entries are gone.
    Ok(tx.query_row(
        "SELECT acked,max(acked,coalesce((SELECT seq FROM sqlite_sequence WHERE name='game_journal'),0))
         FROM game_mirror",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?)
}

impl Store {
    /// The game loop's writes under the Rust owner, in one transaction:
    /// each image replaces its row, each deletion removes one (a row
    /// already gone is no error: a prune may race a game's end), and every
    /// one is journalled in order. A fenced-off worker or a paused family
    /// changes nothing.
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
    /// current rows and journal it before the delivery receipt commits.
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
            ensure!(
                c.table.owned(),
                "not a table the controller owns: {}",
                c.table.name()
            );
            let (source, key) = c.identity(&mut left)?;
            items.push((source, key, c));
        }
        require(tx, f, false)?;
        let version: Option<i64> = tx.query_row(
            "SELECT max(version) FROM migrations WHERE area='game_history'",
            [],
            |r| r.get(0),
        )?;
        ensure!(version == Some(1), "the game copy is not seeded");
        journal(tx)?;
        {
            let mut put = tx.prepare(
                "INSERT INTO game_history_rows VALUES(?,?,?)
                 ON CONFLICT(source,identity) DO UPDATE SET image=excluded.image",
            )?;
            let mut delete =
                tx.prepare("DELETE FROM game_history_rows WHERE source=? AND identity=?")?;
            let mut log = tx.prepare(
                "INSERT INTO game_journal(generation,source,deleted,image) VALUES(?,?,?,?)",
            )?;
            for (source, key, c) in items {
                if c.delete {
                    delete.execute(params![source, key])?;
                } else {
                    put.execute(params![source, key, c.json])?;
                }
                log.execute(params![f.generation, source, c.delete, c.json])?;
            }
        }
        Ok(())
    }

    /// One row of a game table by its key (an image holding at least the
    /// key's columns), as its image's text; None when there is none.
    pub fn game_row(&self, table: Table, key: &str) -> Result<Option<String>> {
        ensure!(
            table.owned(),
            "not a table the controller owns: {}",
            table.name()
        );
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
        ensure!(
            table.owned(),
            "not a table the controller owns: {}",
            table.name()
        );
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

    /// A frame's stored size in Postgres (`body_bytes`, which the capture
    /// adds to every frame it copies), laid on a frame the game loop wrote
    /// once the mirror sent it. Not journalled: Postgres computes it. The
    /// game loop reckons it when it writes the frame (6.3.5,
    /// service/web/games/stored.rs), so that `league.match` has it while
    /// nothing is sent; what Postgres reports replaces that reckoning. The
    /// member goes last, where `jsonb` orders a key of its length among a
    /// frame's columns, so the image keeps Postgres's spelling.
    pub fn frame_bytes(&mut self, game: i64, n: i64, bytes: i64) -> Result<()> {
        let key = serde_json::json!({ "game_id": game, "n": n });
        let identity = Table::LeagueFrames.key(&key)?;
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let image: Option<String> = tx
            .query_row(
                "SELECT image FROM game_history_rows WHERE source='league_frames' AND identity=?",
                [&identity],
                |r| r.get(0),
            )
            .optional()?;
        let Some(image) = image else {
            return Ok(());
        };
        let value: Value = serde_json::from_str(&image)?;
        let had = value.get("body_bytes");
        if had.and_then(Value::as_i64) == Some(bytes) || !image.ends_with('}') || image == "{}" {
            return Ok(());
        }
        let bare = match had {
            None => &image[..image.len() - 1],
            Some(_) => match image.rfind(", \"body_bytes\": ") {
                Some(i) => &image[..i],
                None => return Ok(()),
            },
        };
        let annotated = format!("{bare}, \"body_bytes\": {bytes}}}");
        tx.execute(
            "UPDATE game_history_rows SET image=? WHERE source='league_frames' AND identity=?",
            params![annotated, identity],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Every image of a game table, for the handoff's
    /// comparison with Postgres.
    pub fn game_images(&self, table: Table) -> Result<Vec<String>> {
        ensure!(
            table.owned(),
            "not a table the controller owns: {}",
            table.name()
        );
        // An unseeded copy holds no game row.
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
        ensure!(
            table.owned(),
            "not a table the controller owns: {}",
            table.name()
        );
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
        ensure!(
            table.owned(),
            "not a table the controller owns: {}",
            table.name()
        );
        Ok(self.0.query_row(
            "SELECT count(*),coalesce(sum(length(CAST(image AS BLOB))),0)
             FROM game_history_rows WHERE source=?",
            [table.name()],
            |r| Ok((r.get::<_, i64>(0)? as u64, r.get::<_, i64>(1)? as u64)),
        )?)
    }

    /// The journal after `after`, in order, at most `limit` entries: what
    /// the mirror owes Postgres. Empty before the first write.
    pub fn game_journal(&self, after: i64, limit: u32) -> Result<Vec<GameEntry>> {
        let tx = self.0.unchecked_transaction()?;
        journal(&tx)?;
        let mut stmt = tx.prepare(
            "SELECT seq,source,deleted,image FROM game_journal WHERE seq>? ORDER BY seq LIMIT ?",
        )?;
        let rows = stmt.query_map(params![after, limit], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, bool>(2)?,
                r.get::<_, String>(3)?,
            ))
        })?;
        rows.map(|row| {
            let (seq, source, delete, json) = row?;
            Ok(GameEntry {
                seq,
                table: Table::from_name(&source)
                    .filter(|t| t.owned())
                    .context("a journal entry of no game table")?,
                delete,
                json,
            })
        })
        .collect()
    }

    /// How far Postgres holds the journal, and the journal's last entry.
    pub fn game_mirror_position(&self) -> Result<(i64, i64)> {
        let tx = self.0.unchecked_transaction()?;
        journal(&tx)?;
        position(&tx)
    }

    /// Postgres applied the journal from `from` through `to`, in one
    /// transaction of its own: the checkpoint moves to `to` and those
    /// entries go. `from` must follow the checkpoint exactly.
    pub fn ack_game_mirror(&mut self, from: i64, to: i64) -> Result<()> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        journal(&tx)?;
        let (acked, last) = position(&tx)?;
        ensure!(
            from == acked + 1,
            "not the next batch: {from} after {acked}"
        );
        ensure!(from <= to && to <= last, "past the journal: {to} of {last}");
        tx.execute("UPDATE game_mirror SET acked=?", [to])?;
        tx.execute("DELETE FROM game_journal WHERE seq<=?", [to])?;
        tx.commit()?;
        Ok(())
    }

    /// The way back's check, under the paused Rust owner: Postgres holds
    /// every game write, so Node may write its tables again.
    pub fn games_handback(&self, f: Fence) -> Result<()> {
        ensure!(
            f.family == FAMILY && f.executor == Executor::Rust,
            "not the Rust machines owner"
        );
        let tx = self.0.unchecked_transaction()?;
        require(&tx, f, true)?;
        journal(&tx)?;
        let (acked, last) = position(&tx)?;
        ensure!(
            acked == last,
            "the game mirror is behind: {acked} of {last}"
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests;
