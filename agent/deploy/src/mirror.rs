//! The passive copy of Node's deploy tables (wave 6.8.2), kept in the
//! controller's store. Node's six tables stay the authority in PostgreSQL;
//! the capture nix installs beside them (nix/stacks/daedalus/assets/
//! deploy-capture.sql) queues every committed change in commit order, and
//! the controller follows that queue here, one committed transaction at a
//! time (agent/src/service/deploy.rs).
//!
//! The protocol is the game history's (daedalus-store `history`): a
//! consistent snapshot first, then position N+1 of the epoch held and
//! nothing else, so a duplicate or a skipped transaction is refused at the
//! checkpoint; only the source's positive answer (the batch is no longer
//! kept, or the epoch changed) takes a fresh snapshot, staged and swapped in
//! one transaction. Each row is kept as the image PostgreSQL rendered, so
//! the comparison with the source is by count and content, byte for byte.
//!
//! Its own connection to the store file, its own tables (`deploy_mirror_*`)
//! and its own migration area (`deploy_history`). The store must already be
//! the controller's (`daedalus_store::Store::open` validates and creates it;
//! this refuses any other file). Never network code under a transaction.
use rusqlite::{params, Connection, OpenFlags, TransactionBehavior};
use serde_json::Value;
use std::path::Path;
use std::time::Duration;

pub type Result<T> = std::result::Result<T, Error>;

/// What went wrong, in words that carry no row content.
#[derive(Debug)]
pub struct Error(String);
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Error {}
impl Error {
    /// A failure of the source (its transport, or what it sent), in words
    /// that carry no row content.
    pub fn source(why: impl Into<String>) -> Self {
        Self(why.into())
    }
}
impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Self {
        Self(format!("store: {e}"))
    }
}
fn fail<T>(why: &str) -> Result<T> {
    Err(Error(why.into()))
}
macro_rules! ensure {
    ($cond:expr, $why:expr) => {
        if !$cond {
            return fail($why);
        }
    };
}

/// The controller's store marks itself so (daedalus-store `APP_ID`).
const APP_ID: i64 = 0x44414544;
/// The most logical image bytes one batch or one row may carry.
const CAP: usize = 64 * 1024 * 1024;
const ROW_MAX: usize = 8 * 1024 * 1024;
const BATCH_ROWS: usize = 100_000;
const AREA: &str = "deploy_history";

/// Node's six tables of area 6.8, each keyed by `id` alone, and the deploy
/// platform's rows of `settings`, keyed by `key` (`SETTINGS_KEYS` only).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Table {
    Apps,
    AppEnvVars,
    AppTasks,
    Deployments,
    Builds,
    GithubDeliveries,
    Settings,
}

/// The `settings` keys the capture takes (deploy-capture.sql `settings_keys`):
/// the copy refuses any other.
pub const SETTINGS_KEYS: [&str; 4] = [
    "builds.lastSweep",
    "builds.reportFailures",
    "github.app.creation",
    "github.app.pendingApply",
];

impl Table {
    pub const ALL: [Table; 7] = [
        Self::Apps,
        Self::AppEnvVars,
        Self::AppTasks,
        Self::Deployments,
        Self::Builds,
        Self::GithubDeliveries,
        Self::Settings,
    ];
    /// The source table's name, as PostgreSQL and the change stream spell it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Apps => "apps",
            Self::AppEnvVars => "app_env_vars",
            Self::AppTasks => "app_tasks",
            Self::Deployments => "deployments",
            Self::Builds => "builds",
            Self::GithubDeliveries => "github_deliveries",
            Self::Settings => "settings",
        }
    }
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|t| t.name() == name)
    }
    /// The row's `id` (a uuid, or GitHub's delivery id), or a deploy
    /// setting's `key`.
    pub(crate) fn key(self, value: &Value) -> Result<String> {
        if self == Self::Settings {
            return match value.get("key").and_then(Value::as_str) {
                Some(key) if SETTINGS_KEYS.contains(&key) => Ok(key.into()),
                _ => fail("a settings row the deploy history does not take"),
            };
        }
        match value.get("id").and_then(Value::as_str) {
            Some(id) if !id.is_empty() && id.len() <= 4096 && !id.contains('\0') => Ok(id.into()),
            _ => fail("invalid deploy history identity"),
        }
    }
}

