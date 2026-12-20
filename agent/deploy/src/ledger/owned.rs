//! The controller's deploy ledger, under its ownership fence. A held handle
//! never outlives its generation as a writer. Since Daedalus 1.0 wave 6.8.6
//! the controller is the only deploy writer: a store that never held the
//! family starts under it (`begin_owned`); the 6.8.4 transfer that moved
//! it from Node is gone, with Node's side.
use super::{Ledger, SCHEMA};
use crate::{
    exporter::{history, FAMILY},
    mirror::{Checkpoint, Table},
    projection,
};
use anyhow::{ensure, Context, Result};
use daedalus_store::{
    ownership::{Executor, Fence},
    Store,
};
use rusqlite::{params, Connection, OpenFlags, TransactionBehavior};
use serde_json::Value;
use std::path::Path;

mod images;
pub mod source;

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

    /// Start the family under the controller on a store that never held it:
    /// a site that never ran the 6.8.4 transfer. The fence must be the
    /// writer's first generation, which the cluster's gate seeds alike
    /// (deploy-gate.sql). The ledger starts empty, at a zero origin. False,
    /// and nothing written, when the store already holds the family, under
    /// any owner: whether that owner may write stays `open_owned`'s call.
    pub fn begin_owned(path: &Path, f: Fence) -> Result<bool> {
        ensure!(
            f.family == FAMILY && f.executor == Executor::Rust && f.generation == 1,
            "a new deploy owner is the Rust writer's first generation"
        );
        let mut store = Store::open(path)?;
        if store.holds_family(FAMILY)? {
            return Ok(false);
        }
        let empty: Rows = Default::default();
        let digest = history(&empty)?;
        store.enroll_owned(f, &digest, |tx| {
            tx.execute_batch(SCHEMA)?;
            tx.execute_batch(TABLES)?;
            tx.execute(
                "INSERT INTO deploy_origin VALUES(1,zeroblob(16),0,?)",
                params![digest.as_slice()],
            )?;
            Ok(())
        })?;
        Ok(true)
    }
}

#[cfg(test)]
mod webhook_tests;
