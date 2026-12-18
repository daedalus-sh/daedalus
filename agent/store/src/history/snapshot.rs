//! A snapshot can span many transactions. Spool it into a connection-local
//! SQLite temp table, one row at a time. Keep the primary database unlocked
//! during transport. No staging table survives connection loss.
use super::{follow::Source, prepare_write, Change, Checkpoint, Store, Table, Write};
use anyhow::{ensure, Result};
use rusqlite::{params, Connection, TransactionBehavior};

/// A private scratch filesystem must be sized for both the staged database
/// and the atomic replacement. Limits apply to logical input before indexing.
pub struct Snapshot<'a> {
    db: &'a Connection,
    at: Option<Checkpoint>,
    count: usize,
    received: usize,
    remaining: usize,
    failed: bool,
}

impl Snapshot<'_> {
    /// Totals must be computed independently in the same source snapshot.
    pub fn begin(&mut self, at: Checkpoint, count: usize, bytes: usize) -> Result<()> {
        ensure!(!self.failed, "failed history snapshot");
        self.failed = true;
        ensure!(
            self.at.is_none()
                && at.epoch != [0; 16]
                && at.position >= 0
                && count <= 1_000_000
                && bytes <= 512 * 1024 * 1024
                && (count == 0) == (bytes == 0),
            "invalid snapshot header"
        );
        self.at = Some(at);
        self.count = count;
        self.remaining = bytes;
        self.failed = false;
        Ok(())
    }

    pub fn push(&mut self, index: usize, table: Table, json: &str) -> Result<()> {
        ensure!(!self.failed, "failed history snapshot");
        self.failed = true;
        ensure!(
            self.at.is_some() && index == self.received && index < self.count,
            "invalid snapshot sequence"
        );
        let (source, key) = Change {
            table,
            json,
            delete: false,
        }
        .identity(&mut self.remaining)?;
        self.db
            .prepare_cached("INSERT INTO temp.history_snapshot VALUES(?,?,?)")?
            .execute(params![source, key, json])?;
        self.received += 1;
        self.failed = false;
        Ok(())
    }
}

impl Store {
    fn staged<T>(
        &mut self,
        source: &mut impl Source,
        run: impl FnOnce(&mut Store, Checkpoint) -> Result<T>,
    ) -> Result<T> {
        self.0.execute_batch(
            "DROP TABLE IF EXISTS temp.history_snapshot;
            CREATE TEMP TABLE history_snapshot(
                source TEXT NOT NULL, identity TEXT NOT NULL, image TEXT NOT NULL,
                PRIMARY KEY(source,identity)
            ) STRICT, WITHOUT ROWID;",
        )?;
        let result = (|| {
            let mut sink = Snapshot {
                db: &self.0,
                at: None,
                count: 0,
                received: 0,
                remaining: 0,
                failed: false,
            };
            source.snapshot(&mut sink)?;
            ensure!(
                !sink.failed && sink.received == sink.count && sink.remaining == 0,
                "incomplete history snapshot"
            );
            run(
                self,
                sink.at
                    .ok_or_else(|| anyhow::anyhow!("missing history snapshot"))?,
            )
        })();
        if result.is_err() {
            // Never turn a committed replacement into a reported failure.
            let _ = self
                .0
                .execute_batch("DROP TABLE IF EXISTS temp.history_snapshot");
        }
        result
    }

    pub(super) fn load_snapshot(
        &mut self,
        source: &mut impl Source,
        gap: Option<(Checkpoint, Checkpoint)>,
    ) -> Result<Checkpoint> {
        self.staged(source, |store, at| {
            let write = if let Some((cursor, head)) = gap {
                ensure!(
                    at.epoch == head.epoch && at.position >= head.position,
                    "history changed during recovery"
                );
                Write::Replace(cursor)
            } else {
                Write::Seed
            };
            let tx = store
                .0
                .transaction_with_behavior(TransactionBehavior::Immediate)?;
            let replace = matches!(write, Write::Replace(_));
            prepare_write(&tx, at, write)?;
            // A replacement while Rust owns the games keeps them (own.rs).
            let filter = if replace && super::own::rust_owns(&tx)? {
                format!(" WHERE source NOT IN {}", super::own::OWNED_SOURCES)
            } else {
                String::new()
            };
            tx.execute_batch(&format!(
                "INSERT INTO game_history_rows SELECT * FROM temp.history_snapshot{filter};
                DROP TABLE temp.history_snapshot;"
            ))?;
            tx.commit()?;
            Ok(at)
        })
    }