/// One committed change: a complete row image, or the old key for a deletion.
pub struct Change<'a> {
    pub table: Table,
    pub json: &'a str,
    pub delete: bool,
}

impl Change<'_> {
    fn identity(&self, remaining: &mut usize) -> Result<(&'static str, String)> {
        ensure!(self.json.len() <= ROW_MAX, "deploy history row too large");
        *remaining = match remaining.checked_sub(self.json.len()) {
            Some(left) => left,
            None => return fail("deploy history batch too large"),
        };
        let value: Value = match serde_json::from_str(self.json) {
            Ok(v) => v,
            Err(_) => return fail("invalid deploy history row"),
        };
        ensure!(value.is_object(), "invalid deploy history row");
        Ok((self.table.name(), self.table.key(&value)?))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Checkpoint {
    pub epoch: [u8; 16],
    pub position: i64,
}
impl Checkpoint {
    fn valid(self) -> bool {
        self.epoch != [0; 16] && self.position >= 0
    }
}

/// A batch as the source announced it: its count and bytes come from the
/// source's own bookkeeping, independently of the rows that follow.
pub struct Batch {
    at: Checkpoint,
    rows: Vec<(Table, bool, String)>,
    count: usize,
    remaining: usize,
}

impl Batch {
    pub fn new(at: Checkpoint, count: usize, bytes: usize) -> Result<Self> {
        ensure!(
            at.valid() && count <= BATCH_ROWS && bytes <= CAP && (count == 0) == (bytes == 0),
            "invalid deploy history header"
        );
        Ok(Self {
            at,
            rows: Vec::new(),
            count,
            remaining: bytes,
        })
    }
    pub fn push(&mut self, index: usize, table: Table, delete: bool, json: String) -> Result<()> {
        ensure!(
            index == self.rows.len()
                && index < self.count
                && !json.is_empty()
                && json.len() <= ROW_MAX
                && json.len() <= self.remaining,
            "invalid deploy history row or sequence"
        );
        self.remaining -= json.len();
        self.rows.push((table, delete, json));
        Ok(())
    }
    fn changes(&self) -> Result<Vec<Change<'_>>> {
        ensure!(
            self.rows.len() == self.count && self.remaining == 0,
            "incomplete deploy history page"
        );
        Ok(self
            .rows
            .iter()
            .map(|(table, delete, json)| Change {
                table: *table,
                delete: *delete,
                json,
            })
            .collect())
    }
}

/// A transport failure or an incomplete batch is an error. Only the source
/// can positively say a batch is gone or the epoch changed.
pub enum Next {
    Current(Checkpoint),
    Transaction(Batch),
    Gap(Checkpoint),
}

pub trait Source {
    /// Every captured table and the head they stand at, in one consistent read.
    fn snapshot(&mut self, sink: &mut Snapshot<'_>) -> Result<()>;
    fn next(&mut self, after: Checkpoint) -> Result<Next>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Progress {
    Seeded(Checkpoint),
    Advanced(Checkpoint),
    Replaced(Checkpoint),
    Current(Checkpoint),
}

/// A snapshot, spooled row by row into a connection-local temp table, so the
/// store is never locked while the source is read.
pub struct Snapshot<'a> {
    db: &'a Connection,
    at: Option<Checkpoint>,
    count: usize,
    received: usize,
    remaining: usize,
    failed: bool,
}

impl Snapshot<'_> {
    pub fn begin(&mut self, at: Checkpoint, count: usize, bytes: usize) -> Result<()> {
        ensure!(!self.failed, "failed deploy history snapshot");
        self.failed = true;
        ensure!(
            self.at.is_none()
                && at.valid()
                && count <= 1_000_000
                && bytes <= 512 * 1024 * 1024
                && (count == 0) == (bytes == 0),
            "invalid deploy snapshot header"
        );
        self.at = Some(at);
        self.count = count;
        self.remaining = bytes;
        self.failed = false;
        Ok(())
    }
    pub fn push(&mut self, index: usize, table: Table, json: &str) -> Result<()> {
        ensure!(!self.failed, "failed deploy history snapshot");
        self.failed = true;
        ensure!(
            self.at.is_some() && index == self.received && index < self.count,
            "invalid deploy snapshot sequence"
        );
        let (source, key) = Change {
            table,
            json,
            delete: false,
        }
        .identity(&mut self.remaining)?;
        let inserted = self
            .db
            .prepare_cached("INSERT OR IGNORE INTO temp.deploy_snapshot VALUES(?,?,?)")?
            .execute(params![source, key, json])?;
        ensure!(inserted == 1, "duplicate identity in deploy snapshot");
        self.received += 1;
        self.failed = false;
        Ok(())
    }
}

