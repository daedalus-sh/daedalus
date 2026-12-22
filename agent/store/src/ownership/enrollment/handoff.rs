//! State transfer over an already paused PostgreSQL source. The caller holds
//! the external authority lock throughout and never persists the stream.
use super::*;

pub mod bindings;

impl Store {
    /// Read only through with_current_sessions. A match in the old phone
    /// table alone can never resurrect a revoked or replaced machine.
    pub fn preserved_phone(&self, f: Fence, id: &str, hash: &str) -> Result<bool> {
        ensure!(
            machines::valid_node_id(id) && digest(hash),
            "invalid phone lookup"
        );
        let tx = self.0.unchecked_transaction()?;
        invitations::ready(&tx, f)?;
        machines::installed(&tx)?;
        Ok(tx.query_row("SELECT EXISTS(SELECT 1 FROM enrollment_tokens t
            JOIN enrollment_legacy_links l ON l.id=t.node_id
            JOIN machines m ON m.id=l.id JOIN owners o ON o.family='machines'
            WHERE t.node_id=? AND t.token_hash=? AND l.withdrawn=0
            AND o.executor='rust' AND o.paused=0
            AND json_extract(m.image,'$.state')='approved'
            AND lower(json_extract(m.image,'$.public_key'))=l.public_key
            AND NOT EXISTS(SELECT 1 FROM enrollment_grants WHERE lower(hex(subject))=l.public_key))",
            params![id,hash],|row|row.get(0))?)
    }

    /// The approved machine whose preserved phone token has this digest, by the
    /// same rules as [`Self::preserved_phone`]; read only through
    /// with_current_sessions, like it. Its image is the registry's.
    pub fn preserved_machine(&self, f: Fence, hash: &str) -> Result<Option<machines::Image>> {
        ensure!(digest(hash), "invalid phone lookup");
        let id: Option<String> = self
            .0
            .query_row(
                "SELECT node_id FROM enrollment_tokens WHERE token_hash=?",
                [hash],
                |r| r.get(0),
            )
            .optional()?;
        let Some(id) = id else { return Ok(None) };
        if !self.preserved_phone(f, &id, hash)? {
            return Ok(None);
        }
        Ok(self
            .machines()?
            .into_iter()
            .find(|m| m.get("id").and_then(serde_json::Value::as_str) == Some(id.as_str())))
    }

    /// Call only after a successful pause, with two independent reads of
    /// that pause. A retry verifies the previous copy instead of importing
    /// again. A completed transfer stays paused until separately resumed.
    pub fn stage_enrollment<'a>(
        &mut self,
        epoch: &'a str,
        first: &Snapshot,
        second: &Snapshot,
    ) -> Result<Fence<'a>> {
        let expected = second.checkpoint()?;
        ensure!(first.checkpoint()? == expected, "enrollment source changed");
        let legacy = Fence {
            family: FAMILY,
            executor: Executor::Legacy,
            generation: 1,
            epoch,
        };
        let rust = Fence {
            executor: Executor::Rust,
            generation: 2,
            ..legacy
        };
        if !self.0.query_row(
            "SELECT EXISTS(SELECT 1 FROM migrations WHERE area='ownership')",
            [],
            |r| r.get::<_, bool>(0),
        )? {
            self.enroll_family(legacy)?;
        }
        let state = self
            .0
            .query_row(
                "SELECT generation,paused FROM owners WHERE family=?",
                [FAMILY],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, bool>(1)?)),
            )
            .optional()?;
        if let Some((2, true)) = state {
            ensure!(
                self.enrollment_checkpoint(rust)? == expected,
                "stale enrollment replica"
            );
            ensure!(
                self.0.query_row(
                    "SELECT checkpoint=? FROM owners WHERE family=?",
                    params![expected, FAMILY],
                    |r| r.get::<_, Option<bool>>(0)
                )? == Some(true),
                "not initial transfer"
            );
            return Ok(rust);
        }
        if state.is_none() {
            self.enroll_family(legacy)?;
        }
        if !matches!(state, Some((1, true))) {
            self.pause(legacy)?;
        }
        if !self.0.query_row(
            "SELECT EXISTS(SELECT 1 FROM migrations WHERE area='enrollment')",
            [],
            |r| r.get::<_, bool>(0),
        )? {
            self.import_enrollment(legacy, first, &expected)?;
        }
        let copied = self.enrollment_checkpoint(legacy)?;
        self.transfer(legacy, Executor::Rust, &expected, &copied)
    }
}

/// This is a subtraction from the frozen legacy rows. It contains no
/// credentials, digests, private profiles or proof material. Code ordinals
/// refer to the exact source sorted by digest in byte order.
#[derive(serde::Serialize)]
pub struct ReturnPlan {
    remove_tokens: Vec<String>,
    remove_tunnels: Vec<String>,
    remove_codes: Vec<usize>,
    spent: Vec<(i32, String)>,
}

#[cfg(target_os = "linux")]
pub(in crate::ownership) fn compared(db: &Connection, hash: &[u8; 32]) -> Result<bool> {
    Ok(&checkpoint(db)? == hash)
}

