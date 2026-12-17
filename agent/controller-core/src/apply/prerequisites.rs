//! Requirements are declared by a trusted backend. Observations come from
//! authenticated target probes, never from a browser action. Recheck the
//! complete set on resume instead of persisting a successful click.
use super::{Plan, Requirement};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Settings {
    Network,
}

/// Public instructions only. The ID identifies one check of one desired
/// value. The plan digest must cover the target, network and desired state.
/// The target caption is for people, never for matching a machine.
#[derive(Serialize)]
pub struct Prerequisite<'a> {
    pub id: &'a str,
    #[serde(skip)]
    pub target_id: &'a str,
    pub target: &'a str,
    pub mode: Requirement,
    pub reason: &'a str,
    pub current: &'a str,
    pub desired: &'a str,
    pub impact: &'a str,
    pub undo: &'a str,
    pub instructions: &'a [&'a str],
    pub settings: Option<Settings>,
}

#[derive(Clone, Copy)]
pub enum Outcome {
    Verified,
    Failed,
    ConfirmedByUser,
}

pub struct Observation<'a> {
    pub id: &'a str,
    pub target_id: &'a str,
    pub intent: [u8; 32],
    pub at: u64,
    pub expires: u64,
    pub outcome: Outcome,
}

pub struct Preview<'a> {
    pub pending: Vec<&'a Prerequisite<'a>>,
    pub requirement: Requirement,
}

fn valid_text(s: &str) -> bool {
    !s.trim().is_empty() && s.len() <= 1024 && !s.chars().any(char::is_control)
}

