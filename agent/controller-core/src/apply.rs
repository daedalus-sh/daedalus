//! Pure decisions for the shadow Apply path. No commands, keys, or host
//! access. The executor owns the lease, stores the intent before a step,
//! and reconciles a missing result against the actual target before retry.
use serde::{Deserialize, Serialize};
pub mod checkout;
pub mod executor;
pub mod files;
pub mod modules;
pub mod network;
pub mod prerequisites;
pub mod receipts;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Change {
    Metadata,
    Assignment,
    Topology,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum History {
    LocalOnly,
    Commit,
    CommitAndPush,
}

/// The plan digest binds exact input bytes, target, backend version,
/// policy, recovery epoch, observed base and approved consequences.
/// The same digest must be recomputed against the stage's expected state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    pub digest: [u8; 32],
    /// Fingerprint of the ordered prerequisites, including private target IDs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prerequisites_digest: Option<[u8; 32]>,
    pub change: Change,
    pub history: History,
    pub test_only: bool,
    pub publication: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Step {
    Stage,
    Build,
    Commit,
    BuildCommitted,
    Deliver,
    Activate,
    Test,
    Verify,
    Publish,
    Push,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Requirement {
    Satisfied,
    Automatic,
    Approval,
    Guided,
    Unsupported,
}
#[derive(Clone, Copy)]
pub struct Check {
    pub digest: [u8; 32],
    pub authorized: bool,
    /// True only under the common writer lock. Reading prior results never
    /// conveys ownership of a writer lease.
    pub writer: bool,
    /// The host checks parent, index, worktree, candidate and generation
    /// against the expected checkpoint, including the planned paths.
    pub matches: bool,
    pub requirement: Requirement,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    Refresh,
    Refuse,
    WaitForWriter,
    Meet(Requirement),
    Start(Step),
    Inspect(Step),
    AwaitReboot,
    /// Two settled refusals. Keep the reservation until a separately
    /// checked recovery plan is available. Never dispatch a third attempt.
    ReviewRestore,
    RecoveryBlocked,
    Restored,
    Complete,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Event {
    Started(Step),
    /// Evidence is the digest of the correlated receipt, not the command's
    /// exit status. A failed push leaves the preceding verified steps intact.
    Verified(Step, [u8; 32]),
    /// Requires proof that no work remains running and no effect occurred.
    NotApplied(Step),
    ActivationRefused([u8; 32]),
    /// A separate approval binds the recovery tree, failed revision,
    /// generation, target, actor and policy. Preserve the original run.
    RestoreApproved([u8; 32]),
    /// The first push was definitively rejected. Continue local work
    /// and retry the same revision after verification or at reboot wait.
    /// A timeout must stay in Inspect until the remote is reconciled.
    PushRejected([u8; 32]),
    RebootRequired,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Progress {
    sequence: Vec<Step>,
    done: usize,
    started: bool,
    reboot: bool,
    refusals: u8,
    restoring: bool,
    retry_target: Option<[u8; 32]>,
    digest: [u8; 32],
}
impl Plan {
    /// Bind the approved input digest to the precise execution choices.
    /// The stable serialized form and domain are part of the journal format.
    pub fn intent(&self) -> Result<[u8; 32], serde_json::Error> {
        use sha2::{Digest, Sha256};
        Ok(Sha256::new()
            .chain_update(b"daedalus/site.apply/plan/v2\0")
            .chain_update(serde_json::to_vec(self)?)
            .finalize()
            .into())
    }

    pub fn begin(&self) -> Option<Progress> {
        use Step::*;
        if self.digest == [0; 32]
            || (self.change != Change::Topology && (self.test_only || self.publication))
            || self.test_only && self.publication
        {
            return None;
        }
        let mut sequence = vec![Stage];
        if self.change == Change::Topology {
            sequence.push(Build)
        }
        if self.history != History::LocalOnly {
            sequence.push(Commit);
            if self.history == History::CommitAndPush {
                sequence.push(Push);
            }
            // The committed Nix input can differ from the prepared dirty tree.
            if self.change == Change::Topology {
                sequence.push(BuildCommitted)
            }
        }
        match self.change {
            Change::Metadata => {}
            Change::Assignment => sequence.extend([Deliver, Verify]),
            Change::Topology => {
                sequence.extend([if self.test_only { Test } else { Activate }, Verify]);
                if self.publication {
                    sequence.push(Publish)
                }
            }
        }
        Some(Progress {
            sequence,
            done: 0,
            started: false,
            reboot: false,
            refusals: 0,
            restoring: false,
            retry_target: None,
            digest: self.digest,
        })
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Status {
    /// When true these effects describe the compensating plan only.
    pub restoring: bool,
    pub backup: EffectStatus,
    pub activation: EffectStatus,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EffectStatus {
    NotRequested,
    Pending,
    Inspect,
    AwaitReboot,
    /// Two settled refusals. Keep the reservation until a separately
    /// checked recovery plan is available. Never dispatch a third attempt.
    ReviewRestore,
    Confirmed,
}

impl Progress {
    /// Activation confirms the system profile. Readiness and publication
    /// still require their own steps before the run can complete.
    pub fn status(&self) -> Status {
        let status = |steps: &[Step]| {
            use EffectStatus::*;
            match self.sequence.iter().position(|s| steps.contains(s)) {
                None => NotRequested,
                Some(i) if i < self.done => Confirmed,
                Some(i) if self.reboot && self.sequence[i] == Step::Activate => AwaitReboot,
                Some(i)
                    if self.refusals >= 2
                        && matches!(self.sequence[i], Step::Activate | Step::Test) =>
                {
                    ReviewRestore
                }
                Some(i) if i == self.done && self.started => Inspect,
                _ => Pending,
            }
        };
        Status {
            restoring: self.restoring,
            backup: status(&[Step::Push]),
            activation: status(&[Step::Test, Step::Activate]),
        }
    }

    pub fn digest(&self) -> [u8; 32] {
        self.digest
    }

    /// The journal is indexed by run and sequence number. Reject missing,
    /// duplicate or out-of-order outcomes when reconstructing the cursor.
    pub fn record(&mut self, event: Event) -> Option<()> {
        if let Event::RestoreApproved(digest) = event {
            if self.refusals != 2
                || self.restoring
                || digest == self.digest
                || !matches!(
                    self.status().backup,
                    EffectStatus::NotRequested | EffectStatus::Confirmed
                )
            {
                return None;
            }
            // Reuse the activation mode and Git policy. Never publish the
            // failed change or recursively compensate a failed recovery.
            let history = if self.sequence.contains(&Step::Push) {
                History::CommitAndPush
            } else if self.sequence.contains(&Step::Commit) {
                History::Commit
            } else {
                History::LocalOnly
            };
            *self = Plan {
                digest,
                prerequisites_digest: None,
                change: Change::Topology,
                history,
                test_only: self.sequence.contains(&Step::Test),
                publication: false,
            }
            .begin()?;
            self.restoring = true;
            return Some(());
        }
        let next = *self.sequence.get(self.done)?;
        if self.refusals >= 2 && next != Step::Push {
            return None;
        }
        match event {
            Event::Started(s)
                if !self.started && s == next && !(self.reboot && s == Step::Activate) =>
            {
                self.started = true
            }
            Event::Verified(s, receipt) if self.started && s == next && receipt != [0; 32] => {
                self.done += 1;
                self.reboot &= s != Step::Activate;
                // A push at a reboot checkpoint resumes observation of the
                // existing activation. It never issues another activation.
                self.started = self.reboot;
            }
            Event::PushRejected(target)
                if target != [0; 32]
                    && self.retry_target.is_none()
                    && self.started
                    && next == Step::Push
                    && !self.reboot =>
            {
                self.retry_target = Some(target);
                self.sequence[self.done..].rotate_left(1);
                self.started = false;
            }
            Event::ActivationRefused(proof)
                if self.started
                    && !self.reboot
                    && matches!(next, Step::Activate | Step::Test)
                    && proof != [0; 32] =>
            {
                self.refusals += 1;
                self.started = false;
                // An activation that cannot reach Verify must still let
                // the original rejected backup finish before compensation.
                if self.refusals == 2 && self.sequence.last() == Some(&Step::Push) {
                    self.sequence[self.done..].rotate_right(1);
                }
            }
            Event::NotApplied(s)
                if !matches!(s, Step::Activate | Step::Test)
                    && self.started
                    && s == next
                    && (!self.reboot || s == Step::Push) =>
            {
                self.started = false
            }
            Event::RebootRequired if self.started && next == Step::Activate && !self.reboot => {
                self.reboot = true;
                if self.sequence.last() == Some(&Step::Push) {
                    self.sequence[self.done..].rotate_right(1);
                    self.started = false;
                }
            }
            _ => return None,
        }
        Some(())
    }
    pub fn next(&self, check: Check) -> Decision {
        use Decision::*;
        if !check.authorized {
            return Refuse;
        }
        let Some(&step) = self.sequence.get(self.done) else {
            return if self.restoring { Restored } else { Complete };
        };
        // Even a stale preview must reconcile an outstanding attempt. Inspect
        // cannot start a new effect or infer failure from a missing response.
        if self.reboot && step == Step::Activate {
            return AwaitReboot;
        }
        if self.started {
            return Inspect(step);
        }
        if check.digest != self.digest || !check.matches {
            return Refresh;
        }
        match check.requirement {
            Requirement::Unsupported => return Refuse,
            Requirement::Satisfied => {}
            mode => return Meet(mode),
        }
        if !check.writer && step != Step::Verify {
            return WaitForWriter;
        }
        if self.refusals >= 2 && step != Step::Push {
            return if self.restoring {
                RecoveryBlocked
            } else {
                ReviewRestore
            };
        }
        Start(step)
    }
    /// Verification may run outside the lease. Discard a check whose input
    /// changed while it ran, even if the target returned success.
    pub fn verified(&self, check: Check, receipt: [u8; 32]) -> Option<Event> {
        if !check.authorized
            || !check.matches
            || check.digest != self.digest
            || check.requirement != Requirement::Satisfied
            || receipt == [0; 32]
            || !self.started
        {
            return None;
        }
        Some(Event::Verified(*self.sequence.get(self.done)?, receipt))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const READY: Check = Check {
        digest: [1; 32],
        matches: true,
        authorized: true,
        writer: true,
        requirement: Requirement::Satisfied,
    };
    fn plan(change: Change) -> Plan {
        Plan {
            digest: READY.digest,
            prerequisites_digest: None,
            change,
            history: History::CommitAndPush,
            test_only: false,
            publication: change == Change::Topology,
        }
    }
    fn replay(plan: &Plan, events: &[Event]) -> Progress {
        let mut state = plan.begin().unwrap();
        let wire = serde_json::to_vec(events).unwrap();
        for event in serde_json::from_slice::<Vec<Event>>(&wire).unwrap() {
            state.record(event).unwrap()
        }
        state
    }
    #[test]
    fn restart_before_and_after_every_effect() {
        use Step::*;
        for (kind, expected) in [
            (Change::Metadata, vec![Stage, Commit, Push]),
            (
                Change::Assignment,
                vec![Stage, Commit, Push, Deliver, Verify],
            ),
            (
                Change::Topology,
                vec![
                    Stage,
                    Build,
                    Commit,
                    Push,
                    BuildCommitted,
                    Activate,
                    Verify,
                    Publish,
                ],
            ),
        ] {
            let plan = plan(kind);
            let mut events = Vec::new();
            for step in expected {
                let mut before = replay(&plan, &events);
                assert_eq!(before.next(READY), Decision::Start(step));
                assert_eq!(
                    before.next(Check {
                        matches: false,
                        ..READY
                    }),
                    Decision::Refresh
                );
                assert_eq!(
                    before.next(Check {
                        writer: false,
                        ..READY
                    }),
                    if step == Verify {
                        Decision::Start(Verify)
                    } else {
                        Decision::WaitForWriter
                    }
                );
                assert!(before.record(Event::Verified(step, [2; 32])).is_none());
                events.push(Event::Started(step));
                let mut uncertain = replay(&plan, &events);
                assert_eq!(uncertain.next(READY), Decision::Inspect(step));
                assert!(uncertain.record(Event::Started(step)).is_none());
                assert!(uncertain
                    .verified(
                        Check {
                            matches: false,
                            ..READY
                        },
                        [2; 32]
                    )
                    .is_none());
                assert_eq!(
                    uncertain.next(Check {
                        authorized: false,
                        ..READY
                    }),
                    Decision::Refuse
                );
                if matches!(step, Activate | Test) {
                    assert!(uncertain.record(Event::NotApplied(step)).is_none());
                    uncertain.record(Event::ActivationRefused([3; 32])).unwrap();
                } else {
                    uncertain.record(Event::NotApplied(step)).unwrap();
                }
                assert_eq!(uncertain.next(READY), Decision::Start(step));
                let uncertain = replay(&plan, &events);
                events.push(uncertain.verified(READY, [2; 32]).unwrap());
            }
            assert_eq!(replay(&plan, &events).next(READY), Decision::Complete);
        }
    }
    #[test]
    fn pending_reboot_cannot_push_or_repeat_activation() {
        let mut p = plan(Change::Topology);
        p.history = History::LocalOnly;
        let mut state = p.begin().unwrap();
        for s in [Step::Stage, Step::Build] {
            state.record(Event::Started(s)).unwrap();
            state.record(Event::Verified(s, [3; 32])).unwrap();
        }
        state.record(Event::Started(Step::Activate)).unwrap();
        state.record(Event::RebootRequired).unwrap();
        assert_eq!(state.next(READY), Decision::AwaitReboot);
        assert!(state.record(Event::NotApplied(Step::Activate)).is_none());
        state
            .record(Event::Verified(Step::Activate, [4; 32]))
            .unwrap();
        assert_eq!(state.next(READY), Decision::Start(Step::Verify));
    }
    #[test]
    fn recheck_after_guidance_and_deny_unsupported_plans() {
        let state = plan(Change::Topology).begin().unwrap();
        for requirement in [
            Requirement::Automatic,
            Requirement::Guided,
            Requirement::Approval,
        ] {
            assert_eq!(
                state.next(Check {
                    requirement,
                    ..READY
                }),
                Decision::Meet(requirement)
            );
        }
        assert_eq!(
            state.next(Check {
                requirement: Requirement::Unsupported,
                ..READY
            }),
            Decision::Refuse
        );
        assert_eq!(
            state.next(Check {
                digest: [2; 32],
                ..READY
            }),
            Decision::Refresh
        );
        assert!(Plan {
            test_only: true,
            ..plan(Change::Topology)
        }
        .begin()
        .is_none());
        let p = Plan {
            test_only: true,
            publication: false,
            history: History::LocalOnly,
            ..plan(Change::Topology)
        };
        assert_eq!(
            p.begin().unwrap().sequence,
            [Step::Stage, Step::Build, Step::Test, Step::Verify]
        );
    }

    #[test]
    fn double_refusal_does_not_strand_a_deferred_backup() {
        let mut p = plan(Change::Topology);
        p.history = History::CommitAndPush;
        for test_only in [false, true] {
            p.test_only = test_only;
            p.publication = false;
            let mut state = p.begin().unwrap();
            for step in [
                Step::Stage,
                Step::Build,
                Step::Commit,
                Step::Push,
                Step::BuildCommitted,
            ] {
                state.record(Event::Started(step)).unwrap();
                state
                    .record(if step == Step::Push {
                        Event::PushRejected([2; 32])
                    } else {
                        Event::Verified(step, [1; 32])
                    })
                    .unwrap();
            }
            let activation = if test_only {
                Step::Test
            } else {
                Step::Activate
            };
            for _ in 0..2 {
                state.record(Event::Started(activation)).unwrap();
                state.record(Event::ActivationRefused([1; 32])).unwrap();
            }
            assert_eq!(state.status().activation, EffectStatus::ReviewRestore);
            assert_eq!(state.status().backup, EffectStatus::Pending);
            assert_eq!(state.next(READY), Decision::Start(Step::Push));
            assert!(state.record(Event::RestoreApproved([7; 32])).is_none());
            state.record(Event::Started(Step::Push)).unwrap();
            assert!(state.record(Event::RestoreApproved([7; 32])).is_none());
            assert_eq!(state.next(READY), Decision::Inspect(Step::Push));
            state.record(Event::Verified(Step::Push, [3; 32])).unwrap();
            assert_eq!(state.next(READY), Decision::ReviewRestore);
            state.record(Event::RestoreApproved([7; 32])).unwrap();
            assert!(state.restoring);
            assert!(state.sequence.contains(&activation));
        }
    }
}
