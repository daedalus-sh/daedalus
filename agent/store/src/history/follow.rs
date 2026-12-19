//! Catch up a passive mirror one committed transaction at a time. A source
//! owns its transport and credentials. Only complete, bounded pages cross
//! this boundary. The cursor in SQLite is the only restart position.
pub use super::snapshot::Snapshot;
use super::{Change, Checkpoint, Store, Table, CAP};
use anyhow::{ensure, Result};

/// Count and size come from the source checkpoint, independently of the
/// returned rows. The source must deliver images in transaction order.
pub struct Batch {
    at: Checkpoint,
    rows: Vec<(Table, bool, String)>,
    count: usize,
    remaining: usize,
}

impl Batch {
    pub fn new(at: Checkpoint, count: usize, bytes: usize) -> Result<Self> {
        ensure!(
            at.epoch != [0; 16]
                && at.position >= 0
                && count <= 100_000
                && bytes <= CAP
                && (count == 0) == (bytes == 0),
            "invalid history header"
        );
        Ok(Self {
            at,
            rows: Vec::new(),
            count,
            remaining: bytes,
        })
    }

    /// Index is relative to this page. Database sequence values can skip
    /// after a rollback and are not suitable as delivery counters.
    pub fn push(&mut self, index: usize, table: Table, delete: bool, json: String) -> Result<()> {
        ensure!(
            index == self.rows.len()
                && index < self.count
                && !json.is_empty()
                && json.len() <= 8 * 1024 * 1024
                && json.len() <= self.remaining,
            "invalid history row or sequence"
        );
        self.remaining -= json.len();
        self.rows.push((table, delete, json));
        Ok(())
    }

    fn changes(&self) -> Result<Vec<Change<'_>>> {
        ensure!(
            self.rows.len() == self.count && self.remaining == 0,
            "incomplete history page"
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

/// A network failure or incomplete batch is an error. Only the source can
/// positively identify a retention gap or an epoch change.
pub enum Next {
    Current(Checkpoint),
    Transaction(Batch),
    Gap(Checkpoint),
}

pub trait Source {
    /// Capture all seven tables and their head in one consistent read.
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

impl Store {
    /// One unit of work, so the caller controls cancellation, scheduling
    /// and backoff. No SQLite transaction spans an external read.
    pub fn follow_history(&mut self, source: &mut impl Source) -> Result<Progress> {
        let Some(cursor) = self.history_checkpoint()? else {
            return self.load_snapshot(source, None).map(Progress::Seeded);
        };
        match source.next(cursor)? {
            Next::Current(head) => {
                ensure!(
                    head == cursor && self.history_checkpoint()? == Some(cursor),
                    "stale history head"
                );
                Ok(Progress::Current(cursor))
            }
            Next::Transaction(batch) => {
                ensure!(
                    batch.at.epoch == cursor.epoch
                        && cursor.position.checked_add(1) == Some(batch.at.position),
                    "out of order history"
                );
                self.advance_history(batch.at, &batch.changes()?)?;
                Ok(Progress::Advanced(batch.at))
            }
            Next::Gap(head) => {
                ensure!(
                    head.epoch != [0; 16]
                        && head.position >= 0
                        && (cursor.epoch != head.epoch || head.position > cursor.position),
                    "invalid history gap"
                );
                self.load_snapshot(source, Some((cursor, head)))
                    .map(Progress::Replaced)
            }
        }
    }

    /// A racing writer makes comparison inconclusive, never a successful
    /// proof. Do not seed, repair or advance the store during this read.
    pub fn verify_history(&mut self, source: &mut impl Source) -> Result<bool> {
        self.compare_snapshot(source)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::bail;

    const A: Checkpoint = Checkpoint {
        epoch: [1; 16],
        position: 3,
    };
    const B: Checkpoint = Checkpoint { position: 4, ..A };
    const C: Checkpoint = Checkpoint {
        epoch: [2; 16],
        position: 0,
    };
    const ROW: &str = r#"{"game_id":9007199254740993,"frame":1}"#;

    fn page(at: Checkpoint) -> Batch {
        let mut page = Batch::new(at, 1, ROW.len()).unwrap();
        page.push(0, Table::LeagueGames, false, ROW.into()).unwrap();
        page
    }
    struct Stub(Option<Next>, Option<Batch>);
    impl Source for Stub {
        fn next(&mut self, _: Checkpoint) -> Result<Next> {
            match self.0.take() {
                Some(n) => Ok(n),
                None => bail!("offline"),
            }
        }
        fn snapshot(&mut self, sink: &mut Snapshot<'_>) -> Result<()> {
            let b = self.1.take().expect("unexpected snapshot request");
            sink.begin(b.at, b.count, b.rows.iter().map(|r| r.2.len()).sum())?;
            for (i, row) in b.changes()?.iter().enumerate() {
                sink.push(i, row.table, row.json)?;
            }
            Ok(())
        }
    }

    #[test]
    fn reject_invalid_pages() -> Result<()> {
        assert!(Batch::new(A, 100001, 1).is_err());
        assert!(Batch::new(A, 1, CAP + 1).is_err());
        let mut b = Batch::new(A, 2, 2 * ROW.len())?;
        assert!(b.push(1, Table::LeagueGames, false, ROW.into()).is_err());
        b.push(0, Table::LeagueGames, false, ROW.into())?;
        assert!(b.push(0, Table::LeagueGames, false, ROW.into()).is_err());
        assert!(b.changes().is_err());
        let mut short = Batch::new(A, 1, ROW.len() + 1)?;
        short.push(0, Table::LeagueGames, false, ROW.into())?;
        assert!(short.changes().is_err());
        Ok(())
    }

    #[test]
    fn failed_reads_do_not_move_or_reseed_the_cursor() -> Result<()> {
        // macOS may name the system temp directory through /var. Resolve
        // only that parent, keeping SQLite's no-follow check on the file.
        let temp = std::env::temp_dir();
        #[cfg(unix)]
        let temp = temp.canonicalize()?;
        let path = temp.join(format!("daedalus-follow-{}.sqlite", std::process::id()));
        let open = || Store::open(&path);
        assert_eq!(
            open()?.follow_history(&mut Stub(None, Some(page(A))))?,
            Progress::Seeded(A)
        );
        for mut input in [
            Stub(None, None),
            Stub(Some(Next::Current(B)), None),
            Stub(Some(Next::Transaction(page(A))), None),
            Stub(Some(Next::Transaction(page(C))), None),
            Stub(Some(Next::Transaction(Batch::new(B, 1, ROW.len())?)), None),
            Stub(Some(Next::Gap(A)), None),
            Stub(Some(Next::Gap(B)), Some(page(A))),
            Stub(Some(Next::Gap(C)), Some(page(B))),
        ] {
            assert!(open()?.follow_history(&mut input).is_err());
            assert!(open()?.verify_history(&mut Stub(None, Some(page(A))))?);
        }
        assert_eq!(
            open()?.follow_history(&mut Stub(Some(Next::Transaction(page(B))), None))?,
            Progress::Advanced(B)
        );
        assert_eq!(
            open()?.follow_history(&mut Stub(Some(Next::Gap(C)), Some(page(C))))?,
            Progress::Replaced(C)
        );
        assert_eq!(
            open()?.follow_history(&mut Stub(Some(Next::Current(C)), None))?,
            Progress::Current(C)
        );
        std::fs::remove_file(path)?;
        Ok(())
    }
}