enum Write {
    Seed,
    Replace(Checkpoint),
    Advance,
}

/// The copy, over its own connection to the controller's store.
pub struct Mirror {
    db: Connection,
}

impl Mirror {
    /// The controller's store at `file`, which must already exist as one.
    pub fn open(file: &Path) -> Result<Self> {
        let db = Connection::open_with_flags(
            file,
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )?;
        db.busy_timeout(Duration::from_secs(2))?;
        db.pragma_update(None, "foreign_keys", true)?;
        db.pragma_update(None, "trusted_schema", false)?;
        let id: i64 = db.pragma_query_value(None, "application_id", |r| r.get(0))?;
        ensure!(id == APP_ID, "not the controller's store");
        Ok(Self { db })
    }

    fn version(tx: &Connection) -> Result<Option<i64>> {
        Ok(tx.query_row(
            "SELECT max(version) FROM migrations WHERE area=?",
            [AREA],
            |r| r.get(0),
        )?)
    }

    /// Where the copy stands; `None` before its first snapshot. A missing
    /// migration is the only fresh state; anything else unknown fails closed.
    pub fn checkpoint(&mut self) -> Result<Option<Checkpoint>> {
        let tx = self.db.transaction()?;
        let Some(version) = Self::version(&tx)? else {
            return Ok(None);
        };
        ensure!(version == 1, "incompatible deploy history version");
        let at = tx.query_row(
            "SELECT epoch,position FROM deploy_mirror_position WHERE singleton=1",
            [],
            |r| {
                Ok(Checkpoint {
                    epoch: r.get(0)?,
                    position: r.get(1)?,
                })
            },
        )?;
        ensure!(at.valid(), "invalid deploy history checkpoint");
        Ok(Some(at))
    }

    /// Every row of the copy as its table and image, and the checkpoint they
    /// stand at, from one read. `None` before the first snapshot.
    pub fn scan(&mut self, mut each: impl FnMut(Table, &str)) -> Result<Option<Checkpoint>> {
        let Some(at) = self.checkpoint()? else {
            return Ok(None);
        };
        let tx = self.db.transaction()?;
        let same: bool = tx.query_row(
            "SELECT epoch=? AND position=? FROM deploy_mirror_position WHERE singleton=1",
            params![at.epoch, at.position],
            |r| r.get(0),
        )?;
        ensure!(same, "deploy history moved during scan");
        {
            let mut query = tx.prepare("SELECT source,image FROM deploy_mirror_rows")?;
            let mut rows = query.query([])?;
            while let Some(row) = rows.next()? {
                let Some(table) = Table::from_name(row.get_ref(0)?.as_str().unwrap_or("")) else {
                    return fail("unknown table in the deploy history copy");
                };
                each(table, row.get_ref(1)?.as_str().unwrap_or(""));
            }
        }
        tx.commit()?;
        Ok(Some(at))
    }

    /// One table's images, in `id` order, and the checkpoint they stand at.
    pub fn rows(&mut self, table: Table) -> Result<Option<(Checkpoint, Vec<String>)>> {
        Ok(self
            .tables(&[table])?
            .map(|(at, mut all)| (at, all.pop().unwrap_or_default())))
    }

    /// Several tables' images, each in `id` order, read in one transaction so
    /// that together they stand at one checkpoint.
    pub fn tables(&mut self, tables: &[Table]) -> Result<Option<(Checkpoint, Vec<Vec<String>>)>> {
        let Some(at) = self.checkpoint()? else {
            return Ok(None);
        };
        let tx = self.db.transaction()?;
        let same: bool = tx.query_row(
            "SELECT epoch=? AND position=? FROM deploy_mirror_position WHERE singleton=1",
            params![at.epoch, at.position],
            |r| r.get(0),
        )?;
        ensure!(same, "deploy history moved during read");
        let mut all = Vec::with_capacity(tables.len());
        {
            let mut query = tx
                .prepare("SELECT image FROM deploy_mirror_rows WHERE source=? ORDER BY identity")?;
            for table in tables {
                let rows = query.query_map([table.name()], |r| r.get::<_, String>(0))?;
                all.push(rows.collect::<std::result::Result<Vec<_>, _>>()?);
            }
        }
        tx.commit()?;
        Ok(Some((at, all)))
    }

