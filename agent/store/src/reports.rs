//! Latest local observation only. Enrollment and sequence come from the
//! authenticated controller, never the machine clock. Keep disconnected,
//! stale and missing reports distinct. Reachability requires separate proof.
use super::*;
use rusqlite::{params, OptionalExtension};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Snapshot<'a> {
    pub node: &'a str,
    pub enrollment: i64,
    pub sequence: i64,
    pub observed_at: i64,
    pub connected: bool,
    pub ready: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Availability {
    Missing,
    Stale,
    Offline,
    NotReady,
    ReportedReady,
}

impl Store {
    /// A newly approved enrollment supersedes all earlier sessions.
    pub fn enroll_reporter(&mut self, node: &str, enrollment: i64) -> Result<()> {
        ensure!(
            !node.is_empty() && node.len() <= 128 && enrollment > 0,
            "invalid reporter"
        );
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let schema: Option<i64> = tx.query_row(
            "SELECT max(version) FROM migrations WHERE area='reports'",
            [],
            |r| r.get(0),
        )?;
        match schema {
            None=>tx.execute_batch("CREATE TABLE observations(
                node TEXT PRIMARY KEY,enrollment INTEGER NOT NULL,sequence INTEGER NOT NULL DEFAULT 0,
                observed_at INTEGER, connected INTEGER, ready INTEGER) STRICT;
                INSERT INTO migrations(area,version) VALUES('reports',1);")?,
            Some(1)=>(),
            _=>anyhow::bail!("incompatible report schema")
        }
        ensure!(tx.execute("INSERT INTO observations(node,enrollment) VALUES(?,?)
            ON CONFLICT(node) DO UPDATE SET enrollment=excluded.enrollment,sequence=0,observed_at=NULL,connected=NULL,ready=NULL
            WHERE observations.enrollment < excluded.enrollment",params![node,enrollment])?==1,"old enrollment");
        tx.commit()?;
        Ok(())
    }

    /// Report batches are bounded. A late report cannot erase newer evidence
    /// or make unrelated machines disappear. Return the accepted row count.
    pub fn ingest(&mut self, batch: &[Snapshot], now: i64) -> Result<usize> {
        ensure!(batch.len() <= 64 && now > 0, "invalid batch");
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut accepted = 0;
        {
            let mut insert=tx.prepare_cached("UPDATE observations SET sequence=?1,observed_at=?2,connected=?3,ready=?4
                WHERE node=?5 AND enrollment=?6 AND sequence<?1 AND (observed_at IS NULL OR observed_at<=?2)")?;
            for item in batch {
                if item.observed_at <= 0
                    || item.observed_at > now
                    || item.node.len() > 128
                    || item.sequence <= 0
                {
                    continue;
                }
                accepted += insert.execute(params![
                    item.sequence,
                    item.observed_at,
                    item.connected,
                    item.ready,
                    item.node,
                    item.enrollment
                ])?;
            }
        }
        tx.commit()?;
        Ok(accepted)
    }

    pub fn availability(
        &self,
        node: &str,
        enrollment: i64,
        now: i64,
        ttl: i64,
    ) -> Result<Availability> {
        ensure!(ttl > 0 && now > 0, "invalid freshness window");
        let row:Option<(i64,bool,bool)>=self.0.query_row("SELECT observed_at,connected,ready FROM observations WHERE node=? AND enrollment=? AND sequence>0",
            params![node,enrollment],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional()?;
        Ok(match row {
            None => Availability::Missing,
            Some((at, _, _)) if at > now || now - at >= ttl => Availability::Stale,
            Some((_, false, _)) => Availability::Offline,
            Some((_, _, false)) => Availability::NotReady,
            _ => Availability::ReportedReady,
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_load_and_enrollment_change() -> Result<()> {
        let mut db = Store(Connection::open_in_memory()?);
        db.0.execute_batch("CREATE TABLE migrations(area TEXT PRIMARY KEY,version INTEGER)")?;
        exercise(&mut db, 50, 100)?;
        Ok(())
    }

    fn exercise(db: &mut Store, n: usize, rounds: i64) -> Result<()> {
        let ids: Vec<_> = (0..n).map(|i| format!("node-{i}")).collect();
        for id in &ids {
            db.enroll_reporter(id, 1)?;
        }
        let mut times = Vec::new();
        for sequence in 1..=rounds {
            let batch: Vec<_> = ids
                .iter()
                .map(|node| Snapshot {
                    node,
                    enrollment: 1,
                    sequence,
                    observed_at: sequence,
                    connected: true,
                    ready: true,
                })
                .collect();
            let start = std::time::Instant::now();
            assert_eq!(db.ingest(&batch, sequence)?, n);
            times.push(start.elapsed().as_micros());
            assert_eq!(db.ingest(&batch, sequence)?, 0);
        }
        times.sort_unstable();
        println!(
            "n={n} report batch us p50={} p95={}",
            times[times.len() / 2 - 1],
            times[times.len() * 95 / 100 - 1]
        );
        assert_eq!(
            db.availability(&ids[0], 1, rounds, 5)?,
            Availability::ReportedReady
        );
        assert_eq!(
            db.availability(&ids[0], 1, rounds + 5, 5)?,
            Availability::Stale
        );
        db.enroll_reporter(&ids[0], 2)?;
        let item = Snapshot {
            node: &ids[0],
            enrollment: 1,
            sequence: rounds + 1,
            observed_at: rounds,
            connected: true,
            ready: true,
        };
        assert_eq!(db.ingest(&[item], rounds)?, 0);
        assert_eq!(
            db.availability(&ids[0], 2, rounds, 5)?,
            Availability::Missing
        );
        let item = Snapshot {
            enrollment: 2,
            connected: false,
            ..item
        };
        assert!(db.ingest(&[item; 65], rounds).is_err());
        assert_eq!(db.ingest(&[item], rounds - 1)?, 0);
        assert_eq!(db.ingest(&[item], rounds)?, 1);
        assert_eq!(
            db.availability(&ids[0], 2, rounds, 5)?,
            Availability::Offline
        );
        Ok(())
    }

    #[test]
    #[ignore = "filesystem timing"]
    fn disk_report_load() -> Result<()> {
        for n in [1, 10, 50] {
            let dir = std::env::temp_dir()
                .canonicalize()?
                .join(format!("report-{}-{n}", std::process::id()));
            std::fs::create_dir(&dir)?;
            exercise(&mut Store::open(&dir.join("core.sqlite"))?, n, 100)?;
            let _ = std::fs::remove_dir_all(dir);
        }
        Ok(())
    }
}
