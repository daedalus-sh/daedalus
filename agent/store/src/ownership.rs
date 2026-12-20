//! Controller-local ownership for a family of effects. The caller supplies
//! the outside recovery epoch, the reviewed checkpoint and fresh authorization.
//! No real executor uses this protocol during comparison. Never hold a database
//! transaction across an effect. A started attempt stays ambiguous until observed.
use super::*;
use anyhow::Context;
use rusqlite::{params, OptionalExtension};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Executor {
    Legacy,
    Rust,
}
impl Executor {
    fn name(self) -> &'static str {
        match self {
            Self::Legacy => "legacy",
            Self::Rust => "rust",
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fence<'a> {
    pub family: &'a str,
    pub epoch: &'a str,
    pub executor: Executor,
    pub generation: i64,
}

#[derive(Clone, Copy)]
pub struct Request<'a> {
    pub principal: &'a str,
    pub operation: &'a str,
    pub target: &'a str,
    pub key: &'a str,
    pub intent: &'a [u8; 32],
}
#[derive(Debug, PartialEq, Eq)]
pub enum Admission {
    New(i64),
    Existing(i64),
}
#[derive(Clone, Copy)]
pub enum Observation {
    Applied,
    NotApplied,
}

/// Schema 3: a run may end `unknown`, an effect sent without an answer
/// and with nothing to inspect, neither applied nor cancelled. `runs` is
/// rebuilt with the wider check (SQLite cannot alter one), its rows, ids
/// and sequence kept, with foreign keys off for the swap and checked
/// before the commit. A store at 2 is upgraded on open; one never
/// enrolled is left alone (ownership.sql writes 3 whole).
pub(crate) fn upgrade(db: &mut Connection) -> Result<()> {
    let at = |db: &Connection| -> Result<Option<i64>> {
        Ok(db.query_row(
            "SELECT max(version) FROM migrations WHERE area='ownership'",
            [],
            |r| r.get(0),
        )?)
    };
    if at(db)? != Some(2) {
        return Ok(());
    }
    // A no-op inside a transaction: off before it, on again after.
    db.pragma_update(None, "foreign_keys", false)?;
    let done = (|| -> Result<()> {
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if at(&tx)? != Some(2) {
            return Ok(());
        }
        tx.execute_batch(
            "CREATE TABLE runs_3(
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    family TEXT NOT NULL REFERENCES owners(family),
    generation INTEGER NOT NULL,
    principal TEXT NOT NULL,
    operation TEXT NOT NULL,
    target TEXT NOT NULL,
    request_key TEXT NOT NULL,
    intent BLOB NOT NULL CHECK(length(intent)=32),
    state TEXT NOT NULL CHECK(state IN ('pending','uncertain','applied','restored','cancelled','unknown')),
    UNIQUE(principal,operation,target,request_key)
) STRICT;
INSERT INTO runs_3 SELECT id,family,generation,principal,operation,target,request_key,intent,state FROM runs;
CREATE TEMP TABLE runs_seq AS SELECT seq FROM sqlite_sequence WHERE name='runs';
DROP TABLE runs;
ALTER TABLE runs_3 RENAME TO runs;
UPDATE sqlite_sequence SET seq=max(seq,(SELECT coalesce(max(seq),0) FROM temp.runs_seq)) WHERE name='runs';
INSERT INTO sqlite_sequence(name,seq) SELECT 'runs',seq FROM temp.runs_seq
 WHERE NOT EXISTS(SELECT 1 FROM sqlite_sequence WHERE name='runs');
DROP TABLE temp.runs_seq;
CREATE UNIQUE INDEX active_target ON runs(target) WHERE state IN ('pending','uncertain');
INSERT INTO migrations(area,version) VALUES('ownership',3);",
        )?;
        let broken: i64 =
            tx.query_row("SELECT count(*) FROM pragma_foreign_key_check", [], |r| {
                r.get(0)
            })?;
        ensure!(broken == 0, "the runs rebuild broke {broken} references");
        tx.commit()?;
        Ok(())
    })();
    db.pragma_update(None, "foreign_keys", true)?;
    done
}