    /// One unit of work: seed, advance by one transaction, replace after a
    /// gap, or say the copy is current. No transaction spans a source read.
    pub fn follow(&mut self, source: &mut impl Source) -> Result<Progress> {
        let Some(cursor) = self.checkpoint()? else {
            return self.load(source, None).map(Progress::Seeded);
        };
        match source.next(cursor)? {
            Next::Current(head) => {
                ensure!(
                    head == cursor && self.checkpoint()? == Some(cursor),
                    "stale deploy history head"
                );
                Ok(Progress::Current(cursor))
            }
            Next::Transaction(batch) => {
                ensure!(
                    batch.at.epoch == cursor.epoch
                        && cursor.position.checked_add(1) == Some(batch.at.position),
                    "out of order deploy history"
                );
                self.advance(batch.at, &batch.changes()?)?;
                Ok(Progress::Advanced(batch.at))
            }
            Next::Gap(head) => {
                ensure!(
                    head.valid() && (cursor.epoch != head.epoch || head.position > cursor.position),
                    "invalid deploy history gap"
                );
                self.load(source, Some((cursor, head)))
                    .map(Progress::Replaced)
            }
        }
    }

    /// The whole copy against one consistent read of the source. A source
    /// that moved meanwhile makes it an error (inconclusive), never a proof.
    pub fn verify(&mut self, source: &mut impl Source) -> Result<bool> {
        self.staged(source, |db, at| {
            let tx = db.transaction()?;
            let same: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM deploy_mirror_position
                    WHERE singleton=1 AND epoch=? AND position=?)",
                params![at.epoch, at.position],
                |r| r.get(0),
            )?;
            ensure!(same, "incompatible deploy history checkpoint");
            ensure!(
                Self::version(&tx)? == Some(1),
                "deploy history missing or incompatible"
            );
            let equal: bool = tx.query_row(
                "SELECT
                (SELECT count(*) FROM deploy_mirror_rows)=(SELECT count(*) FROM temp.deploy_snapshot)
                AND NOT EXISTS(SELECT 1 FROM temp.deploy_snapshot s
                    LEFT JOIN deploy_mirror_rows r USING(source,identity)
                    WHERE r.image IS NOT s.image)",
                [],
                |r| r.get(0),
            )?;
            tx.execute_batch("DROP TABLE temp.deploy_snapshot")?;
            tx.commit()?;
            Ok(equal)
        })
    }

    pub fn advance(&mut self, at: Checkpoint, rows: &[Change<'_>]) -> Result<()> {
        ensure!(at.valid(), "invalid deploy history checkpoint");
        ensure!(!rows.is_empty(), "empty deploy history transaction");
        ensure!(rows.len() <= BATCH_ROWS, "oversized deploy history batch");
        let mut left = CAP;
        let mut items = Vec::with_capacity(rows.len());
        for row in rows {
            let (source, key) = row.identity(&mut left)?;
            items.push((source, key, row));
        }
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        prepare(&tx, at, Write::Advance)?;
        {
            let mut put = tx.prepare(
                "INSERT INTO deploy_mirror_rows VALUES(?,?,?)
                 ON CONFLICT(source,identity) DO UPDATE SET image=excluded.image",
            )?;
            let mut delete =
                tx.prepare("DELETE FROM deploy_mirror_rows WHERE source=? AND identity=?")?;
            for (source, key, row) in items {
                if row.delete {
                    ensure!(
                        delete.execute(params![source, key])? == 1,
                        "missing deploy history deletion"
                    );
                } else {
                    put.execute(params![source, key, row.json])?;
                }
            }
        }
        tx.commit()?;
        Ok(())
    }

    fn staged<T>(
        &mut self,
        source: &mut impl Source,
        run: impl FnOnce(&mut Connection, Checkpoint) -> Result<T>,
    ) -> Result<T> {
        self.db.execute_batch(
            "DROP TABLE IF EXISTS temp.deploy_snapshot;
            CREATE TEMP TABLE deploy_snapshot(
                source TEXT NOT NULL, identity TEXT NOT NULL, image TEXT NOT NULL,
                PRIMARY KEY(source,identity)
            ) STRICT, WITHOUT ROWID;",
        )?;
        let result = (|| {
            let mut sink = Snapshot {
                db: &self.db,
                at: None,
                count: 0,
                received: 0,
                remaining: 0,
                failed: false,
            };
            source.snapshot(&mut sink)?;
            ensure!(
                !sink.failed && sink.received == sink.count && sink.remaining == 0,
                "incomplete deploy history snapshot"
            );
            let Some(at) = sink.at else {
                return fail("missing deploy history snapshot");
            };
            run(&mut self.db, at)
        })();
        if result.is_err() {
            let _ = self
                .db
                .execute_batch("DROP TABLE IF EXISTS temp.deploy_snapshot");
        }
        result
    }

    fn load(
        &mut self,
        source: &mut impl Source,
        gap: Option<(Checkpoint, Checkpoint)>,
    ) -> Result<Checkpoint> {
        self.staged(source, |db, at| {
            let write = if let Some((cursor, head)) = gap {
                ensure!(
                    at.epoch == head.epoch && at.position >= head.position,
                    "deploy history changed during recovery"
                );
                Write::Replace(cursor)
            } else {
                Write::Seed
            };
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            prepare(&tx, at, write)?;
            tx.execute_batch(
                "INSERT INTO deploy_mirror_rows SELECT * FROM temp.deploy_snapshot;
                DROP TABLE temp.deploy_snapshot;",
            )?;
            tx.commit()?;
            Ok(at)
        })
    }
}

