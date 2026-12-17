//! Compare independently observed effects to a reserved operation. A failed
//! command, a timeout and a missing observation never prove non-application.
use super::{Check, Event, Progress, Step};
use serde::Serialize;
use sha2::{Digest, Sha256};

/// Fixed upstream identity and branch come from the approved checkout.
/// An in-flight transport may still change the remote after a read.
#[derive(Clone, Copy, Serialize)]
pub struct Remote<'a> {
    pub upstream: &'a str,
    pub branch: &'a str,
    pub revision: &'a str,
}

#[derive(Clone, Copy, Serialize)]
pub struct System<'a> {
    pub running: &'a str,
    pub boot: &'a str,
}

#[derive(Clone, Copy, Serialize)]
pub enum Evidence<'a> {
    Push {
        expected: Remote<'a>,
        observed: Remote<'a>,
    },
    /// Only after the job has settled and the adapter independently
    /// observed the previously approved remote tip still in place.
    RejectedPush {
        expected: Remote<'a>,
        previous: &'a str,
        observed: Remote<'a>,
    },
    /// The authenticated executor proved it stopped before any effects.
    /// Matching links alone cannot rule out a partial service restart.
    RefusedBeforeActivation {
        output: &'a str,
        previous: System<'a>,
        observed: System<'a>,
        proof: [u8; 32],
    },
    Activate {
        output: &'a str,
        observed: System<'a>,
    },
    Test {
        output: &'a str,
        previous_boot: &'a str,
        observed: System<'a>,
    },
    /// Only a separate readiness check can acknowledge Verify.
    Ready {
        target: &'a str,
        revision: &'a str,
        observed_target: &'a str,
        observed_revision: &'a str,
        proof: [u8; 32],
    },
}

/// The backend has already matched the authenticated job, run and target.
/// A job still running or with unknown status must stay in inspection.
#[derive(Serialize)]
pub struct Receipt<'a> {
    pub run: i64,
    pub sequence: u64,
    pub evidence: Evidence<'a>,
}

fn identity(s: &str) -> bool {
    !s.trim().is_empty() && !s.chars().any(char::is_control)
}

impl Remote<'_> {
    fn fingerprint(self) -> Option<[u8; 32]> {
        if !super::checkout::oid(self.revision)
            || !identity(self.upstream)
            || !identity(self.branch)
        {
            return None;
        }
        Some(
            Sha256::new()
                .chain_update(b"daedalus/site.apply/push/v1\0")
                .chain_update(serde_json::to_vec(&self).ok()?)
                .finalize()
                .into(),
        )
    }
}

impl Progress {
    /// Require the same destination and commit before redispatch as
    /// well as at receipt time. Initial pushes have no deferred target.
    pub fn accepts_push_target(&self, retry: Option<Remote<'_>>) -> bool {
        match (self.retry_target, retry) {
            (Some(target), Some(remote)) => remote.fingerprint() == Some(target),
            (None, None) => true,
            _ => false,
        }
    }

