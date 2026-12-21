//! Passive history of area 6.3: the game tables and `nodes`. No
//! subscriptions or authority; read only by the handlers that answer
//! beside Node (read.rs). The
//! source must emit a consistent snapshot followed by committed batches in
//! uninterrupted order. A database sequence assigned before commit does
//! not satisfy that contract. Never run network code under this transaction.
use super::*;
pub mod follow;
mod own;
pub mod read;
mod snapshot;
pub use own::GameEntry;
use rusqlite::params;
use serde_json::Value;
enum Write {
    Seed,
    Replace(Checkpoint),
    Advance,
}
const CAP: usize = 64 * 1024 * 1024;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Table {
    LeagueLatest,
    LeagueGames,
    LeagueFrames,
    AoeClients,
    AoeGames,
    AoeOps,
    AoeNames,
    Nodes,
    Settings,
    RunnerJobs,
    Runners,
}
/// The `settings` rows the copy holds: an allowlist, never the table. A
/// settings row can hold anything the app keeps; the capture shows the
/// reader these alone (`history.settings`, history-capture.sql), and the
/// store refuses any other.
pub const SETTINGS: &[&str] = &["providers.box"];
impl Table {
    pub const ALL: [Table; 11] = [
        Self::LeagueGames,
        Self::LeagueFrames,
        Self::LeagueLatest,
        Self::AoeClients,
        Self::AoeGames,
        Self::AoeOps,
        Self::AoeNames,
        Self::Nodes,
        Self::Settings,
        Self::RunnerJobs,
        Self::Runners,
    ];
    /// What the follower still reads from PostgreSQL (6.3.6): the
    /// allowlisted `settings` rows alone. The nine tables Rust owns are
    /// the store's own, and Postgres's `nodes` is gone, the registry
    /// (ownership/machines.rs) being the machines' only copy.
    pub const FOLLOWED: [Table; 1] = [Self::Settings];
    /// The source table's name, as PostgreSQL and the change stream spell it.
    pub fn name(self) -> &'static str {
        self.spec().0
    }
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|t| t.name() == name)
    }
    /// The relation the snapshot reads: the table itself, for `settings` the
    /// view of its captured keys, for `league_frames` the view that adds each
    /// body's stored size (`body_bytes`, as the capture writes it).
    pub fn relation(self) -> String {
        match self {
            Self::Settings => "history.settings".into(),
            Self::LeagueFrames => "history.league_frames".into(),
            t => format!("public.{}", t.name()),
        }
    }
    fn spec(self) -> (&'static str, &'static [&'static str]) {
        match self {
            Self::LeagueLatest => ("league_latest", &["node_id", "kind", "key"]),
            Self::LeagueGames => ("league_games", &["game_id"]),
            Self::LeagueFrames => ("league_frames", &["game_id", "n"]),
            Self::AoeClients => ("aoe_clients", &["node_id"]),
            Self::AoeGames => ("aoe_games", &["key"]),
            Self::AoeOps => ("aoe_ops", &["key", "first"]),
            Self::AoeNames => ("aoe_names", &["kind", "id"]),
            Self::Nodes => ("nodes", &["id"]),
            Self::Settings => ("settings", &["key"]),
            Self::RunnerJobs => ("runner_jobs", &["id"]),
            Self::Runners => ("runners", &["name"]),
        }
    }
    fn key(self, value: &Value) -> Result<String> {
        let mut parts = vec![];
        for &field in self.spec().1 {
            let part = &value[field];
            let valid = match field {
                "game_id" => part.as_i64().is_some(),
                "id" if self == Self::RunnerJobs => part.as_i64().is_some(),
                "id" if self == Self::Nodes => part
                    .as_str()
                    .is_some_and(|s| !s.contains('\0') && s.len() <= 4096),
                "key" if self == Self::Settings => {
                    part.as_str().is_some_and(|s| SETTINGS.contains(&s))
                }
                "n" | "first" | "id" => part.as_i64().is_some_and(|n| i32::try_from(n).is_ok()),
                _ => part
                    .as_str()
                    .is_some_and(|s| !s.contains('\0') && s.len() <= 4096),
            };
            ensure!(valid, "invalid history identity");
            parts.push(part);
        }
        Ok(serde_json::to_string(&parts)?)
    }
}
pub struct Change<'a> {
    pub table: Table,
    /// A complete PostgreSQL row image, or the old key for a deletion.
    pub json: &'a str,
    pub delete: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Checkpoint {
    pub epoch: [u8; 16],
    pub position: i64,
}
impl Change<'_> {
    fn identity(&self, remaining: &mut usize) -> Result<(&'static str, String)> {
        ensure!(self.json.len() <= 8 * 1024 * 1024, "history row too large");
        *remaining = remaining
            .checked_sub(self.json.len())
            .ok_or_else(|| anyhow::anyhow!("history batch too large"))?;
        let value: Value =
            serde_json::from_str(self.json).map_err(|_| anyhow::anyhow!("invalid history row"))?;
        Ok((self.table.spec().0, self.table.key(&value)?))
    }
}
impl Store {
    /// A missing migration is the only fresh state. Missing checkpoint
    /// rows and unknown versions fail closed, including after a restart.
    pub fn history_checkpoint(&mut self) -> Result<Option<Checkpoint>> {
        let tx = self.0.transaction()?;
        let version: Option<i64> = tx.query_row(
            "SELECT max(version) FROM migrations WHERE area='game_history'",
            [],
            |r| r.get(0),
        )?;
        let Some(version) = version else {
            return Ok(None);
        };
        ensure!(version == 1, "incompatible history version");
        let at = tx.query_row(
            "SELECT epoch,position FROM game_history_position WHERE singleton=1",
            [],
            |r| {
                Ok(Checkpoint {
                    epoch: r.get(0)?,
                    position: r.get(1)?,
                })
            },
        )?;
        ensure!(
            at.epoch != [0; 16] && at.position >= 0,
            "invalid history checkpoint"
        );
        Ok(Some(at))
    }