fn prepare(tx: &rusqlite::Transaction<'_>, at: Checkpoint, write: Write) -> Result<()> {
    let version = Mirror::version(tx)?;
    match write {
        Write::Replace(old) => {
            ensure!(version == Some(1), "deploy history missing or incompatible");
            ensure!(
                tx.execute(
                    "UPDATE deploy_mirror_position SET epoch=?,position=?
                     WHERE singleton=1 AND epoch=? AND position=?",
                    params![at.epoch, at.position, old.epoch, old.position],
                )? == 1,
                "deploy history advanced during snapshot"
            );
            tx.execute("DELETE FROM deploy_mirror_rows", [])?;
        }
        Write::Seed => {
            ensure!(version.is_none(), "deploy history already initialized");
            tx.execute_batch(
                "CREATE TABLE deploy_mirror_position(
                    singleton INTEGER PRIMARY KEY CHECK(singleton=1),
                    epoch BLOB NOT NULL CHECK(length(epoch)=16),
                    position INTEGER NOT NULL CHECK(position>=0)
                 ) STRICT;
                 CREATE TABLE deploy_mirror_rows(
                    source TEXT NOT NULL,
                    identity TEXT NOT NULL,
                    image TEXT NOT NULL,
                    PRIMARY KEY(source,identity)
                 ) STRICT, WITHOUT ROWID;",
            )?;
            tx.execute("INSERT INTO migrations(area,version) VALUES(?,1)", [AREA])?;
            tx.execute(
                "INSERT INTO deploy_mirror_position VALUES(1,?,?)",
                params![at.epoch, at.position],
            )?;
        }
        Write::Advance => {
            ensure!(version == Some(1), "deploy history missing or incompatible");
            ensure!(
                tx.execute(
                    "UPDATE deploy_mirror_position SET position=?
                     WHERE singleton=1 AND epoch=? AND position=?",
                    params![at.position, at.epoch, at.position - 1],
                )? == 1,
                "stale, duplicate or missing deploy history transaction"
            );
        }
    }
    Ok(())
}

/// Per table, the number of rows and an order-free digest of their images:
/// the sum, modulo 2^64, of the first eight bytes of each image's SHA-256
/// read big-endian. Equal for the same rows in any order, so a reader with
/// the source alone can check the copy (check-deploy-mirror.sh).
pub fn digest(rows: impl IntoIterator<Item = (Table, String)>) -> Vec<(Table, u64, u64)> {
    use sha2::{Digest, Sha256};
    let mut sums: std::collections::BTreeMap<Table, (u64, u64)> =
        Table::ALL.iter().map(|t| (*t, (0, 0))).collect();
    for (table, image) in rows {
        let hash = Sha256::digest(image.as_bytes());
        let mut first = [0; 8];
        first.copy_from_slice(&hash[..8]);
        let sum = sums.entry(table).or_default();
        sum.0 += 1;
        sum.1 = sum.1.wrapping_add(u64::from_be_bytes(first));
    }
    sums.into_iter().map(|(t, (n, d))| (t, n, d)).collect()
}
