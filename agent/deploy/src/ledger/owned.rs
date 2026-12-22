//! The deploy tables of the controller's store. The family has started when
//! the store's `migrations` table names it: only `begin_owned` writes that
//! row, so a restored or foreign file is never taken for an empty ledger.
use super::{Ledger, SCHEMA};
use crate::{mirror::Table, projection};
use anyhow::{ensure, Context, Result};
use daedalus_store::Store;
use rusqlite::{params, Connection, OpenFlags, TransactionBehavior};
use serde_json::Value;
use std::path::Path;

mod images;
pub mod source;

pub const FAMILY: &str = "deploy";

type Rows = [Vec<String>; 7];

const TABLES: &str = "
CREATE TABLE IF NOT EXISTS deploy_setup(
 singleton INTEGER PRIMARY KEY CHECK(singleton=1),
 register_sha256 BLOB, setup_apply TEXT
) STRICT;
CREATE TABLE IF NOT EXISTS deploy_source(
 name TEXT NOT NULL, id TEXT NOT NULL, image TEXT NOT NULL, projected TEXT,
 PRIMARY KEY(name,id)
) STRICT;";

fn open(path: &Path) -> Result<Connection> {
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    ensure!(
        db.query_row("PRAGMA application_id", [], |r| r.get::<_, i64>(0))? == 0x44414544
            && db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))?
                == daedalus_store::VERSION,
        "controller store required"
    );
    db.pragma_update(None, "foreign_keys", true)?;
    Ok(db)
}

impl Ledger {
    /// Fails on a store where the family has not started.
    pub fn open_owned(path: &Path) -> Result<Self> {
        let db = open(path)?;
        ensure!(
            db.query_row(
                "SELECT EXISTS(SELECT 1 FROM migrations WHERE area=?)",
                [FAMILY],
                |r| r.get::<_, bool>(0)
            )?,
            "deploy ledger not started"
        );
        Ok(Self { db })
    }

    /// Read one consistent snapshot. Never authorize a write from it.
    pub fn owned_snapshot(path: &Path) -> Result<projection::Copy> {
        let source = Self::open_owned(path)?;
        let tx = source.db.unchecked_transaction()?;
        let rows = source.images()?;
        tx.commit()?;
        Ok(projection::from_rows(rows)?)
    }

    /// Start an empty ledger on a store that has none. False, and nothing
    /// written, when it has one.
    pub fn begin_owned(path: &Path) -> Result<bool> {
        Store::open(path)?.begin_family(FAMILY, |tx| {
            tx.execute_batch(SCHEMA)?;
            tx.execute_batch(TABLES)?;
            tx.execute("INSERT INTO migrations(area,version) VALUES(?,1)", [FAMILY])?;
            Ok(())
        })
    }
}

#[cfg(test)]
mod migrated_tests;
#[cfg(test)]
mod webhook_tests;
