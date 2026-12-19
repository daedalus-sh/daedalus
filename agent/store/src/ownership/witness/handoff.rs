//! The last Rust write advances the independent witness and pauses the
//! writer in one SQLite transaction. A crash before publication quarantines
//! the store exactly as an interrupted enrollment would.
use super::*;
use enrollment::{handoff::ReturnPlan, Snapshot};

fn paused(db: &Connection, f: Fence, lock: &Locked<'_>) -> Result<()> {
    ensure!(
        f.family == enrollment::FAMILY && f.executor == Executor::Rust && f.generation == 2,
        "wrong enrollment owner"
    );
    require(db, f, true)?;
    ensure!(
        db.query_row(
            "SELECT EXISTS(SELECT 1 FROM enrollment_witness WHERE id=1 AND stamp=?)",
            [lock.current()?],
            |r| r.get::<_, bool>(0)
        )?,
        "restored enrollment state"
    );
    Ok(())
}

impl Store {
    /// Drain all machine decisions, mirrors, modern grants and provider
    /// cleanups before beginning a return. Retain the installed legacy peers.
    pub fn pause_enrollment_for_return(&mut self, path: &Path, f: Fence) -> Result<()> {
        let (lock, old) = self.lock_enrollment(path, f, false)?;
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        check(&tx, f)?;
        ensure!(f.generation == 2, "wrong generation");
        ensure!(!tx.query_row("SELECT EXISTS(
            SELECT 1 FROM runs WHERE family IN ('machines','enrollment') AND state IN ('pending','uncertain')
            UNION ALL SELECT 1 FROM enrollment_grants WHERE state!='ended'
            UNION ALL SELECT 1 FROM enrollment_tunnels t WHERE NOT EXISTS(
                SELECT 1 FROM enrollment_legacy_peers b JOIN enrollment_legacy_links l ON l.id=b.node_id
                WHERE t.node_id=b.node_id AND t.address=b.address AND t.client_id=b.client_id
                AND t.created_at=b.created_at AND l.withdrawn=0 AND l.public_key=lower(hex(b.identity)))
            UNION ALL SELECT 1 FROM enrollment_tokens t WHERE NOT EXISTS(
                SELECT 1 FROM enrollment_legacy_links l WHERE t.node_id=l.id AND l.withdrawn=0)
            UNION ALL SELECT 1 FROM machine_journal WHERE seq>(SELECT acked FROM machine_mirror WHERE one=1)
        )",[],|r| r.get::<_,bool>(0))?,"drain enrollment before return");
        tx.execute(
            "UPDATE invitations SET invalidated=1 WHERE spent IS NULL",
            [],
        )?;
        ensure!(
            tx.execute(
                "UPDATE owners SET paused=1,checkpoint=NULL WHERE family=? AND paused=0",
                [f.family]
            )? == 1,
            "stale enrollment owner"
        );
        let next = lock.begin()?;
        ensure!(
            tx.execute(
                "UPDATE enrollment_witness SET stamp=? WHERE id=1 AND stamp=?",
                params![next, old]
            )? == 1,
            "changed witness"
        );
        tx.commit()?;
        lock.publish()
    }

    /// Never reopen a paused store from a Git rollback. Verify the current
    /// outside stamp on each side of the PostgreSQL transaction.
    pub fn enrollment_return_plan(
        &self,
        path: &Path,
        f: Fence,
        source: Snapshot,
    ) -> Result<ReturnPlan> {
        let lock = Locked::open(path, true)?;
        let tx = self.0.unchecked_transaction()?;
        paused(&tx, f, &lock)?;
        enrollment::handoff::reconcile(&tx, source)
    }

    /// Verify the fresh, committed PostgreSQL read under the outside lock.
    /// Retire the active marker only after the last comparison. Keep the
    /// archive and host stamp so this database cannot bootstrap again.
    pub fn finish_enrollment_return<'a>(
        &mut self,
        path: &Path,
        f: Fence<'a>,
        copy: &Snapshot,
    ) -> Result<Fence<'a>> {
        let lock = Locked::open(path, false)?;
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        paused(&tx, f, &lock)?;
        let hash = copy.checkpoint()?;
        ensure!(
            enrollment::handoff::compared(&tx, &hash)?,
            "reverse enrollment comparison failed"
        );
        ensure!(tx.execute("UPDATE owners SET executor='legacy',generation=3,checkpoint=?,paused=0
          WHERE family='enrollment' AND checkpoint IS NULL AND NOT EXISTS(SELECT 1 FROM runs WHERE family IN ('machines','enrollment') AND state IN ('pending','uncertain'))",[hash])?==1,"drain enrollment before return");
        tx.execute_batch(
            "DROP TRIGGER withdraw_deleted_link; DROP TRIGGER withdraw_changed_link;
           DROP TRIGGER withdraw_new_link; DROP TRIGGER withdraw_revoked_link;
           ALTER TABLE enrollment_witness RENAME TO retired_enrollment_witness;",
        )?;
        tx.commit()?;
        Ok(Fence {
            generation: 3,
            executor: Executor::Legacy,
            ..f
        })
    }
}

impl Store {
    /// Idempotent only while the initial, compared image is still exact.
    pub fn prepare_enrollment_transfer(
        &mut self,
        path: &Path,
        f: Fence,
        source: &Snapshot,
    ) -> Result<()> {
        let sum = source.checkpoint()?;
        ensure!(f.family==enrollment::FAMILY && f.executor==Executor::Rust && f.generation==2
            && self.0.query_row("SELECT EXISTS(SELECT 1 FROM owners WHERE family='enrollment' AND checkpoint=?)",[sum],|r|r.get::<_,bool>(0))?
            && enrollment::handoff::compared(&self.0,&sum)?,"source changed");
        if require(&self.0, f, true).is_ok() {
            self.resume(f, &sum)?;
        }
        require(&self.0, f, false)?;
        if !self.has_enrollment_witness()? {
            self.enable_invitations(f)?;
            self.initialize_enrollment_witness(path, f)?;
        }
        self.with_current_sessions(path, f, |_| Ok(()))
    }

    pub fn verified_return(&self, path: &Path, f: Fence, source: &Snapshot) -> Result<bool> {
        let legacy = Fence {
            executor: Executor::Legacy,
            generation: 3,
            ..f
        };
        if require(&self.0, legacy, false).is_err() {
            return Ok(false);
        }
        let lock = Locked::open(path, true)?;
        ensure!(
            self.0.query_row(
                "SELECT EXISTS(SELECT 1 FROM retired_enrollment_witness w
             JOIN owners o ON o.family='enrollment' WHERE w.id=1 AND w.stamp=? AND o.checkpoint=?)",
                params![lock.current()?, source.checkpoint()?],
                |r| r.get::<_, bool>(0)
            )?,
            "stale return"
        );
        Ok(true)
    }
}

impl Store {
    pub fn enrollment_transferred(&self, f: Fence) -> Result<bool> {
        ensure!(
            f.family == enrollment::FAMILY && f.executor == Executor::Rust && f.generation == 2,
            "wrong enrollment fence"
        );
        if !self.0.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='owners')",
            [],
            |r| r.get::<_, bool>(0),
        )? {
            return Ok(false);
        }
        Ok(self.0.query_row("SELECT EXISTS(SELECT 1 FROM owners WHERE family=? AND executor='rust' AND generation=2 AND epoch=? AND paused=0)",params![f.family,f.epoch],|r|r.get(0))?)
    }
}
