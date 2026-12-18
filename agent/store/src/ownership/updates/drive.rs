//! 6.7.4, dormant: the runs the controller drives itself, step by step
//! (agent/updates `Driver`), rather than hand to a verb that runs them whole.
//!
//! Such a run is an ordinary update run (`begin_driven_update` is
//! `begin_update` plus what a restart needs) with two things beside it: the
//! context its machine was built with (the pins and the site as they were
//! when it began, since the run itself changes them), and its journal, one
//! line per step, appended before the step is asked for and after its
//! answer is in. A controller that starts again adopts the runs its
//! predecessor was driving (`adopt_update`) and resumes each from its
//! journal: a driven run is never left uncertain for a reconcile from a
//! status file, only by its driver, when it cannot tell what a step did
//! (`lose_update`), for a person to settle from the box.
//!
//! The tables are installed by the first driven run (area `update-drives`),
//! so a store that never drives one is the 6.7.3 store unchanged.
use super::*;

const AREA: &str = "update-drives";
const DRIVES_VERSION: i64 = 1;
/// A step's line: an effect or its reply. The largest is the image lock's
/// text, read and published whole.
const MAX_ENTRY: usize = 256 * 1024;
/// The pins and the site a run began with.
const MAX_CONTEXT: usize = 1024 * 1024;

/// A driven run in flight, as a controller resumes it.
#[derive(Clone, Debug, PartialEq)]
pub struct Driven {
    pub id: i64,
    pub generation: i64,
    pub kind: Kind,
    pub operation: String,
    /// The run as the app follows it (`root.follow`, the status file's id).
    pub unit: String,
    /// The controller life driving it now; another one's is to adopt.
    pub session: Option<String>,
    pub request: Value,
    pub context: Value,
}

fn drives_version(db: &Connection) -> Result<Option<i64>> {
    Ok(db.query_row(
        "SELECT max(version) FROM migrations WHERE area=?",
        [AREA],
        |r| r.get(0),
    )?)
}

/// Whether any run was ever driven here.
pub(super) fn drives_installed(db: &Connection) -> Result<bool> {
    match drives_version(db)? {
        None => Ok(false),
        Some(DRIVES_VERSION) => Ok(true),
        _ => anyhow::bail!("incompatible update drives schema"),
    }
}

fn install_drives(tx: &Connection) -> Result<()> {
    if drives_installed(tx)? {
        return Ok(());
    }
    tx.execute_batch(
        "CREATE TABLE update_drives(
       run INTEGER PRIMARY KEY REFERENCES update_runs(run),
       context TEXT NOT NULL CHECK(json_valid(context))
     ) STRICT;
     CREATE TABLE update_steps(
       run INTEGER NOT NULL REFERENCES update_drives(run),
       seq INTEGER NOT NULL CHECK(seq>=0),
       entry TEXT NOT NULL CHECK(json_valid(entry)),
       at INTEGER NOT NULL DEFAULT(unixepoch()),
       PRIMARY KEY(run,seq)
     ) STRICT;
     INSERT INTO migrations(area,version) VALUES('update-drives',1);",
    )?;
    Ok(())
}

fn driven(tx: &Connection, id: i64) -> Result<bool> {
    Ok(drives_installed(tx)?
        && tx.query_row(
            "SELECT count(*) FROM update_drives WHERE run=?",
            [id],
            |r| r.get::<_, i64>(0),
        )? == 1)
}

