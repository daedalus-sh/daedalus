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
        // A missing store is built whole beside it and only then linked into
        // place: a crash part-way leaves a stray temporary file, never an
        // empty or half-made store that every later open would refuse.
        match std::fs::symlink_metadata(file) {
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => create(file)?,
            Err(e) => return Err(e.into()),
        }
        let mut db = connect(file)?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let id: i64 = tx.pragma_query_value(None, "application_id", |r| r.get(0))?;
        let version: i64 = tx.pragma_query_value(None, "user_version", |r| r.get(0))?;
        ensure!(
            id == APP_ID && version == 1,
            "incompatible controller database"
        );
        ensure!(
            tx.query_row(
                "SELECT max(version) FROM migrations WHERE area='core'",
                [],
                |r| r.get::<_, i64>(0)
            )? == 1,
            "invalid core migration history"
        );
        tx.commit()?;
        ownership::upgrade(&mut db)?;
        Ok(Self(db))
    }

    pub fn schema_version(&self) -> Result<u32> {
        Ok(self
            .0
            .pragma_query_value(None, "user_version", |row| row.get(0))?)
    }
}

fn connect(file: &Path) -> Result<Connection> {
    let db = Connection::open_with_flags(
        file,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )?;
    db.busy_timeout(Duration::from_secs(2))?;
    db.pragma_update(None, "foreign_keys", true)?;
    db.pragma_update(None, "trusted_schema", false)?;
    Ok(db)
}

/// A fresh store in a new temporary file in `file`'s directory, synced, then
/// hard-linked to `file`, which fails rather than replace a store another
/// open made meanwhile (that one is then validated like any other).
fn create(file: &Path) -> Result<()> {
    use std::sync::atomic::{AtomicU32, Ordering};
    static COUNT: AtomicU32 = AtomicU32::new(0);
    let dir = file
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let name = file
        .file_name()
        .ok_or_else(|| anyhow::anyhow!("store path has no file name"))?;
    let temp = dir.join(format!(
        ".{}.{}-{}.new",
        name.to_string_lossy(),
        std::process::id(),
        COUNT.fetch_add(1, Ordering::Relaxed)
    ));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let made = options.open(&temp)?;
    let result = (|| -> Result<()> {
        let mut db = connect(&temp)?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.pragma_update(None, "application_id", APP_ID)?;
        tx.execute_batch(
            "CREATE TABLE migrations (
            area TEXT NOT NULL, version INTEGER NOT NULL CHECK(version > 0),
            applied_at INTEGER NOT NULL DEFAULT(unixepoch()),
            PRIMARY KEY(area,version)) STRICT;
            INSERT INTO migrations(area,version) VALUES('core',1);
            PRAGMA user_version=1;",
        )?;
        tx.commit()?;
        db.close().map_err(|(_, e)| e)?;
        made.sync_all()?;
        if let Err(e) = std::fs::hard_link(&temp, file) {
            ensure!(e.kind() == std::io::ErrorKind::AlreadyExists, e);
        }
        #[cfg(unix)]
        std::fs::File::open(dir)?.sync_all()?;
        Ok(())
    })();
    let _ = std::fs::remove_file(&temp);
    result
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

    /// The store used to be created empty and filled by a later transaction:
    /// a crash between the two left a 0-byte file refused on every open.
    /// Now an interrupted creation leaves only a stray temporary file, which
    /// neither blocks the next open nor is taken for the store; an empty file
    /// at the store's own path is still someone else's and still refused.
    #[test]
    fn interrupted_creation_never_leaves_an_empty_store() -> Result<()> {
        // macOS may name the system temp directory through /var. Resolve
        // only that parent, keeping SQLite's no-follow check on the file.
        let temp = std::env::temp_dir();
        #[cfg(unix)]
        let temp = temp.canonicalize()?;
        let dir = temp.join(format!("store-new-{}", std::process::id()));
        std::fs::create_dir(&dir)?;
        let file = dir.join("core.sqlite");
        let stray = dir.join(".core.sqlite.1-0.new");
        std::fs::File::create(&stray)?;
        assert_eq!(Store::open(&file)?.schema_version()?, 1);
        assert!(std::fs::metadata(&file)?.len() > 0);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&file)?.permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        let mut left: Vec<_> = std::fs::read_dir(&dir)?
            .map(|e| e.map(|e| e.file_name()))
            .collect::<Result<_, _>>()?;
        left.sort();
        assert_eq!(
            left,
            [stray.file_name().unwrap(), file.file_name().unwrap()]
        );
        // A second creation racing the first finds the store in place and
        // keeps it.
        create(&file)?;
        assert_eq!(Store::open(&file)?.schema_version()?, 1);
        let empty = dir.join("empty.sqlite");
        std::fs::File::create(&empty)?;
        assert!(Store::open(&empty).is_err());
        assert_eq!(std::fs::metadata(&empty)?.len(), 0);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }
}

pub mod apply_ops;
pub mod catalog;
pub mod draft;
pub mod history;
pub mod module_actions;
pub mod ownership;
pub mod people;
pub mod preferences;
pub mod reports;
