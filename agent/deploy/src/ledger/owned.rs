//! Durable deploy handoff. This connection is separate from the passive
//! mirror. A held handle never outlives its generation as a writer.
use super::{Ledger, SCHEMA};
use crate::{
    exporter::{history, FAMILY},
    mirror::{Checkpoint, Table},
    projection,
};
use anyhow::{ensure, Context, Result};
use daedalus_store::ownership::{Executor, Fence};
use rusqlite::{params, Connection, OpenFlags, TransactionBehavior};
use serde_json::Value;
use std::path::Path;

mod images;
pub mod source;
pub mod transfer;

type Rows = [Vec<String>; 7];

const TABLES: &str = "
CREATE TABLE IF NOT EXISTS deploy_setup(
 singleton INTEGER PRIMARY KEY CHECK(singleton=1),
 epoch TEXT NOT NULL, generation INTEGER NOT NULL,
 register_sha256 BLOB, setup_apply TEXT
) STRICT;
CREATE TABLE IF NOT EXISTS deploy_origin(
 singleton INTEGER PRIMARY KEY CHECK(singleton=1),
 epoch BLOB NOT NULL, position INTEGER NOT NULL, digest BLOB NOT NULL
) STRICT;
CREATE TABLE IF NOT EXISTS deploy_source(
 name TEXT NOT NULL, id TEXT NOT NULL, image TEXT NOT NULL, projected TEXT,
 PRIMARY KEY(name,id)
) STRICT;";

fn open(path: &Path) -> Result<Connection> {
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    ensure!(
        db.query_row("PRAGMA application_id", [], |r| r.get::<_, i64>(0))? == 0x44414544,
        "controller store required"
    );
    db.pragma_update(None, "foreign_keys", true)?;
    Ok(db)
}

fn name(e: Executor) -> &'static str {
    match e {
        Executor::Legacy => "legacy",
        Executor::Rust => "rust",
    }
}
fn state(db: &Connection, f: Fence) -> Result<Option<(bool, Option<Vec<u8>>)>> {
    use rusqlite::OptionalExtension;
    ensure!(f.family == FAMILY, "wrong family");
    Ok(db.query_row("SELECT paused, checkpoint FROM owners WHERE family='deploy' AND epoch=? AND executor=? AND generation=?",params![f.epoch,name(f.executor),f.generation],|r|Ok((r.get(0)?,r.get(1)?))).optional()?)
}