// Bind stable inputs, not the current reading. A change to the desired value,
// target, permissions or order invalidates the previous observations.
fn fingerprint(steps: &[Prerequisite<'_>]) -> Option<[u8; 32]> {
    use sha2::{Digest, Sha256};
    if steps.len() > 64 {
        return None;
    }
    let mut hash = Sha256::new().chain_update(b"daedalus/site.apply/prerequisites/v1\0");
    let mut ids = BTreeSet::new();
    for step in steps {
        if !ids.insert(step.id)
            || step.mode == Requirement::Satisfied
            || ![
                step.id,
                step.target_id,
                step.target,
                step.reason,
                step.current,
                step.desired,
                step.impact,
                step.undo,
            ]
            .into_iter()
            .all(valid_text)
            || step.instructions.len() > 12
            || step.instructions.iter().any(|s| !valid_text(s))
            || (step.mode == Requirement::Guided && step.instructions.is_empty())
        {
            return None;
        }

        hash.update(
            serde_json::to_vec(&(
                step.id,
                step.target_id,
                step.target,
                step.mode,
                step.settings,
                step.desired,
            ))
            .ok()?,
        );
    }
    Some(hash.finalize().into())
}

impl Plan {
    /// Build a new plan before approval. Recovery uses the journaled plan
    /// directly and cannot silently discard a missing prerequisite.
    pub fn requiring(mut self, steps: &[Prerequisite<'_>]) -> Option<Self> {
        if self.prerequisites_digest.is_some() {
            return None;
        }
        if !steps.is_empty() {
            self.prerequisites_digest = Some(fingerprint(steps)?);
        }
        Some(self)
    }

    /// None means an invalid declaration or ambiguous observation. It must
    /// block the run, never be treated as a preview with no requirements.
    pub fn prerequisites<'a>(
        &self,
        steps: &'a [Prerequisite<'a>],
        observations: &[Observation<'_>],
        now: u64,
    ) -> Option<Preview<'a>> {
        self.begin()?;
        let digest = if steps.is_empty() {
            None
        } else {
            Some(fingerprint(steps)?)
        };
        if self.prerequisites_digest != digest || observations.len() > 64 {
            return None;
        }
        let intent = self.intent().ok()?;
        let mut latest = BTreeMap::new();
        for observation in observations {
            if observation.intent == intent && latest.insert(observation.id, observation).is_some()
            {
                return None;
            }
        }
        let mut pending = Vec::new();
        for step in steps {
            if step.mode != Requirement::Unsupported
                && latest.get(step.id).is_some_and(|o| {
                    o.target_id == step.target_id
                        && o.at <= now
                        && now < o.expires
                        && matches!(o.outcome, Outcome::Verified)
                })
            {
                continue;
            }
            pending.push(step);
        }
        // Check the whole plan for unsupported work before proposing even
        // the first automatic change. Otherwise preserve prerequisite order.
        let requirement = if pending.iter().any(|s| s.mode == Requirement::Unsupported) {
            Requirement::Unsupported
        } else {
            pending.first().map_or(Requirement::Satisfied, |s| s.mode)
        };
        Some(Preview {
            pending,
            requirement,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::apply::{Change, Check, Decision, History, Step};

    fn plan() -> Plan {
        Plan {
            change: Change::Topology,
            history: History::Commit,
            digest: [1; 32],
            prerequisites_digest: None,
            publication: false,
            test_only: false,
        }
    }
    fn resolver() -> Prerequisite<'static> {
        Prerequisite {
            id: "dns",
            target_id: "private-id",
            target: "Laptop on Home",
            mode: Requirement::Guided,
            reason: "Resolve private names",
            current: "Default",
            desired: "192.0.2.1",
            impact: "Changes private name lookup",
            undo: "Restore the default",
            instructions: &["Open Network settings", "Choose Home"],
            settings: Some(Settings::Network),
        }
    }
    #[test]
    fn only_fresh_target_evidence_survives_resume() {
        let steps = [resolver()];
        let p = plan().requiring(&steps).unwrap();
        let p: Plan = serde_json::from_slice(&serde_json::to_vec(&p).unwrap()).unwrap();
        assert!(p.prerequisites(&[], &[], 9).is_none());
        assert!(p
            .prerequisites(
                &[Prerequisite {
                    desired: "different",
                    ..resolver()
                }],
                &[],
                9
            )
            .is_none());
        assert!(p
            .prerequisites(
                &[Prerequisite {
                    current: "changed",
                    ..resolver()
                }],
                &[],
                9
            )
            .is_some());
        let mut observation = Observation {
            id: "dns",
            target_id: "controller",
            intent: p.intent().unwrap(),
            at: 7,
            expires: 10,
            outcome: Outcome::Verified,
        };
        let gate = |o: &Observation<'_>, now| {
            p.prerequisites(&steps, std::slice::from_ref(o), now)
                .unwrap()
                .requirement
        };
        assert_eq!(gate(&observation, 8), Requirement::Guided);
        observation.target_id = "private-id";
        assert_eq!(gate(&observation, 6), Requirement::Guided);
        assert_eq!(gate(&observation, 8), Requirement::Satisfied);
        assert_eq!(gate(&observation, 10), Requirement::Guided);
        let altered = Plan {
            test_only: true,
            ..p.clone()
        };
        observation.intent = altered.intent().unwrap();
        assert_eq!(gate(&observation, 8), Requirement::Guided);
        observation.intent = p.intent().unwrap();
        for outcome in [Outcome::ConfirmedByUser, Outcome::Failed] {
            observation.outcome = outcome;
            assert_eq!(gate(&observation, 8), Requirement::Guided);
        }
        let pending = p.prerequisites(&steps, &[], 9).unwrap().pending;
        let public = serde_json::to_value(pending).unwrap();
        assert_eq!(public[0]["mode"], "guided");
        assert!(!public.to_string().contains("private-id"));
    }

    #[test]
    fn unsupported_later_in_plan_blocks_early_changes() {
        let p = plan();
        let steps = [
            Prerequisite {
                id: "install",
                mode: Requirement::Automatic,
                ..resolver()
            },
            Prerequisite {
                id: "permission",
                mode: Requirement::Approval,
                ..resolver()
            },
            resolver(),
            Prerequisite {
                id: "firewall",
                mode: Requirement::Unsupported,
                ..resolver()
            },
        ];
        let blocked = p.clone().requiring(&steps).unwrap();
        let p = p.requiring(&steps[..3]).unwrap();
        let mut progress = p.begin().unwrap();
        let mut proof = vec![];
        for (i, expected) in [
            Requirement::Automatic,
            Requirement::Approval,
            Requirement::Guided,
            Requirement::Satisfied,
        ]
        .into_iter()
        .enumerate()
        {
            let preview = p.prerequisites(&steps[..3], &proof, 9).unwrap();
            assert_eq!(preview.pending.len(), 3 - i);
            assert_eq!(preview.requirement, expected);
            let check = Check {
                authorized: true,
                digest: p.digest,
                matches: true,
                writer: true,
                requirement: expected,
            };
            let all = blocked.prerequisites(&steps, &proof, 9).unwrap();
            assert_eq!(
                progress.next(Check {
                    requirement: all.requirement,
                    ..check
                }),
                Decision::Refuse
            );
            if i == 3 {
                assert_eq!(progress.next(check), Decision::Start(Step::Stage));
                progress
                    .record(crate::apply::Event::Started(Step::Stage))
                    .unwrap();
                assert!(progress
                    .verified(
                        Check {
                            requirement: Requirement::Guided,
                            ..check
                        },
                        [2; 32]
                    )
                    .is_none());
            } else {
                assert_eq!(progress.next(check), Decision::Meet(expected));
                proof.push(Observation {
                    id: steps[i].id,
                    target_id: "private-id",
                    intent: p.intent().unwrap(),
                    at: 8,
                    expires: 10,
                    outcome: Outcome::Verified,
                });
            }
        }
        assert!(p.prerequisites(&[resolver(), resolver()], &[], 9).is_none());
        assert!(p
            .prerequisites(
                &[Prerequisite {
                    instructions: &[],
                    ..resolver()
                }],
                &[],
                9
            )
            .is_none());
    }
}
