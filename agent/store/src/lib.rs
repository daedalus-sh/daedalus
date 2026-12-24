//! The controller owns a single connection. A transaction acquires the
//! writer lock before inspecting the migration history. Never recreate
//! an unreadable store or initialize an unrelated SQLite file.
#![forbid(unsafe_code)]
use anyhow::{ensure, Result};
use rusqlite::{Connection, ErrorCode, OpenFlags, TransactionBehavior};
use std::{path::Path, time::Duration};
const APP_ID: i64 = 0x44414544;
/// The shared schema: 2 has one writer (`migrate.rs`).
pub const VERSION: i64 = 2;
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
            id == APP_ID && (version == 1 || version == VERSION),
            "incompatible controller database"
        );
        ensure!(
            self::version(&tx, "core")? == Some(version),
            "invalid core migration history"
        );
        tx.commit()?;
        if version == 1 {
            migrate::run(&mut db)?;
        }
        write_ahead(&db)?;
        Ok(Self(db))
    }

    /// Bring a store of the last version to this one. Any other is only read:
    /// its open for writing would fold its log into the file.
    pub fn upgrade(file: &Path) -> Result<()> {
        let db = Connection::open_with_flags(
            file,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )?;
        db.busy_timeout(Duration::from_secs(2))?;
        let version: i64 = db.pragma_query_value(None, "user_version", |r| r.get(0))?;
        drop(db);
        if version == 1 {
            Self::open(file)?;
        }
        Ok(())
    }

    /// The file this connection holds, as SQLite resolved it.
    pub fn path(&self) -> Option<&str> {
        self.0.path()
    }

    pub fn schema_version(&self) -> Result<u32> {
        Ok(self
            .0
            .pragma_query_value(None, "user_version", |row| row.get(0))?)
    }
}

/// The version one area of the store is at; none before its tables were made.
fn version(db: &Connection, area: &str) -> Result<Option<i64>> {
    Ok(db.query_row(
        "SELECT max(version) FROM migrations WHERE area=?",
        [area],
        |r| r.get(0),
    )?)
}

/// Write-ahead logging, kept in the file's header: a reader never waits for
/// a commit, nor a commit for a reader. In the default rollback journal a
/// link's check was refused while any commit waited. The change needs the file alone for
/// a moment; one that cannot have it now is left to the next open.
fn write_ahead(db: &Connection) -> Result<()> {
    let mode: String = db.pragma_query_value(None, "journal_mode", |r| r.get(0))?;
    if mode != "wal" {
        match db.pragma_update(None, "journal_mode", "wal") {
            Err(e) if !locked(&e) => return Err(e.into()),
            _ => {}
        }
    }
    Ok(())
}

fn locked(e: &rusqlite::Error) -> bool {
    matches!(
        e.sqlite_error_code(),
        Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked)
    )
}

/// Whether `e` is only another connection holding the store: worth asking
/// again, and nothing about what was asked.
pub fn busy(e: &anyhow::Error) -> bool {
    e.chain().any(|c| c.downcast_ref().is_some_and(locked))
}

/// Whether `e` came from the store's file rather than from what it says.
pub fn from_store(e: &anyhow::Error) -> bool {
    e.chain().any(|c| c.is::<rusqlite::Error>())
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
            INSERT INTO migrations(area,version) VALUES('core',2);
            PRAGMA user_version=2;",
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
        assert_eq!(Store::open(&file)?.schema_version()?, 2);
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
        store.0.pragma_update(None, "user_version", 3)?;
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
        let _ = std::fs::remove_dir_all(dir);
        Ok(())
    }

    /// The link's check opens read-only while others commit. In the rollback
    /// journal a commit that waited for one long read refused every new one.
    #[test]
    fn readers_and_commits_never_wait_for_each_other() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("store-wal-{}", std::process::id()));
        std::fs::create_dir(&dir)?;
        #[cfg(unix)]
        let dir = dir.canonicalize()?;
        let file = dir.join("core.sqlite");
        let mut writer = Store::open(&file)?;
        writer.0.execute_batch("CREATE TABLE t(x)")?;
        let long = Store::enrollment_reader(&file)?;
        let read = long.0.unchecked_transaction()?;
        read.query_row("SELECT count(*) FROM t", [], |r| r.get::<_, i64>(0))?;
        let tx = writer
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute("INSERT INTO t VALUES(1)", [])?;
        let count = |db: &Connection| -> Result<i64> {
            Ok(db.query_row("SELECT count(*) FROM t", [], |r| r.get(0))?)
        };
        assert_eq!(count(&Store::enrollment_reader(&file)?.0)?, 0);
        tx.commit()?;
        assert_eq!(count(&Store::enrollment_reader(&file)?.0)?, 1);
        assert_eq!(count(&read)?, 0);

        // What a crash leaves: the file and its log, no shared index. The
        // read-only door opens it, and sees what was committed.
        let crashed = dir.join("crashed.sqlite");
        std::fs::copy(&file, &crashed)?;
        std::fs::copy(dir.join("core.sqlite-wal"), dir.join("crashed.sqlite-wal"))?;
        assert_eq!(count(&Store::enrollment_reader(&crashed)?.0)?, 1);
        drop(read);

        // A store from before this, held by a reader: left as it is, and
        // changed by a later open.
        let old = dir.join("old.sqlite");
        create(&old)?;
        let mode = |db: &Connection| -> Result<String> {
            Ok(db.pragma_query_value(None, "journal_mode", |r| r.get(0))?)
        };
        let before = Connection::open(&old)?;
        before.execute_batch("BEGIN")?;
        before.query_row("SELECT count(*) FROM migrations", [], |r| {
            r.get::<_, i64>(0)
        })?;
        let now = connect(&old)?;
        write_ahead(&now)?;
        assert_eq!(mode(&now)?, "delete");
        drop(now);
        before.execute_batch("COMMIT")?;
        drop(before);
        assert_eq!(mode(&Store::open(&old)?.0)?, "wal");

        // Told apart from every other failure, through any context.
        let holder = Connection::open(&old)?;
        holder.pragma_update(None, "journal_mode", "delete")?;
        holder.execute_batch("BEGIN EXCLUSIVE")?;
        let error = Store::enrollment_reader(&old)
            .err()
            .expect("an exclusive holder")
            .context("read");
        assert!(busy(&error) && from_store(&error), "{error:#}");
        let other = anyhow::anyhow!("revoked");
        assert!(!busy(&other) && !from_store(&other));
        let _ = std::fs::remove_dir_all(dir);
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
        assert_eq!(Store::open(&file)?.schema_version()?, 2);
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
        assert_eq!(Store::open(&file)?.schema_version()?, 2);
        let empty = dir.join("empty.sqlite");
        std::fs::File::create(&empty)?;
        assert!(Store::open(&empty).is_err());
        assert_eq!(std::fs::metadata(&empty)?.len(), 0);
        let _ = std::fs::remove_dir_all(dir);
        Ok(())
    }
}

pub mod activity;
pub mod apply_ops;
pub mod draft;
pub mod history;
mod migrate;
pub mod module_actions;
pub mod ownership;
pub mod parts;
pub mod people;
pub mod preferences;
pub mod reports;
pub mod sources;
#[cfg(any(test, feature = "testing"))]
pub use migrate::V1;