fn valid(s: &str) -> bool {
    !s.is_empty() && s.len() <= 256 && !s.chars().any(char::is_control)
}
pub(crate) fn require(db: &Connection, f: Fence, paused: bool) -> Result<()> {
    ensure!(
        db.query_row(
            "SELECT max(version) FROM migrations WHERE area='ownership'",
            [],
            |r| r.get::<_, Option<i64>>(0)
        )? == Some(3),
        "incompatible ownership schema"
    );
    ensure!(db.query_row("SELECT EXISTS(SELECT 1 FROM owners WHERE family=? AND epoch=? AND executor=? AND generation=? AND paused=?)",
        params![f.family,f.epoch,f.executor.name(),f.generation,paused],|r|r.get::<_,bool>(0))?,"stale ownership or paused");
    Ok(())
}

impl Store {
    /// Explicit initial enrollment only. Opening a store never claims effects.
    pub fn enroll_family(&mut self, f: Fence) -> Result<()> {
        ensure!(
            valid(f.family)
                && valid(f.epoch)
                && f.generation == 1
                && f.executor == Executor::Legacy,
            "invalid initial ownership"
        );
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let schema: Option<i64> = tx.query_row(
            "SELECT max(version) FROM migrations WHERE area='ownership'",
            [],
            |r| r.get(0),
        )?;
        match schema {
            None => tx.execute_batch(include_str!("ownership.sql"))?,
            Some(3) => (),
            _ => anyhow::bail!("incompatible ownership schema"),
        }
        tx.execute(
            "INSERT INTO owners(family,epoch,executor,generation,paused) VALUES(?,?,'legacy',1,0)",
            params![f.family, f.epoch],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Whether any owner holds the family, at any epoch or generation. A
    /// store never enrolled holds none.
    pub fn holds_family(&self, family: &str) -> Result<bool> {
        let enrolled: bool = self.0.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='owners')",
            [],
            |r| r.get(0),
        )?;
        if !enrolled {
            return Ok(false);
        }
        Ok(self.0.query_row(
            "SELECT EXISTS(SELECT 1 FROM owners WHERE family=?)",
            [family],
            |r| r.get(0),
        )?)
    }