    pub(super) fn compare_snapshot(&mut self, source: &mut impl Source) -> Result<bool> {
        self.staged(source, |store, at| {
            let tx = store.0.transaction()?;
            let same: bool = tx.query_row(
                "SELECT EXISTS(
                SELECT 1 FROM game_history_position WHERE singleton=1 AND epoch=? AND position=?
                AND (SELECT max(version) FROM migrations WHERE area='game_history')=1)",
                params![at.epoch, at.position],
                |r| r.get(0),
            )?;
            ensure!(same, "incompatible history checkpoint");
            // While Rust owns the games, Postgres's copy of them trails the
            // store's: the comparison is of the rest (own.rs).
            let rest = if super::own::rust_owns(&tx)? {
                format!("NOT IN {}", super::own::OWNED_SOURCES)
            } else {
                "IS NOT NULL".to_owned()
            };
            let equal = tx.query_row(
                &format!(
                    "SELECT
                (SELECT count(*) FROM game_history_rows WHERE source {rest})
                    =(SELECT count(*) FROM temp.history_snapshot WHERE source {rest})
                AND NOT EXISTS(SELECT 1 FROM temp.history_snapshot s
                    LEFT JOIN game_history_rows r USING(source,identity)
                    WHERE s.source {rest} AND r.image IS NOT s.image)"
                ),
                [],
                |r| r.get(0),
            )?;
            tx.execute_batch("DROP TABLE temp.history_snapshot")?;
            tx.commit()?;
            Ok(equal)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::follow::{Next, Progress};
    const OLD: Checkpoint = Checkpoint {
        epoch: [7; 16],
        position: 5,
    };
    const HEAD: Checkpoint = Checkpoint { position: 7, ..OLD };
    const ONE: &str = r#"{"game_id":1}"#;
    const TWO: &str = r#"{"game_id":2}"#;
    enum Read<'a> {
        Short,
        Duplicate,
        Race(&'a mut Store),
        Broken,
        Good,
    }

    impl Source for Read<'_> {
        fn next(&mut self, _: Checkpoint) -> Result<Next> {
            Ok(Next::Gap(HEAD))
        }
        fn snapshot(&mut self, sink: &mut Snapshot<'_>) -> Result<()> {
            sink.begin(HEAD, 2, ONE.len() + TWO.len())?;
            sink.push(0, Table::LeagueGames, ONE)?;
            match self {
                Read::Short => return Ok(()),
                Read::Duplicate => {
                    assert!(sink.push(1, Table::LeagueGames, ONE).is_err());
                    assert!(sink.push(1, Table::LeagueGames, TWO).is_err());
                    return Ok(());
                }
                Read::Race(other) => other.advance_history(
                    Checkpoint { position: 6, ..OLD },
                    &[Change {
                        table: Table::LeagueGames,
                        json: TWO,
                        delete: false,
                    }],
                )?,
                Read::Good | Read::Broken => {}
            }
            sink.push(1, Table::LeagueGames, TWO)?;
            ensure!(!matches!(self, Read::Broken), "transport failed at end");
            Ok(())
        }
    }

    #[test]
    fn interrupted_or_stale_import_never_replaces_history() -> Result<()> {
        let path = std::env::temp_dir()
            .canonicalize()?
            .join(format!("snapshot-race-{}.sqlite", std::process::id()));
        let mut db = Store::open(&path)?;
        db.seed_history(OLD, &[])?;
        for mut source in [Read::Short, Read::Duplicate, Read::Broken] {
            assert!(db.follow_history(&mut source).is_err());
            assert!(db.compare_history(OLD, &[])?);
        }
        let mut other = Store::open(&path)?;
        assert!(db.follow_history(&mut Read::Race(&mut other)).is_err());
        assert!(other.compare_history(
            Checkpoint { position: 6, ..OLD },
            &[Change {
                table: Table::LeagueGames,
                json: TWO,
                delete: false
            }]
        )?);
        assert_eq!(
            db.follow_history(&mut Read::Good)?,
            Progress::Replaced(HEAD)
        );
        assert!(other.verify_history(&mut Read::Good)?);
        drop(other);
        drop(db);
        std::fs::remove_file(path)?;
        Ok(())
    }
}
