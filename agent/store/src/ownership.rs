//! The journal every family of effects shares: one row per request, from its
//! admission to its observed outcome. The controller is the only writer.
//! Never hold a database transaction across an effect. A started attempt
//! stays ambiguous until observed.
//!
//! A family starts when its own tables are installed, under a row of its name
//! in `migrations`; a family that never started refuses every call.
use super::*;
use anyhow::Context;
use rusqlite::{params, OptionalExtension};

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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Observation {
    Applied,
    NotApplied,
}

fn valid(s: &str) -> bool {
    !s.is_empty() && s.len() <= 256 && !s.chars().any(char::is_control)
}

fn started(db: &Connection, family: &str) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM migrations WHERE area=?)",
        [family],
        |r| r.get(0),
    )?)
}

/// The journal is this version's and `family` has started.
pub(crate) fn require(db: &Connection, family: &str) -> Result<()> {
    ensure!(
        version(db, "ownership")? == Some(RUNS),
        "incompatible ownership schema"
    );
    ensure!(started(db, family)?, "{family} never started");
    Ok(())
}

const RUNS: i64 = 4;

/// The journal's table, made by the first family that starts.
fn install_runs(tx: &Connection) -> Result<()> {
    match version(tx, "ownership")? {
        None => tx.execute_batch(include_str!("ownership.sql"))?,
        Some(RUNS) => (),
        _ => anyhow::bail!("incompatible ownership schema"),
    }
    Ok(())
}

impl Store {
    pub fn has_family(&self, family: &str) -> Result<bool> {
        started(&self.0, family)
    }

    /// Start a family another crate keeps the tables of: `install` makes them
    /// and records the family in `migrations`, in one transaction. False, and
    /// nothing written, when it already started.
    pub fn begin_family(
        &mut self,
        family: &str,
        install: impl FnOnce(&rusqlite::Transaction<'_>) -> Result<()>,
    ) -> Result<bool> {
        ensure!(valid(family), "invalid family");
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        if started(&tx, family)? {
            return Ok(false);
        }
        install_runs(&tx)?;
        install(&tx)?;
        require(&tx, family)?;
        tx.commit()?;
        Ok(true)
    }

    /// Resume inspection after a crash. This never grants a claim or exposes
    /// a request body.
    pub fn uncertain(&self, family: &str, after: i64) -> Result<Vec<(i64, String, String)>> {
        self.outstanding(family, after, "uncertain")
    }

    /// An admitted request can outlive its worker before any effect starts.
    /// Discovery alone grants no right to act. Resume with begin_effect only
    /// after reconstructing the original request and rechecking authority.
    pub fn pending(&self, family: &str, after: i64) -> Result<Vec<(i64, String, String)>> {
        self.outstanding(family, after, "pending")
    }

    fn outstanding(
        &self,
        family: &str,
        after: i64,
        state: &str,
    ) -> Result<Vec<(i64, String, String)>> {
        let tx = self.0.unchecked_transaction()?;
        require(&tx, family)?;
        let mut stmt = tx.prepare(
            "SELECT id,operation,target FROM runs WHERE family=? AND state=? AND id>? ORDER BY id LIMIT 64",
        )?;
        let rows = stmt.query_map(params![family, state, after], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The transaction commits before returning the run. Retry lookup is
    /// authorized just like first admission, even for completed requests.
    pub fn admit(&mut self, family: &str, r: Request, permitted: bool) -> Result<Admission> {
        ensure!(permitted, "not authorized");
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let admission = Self::reserve(&tx, family, r)?;
        tx.commit()?;
        Ok(admission)
    }

    pub(crate) fn reserve(tx: &Connection, family: &str, r: Request) -> Result<Admission> {
        ensure!(
            [r.principal, r.operation, r.target, r.key]
                .into_iter()
                .all(valid),
            "invalid request"
        );
        require(tx, family)?;
        let existing=tx.query_row("SELECT id,intent,family FROM runs WHERE principal=? AND operation=? AND target=? AND request_key=?",
            params![r.principal,r.operation,r.target,r.key],|row|Ok((row.get::<_,i64>(0)?,row.get::<_,Vec<u8>>(1)?,row.get::<_,String>(2)?))).optional()?;
        if let Some((id, intent, held)) = existing {
            ensure!(intent == r.intent && held == family, "request conflict");
            return Ok(Admission::Existing(id));
        }
        tx.execute("INSERT INTO runs(family,principal,operation,target,request_key,intent,state) VALUES(?,?,?,?,?,?,'pending')",
            params![family,r.principal,r.operation,r.target,r.key,r.intent])?;
        let id = tx.last_insert_rowid();
        Ok(Admission::New(id))
    }

    /// Exactly one caller may take the stable run ID to the effect boundary.
    /// The endpoint must check local consent again there.
    pub fn begin_effect(
        &mut self,
        family: &str,
        id: i64,
        r: Request,
        permitted: bool,
    ) -> Result<()> {
        ensure!(permitted, "not authorized");
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        require(&tx, family)?;
        ensure!(tx.execute("UPDATE runs SET state='uncertain' WHERE id=? AND family=? AND principal=? AND operation=? AND target=? AND request_key=? AND intent=? AND state='pending'",
            params![id,family,r.principal,r.operation,r.target,r.key,r.intent])?==1,"attempt refused");
        tx.commit()?;
        Ok(())
    }

    /// Release only a reservation that never reached its effect boundary.
    /// If another worker started first, the caller must reconcile instead.
    pub fn cancel_pending(&mut self, family: &str, id: i64, permitted: bool) -> Result<()> {
        ensure!(permitted, "not authorized");
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        require(&tx, family)?;
        ensure!(
            tx.execute(
                "UPDATE runs SET state='cancelled' WHERE id=? AND family=? AND state='pending'",
                params![id, family]
            )? == 1,
            "not a pending reservation"
        );
        tx.commit()?;
        Ok(())
    }

    /// Resolve an ambiguous publication only after reconstructing the
    /// original request.
    pub fn observe_matching(
        &mut self,
        family: &str,
        id: i64,
        request: Request,
        observed: Observation,
    ) -> Result<()> {
        self.observe_inner(family, id, Some(request), observed)
    }

    /// Only verified observations can release a resource. Missing evidence
    /// leaves the attempt uncertain.
    pub fn observe(&mut self, family: &str, id: i64, observed: Observation) -> Result<()> {
        self.observe_inner(family, id, None, observed)
    }

    fn observe_inner(
        &mut self,
        family: &str,
        id: i64,
        request: Option<Request>,
        observed: Observation,
    ) -> Result<()> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        require(&tx, family)?;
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
        ensure!(
            tx.execute(
                "UPDATE runs SET state=? WHERE id=? AND family=? AND state='uncertain'",
                params![state, id, family]
            )? == 1,
            "not an active attempt"
        );
        tx.commit()?;
        Ok(())
    }
}
pub mod enrollment;
pub mod machines;
pub mod mcp;
pub mod routes;
#[cfg(test)]
mod tests;
pub mod updates;
#[cfg(target_os = "linux")]
pub mod witness;
