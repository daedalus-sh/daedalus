//! Opt-in shadow Apply journal. Store::open does not install these tables.
//! The ownership row, compile-time plan type and sequence number prevent
//! stale workers from acknowledging or repeating another run's step.
use super::*;
use daedalus_controller_core::apply::{
    receipts::{Receipt, Remote},
    Step,
};
enum Entry<'a> {
    Event(Event),
    Restore(Check),
    Receipt(Receipt<'a>),
    Retry(Remote<'a>),
}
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
       last_seq INTEGER NOT NULL DEFAULT 0 CHECK(last_seq>=0)
     ) STRICT;
     CREATE TABLE apply_events(
       run INTEGER NOT NULL REFERENCES apply_plans(run),
       seq INTEGER NOT NULL CHECK(seq>0),
       event BLOB NOT NULL CHECK(length(event)<=1024),
       repeats INTEGER NOT NULL DEFAULT 1 CHECK(repeats>=1),
       PRIMARY KEY(run,seq)
     ) STRICT;
     INSERT INTO migrations(area,version) VALUES('apply',4);",
        )?,
        Some(4) => (),
        _ => anyhow::bail!("incompatible Apply schema"),
    }
    Ok(())
}

fn recover(db: &Connection, f: Fence, id: i64) -> Result<(Progress, u64, String)> {
    ensure!(f.family == FAMILY, "not an Apply fence");
    require(db, f, false).or_else(|_| require(db, f, true))?;
    ensure!(
        db.query_row(
            "SELECT max(version) FROM migrations WHERE area='apply'",
            [],
            |r| r.get::<_, i64>(0)
        )? == 4,
        "incompatible Apply schema"
    );
    let (bytes, digest, state, last): (Vec<u8>, Vec<u8>, String, u64) = db.query_row(
        "SELECT p.plan,r.intent,r.state,p.last_seq FROM apply_plans p JOIN runs r ON r.id=p.run
   WHERE p.run=? AND r.family=? AND r.generation=?",
        params![id, f.family, f.generation],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    )?;
    let plan: Plan = serde_json::from_slice(&bytes)?;
    ensure!(digest == plan.intent()?, "changed intent");
    let mut progress = plan.begin().context("invalid plan")?;
    let mut stmt =
        db.prepare("SELECT seq,event,repeats FROM apply_events WHERE run=? ORDER BY seq")?;
    let mut rows = stmt.query([id])?;
    let mut seq = 0u64;
    while let Some(row) = rows.next()? {
        seq = seq.checked_add(1).context("invalid Apply cursor")?;
        ensure!(row.get::<_, u64>(0)? == seq, "missing Apply event");
        let bytes: Vec<u8> = row.get(1)?;
        let event: Event = serde_json::from_slice(&bytes)?;
        let repeats: u64 = row.get(2)?;
        ensure!(repeats > 0, "invalid repeat count");
        if repeats > 1 {
            ensure!(
                matches!(event, Event::NotApplied(_)),
                "repeated Apply effect"
            );
            // Only identical Start/NotApplied pairs can be folded. Their
            // effect on the cursor is the identity. Keep the logical sequence
            // monotone so no stale worker can reuse an earlier reservation.
            seq = seq
                .checked_add(
                    (repeats - 1)
                        .checked_mul(2)
                        .context("invalid retry count")?,
                )
                .context("invalid Apply cursor")?;
        }
        progress.record(event).context("invalid Apply history")?;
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
    pub fn inspect_apply(&self, f: Fence, id: i64, check: Check) -> Result<(u64, Decision)> {
        let (seq, decision, _) = self.apply_status(f, id, check)?;
        Ok((seq, decision))
    }

    pub fn apply_status(
        &self,
        f: Fence,
        id: i64,
        check: Check,
    ) -> Result<(u64, Decision, daedalus_controller_core::apply::Status)> {
        ensure!(check.authorized, "not authorized");
        let tx = self.0.unchecked_transaction()?;
        let (progress, seq, state) = recover(&tx, f, id)?;
        ensure!(state != "cancelled", "cancelled Apply");
        let decision = progress.next(check);
        ensure!(
            (state == "applied") == (decision == Decision::Complete)
                && (state == "restored") == (decision == Decision::Restored),
            "inconsistent completion"
        );
        if matches!(decision, Decision::Start(_)) {
            require(&tx, f, false)?
        }
        Ok((seq, decision, progress.status()))
    }

    pub fn record_apply(
        &mut self,
        f: Fence,
        id: i64,
        expected: u64,
        event: Event,
        check: Check,
    ) -> Result<()> {
        ensure!(
            !matches!(
                event,
                Event::PushRejected(_)
                    | Event::ActivationRefused(_)
                    | Event::RestoreApproved(_)
                    | Event::NotApplied(Step::Activate | Step::Test)
                    | Event::Verified(Step::Activate | Step::Test | Step::Verify | Step::Push, _)
            ),
            "typed evidence required"
        );
        self.append_apply(f, id, expected, Entry::Event(event), check)
    }

    /// Admit a separately authorized restore while retaining the checkout
    /// reservation. Both views are checked under the same host writer lease.
    pub fn approve_apply_restore(
        &mut self,
        f: Fence,
        id: i64,
        expected: u64,
        failed: Check,
        restore: Check,
    ) -> Result<()> {
        self.append_apply(f, id, expected, Entry::Restore(restore), failed)
    }

    pub fn confirm_apply(
        &mut self,
        f: Fence,
        id: i64,
        expected: u64,
        receipt: Receipt<'_>,
        check: Check,
    ) -> Result<()> {
        self.append_apply(f, id, expected, Entry::Receipt(receipt), check)
    }

    /// Reserve a deferred retry only for the original full revision.
    /// The adapter must push this exact object without force.
    pub fn retry_apply_push(
        &mut self,
        f: Fence,
        id: i64,
        expected: u64,
        target: Remote<'_>,
        check: Check,
    ) -> Result<()> {
        self.append_apply(f, id, expected, Entry::Retry(target), check)
    }

    fn append_apply(
        &mut self,
        f: Fence,
        id: i64,
        expected: u64,
        entry: Entry<'_>,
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
        let event = match entry {
            Entry::Restore(restore) => {
                require(&tx, f, false)?;
                ensure!(
                    progress.next(check) == Decision::ReviewRestore
                        && restore.authorized
                        && restore.writer
                        && restore.matches
                        && restore.requirement
                            == daedalus_controller_core::apply::Requirement::Satisfied,
                    "restore not approved"
                );
                Event::RestoreApproved(restore.digest)
            }
            Entry::Retry(remote) => {
                ensure!(
                    progress.accepts_push_target(Some(remote)),
                    "different retry target"
                );
                Event::Started(Step::Push)
            }
            Entry::Event(event) => {
                if event == Event::Started(Step::Push) {
                    ensure!(progress.accepts_push_target(None), "retry target required");
                }
                event
            }
            Entry::Receipt(receipt) => progress
                .reconcile(check, id, seq, receipt)
                .context("unconfirmed Apply receipt")?,
        };
        match event {
            Event::Started(step) => {
                require(&tx, f, false)?;
                ensure!(seq <= i64::MAX as u64 - 3, "Apply cursor exhausted");
                ensure!(
                    progress.next(check) == Decision::Start(step),
                    "step not ready"
                );
            }
            Event::Verified(_, proof) => ensure!(
                progress.verified(check, proof) == Some(event),
                "stale observation"
            ),
            Event::RestoreApproved(_)
            | Event::ActivationRefused(_)
            | Event::PushRejected(_)
            | Event::NotApplied(_)
            | Event::RebootRequired => {
                // These outcomes change what the next worker can attempt.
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
        let next = match progress.next(check) {
            Decision::Complete => "applied",
            Decision::Restored => "restored",
            _ => "uncertain",
        };
        let bytes = serde_json::to_vec(&event)?;
        // A verified non-application permits a retry. Identical failed
        // attempts contain no receipt. Preserve their exact count, without
        // ever compressing an outstanding attempt or a reboot or receipt.
        let repeated = matches!(event, Event::NotApplied(_))
            && tx.execute(
                "UPDATE apply_events SET repeats=repeats+1
             WHERE run=? AND seq=(SELECT max(seq) FROM apply_events WHERE run=? AND seq<?)
               AND event=?",
                params![id, id, seq, bytes],
            )? == 1;
        if repeated {
            ensure!(
                tx.execute(
                    "DELETE FROM apply_events WHERE run=? AND seq=?",
                    params![id, seq]
                )? == 1,
                "missing Apply attempt"
            );
        } else {
            tx.execute(
                "INSERT INTO apply_events(run,seq,event) VALUES(?,?,?)",
                params![id, seq + 1, bytes],
            )?;
        }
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