    /// For a settled job only. The store rechecks the reservation and
    /// sequence when appending the event. None keeps the attempt uncertain.
    pub fn reconcile(
        &self,
        check: Check,
        run: i64,
        sequence: u64,
        receipt: Receipt<'_>,
    ) -> Option<Event> {
        if run <= 0
            || receipt.run != run
            || sequence == 0
            || receipt.sequence != sequence
            || !self.started
        {
            return None;
        }
        let step = *self.sequence.get(self.done)?;
        match (step, receipt.evidence) {
            (
                Step::Activate | Step::Test,
                Evidence::RefusedBeforeActivation {
                    output,
                    previous,
                    observed,
                    proof,
                },
            ) if check.writer
                && !self.reboot
                && proof != [0; 32]
                && identity(output)
                && identity(previous.running)
                && identity(previous.boot)
                && previous.running != output
                && observed.running == previous.running
                && observed.boot == previous.boot => {}
            (
                Step::Push,
                Evidence::RejectedPush {
                    expected,
                    previous,
                    observed,
                },
            ) => {
                let target = expected.fingerprint()?;
                if !check.writer
                    || self.retry_target.is_some()
                    || previous == expected.revision
                    || previous.len() != expected.revision.len()
                    || !super::checkout::oid(previous)
                    || observed.revision != previous
                    || expected.upstream != observed.upstream
                    || expected.branch != observed.branch
                {
                    return None;
                }
                self.verified(check, target)?;
                return Some(Event::PushRejected(target));
            }
            (Step::Push, Evidence::Push { expected, observed }) => {
                let target = expected.fingerprint()?;
                if self.retry_target.is_some_and(|t| t != target)
                    || target != observed.fingerprint()?
                {
                    return None;
                }
            }
            (Step::Activate, Evidence::Activate { output, observed })
                if identity(output) && observed.running == output && observed.boot == output => {}
            (
                Step::Test,
                Evidence::Test {
                    output,
                    previous_boot,
                    observed,
                },
            ) if identity(output)
                && identity(previous_boot)
                && observed.running == output
                && observed.boot == previous_boot => {}
            (
                Step::Verify,
                Evidence::Ready {
                    target,
                    revision,
                    observed_target,
                    observed_revision,
                    proof,
                },
            ) if target == observed_target
                && revision == observed_revision
                && identity(target)
                && identity(revision)
                && proof != [0; 32] => {}
            _ => return None,
        }
        let digest = Sha256::new()
            .chain_update(b"daedalus/site.apply/receipt/v1\0")
            .chain_update(self.digest)
            .chain_update(serde_json::to_vec(&receipt).ok()?)
            .finalize()
            .into();
        let verified = self.verified(check, digest)?;
        Some(
            if matches!(receipt.evidence, Evidence::RefusedBeforeActivation { .. }) {
                Event::ActivationRefused(digest)
            } else {
                verified
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::apply::Requirement;
    fn accepts(step: Step, evidence: Evidence<'_>) -> bool {
        let p = Progress {
            sequence: vec![step],
            done: 0,
            started: true,
            reboot: false,
            refusals: 0,
            restoring: false,
            retry_target: None,
            digest: [2; 32],
        };
        let check = Check {
            digest: p.digest,
            writer: true,
            authorized: true,
            matches: true,
            requirement: Requirement::Satisfied,
        };
        p.reconcile(
            check,
            1,
            1,
            Receipt {
                run: 1,
                sequence: 1,
                evidence,
            },
        )
        .is_some()
    }
    #[test]
    fn a_different_remote_or_branch_cannot_acknowledge_a_push() {
        let expected = Remote {
            upstream: "origin",
            branch: "main",
            revision: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        };
        for observed in [
            Remote {
                upstream: "mirror",
                ..expected
            },
            Remote {
                branch: "other",
                ..expected
            },
            Remote {
                revision: "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
                ..expected
            },
        ] {
            assert!(!accepts(Step::Push, Evidence::Push { expected, observed }));
        }
        let short = Remote {
            revision: "aaaaaaaa",
            ..expected
        };
        assert!(!accepts(
            Step::Push,
            Evidence::Push {
                expected: short,
                observed: short
            }
        ));
    }
    #[test]
    fn temporary_activation_preserves_boot_and_cannot_prove_readiness() {
        for running in ["old", "new"] {
            for boot in ["old", "new"] {
                let observed = System { running, boot };
                let active = Evidence::Activate {
                    output: "new",
                    observed,
                };
                let test = Evidence::Test {
                    output: "new",
                    previous_boot: "old",
                    observed,
                };
                assert_eq!(
                    accepts(Step::Activate, active),
                    running == "new" && boot == "new"
                );
                assert_eq!(accepts(Step::Test, test), running == "new" && boot == "old");
                assert!(!accepts(Step::Verify, active));
                assert!(!accepts(Step::Activate, test));
            }
        }
        for (observed_target, observed_revision, proof) in [
            ("other", "new", [1; 32]),
            ("box", "old", [1; 32]),
            ("box", "new", [0; 32]),
        ] {
            assert!(!accepts(
                Step::Verify,
                Evidence::Ready {
                    target: "box",
                    revision: "new",
                    observed_target,
                    observed_revision,
                    proof
                }
            ));
        }
    }
}
