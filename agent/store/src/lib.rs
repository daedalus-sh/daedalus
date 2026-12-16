//! The controller owns a single connection. A transaction acquires the
//! writer lock before inspecting the migration history. Never recreate
//! an unreadable store or initialize an unrelated SQLite file.
#![forbid(unsafe_code)]
use anyhow::{ensure, Result};
use rusqlite::{Connection, OpenFlags, TransactionBehavior};
use std::{path::Path, time::Duration};
const APP_ID: i64 = 0x44414544;
pub struct Store(Connection);
impl Store {
    pub fn open(file: &Path) -> Result<Self> {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let created = match options.open(file) {
            Ok(_) => true,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => false,
            Err(e) => return Err(e.into()),
        };
        let mut db = Connection::open_with_flags(
            file,
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )?;
        db.busy_timeout(Duration::from_secs(2))?;
        db.pragma_update(None, "foreign_keys", true)?;
        db.pragma_update(None, "trusted_schema", false)?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let id: i64 = tx.pragma_query_value(None, "application_id", |r| r.get(0))?;
        let version: i64 = tx.pragma_query_value(None, "user_version", |r| r.get(0))?;
        if created && id == 0 && version == 0 {
            ensure!(
                tx.query_row("SELECT count(*) FROM sqlite_schema", [], |r| r
                    .get::<_, i64>(0))?
                    == 0,
                "unrecognized database"
            );
            tx.pragma_update(None, "application_id", APP_ID)?;
            tx.execute_batch(
                "CREATE TABLE migrations (
                area TEXT NOT NULL, version INTEGER NOT NULL CHECK(version > 0),
                applied_at INTEGER NOT NULL DEFAULT(unixepoch()),
                PRIMARY KEY(area,version)) STRICT;
                INSERT INTO migrations(area,version) VALUES('core',1);
                PRAGMA user_version=1;",
            )?;
        } else {
            ensure!(
                id == APP_ID && version == 1,
                "incompatible controller database"
            );
        }
        ensure!(
            tx.query_row(
                "SELECT max(version) FROM migrations WHERE area='core'",
                [],
                |r| r.get::<_, i64>(0)
            )? == 1,
            "invalid core migration history"
        );
        tx.commit()?;
        Ok(Self(db))
    }

    pub fn schema_version(&self) -> Result<u32> {
        Ok(self
            .0
            .pragma_query_value(None, "user_version", |row| row.get(0))?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn migration_is_idempotent_and_refuses_later_schemas() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("store-{}", std::process::id()));
        std::fs::create_dir(&dir)?;
        // macOS temp_dir can be under /var, a symlink to /private/var.
        #[cfg(unix)]
        let dir = dir.canonicalize()?;
        let file = dir.join("core.sqlite");
        assert_eq!(Store::open(&file)?.schema_version()?, 1);
        #[cfg(unix)]
        {
            let link = dir.join("alias.sqlite");
            std::os::unix::fs::symlink(&file, &link)?;
            assert!(Store::open(&link).is_err());
        }
        let store = Store::open(&file)?;
        assert_eq!(
            store
                .0
                .query_row("SELECT count(*) FROM migrations", [], |r| r
                    .get::<_, i64>(0))?,
            1
        );
        store.0.pragma_update(None, "user_version", 2)?;
        drop(store);
        assert!(Store::open(&file).is_err());
        let foreign = dir.join("foreign.sqlite");
        Connection::open(&foreign)?.execute("CREATE TABLE foreign_data(x)", [])?;
        assert!(Store::open(&foreign).is_err());
        let empty = dir.join("empty.sqlite");
        std::fs::File::create(&empty)?;
        assert!(Store::open(&empty).is_err());
        let damaged = dir.join("invalid");
        std::fs::write(&damaged, b"not a database")?;
        assert!(Store::open(&damaged).is_err());
        assert_eq!(std::fs::read(&damaged)?, b"not a database");
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }
}

pub mod catalog;
pub mod history;
pub mod ownership;
pub mod reports;
