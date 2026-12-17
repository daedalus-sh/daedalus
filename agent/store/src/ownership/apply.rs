//! Opt-in shadow Apply journal. Store::open does not install these tables.
//! The ownership row, compile-time plan type and sequence number prevent
//! stale workers from acknowledging or repeating another run's step.
use super::*;
use daedalus_controller_core::apply::{Check, Decision, Event, Plan, Progress};

pub(super) const FAMILY: &str = "site.apply";

fn schema(tx: &Connection) -> Result<()> {
    let v: Option<i64> = tx.query_row(
        "SELECT max(version) FROM migrations WHERE area='apply'",
        [],
        |r| r.get(0),
    )?;
    match v {
        None => tx.execute_batch(
            "CREATE TABLE apply_plans(
       run INTEGER PRIMARY KEY REFERENCES runs(id),
       plan BLOB NOT NULL CHECK(length(plan)<=1024),
       last_seq INTEGER NOT NULL DEFAULT 0 CHECK(last_seq BETWEEN 0 AND 256)
     ) STRICT;
     CREATE TABLE apply_events(
       run INTEGER NOT NULL REFERENCES apply_plans(run),
       seq INTEGER NOT NULL CHECK(seq BETWEEN 1 AND 256),
       event BLOB NOT NULL CHECK(length(event)<=1024),
       PRIMARY KEY(run,seq)
     ) STRICT;
     INSERT INTO migrations(area,version) VALUES('apply',1);",
        )?,
        Some(1) => (),
        _ => anyhow::bail!("incompatible Apply schema"),
    }
    Ok(())
}

fn recover(db: &Connection, f: Fence, id: i64) -> Result<(Progress, u16, String)> {
    ensure!(f.family == FAMILY, "not an Apply fence");
    require(db, f, false).or_else(|_| require(db, f, true))?;
    ensure!(
        db.query_row(
            "SELECT max(version) FROM migrations WHERE area='apply'",
            [],
            |r| r.get::<_, i64>(0)
        )? == 1,
        "incompatible Apply schema"
    );
    let (bytes, digest, state, last): (Vec<u8>, Vec<u8>, String, u16) = db.query_row(
        "SELECT p.plan,r.intent,r.state,p.last_seq FROM apply_plans p JOIN runs r ON r.id=p.run
   WHERE p.run=? AND r.family=? AND r.generation=?",
        params![id, f.family, f.generation],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    )?;
    let plan: Plan = serde_json::from_slice(&bytes)?;
    ensure!(digest == plan.intent()?, "changed intent");
    let mut progress = plan.begin().context("invalid plan")?;
    let mut stmt = db.prepare("SELECT seq,event FROM apply_events WHERE run=? ORDER BY seq")?;
    let mut rows = stmt.query([id])?;
    let mut seq = 0u16;
    while let Some(row) = rows.next()? {
        seq += 1;
        ensure!(row.get::<_, u16>(0)? == seq, "missing Apply event");
        let bytes: Vec<u8> = row.get(1)?;
        progress
            .record(serde_json::from_slice(&bytes)?)
            .context("invalid Apply history")?;
    }
    ensure!(seq == last, "truncated Apply history");
    ensure!(
        (seq == 0) == (state == "pending" || state == "cancelled"),
        "inconsistent Apply reservation"
    );
    Ok((progress, seq, state))
}

impl Store {
    /// Request intent is the approved plan digest. Neither the draft nor a
    /// credential belongs in the recovery journal. One checkout, one target.
    pub fn admit_apply(
        &mut self,
        f: Fence,
        r: Request,
        plan: &Plan,
        permitted: bool,
    ) -> Result<Admission> {
        ensure!(
            permitted && f.family == FAMILY && r.operation == FAMILY && r.target == "site.checkout",
            "invalid Apply authority"
        );
        ensure!(
            r.intent == &plan.intent()? && plan.begin().is_some(),
            "invalid Apply plan"
        );
        let bytes = serde_json::to_vec(plan)?;
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let admission = Self::reserve(&tx, f, r)?;
        schema(&tx)?;
        match admission {
            Admission::New(id) => {
                tx.execute(
                    "INSERT INTO apply_plans(run,plan) VALUES(?,?)",
                    params![id, bytes],
                )?;
            }
            Admission::Existing(id) => ensure!(
                tx.query_row("SELECT plan FROM apply_plans WHERE run=?", [id], |row| row
                    .get::<_, Vec<
                    u8,
                >>(
                    0
                ))? == bytes,
                "plan conflict"
            ),
        }
        tx.commit()?;
        Ok(admission)
    }

    /// Only an append of Started at the returned sequence may dispatch work.
    /// Reading an outstanding attempt does not authorize repeating it.
    pub fn inspect_apply(&self, f: Fence, id: i64, check: Check) -> Result<(u16, Decision)> {
        ensure!(check.authorized, "not authorized");
        let tx = self.0.unchecked_transaction()?;
        let (progress, seq, state) = recover(&tx, f, id)?;
        ensure!(state != "cancelled", "cancelled Apply");
        let decision = progress.next(check);
        ensure!(
            (state == "applied") == (decision == Decision::Complete),
            "inconsistent completion"
        );
        if matches!(decision, Decision::Start(_)) {
            require(&tx, f, false)?
        }
        Ok((seq, decision))
    }

    pub fn record_apply(
        &mut self,
        f: Fence,
        id: i64,
        expected: u16,
        event: Event,
        check: Check,
    ) -> Result<()> {
        ensure!(check.authorized, "not authorized");
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let (mut progress, seq, state) = recover(&tx, f, id)?;
        ensure!(
            seq == expected && matches!(state.as_str(), "pending" | "uncertain"),
            "stale Apply worker"
        );
        match event {
            Event::Started(step) => {
                require(&tx, f, false)?;
                ensure!(
                    progress.next(check) == Decision::Start(step),
                    "step not ready"
                );
            }
            Event::Verified(_, proof) => ensure!(
                progress.verified(check, proof) == Some(event),
                "stale observation"
            ),
            Event::NotApplied(_) | Event::RebootRequired => {
                // Both outcomes change what the next worker can attempt.
                // A timeout or a stale observation must leave Inspect intact.
                ensure!(
                    check.writer && check.matches && check.digest == progress.digest(),
                    "unconfirmed Apply outcome"
                );
            }
        }
        progress
            .record(event)
            .context("unexpected Apply transition")?;
        let next = if progress.next(check) == Decision::Complete {
            "applied"
        } else {
            "uncertain"
        };
        tx.execute(
            "INSERT INTO apply_events VALUES(?,?,?)",
            params![id, seq + 1, serde_json::to_vec(&event)?],
        )?;
        ensure!(
            tx.execute(
                "UPDATE apply_plans SET last_seq=? WHERE run=? AND last_seq=?",
                params![seq + 1, id, seq]
            )? == 1,
            "stale Apply checkpoint"
        );
        ensure!(
            tx.execute(
                "UPDATE runs SET state=? WHERE id=? AND state=?",
                params![next, id, state]
            )? == 1,
            "changed reservation"
        );
        tx.commit()?;
        Ok(())
    }
}