#[cfg(target_os = "linux")]
pub(in crate::ownership) fn reconcile(db: &Connection, mut s: Snapshot) -> Result<ReturnPlan> {
    let mut plan = ReturnPlan {
        remove_tokens: vec![],
        remove_tunnels: vec![],
        remove_codes: vec![],
        spent: vec![],
    };
    for t in &s.node_tokens {
        if !db.query_row(
            "SELECT EXISTS(SELECT 1 FROM enrollment_tokens WHERE node_id=?)",
            [&t.node_id],
            |r| r.get::<_, bool>(0),
        )? {
            ensure!(withdrawn(db, &t.node_id)?, "unexplained token change");
            plan.remove_tokens.push(t.node_id.clone());
        }
    }
    for t in &s.node_tunnels {
        if !db.query_row(
            "SELECT EXISTS(SELECT 1 FROM enrollment_tunnels WHERE node_id=?)",
            [&t.node_id],
            |r| r.get::<_, bool>(0),
        )? {
            ensure!(withdrawn(db,&t.node_id)? && db.query_row("SELECT EXISTS(SELECT 1 FROM enrollment_legacy_peers WHERE node_id=? AND client_id=? AND address=? AND created_at=?)",params![t.node_id,t.client_id,t.address,t.created_at],|r| r.get::<_,bool>(0))?,"unexplained tunnel change");
            plan.remove_tunnels.push(t.node_id.clone());
        }
    }
    for t in &mut s.node_pair_tickets {
        let spent: Option<i64> = db.query_row(
            "SELECT spent_at FROM enrollment_tickets WHERE ticket_hash=?",
            [&t.ticket_hash],
            |r| r.get(0),
        )?;
        if let (None, Some(at)) = (t.spent_at, spent) {
            plan.spent.push((t.client_id, at.to_string()));
            t.spent_at = Some(at);
        }
    }
    s.enroll_codes
        .sort_unstable_by(|a, b| a.code_hash.cmp(&b.code_hash));
    let mut keep = vec![];
    for (i, c) in s.enroll_codes.drain(..).enumerate() {
        if db.query_row(
            "SELECT EXISTS(SELECT 1 FROM enrollment_codes WHERE code_hash=?)",
            [&c.code_hash],
            |r| r.get::<_, bool>(0),
        )? {
            keep.push(c);
        } else {
            plan.remove_codes.push(i + 1);
        }
    }
    s.enroll_codes = keep;
    s.node_tokens
        .retain(|t| !plan.remove_tokens.contains(&t.node_id));
    s.node_tunnels
        .retain(|t| !plan.remove_tunnels.contains(&t.node_id));
    ensure!(compared(db, &s.checkpoint()?)?, "legacy source drift");
    Ok(plan)
}
#[cfg(target_os = "linux")]
fn withdrawn(db: &Connection, id: &str) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM enrollment_legacy_links WHERE id=? AND withdrawn=1)",
        [id],
        |r| r.get(0),
    )?)
}

#[cfg(all(test, target_os = "linux"))]
mod tests;

impl Store {
    /// Staging never grants a live fence. A failed or refused review can
    /// release the PostgreSQL pause without rewinding a controller owner.
    pub fn trial_enrollment(&self, f: Fence, first: &Snapshot, second: &Snapshot) -> Result<Self> {
        ensure!(
            f.family == FAMILY && f.executor == Executor::Rust && f.generation == 2,
            "invalid trial fence"
        );
        let m = self.machines_owner()?.context("missing machine registry")?;
        ensure!(
            m.executor == Executor::Rust && !m.paused,
            "machine registry unavailable"
        );
        let (acked, last) = self.mirror_position()?;
        ensure!(
            acked == last
                && self.pending(m.fence(), 0)?.is_empty()
                && self.uncertain(m.fence(), 0)?.is_empty(),
            "machine decisions still pending"
        );
        let mut trial = Store(Connection::open_in_memory()?);
        trial.0.execute_batch("PRAGMA temp_store=MEMORY; CREATE TABLE migrations(area TEXT,version INTEGER,PRIMARY KEY(area,version))")?;
        trial.people_enable()?;
        let m = Fence {
            family: machines::FAMILY,
            epoch: "trial",
            generation: 1,
            executor: Executor::Legacy,
        };
        trial.enroll_family(m)?;
        trial.pause(m)?;
        let hash = trial.import_machines(m, &self.machines()?)?;
        let m = trial.transfer(m, Executor::Rust, &hash, &hash)?;
        trial.resume(m, &hash)?;
        let f = trial.stage_enrollment(f.epoch, first, second)?;
        trial.resume(f, &first.checkpoint()?)?;
        trial.enable_invitations(f)?;
        links::freeze(&trial.0)?;
        Ok(trial)
    }

    pub fn can_abort_trial(&self) -> Result<bool> {
        Ok(!self.0.query_row("SELECT EXISTS(
            SELECT 1 FROM owners WHERE family='enrollment'
            UNION ALL SELECT 1 FROM migrations WHERE area IN ('enrollment','invitations','enrollment_grants')
            UNION ALL SELECT 1 FROM sqlite_schema WHERE name IN ('enrollment_witness','retired_enrollment_witness')
        )",[],|r|r.get::<_,bool>(0))?)
    }
}
