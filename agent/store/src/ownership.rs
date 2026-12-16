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

fn valid(s: &str) -> bool {
    !s.is_empty() && s.len() <= 256 && !s.chars().any(char::is_control)
}
fn require(db: &Connection, f: Fence, paused: bool) -> Result<()> {
    ensure!(
        db.query_row(
            "SELECT max(version) FROM migrations WHERE area='ownership'",
            [],
            |r| r.get::<_, Option<i64>>(0)
        )? == Some(1),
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
            Some(1) => (),
            _ => anyhow::bail!("incompatible ownership schema"),
        }
        tx.execute(
            "INSERT INTO owners(family,epoch,executor,generation,paused) VALUES(?,?,'legacy',1,0)",
            params![f.family, f.epoch],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Resume inspection after a crash. This never grants a claim or exposes
    /// a request body. The caller supplies the epoch from outside the store.
    pub fn uncertain(&self, f: Fence, after: i64) -> Result<Vec<(i64, String, String)>> {
        let tx = self.0.unchecked_transaction()?;
        require(&tx, f, false).or_else(|_| require(&tx, f, true))?;
        let mut stmt=tx.prepare("SELECT id,operation,target FROM runs WHERE family=? AND generation=? AND state='uncertain' AND id>? ORDER BY id LIMIT 64")?;
        let rows = stmt.query_map(params![f.family, f.generation, after], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The transaction commits before returning the run. Retry lookup is
    /// authorized just like first admission, even for completed requests.
    pub fn admit(&mut self, f: Fence, r: Request, permitted: bool) -> Result<Admission> {
        ensure!(permitted, "not authorized");
        ensure!(
            [r.principal, r.operation, r.target, r.key]
                .into_iter()
                .all(valid),
            "invalid request"
        );
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        require(&tx, f, false)?;
        let existing=tx.query_row("SELECT id,intent,family FROM runs WHERE principal=? AND operation=? AND target=? AND request_key=?",
            params![r.principal,r.operation,r.target,r.key],|row|Ok((row.get::<_,i64>(0)?,row.get::<_,Vec<u8>>(1)?,row.get::<_,String>(2)?))).optional()?;
        if let Some((id, intent, family)) = existing {
            ensure!(intent == r.intent && family == f.family, "request conflict");
            tx.commit()?;
            return Ok(Admission::Existing(id));
        }
        tx.execute("INSERT INTO runs(family,generation,principal,operation,target,request_key,intent,state) VALUES(?,?,?,?,?,?,?,'pending')",
            params![f.family,f.generation,r.principal,r.operation,r.target,r.key,r.intent])?;
        let id = tx.last_insert_rowid();
        tx.commit()?;
        Ok(Admission::New(id))
    }

    /// Exactly one caller may take the stable run ID to the effect boundary.
    /// The endpoint must check the fence and local consent again there.
    pub fn begin_effect(&mut self, f: Fence, id: i64, r: Request, permitted: bool) -> Result<()> {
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

    /// Only verified observations can release a resource. Missing evidence
    /// leaves the attempt uncertain, including during a paused handoff.
    pub fn observe(&mut self, f: Fence, id: i64, observed: Observation) -> Result<()> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        require(&tx, f, false).or_else(|_| require(&tx, f, true))?;
        let state = match observed {
            Observation::Applied => "applied",
            Observation::NotApplied => "cancelled",
        };
        ensure!(tx.execute("UPDATE runs SET state=? WHERE id=? AND family=? AND generation=? AND state='uncertain'",params![state,id,f.family,f.generation])?==1,"not an active attempt");
        tx.commit()?;
        Ok(())
    }
    pub fn pause(&mut self, f: Fence) -> Result<()> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        require(&tx, f, false)?;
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
#[cfg(test)]
mod tests;