impl Store {
    /// `begin_update` for a run this controller drives itself: the effect
    /// boundary, with the context its machine is built from. Once begun,
    /// only its journal moves it on.
    #[allow(clippy::too_many_arguments)]
    pub fn begin_driven_update(
        &mut self,
        f: Fence,
        id: i64,
        session: &str,
        unit: &str,
        context: &Value,
        permitted: bool,
    ) -> Result<()> {
        ensure!(
            f.family == FAMILY && f.executor == Executor::Rust,
            "only the Rust owner starts updates"
        );
        ensure!(permitted, "not authorized");
        ensure!(valid(session) && valid(unit), "invalid worker");
        let context = serde_json::to_string(context)?;
        ensure!(
            context.len() <= MAX_CONTEXT,
            "the run's context is too large"
        );
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        require(&tx, f, false)?;
        installed(&tx)?;
        install_drives(&tx)?;
        ensure!(
            tx.execute(
                "UPDATE runs SET state='uncertain' WHERE id=? AND family=? AND generation=? AND state='pending'",
                params![id, f.family, f.generation]
            )? == 1,
            "attempt refused"
        );
        ensure!(
            tx.execute(
                "UPDATE update_runs SET session=?,unit=?,updated_at=unixepoch() WHERE run=?",
                params![session, unit, id]
            )? == 1,
            "not an update run"
        );
        tx.execute(
            "INSERT INTO update_drives(run,context) VALUES(?,?)",
            params![id, context],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// One journal line, as line `seq` of the run: the next one, never a
    /// gap or a line written twice. Only the run's driver writes it, under
    /// the generation the run began with, paused or not (a pause drains).
    pub fn append_update_step(
        &mut self,
        f: Fence,
        id: i64,
        unit: &str,
        seq: i64,
        entry: &Value,
    ) -> Result<()> {
        let entry = serde_json::to_string(entry)?;
        ensure!(entry.len() <= MAX_ENTRY, "the step is too large");
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        worker(&tx, f, id, unit)?;
        ensure!(driven(&tx, id)?, "not a driven run");
        let next: i64 =
            tx.query_row("SELECT count(*) FROM update_steps WHERE run=?", [id], |r| {
                r.get(0)
            })?;
        ensure!(seq == next, "the journal is at line {next}, not {seq}");
        tx.execute(
            "INSERT INTO update_steps(run,seq,entry) VALUES(?,?,?)",
            params![id, seq, entry],
        )?;
        tx.execute(
            "UPDATE update_runs SET updated_at=unixepoch() WHERE run=?",
            [id],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// A driven run's journal, line by line, with when each was kept.
    pub fn update_steps(&self, id: i64) -> Result<Vec<(Value, i64)>> {
        let tx = self.0.unchecked_transaction()?;
        if !drives_installed(&tx)? {
            return Ok(Vec::new());
        }
        let mut stmt = tx.prepare("SELECT entry,at FROM update_steps WHERE run=? ORDER BY seq")?;
        let rows = stmt.query_map([id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?;
        rows.map(|row| {
            let (entry, at) = row?;
            Ok((serde_json::from_str(&entry)?, at))
        })
        .collect()
    }

    /// The driven runs still in flight (begun, not ended, not given up on),
    /// oldest first: what a starting controller resumes.
    pub fn driven_updates(&self) -> Result<Vec<Driven>> {
        let tx = self.0.unchecked_transaction()?;
        if !self.updates_installed()? || !drives_installed(&tx)? {
            return Ok(Vec::new());
        }
        let mut stmt = tx.prepare(
            "SELECT id,generation,kind,operation,unit,session,request,context
             FROM runs JOIN update_runs ON update_runs.run=id JOIN update_drives ON update_drives.run=id
             WHERE family=? AND state='uncertain' AND lost=0 ORDER BY id",
        )?;
        let rows = stmt.query_map([FAMILY], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, Option<String>>(4)?,
                r.get::<_, Option<String>>(5)?,
                r.get::<_, String>(6)?,
                r.get::<_, String>(7)?,
            ))
        })?;
        rows.map(|row| {
            let (id, generation, kind, operation, unit, session, request, context) = row?;
            Ok(Driven {
                id,
                generation,
                kind: Kind::parse(&kind)?,
                operation,
                unit: unit.context("a driven run without its unit")?,
                session,
                request: serde_json::from_str(&request)?,
                context: serde_json::from_str(&context)?,
            })
        })
        .collect()
    }

    /// A starting controller takes over a driven run its predecessor left
    /// in flight: from here it is `running` in life `session` again, under
    /// the generation it began with. Never a run given up on (`lost`), and
    /// never one that is not driven: those are settled from the box.
    pub fn adopt_update(&mut self, f: Fence, id: i64, session: &str, unit: &str) -> Result<()> {
        ensure!(valid(session), "invalid worker");
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        worker(&tx, f, id, unit)?;
        ensure!(driven(&tx, id)?, "not a driven run");
        ensure!(
            tx.execute(
                "UPDATE update_runs SET session=?,updated_at=unixepoch() WHERE run=? AND lost=0",
                params![session, id]
            )? == 1,
            "a run given up on is settled from the box, not adopted"
        );
        tx.commit()?;
        Ok(())
    }

    /// Whether run `id` is one a controller drives.
    pub fn update_is_driven(&self, id: i64) -> Result<bool> {
        let tx = self.0.unchecked_transaction()?;
        driven(&tx, id)
    }
}