    /// Every row of the copy, as its source table and image, and the
    /// checkpoint they stand at, in one read. `None` before the first seed.
    pub fn history_scan(&mut self, mut each: impl FnMut(&str, &str)) -> Result<Option<Checkpoint>> {
        let Some(at) = self.history_checkpoint()? else {
            return Ok(None);
        };
        let tx = self.0.transaction()?;
        ensure!(
            tx.query_row(
                "SELECT epoch=? AND position=? FROM game_history_position WHERE singleton=1",
                params![at.epoch, at.position],
                |r| r.get::<_, bool>(0),
            )?,
            "history moved during scan"
        );
        {
            let mut query = tx.prepare("SELECT source,image FROM game_history_rows")?;
            let mut rows = query.query([])?;
            while let Some(row) = rows.next()? {
                each(row.get_ref(0)?.as_str()?, row.get_ref(1)?.as_str()?);
            }
        }
        tx.commit()?;
        Ok(Some(at))
    }

    /// Forget the rows of a table the follower no longer reads (6.3.6:
    /// `nodes`), so the copy holds what its source still has. Neither an
    /// owned table nor a followed one; nothing before the first seed.
    /// Answers how many rows went.
    pub fn retire_history(&mut self, table: Table) -> Result<usize> {
        ensure!(
            !table.owned() && !Table::FOLLOWED.contains(&table),
            "not a retired history table"
        );
        if self.history_checkpoint()?.is_none() {
            return Ok(0);
        }
        Ok(self.0.execute(
            "DELETE FROM game_history_rows WHERE source=?",
            [table.name()],
        )?)
    }
    /// One initialization per replica. Loading a snapshot cannot overwrite an
    /// existing replica. The supplied data must already be materialized.
    pub fn seed_history(&mut self, at: Checkpoint, rows: &[Change<'_>]) -> Result<()> {
        self.history_batch(at, rows, Write::Seed)
    }
    /// Recover from a retention gap or a source restore. Read a fresh,
    /// complete snapshot from the authoritative source after observing
    /// expected. Never replace a mirror another worker has advanced.
    pub fn replace_history(
        &mut self,
        expected: Checkpoint,
        at: Checkpoint,
        rows: &[Change<'_>],
    ) -> Result<()> {
        ensure!(
            expected.epoch != [0; 16]
                && expected.position >= 0
                && (at.epoch != expected.epoch || at.position > expected.position),
            "invalid history replacement"
        );
        self.history_batch(at, rows, Write::Replace(expected))
    }
    pub fn advance_history(&mut self, at: Checkpoint, rows: &[Change<'_>]) -> Result<()> {
        self.history_batch(at, rows, Write::Advance)
    }
    /// Compare one complete, consistently encoded source snapshot. Use
    /// canonical PostgreSQL JSON text on both reads. Do not reserialize it
    /// through JavaScript or floating-point numbers. No payload in errors.
    pub fn compare_history(&mut self, at: Checkpoint, rows: &[Change<'_>]) -> Result<bool> {
        ensure!(rows.len() <= 100_000, "oversized comparison");
        let mut expected = std::collections::BTreeMap::new();
        let mut left = CAP;
        for row in rows {
            ensure!(!row.delete, "deletion in comparison");
            let key = row.identity(&mut left)?;
            ensure!(
                expected.insert(key, row.json).is_none(),
                "duplicate identity"
            );
        }
        let tx = self.0.transaction()?;
        let matching: bool = tx.query_row(
            "SELECT EXISTS(
                SELECT 1 FROM game_history_position
                WHERE singleton=1 AND epoch=? AND position=?
                AND (SELECT max(version) FROM migrations WHERE area='game_history')=1
            )",
            params![at.epoch, at.position],
            |r| r.get(0),
        )?;
        ensure!(matching, "incompatible history checkpoint");
        let count: i64 =
            tx.query_row("SELECT count(*) FROM game_history_rows", [], |r| r.get(0))?;
        if count != expected.len() as i64 {
            return Ok(false);
        }
        let mut query =
            tx.prepare("SELECT image FROM game_history_rows WHERE source=? AND identity=?")?;
        for ((source, key), image) in expected {
            let mut found = query.query(params![source, key])?;
            if !matches!(found.next()?,Some(r) if r.get_ref(0)?.as_str()?==image) {
                return Ok(false);
            }
        }
        Ok(true)
    }
    fn history_batch(&mut self, at: Checkpoint, rows: &[Change<'_>], write: Write) -> Result<()> {
        let seed = !matches!(write, Write::Advance);
        ensure!(
            at.epoch != [0; 16] && at.position >= 0,
            "invalid history checkpoint"
        );
        ensure!(seed || !rows.is_empty(), "empty history transaction");
        ensure!(rows.len() <= 100_000, "oversized history batch");
        let mut left = CAP;
        let mut items = Vec::with_capacity(rows.len());
        for row in rows {
            ensure!(!seed || !row.delete, "deletion in snapshot");
            let (source, key) = row.identity(&mut left)?;
            items.push((source, key, row));
        }
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        // While Rust owns the games, what the source says of them is the
        // mirror's echo of Rust's own writes (own.rs): left alone.
        let games_off = own::rust_owns(&tx)?;
        prepare_write(&tx, at, write)?;
        {
            let insert = if seed {
                "INSERT INTO game_history_rows VALUES(?,?,?)"
            } else {
                "INSERT INTO game_history_rows VALUES(?,?,?)
                 ON CONFLICT(source,identity) DO UPDATE SET image=excluded.image"
            };
            let mut put = tx.prepare(insert)?;
            let mut delete =
                tx.prepare("DELETE FROM game_history_rows WHERE source=? AND identity=?")?;
            for (source, key, row) in items {
                if games_off && row.table.owned() {
                    continue;
                }
                if row.delete {
                    ensure!(
                        delete.execute(params![source, key])? == 1,
                        "missing history deletion"
                    );
                } else {
                    // Retain the original text, including precision beyond JS safe integers.
                    put.execute(params![source, key, row.json])?;
                }
            }
        }
        tx.commit()?;
        Ok(())
    }
}
fn prepare_write(tx: &rusqlite::Transaction<'_>, at: Checkpoint, write: Write) -> Result<()> {
    let version: Option<i64> = tx.query_row(
        "SELECT max(version) FROM migrations WHERE area='game_history'",
        [],
        |r| r.get(0),
    )?;
    if let Write::Replace(old) = write {
        ensure!(version == Some(1), "history missing or incompatible");
        ensure!(
            tx.execute(
                "UPDATE game_history_position SET epoch=?,position=?
                 WHERE singleton=1 AND epoch=? AND position=?",
                params![at.epoch, at.position, old.epoch, old.position],
            )? == 1,
            "history advanced during snapshot"
        );
        if own::rust_owns(tx)? {
            // The games are Rust's own: only the rest is replaced.
            tx.execute(
                &format!(
                    "DELETE FROM game_history_rows WHERE source NOT IN {}",
                    own::OWNED_SOURCES
                ),
                [],
            )?;
        } else {
            tx.execute("DELETE FROM game_history_rows", [])?;
        }
    } else if matches!(write, Write::Seed) {
        ensure!(version.is_none(), "history already initialized");
        tx.execute_batch(
            "CREATE TABLE game_history_position(
                    singleton INTEGER PRIMARY KEY CHECK(singleton=1),
                    epoch BLOB NOT NULL CHECK(length(epoch)=16),
                    position INTEGER NOT NULL CHECK(position>=0)
                 ) STRICT;
                 CREATE TABLE game_history_rows(
                    source TEXT NOT NULL,
                    identity TEXT NOT NULL,
                    image TEXT NOT NULL,
                    PRIMARY KEY(source,identity)
                 ) STRICT, WITHOUT ROWID;
                 INSERT INTO migrations(area,version) VALUES('game_history',1);",
        )?;
        tx.execute(
            "INSERT INTO game_history_position VALUES(1,?,?)",
            params![at.epoch, at.position],
        )?;
    } else {
        ensure!(version == Some(1), "history missing or incompatible");
        let changed = tx.execute(
            "UPDATE game_history_position SET position=?
                 WHERE singleton=1 AND epoch=? AND position=?",
            params![at.position, at.epoch, at.position - 1],
        )?;
        ensure!(
            changed == 1,
            "stale, duplicate or missing history transaction"
        );
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_keys_for_each_game_table() -> Result<()> {
        use Table::*;
        let cases = [
            (LeagueLatest, r#"{"node_id":"a","kind":"x","key":"a|b"}"#),
            (LeagueGames, r#"{"game_id":9223372036854775807}"#),
            (LeagueFrames, r#"{"game_id":9223372036854775807,"n":2}"#),
            (AoeClients, r#"{"node_id":"a"}"#),
            (AoeGames, r#"{"key":"a"}"#),
            (AoeOps, r#"{"key":"a","first":2}"#),
            (AoeNames, r#"{"kind":"x","id":2}"#),
            (Nodes, r#"{"id":"n1"}"#),
            (Settings, r#"{"key":"providers.box"}"#),
            (LeagueLatest, r#"{"node_id":"a","kind":"x|a","key":"b"}"#),
        ];
        let rows = cases.map(|(table, json)| Change {
            table,
            json,
            delete: false,
        });
        let at = Checkpoint {
            epoch: [2; 16],
            position: 0,
        };
        let dir = std::env::temp_dir()
            .canonicalize()?
            .join(format!("all-keys-{}", std::process::id()));
        std::fs::create_dir(&dir)?;
        let mut db = Store::open(&dir.join("keys.sqlite"))?;
        db.seed_history(at, &rows)?;
        assert!(db.compare_history(at, &rows)?);
        let deletes = cases.map(|(table, json)| Change {
            table,
            json,
            delete: true,
        });
        let next = Checkpoint { position: 1, ..at };
        db.advance_history(next, &deletes)?;
        assert!(db.compare_history(next, &[])?);
        drop(db);
        std::fs::remove_dir_all(dir)?;
        for v in [
            r#"{"game_id":"1","n":0}"#,
            r#"{"game_id":1,"n":2147483648}"#,
            r#"{"n":0}"#,
        ] {
            assert!(LeagueFrames.key(&serde_json::from_str(v)?).is_err());
        }
        // A settings row the allowlist does not name is never kept.
        for v in [r#"{"key":"github.app"}"#, r#"{"key":null}"#, r#"{}"#] {
            assert!(Settings.key(&serde_json::from_str(v)?).is_err());
        }
        Ok(())
    }
    #[test]
    fn a_retired_table_leaves_the_copy_and_the_rest_stays() -> Result<()> {
        let dir = std::env::temp_dir()
            .canonicalize()?
            .join(format!("retire-{}", std::process::id()));
        std::fs::create_dir(&dir)?;
        let mut db = Store::open(&dir.join("retire.sqlite"))?;
        assert_eq!(db.retire_history(Table::Nodes)?, 0);
        let at = Checkpoint {
            epoch: [4; 16],
            position: 1,
        };
        let up = |table, json| Change {
            table,
            json,
            delete: false,
        };
        let settings = up(Table::Settings, r#"{"key":"providers.box","value":{}}"#);
        db.seed_history(at, &[up(Table::Nodes, r#"{"id":"n1"}"#), settings])?;
        assert!(db.retire_history(Table::Settings).is_err());
        assert!(db.retire_history(Table::LeagueGames).is_err());
        assert_eq!(db.retire_history(Table::Nodes)?, 1);
        assert_eq!(db.retire_history(Table::Nodes)?, 0);
        let settings = up(Table::Settings, r#"{"key":"providers.box","value":{}}"#);
        assert!(db.compare_history(at, &[settings])?);
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }
    #[test]
    fn restart_and_failed_transactions_never_skip_a_position() -> Result<()> {
        let dir = std::env::temp_dir()
            .canonicalize()?
            .join(format!("history-{}", std::process::id()));
        std::fs::create_dir(&dir)?;
        let path = dir.join("fixture.sqlite");
        let mut db = Store::open(&path)?;
        assert_eq!(db.history_checkpoint()?, None);
        let at = |position| Checkpoint {
            epoch: [1; 16],
            position,
        };
        let row = |json, delete| Change {
            table: Table::LeagueFrames,
            json,
            delete,
        };
        let original = r#"{"game_id":9007199254740993,"n":1,"body":1.230000000000000001}"#;
        let replacement = r#"{"game_id":9007199254740993,"n":1,"body":null}"#;
        let absent = r#"{"game_id":9007199254740993,"n":2}"#;
        assert!(db
            .seed_history(at(5), &[row(original, false), row(original, false)])
            .is_err());
        db.seed_history(at(5), &[row(original, false)])?;
        assert!(db.seed_history(at(5), &[]).is_err());
        assert!(db
            .advance_history(at(7), &[row(replacement, false)])
            .is_err());
        assert!(db.advance_history(at(6), &[]).is_err());
        assert!(db
            .advance_history(
                Checkpoint {
                    epoch: [2; 16],
                    position: 6
                },
                &[row(replacement, false)]
            )
            .is_err());
        assert!(db
            .advance_history(at(6), &[row(replacement, false), row(absent, true)])
            .is_err());
        drop(db);
        let mut db = Store::open(&path)?;
        assert_eq!(db.history_checkpoint()?, Some(at(5)));
        let read = |db: &Store| {
            db.0.query_row("SELECT image FROM game_history_rows", [], |r| {
                r.get::<_, String>(0)
            })
        };
        assert_eq!(read(&db)?, original);
        assert!(db.compare_history(at(5), &[row(original, false)])?);
        assert!(!db.compare_history(at(5), &[row(replacement, false)])?);
        assert!(db.compare_history(at(6), &[row(original, false)]).is_err());
        assert!(db
            .compare_history(at(5), &[row(original, false), row(original, false)])
            .is_err());
        assert!(!db.compare_history(at(5), &[])?);
        assert!(!db.compare_history(at(5), &[row(absent, false)])?);
        db.advance_history(at(6), &[row(replacement, false)])?;
        assert_eq!(read(&db)?, replacement);
        assert!(db.advance_history(at(6), &[row(original, false)]).is_err());
        assert!(db.advance_history(at(7), &[row("{}", false)]).is_err());
        db.advance_history(at(7), &[row(original, true)])?;
        assert!(matches!(
            read(&db),
            Err(rusqlite::Error::QueryReturnedNoRows)
        ));
        drop(db);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }
}