impl Ledger {
    pub fn open_owned(path: &Path, f: Fence) -> Result<Self> {
        let db = open(path)?;
        ensure!(
            f.executor == Executor::Rust && matches!(state(&db, f)?, Some((false, Some(_)))),
            "deploy owner not active"
        );
        db.query_row("SELECT 1 FROM deploy_origin WHERE singleton=1", [], |_| {
            Ok(())
        })?;
        db.execute_batch("CREATE TEMP TABLE holder(epoch TEXT,generation INTEGER) STRICT;")?;
        db.execute(
            "INSERT INTO holder VALUES(?,?)",
            params![f.epoch, f.generation],
        )?;
        for table in [
            "deploy_builds",
            "deploy_deployments",
            "deploy_deliveries",
            "deploy_requests",
            "deploy_locks",
            "deploy_delivery_receipts",
            "deploy_dispatch",
            "deploy_source",
        ] {
            for op in ["INSERT", "UPDATE", "DELETE"] {
                db.execute_batch(&format!("CREATE TEMP TRIGGER fence_{table}_{op} BEFORE {op} ON main.{table}
 WHEN NOT EXISTS(SELECT 1 FROM owners JOIN holder USING(epoch,generation) WHERE family='deploy' AND executor='rust' AND paused=0 AND checkpoint IS NOT NULL)
 BEGIN SELECT RAISE(ABORT,'stale deploy owner'); END;"))?;
            }
        }
        Ok(Self { db })
    }

    /// Read one consistent snapshot. The checkpoint identifies the import,
    /// not the revision of a later Rust edit. Never authorize a write from it.
    pub fn owned_snapshot(path: &Path, fence: Fence) -> Result<projection::Copy> {
        let source = Self::open_owned(path, fence)?;
        let tx = source.db.unchecked_transaction()?;
        ensure!(
            matches!(state(&tx, fence)?, Some((false, Some(_)))),
            "stale deploy snapshot"
        );
        let at = tx.query_row(
            "SELECT epoch,position FROM deploy_origin WHERE singleton=1",
            [],
            |row| {
                Ok(Checkpoint {
                    epoch: row.get(0)?,
                    position: row.get(1)?,
                })
            },
        )?;
        let rows = source.images()?;
        tx.commit()?;
        Ok(projection::from_rows(at, rows)?)
    }

    fn drained(&self) -> Result<()> {
        let pending: bool =
            self.db
                .query_row("SELECT EXISTS(SELECT 1 FROM deploy_dispatch)", [], |row| {
                    row.get(0)
                })?;
        ensure!(!pending, "unresolved dispatch");
        ensure!(self.live_builds()?.is_empty() && !self.db.query_row("SELECT EXISTS(SELECT 1 FROM deploy_locks) OR EXISTS(SELECT 1 FROM deploy_requests WHERE outcome IS NULL)",[],|r|r.get::<_,bool>(0))?,"queued or unresolved deploy work");
        Ok(())
    }

    fn load(&mut self, f: Fence, at: Checkpoint, rows: &Rows) -> Result<()> {
        let apps = projection::registry(&rows[0], &rows[1], &rows[2])?;
        let builds = projection::history(&rows[4], &apps)?;
        ensure!(builds.len() == rows[4].len(), "orphaned build");
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        ensure!(
            state(&tx, f)? == Some((true, None)) && f.executor == Executor::Legacy,
            "paused legacy owner required"
        );
        tx.execute_batch(
            "DELETE FROM deploy_builds; DELETE FROM deploy_deployments; DELETE FROM deploy_source;",
        )?;
        for build in &builds {
            Self::import_into(&tx, build)?;
        }
        for raw in &rows[3] {
            let d = projection::deployment(&serde_json::from_str(raw)?)?;
            Self::deploy_into(&tx, &[d])?;
        }
        for raw in &rows[5] {
            let v: Value = serde_json::from_str(raw)?;
            let t = v["received_at"]
                .as_str()
                .and_then(crate::builds::parse_time)
                .context("invalid delivery time")?;
            let id = Table::GithubDeliveries.key(&v)?;
            let event = v["event"].as_str().context("missing event")?;
            let outcome = v["outcome"].as_str().context("missing outcome")?;
            let action = v["action"].as_str();
            // A receipt and branch edge must never attach to a different replay.
            ensure!(tx.execute("INSERT INTO deploy_deliveries(id,event,action,outcome,received_at) VALUES(?,?,?,?,?)
 ON CONFLICT(id) DO UPDATE SET event=excluded.event WHERE event=excluded.event AND action IS excluded.action AND outcome=excluded.outcome AND received_at=excluded.received_at",params![id,event,action,outcome,t])?==1,"delivery identity changed");
        }
        for (table, records) in Table::ALL.into_iter().zip(rows) {
            for raw in records {
                let id = table.key(&serde_json::from_str(raw)?)?;
                tx.execute(
                    "INSERT INTO deploy_source(name,id,image) VALUES(?,?,?)",
                    params![table.name(), id, raw],
                )?;
            }
        }
        tx.execute("DELETE FROM deploy_deliveries WHERE id NOT IN(SELECT id FROM deploy_source WHERE name='github_deliveries')",[])?;
        tx.execute("DELETE FROM deploy_delivery_receipts WHERE id NOT IN(SELECT id FROM deploy_deliveries)",[])?;
        for table in images::TYPED {
            let typed = images::typed(&tx, table)?;
            ensure!(
                typed.len() == rows[table as usize].len(),
                "incomplete typed import"
            );
            for (id, image) in typed {
                ensure!(
                    tx.execute(
                        "UPDATE deploy_source SET projected=? WHERE name=? AND id=?",
                        params![image.to_string(), table.name(), id]
                    )? == 1,
                    "unmatched typed row"
                );
            }
        }
        tx.execute(
            "INSERT OR REPLACE INTO deploy_origin VALUES(1,?,?,?)",
            params![at.epoch, at.position, history(rows)?],
        )?;
        tx.commit()?;
        Ok(())
    }

    fn original(&self, at: Checkpoint, rows: &Rows) -> Result<bool> {
        Ok(self.db.query_row(
            "SELECT EXISTS(SELECT 1 FROM deploy_origin WHERE epoch=? AND position=? AND digest=?)",
            params![at.epoch, at.position, history(rows)?],
            |r| r.get(0),
        )?)
    }
}

#[cfg(test)]
mod webhook_tests;