    /// Explicit initial enrollment of a family whose first owner is the
    /// controller itself, active at once with `checkpoint`: one no other
    /// executor ever held (deploy, on a site that never ran its transfer).
    /// `then` writes the family's own first rows in the same transaction.
    pub fn enroll_owned(
        &mut self,
        f: Fence,
        checkpoint: &[u8; 32],
        then: impl FnOnce(&rusqlite::Transaction<'_>) -> Result<()>,
    ) -> Result<()> {
        ensure!(
            valid(f.family) && valid(f.epoch) && f.generation == 1 && f.executor == Executor::Rust,
            "invalid initial ownership"
        );
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let schema: Option<i64> = tx.query_row(
            "SELECT max(version) FROM migrations WHERE area='ownership'",
            [],
            |r| r.get(0),
        )?;
        match schema {
            None => tx.execute_batch(include_str!("ownership.sql"))?,
            Some(3) => (),
            _ => anyhow::bail!("incompatible ownership schema"),
        }
        tx.execute(
            "INSERT INTO owners(family,epoch,executor,generation,paused,checkpoint) VALUES(?,?,'rust',1,0,?)",
            params![f.family, f.epoch, checkpoint.as_slice()],
        )?;
        then(&tx)?;
        tx.commit()?;
        Ok(())
    }

    /// Resume inspection after a crash. This never grants a claim or exposes
    /// a request body. The caller supplies the epoch from outside the store.
    pub fn uncertain(&self, f: Fence, after: i64) -> Result<Vec<(i64, String, String)>> {
        self.outstanding(f, after, "uncertain")
    }

    /// An admitted request can outlive its worker before any effect starts.
    /// Discovery alone grants no right to act. Resume with begin_effect only
    /// after reconstructing the original request and rechecking authority.
    pub fn pending(&self, f: Fence, after: i64) -> Result<Vec<(i64, String, String)>> {
        self.outstanding(f, after, "pending")
    }

    fn outstanding(&self, f: Fence, after: i64, state: &str) -> Result<Vec<(i64, String, String)>> {
        let tx = self.0.unchecked_transaction()?;
        require(&tx, f, false).or_else(|_| require(&tx, f, true))?;
        let mut stmt=tx.prepare("SELECT id,operation,target FROM runs WHERE family=? AND generation=? AND state=? AND id>? ORDER BY id LIMIT 64")?;
        let rows = stmt.query_map(params![f.family, f.generation, state, after], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The transaction commits before returning the run. Retry lookup is
    /// authorized just like first admission, even for completed requests.
    pub fn admit(&mut self, f: Fence, r: Request, permitted: bool) -> Result<Admission> {
        ensure!(f.family != apply::FAMILY, "use the Apply journal");
        ensure!(permitted, "not authorized");
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let admission = Self::reserve(&tx, f, r)?;
        tx.commit()?;
        Ok(admission)
    }

    fn reserve(tx: &Connection, f: Fence, r: Request) -> Result<Admission> {
        ensure!(
            [r.principal, r.operation, r.target, r.key]
                .into_iter()
                .all(valid),
            "invalid request"
        );
        require(tx, f, false)?;
        let existing=tx.query_row("SELECT id,intent,family FROM runs WHERE principal=? AND operation=? AND target=? AND request_key=?",
            params![r.principal,r.operation,r.target,r.key],|row|Ok((row.get::<_,i64>(0)?,row.get::<_,Vec<u8>>(1)?,row.get::<_,String>(2)?))).optional()?;
        if let Some((id, intent, family)) = existing {
            ensure!(intent == r.intent && family == f.family, "request conflict");
            return Ok(Admission::Existing(id));
        }
        tx.execute("INSERT INTO runs(family,generation,principal,operation,target,request_key,intent,state) VALUES(?,?,?,?,?,?,?,'pending')",
            params![f.family,f.generation,r.principal,r.operation,r.target,r.key,r.intent])?;
        let id = tx.last_insert_rowid();
        Ok(Admission::New(id))
    }

    /// Exactly one caller may take the stable run ID to the effect boundary.
    /// The endpoint must check the fence and local consent again there.
    pub fn begin_effect(&mut self, f: Fence, id: i64, r: Request, permitted: bool) -> Result<()> {
        ensure!(f.family != apply::FAMILY, "use the Apply journal");
        ensure!(permitted, "not authorized");
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        require(&tx, f, false)?;
        ensure!(tx.execute("UPDATE runs SET state='uncertain' WHERE id=? AND family=? AND generation=? AND principal=? AND operation=? AND target=? AND request_key=? AND intent=? AND state='pending'",
            params![id,f.family,f.generation,r.principal,r.operation,r.target,r.key,r.intent])?==1,"attempt refused");
        tx.commit()?;
        Ok(())
    }

    /// Release only a reservation that never reached its effect boundary.
    /// If another worker started first, the caller must reconcile instead.
    pub fn cancel_pending(&mut self, f: Fence, id: i64, permitted: bool) -> Result<()> {
        ensure!(permitted, "not authorized");
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        require(&tx, f, false)?;
        ensure!(tx.execute(
            "UPDATE runs SET state='cancelled' WHERE id=? AND family=? AND generation=? AND state='pending'",
            params![id,f.family,f.generation]
        )? == 1, "not a pending reservation");
        tx.commit()?;
        Ok(())
    }

    /// Only verified observations can release a resource. Missing evidence
    /// leaves the attempt uncertain, including during a paused handoff.
    /// Resolve an ambiguous publication only after reconstructing the
    /// original request. This is allowed while paused, before handoff.
    pub fn observe_matching(
        &mut self,
        f: Fence,
        id: i64,
        request: Request,
        observed: Observation,
    ) -> Result<()> {
        self.observe_inner(f, id, Some(request), observed)
    }

    pub fn observe(&mut self, f: Fence, id: i64, observed: Observation) -> Result<()> {
        self.observe_inner(f, id, None, observed)
    }

    fn observe_inner(
        &mut self,
        f: Fence,
        id: i64,
        request: Option<Request>,
        observed: Observation,
    ) -> Result<()> {
        ensure!(f.family != apply::FAMILY, "use the Apply journal");
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        require(&tx, f, false).or_else(|_| require(&tx, f, true))?;
        if let Some(r) = request {
            ensure!(tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM runs WHERE id=? AND principal=? AND operation=? AND target=? AND request_key=? AND intent=?)",
                params![id,r.principal,r.operation,r.target,r.key,r.intent],
                |row| row.get::<_,bool>(0))?, "publication request changed");
        }
        let state = match observed {
            Observation::Applied => "applied",
            Observation::NotApplied => "cancelled",
        };
        ensure!(tx.execute("UPDATE runs SET state=? WHERE id=? AND family=? AND generation=? AND state='uncertain'",params![state,id,f.family,f.generation])?==1,"not an active attempt");
        tx.commit()?;
        Ok(())
    }
    /// A stopped deployment transfer checks before committing its remote
    /// pause. The actual local pause repeats these checks atomically.
    pub fn check_pause(&mut self, f: Fence) -> Result<()> {
        self.pause_inner(f, false)
    }
    pub fn pause(&mut self, f: Fence) -> Result<()> {
        self.pause_inner(f, true)
    }
    fn pause_inner(&mut self, f: Fence, commit: bool) -> Result<()> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        require(&tx, f, false)?;
        // Pausing a multi-step writer mid-run would strand its next step.
        // Drain before transfer, including partial success and pending reboot.
        if f.family == apply::FAMILY {
            ensure!(!tx.query_row(
             "SELECT EXISTS(SELECT 1 FROM runs WHERE family=? AND generation=? AND state='uncertain')",
             params![f.family,f.generation],|row|row.get::<_,bool>(0))?,"drain Apply before handoff");
        }
        if f.family == "deploy" && tx.table_exists(None, "apply_operations")? {
            let applying: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM apply_operations WHERE state IN ('intent','started'))",
                [],
                |row| row.get(0),
            )?;
            ensure!(!applying, "drain Apply before deploy handoff");
        }
        if f.family == "deploy" && f.executor == Executor::Rust {
            // Check inside the same immediate transaction as the pause.
            // In particular a failed build can still have an unacknowledged dispatch.
            let busy: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM deploy_dispatch)
                 OR EXISTS(SELECT 1 FROM deploy_builds WHERE state NOT IN
                    ('succeeded','failed','cancelled','superseded'))
                 OR EXISTS(SELECT 1 FROM deploy_locks)
                 OR EXISTS(SELECT 1 FROM deploy_requests WHERE outcome IS NULL)
                 OR EXISTS(SELECT 1 FROM runs WHERE family='deploy' AND state IN ('uncertain','pending'))",
                [], |r| r.get(0),
            )?;
            ensure!(!busy, "drain deploy before handoff");
        }
        if !commit {
            return Ok(());
        }
        tx.execute(
            "UPDATE owners SET paused=1,checkpoint=NULL WHERE family=?",
            [f.family],
        )?;
        // Never replay pending intents under a new generation.
        tx.execute(
            "UPDATE runs SET state='cancelled' WHERE family=? AND state='pending'",
            [f.family],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn transfer<'a>(
        &mut self,
        f: Fence<'a>,
        to: Executor,
        source: &[u8; 32],
        replica: &[u8; 32],
    ) -> Result<Fence<'a>> {
        ensure!(source == replica, "checkpoint mismatch");
        let next = f
            .generation
            .checked_add(1)
            .context("generation exhausted")?;
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        require(&tx, f, true)?;
        ensure!(tx.execute("UPDATE owners SET executor=?,generation=?,checkpoint=? WHERE family=? AND checkpoint IS NULL AND NOT EXISTS (SELECT 1 FROM runs WHERE family=? AND state IN ('pending','uncertain'))",params![to.name(),next,source,f.family,f.family])?==1,"drain outstanding work first");
        tx.commit()?;
        Ok(Fence {
            executor: to,
            generation: next,
            ..f
        })
    }

    pub fn resume(&mut self, f: Fence, verified: &[u8; 32]) -> Result<()> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        require(&tx, f, true)?;
        ensure!(
            tx.execute(
                "UPDATE owners SET paused=0 WHERE family=? AND checkpoint=?",
                params![f.family, verified]
            )? == 1,
            "unverified checkpoint"
        );
        tx.commit()?;
        Ok(())
    }
}
mod apply;
pub mod enrollment;
pub mod machines;
pub mod mcp;
pub mod routes;
#[cfg(test)]
mod tests;
pub mod updates;
#[cfg(target_os = "linux")]
pub mod witness;
