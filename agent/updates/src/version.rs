//! The version updater: host/version-update.sh and the app's
//! host/version-update.ts, as one machine.
//!
//! ```text
//! validate ─▶ (no move: done/no-change) ─▶ lock ─▶ find + rewrite (per field) ─▶ commit ─▶ build
//!                                                                          build fail ─▶ revert ─▶ failed/building
//! reboot check ─reboot▶ revert ─▶ done/reboot-required
//!     │
//! snapshot (if a dataset) ─fail▶ revert ─▶ failed/snapshotting
//!     │
//! switch ─fail▶ switch (20 s) ─fail▶ ┐
//!     │                              ├▶ stop container ─▶ zfs rollback (if a snapshot) ─▶ revert ─▶ switch back ─▶ failed
//! verify (verifier, or running) ─fail┘
//!     │
//! prune older snapshots ─▶ push (failure logged) ─▶ done/complete
//! ```
use crate::policy::{self, Site};
use crate::{asked_by, Done, Effect, Machine, Next, Outcome, Phase, Reply};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Field {
    pub binding: String,
    pub value: String,
    /// The stack's pattern, a POSIX ERE, matched anchored.
    pub pattern: String,
}

/// The resolver is configured by the host. No request may select a file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Candidate {
    pub candidate_file: String,
    pub candidate_version: Option<String>,
    pub candidate_nixpkgs: Option<String>,
    pub candidate_recipe: Option<String>,
    pub candidate_rev: Option<String>,
    pub uid: u32,
}

fn stop_by_default() -> bool {
    true
}

/// One `fleet.versionPins` entry as the verb reads it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pin {
    pub container: String,
    #[serde(default)]
    pub dataset: Option<String>,
    pub fields: BTreeMap<String, Field>,
    #[serde(default)]
    pub verify: Option<String>,
    #[serde(default)]
    pub candidate: Option<Candidate>,
    #[serde(default = "stop_by_default", rename = "stopForRollback")]
    pub stop_for_rollback: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    pub target: String,
    pub values: BTreeMap<String, String>,
    pub actor: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Move {
    pub field: String,
    pub binding: String,
    pub from: String,
    pub to: String,
}

/// An anchored POSIX ERE match: `[[ $value =~ ^($pattern)$ ]]`. Injected,
/// because the box's answer is bash's regex engine and this crate carries
/// none.
pub type Matcher = fn(pattern: &str, value: &str) -> bool;

/// The flow's structural check (host/version-update.ts), asked before busy.
/// Values are checked in key order; the flow walks the request's own order.
pub fn check(request: &Request) -> Result<(), String> {
    if !policy::target_name(&request.target) {
        return Err("no target named".into());
    }
    if request.values.is_empty() {
        return Err("no values to move".into());
    }
    if let Some((k, v)) = request
        .values
        .iter()
        .find(|(k, v)| !policy::field_name(k) || !policy::safe_value(v))
    {
        return Err(format!("{k} = {v} is not a valid pin"));
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Stage {
    Lock,
    Find(usize),
    Rewrite(usize, String),
    Commit,
    Build,
    Reboot,
    Snapshot,
    Switch(u8),
    Verify,
    Prune,
    Push,
    /// A failure before the switch: only the commit goes back.
    Revert(Outcome),
    /// A failure after it: stop, roll the dataset back, revert, switch back.
    Stop(Outcome),
    Rollback(Outcome),
    RevertAll(Outcome),
    SwitchBack(Outcome),
    End(Outcome),
}

#[derive(Clone, Debug)]
pub struct VersionUpdate {
    request: Request,
    pin: Option<Pin>,
    site: Site,
    /// `date -u +%Y%m%dT%H%M%SZ`, taken when the run started so the snapshot
    /// name survives a restart (the verb takes it right before the snapshot).
    stamp: String,
    moves: Vec<Move>,
    touched: Vec<String>,
    snapshot: String,
    commit: Option<String>,
    rolled_back: bool,
    stage: Stage,
}

impl VersionUpdate {
    pub fn new(
        request: Request,
        pins: &BTreeMap<String, Pin>,
        site: Site,
        stamp: String,
        matcher: Matcher,
    ) -> Self {
        let mut run = VersionUpdate {
            pin: pins.get(&request.target).cloned(),
            request,
            site,
            stamp,
            moves: Vec::new(),
            touched: Vec::new(),
            snapshot: String::new(),
            commit: None,
            rolled_back: false,
            stage: Stage::Lock,
        };
        run.stage = match run.validate(matcher) {
            Err(e) => Stage::End(Outcome::failed(Phase::Validating, e)),
            Ok(moves) if moves.is_empty() => Stage::End(Outcome::done(Done::NoChange)),
            Ok(moves) => {
                run.moves = moves;
                Stage::Lock
            }
        };
        run
    }

    pub fn moves(&self) -> &[Move] {
        &self.moves
    }
    pub fn snapshot(&self) -> &str {
        &self.snapshot
    }
    pub fn rolled_back(&self) -> bool {
        self.rolled_back
    }
    pub fn commit(&self) -> Option<&str> {
        self.commit.as_deref()
    }

    fn validate(&self, matcher: Matcher) -> Result<Vec<Move>, String> {
        if self.site.engine_override {
            return Err("clear the engine override first: the running system is built from the engine clone, not from the pinned engine (Settings › Developer)".into());
        }
        let t = &self.request.target;
        if !policy::target_name(t) {
            return Err("no well-formed target named in the request".into());
        }
        let Some(pin) = &self.pin else {
            return Err(format!(
                "'{t}' pins no version this configuration lets daedalus move (fleet.versionPins)"
            ));
        };
        if !pin.stop_for_rollback
            && (self.dataset().is_some() || pin.verify.as_deref().is_none_or(str::is_empty))
        {
            return Err("native rollback requires a verifier and no dataset".into());
        }
        if let Some(c) = &pin.candidate {
            if !pin.fields.keys().eq(self.request.values.keys()) {
                return Err("the complete resolver candidate is required".into());
            }
            let version = self
                .request
                .values
                .get("version")
                .ok_or("missing release version")?;
            if c.candidate_version.as_ref().is_some_and(|v| v != version) {
                return Err("the requested version differs from the selected release".into());
            }
            if c.candidate_rev
                .as_ref()
                .is_some_and(|r| self.request.values.get("rev") != Some(r))
            {
                return Err("the requested revision differs from the selected release".into());
            }
            let release = |v: &str| -> Option<[u64; 3]> {
                let mut components = v.split('.');
                let mut next = || components.next()?.parse().ok();
                let parts = [next()?, next()?, next()?];
                components.next().is_none().then_some(parts)
            };
            if release(version).ok_or("invalid candidate version")?
                <= release(&pin.fields["version"].value).ok_or("invalid installed version")?
            {
                return Err("the candidate must be a newer release".into());
            }
        }
        let unknown: Vec<&str> = self
            .request
            .values
            .keys()
            .filter(|k| !pin.fields.contains_key(*k))
            .map(String::as_str)
            .collect();
        if !unknown.is_empty() {
            return Err(format!("'{t}' has no field named: {}", unknown.join(", ")));
        }
        let mut moves = Vec::new();
        for (field, new) in &self.request.values {
            if !policy::field_name(field) {
                return Err(format!("'{field}' is not a field name"));
            }
            let f = &pin.fields[field];
            if !matcher(&f.pattern, new) {
                return Err(format!("'{new}' is not a valid {field} for {t}"));
            }
            if !policy::safe_value(new) {
                return Err(format!("'{new}' holds characters a pin may not"));
            }
            if *new != f.value {
                moves.push(Move {
                    field: field.clone(),
                    binding: f.binding.clone(),
                    from: f.value.clone(),
                    to: new.clone(),
                });
            }
        }
        Ok(moves)
    }

    pub fn message(&self) -> Vec<String> {
        let summary = self
            .moves
            .iter()
            .map(|m| format!("{} {} → {}", m.field, m.from, m.to))
            .collect::<Vec<_>>()
            .join(", ");
        vec![
            format!("versions: {}: {summary}", self.request.target),
            format!(
                "Applied from daedalus by {}.",
                asked_by(&self.request.actor)
            ),
        ]
    }

    /// `NEW_<FIELD>` for every moved field, then every other field at its
    /// current value.
    pub fn verifier_env(&self) -> Vec<(String, String)> {
        let mut env: Vec<(String, String)> = self
            .moves
            .iter()
            .map(|m| (format!("NEW_{}", m.field.to_uppercase()), m.to.clone()))
            .collect();
        if let Some(pin) = &self.pin {
            for (field, f) in &pin.fields {
                let key = format!("NEW_{}", field.to_uppercase());
                if !env.iter().any(|(k, _)| *k == key) {
                    env.push((key, f.value.clone()));
                }
            }
        }
        env
    }

    fn pin(&self) -> &Pin {
        self.pin.as_ref().expect("a run past validation has a pin")
    }
    fn dataset(&self) -> Option<&str> {
        self.pin().dataset.as_deref().filter(|d| !d.is_empty())
    }

    fn roll_back(&self, then: Outcome) -> Stage {
        if self.pin().stop_for_rollback {
            Stage::Stop(then)
        } else {
            Stage::RevertAll(then)
        }
    }
}

impl Machine for VersionUpdate {
    fn next(&self) -> Next {
        Next::Do(match &self.stage {
            Stage::End(o) => return Next::Finish(o.clone()),
            Stage::Lock => Effect::AcquireRebuildLock,
            Stage::Find(i) => Effect::FindBinding {
                binding: self.moves[*i].binding.clone(),
                value: self.moves[*i].from.clone(),
            },
            Stage::Rewrite(i, file) => Effect::RewriteBinding {
                file: file.clone(),
                binding: self.moves[*i].binding.clone(),
                from: self.moves[*i].from.clone(),
                to: self.moves[*i].to.clone(),
            },
            Stage::Commit => Effect::Commit {
                repo: crate::Repo::Config,
                paths: self.touched.clone(),
                message: self.message(),
            },
            Stage::Build => Effect::Build,
            Stage::Reboot => Effect::RebootCheck,
            Stage::Snapshot => Effect::Snapshot {
                name: format!(
                    "{}@daedalus-pre-{}-{}",
                    self.dataset().unwrap_or_default(),
                    self.request.target,
                    self.stamp
                ),
            },
            Stage::Switch(n) => Effect::Switch { attempt: *n },
            Stage::Verify => match &self.pin().verify {
                Some(v) if !v.is_empty() => Effect::RunVerifier {
                    verifier: v.clone(),
                    env: self.verifier_env(),
                },
                _ => Effect::ContainerRunning {
                    container: self.pin().container.clone(),
                },
            },
            Stage::Prune => Effect::PruneSnapshots {
                dataset: self.dataset().unwrap_or_default().into(),
                prefix: format!(
                    "{}@daedalus-pre-{}-",
                    self.dataset().unwrap_or_default(),
                    self.request.target
                ),
                keep: self.snapshot.clone(),
            },
            Stage::Push => Effect::Push {
                repo: crate::Repo::Config,
                branch: None,
            },
            Stage::Revert(_) | Stage::RevertAll(_) => Effect::Revert {
                commit: self.commit.clone().unwrap_or_default(),
            },
            Stage::Stop(_) => Effect::StopContainer {
                container: self.pin().container.clone(),
            },
            Stage::Rollback(_) => Effect::ZfsRollback {
                snapshot: self.snapshot.clone(),
            },
            Stage::SwitchBack(_) => Effect::SwitchBack,
        })
    }

    fn absorb(&mut self, effect: &Effect, reply: Reply) {
        let stage = std::mem::replace(&mut self.stage, Stage::Lock);
        let fail = |phase, e: String| Stage::End(Outcome::failed(phase, e));
        self.stage = match (stage, reply) {
            (Stage::Lock, r) if r.is_ok() => Stage::Find(0),
            (Stage::Lock, _) => fail(
                Phase::Waiting,
                format!(
                    "another rebuild held {} for 20 minutes. Nothing was changed.",
                    self.site.lockfile
                ),
            ),
            (Stage::Find(i), Reply::List(files)) => {
                let m = &self.moves[i];
                let mut unique = files.clone();
                unique.dedup();
                let line = format!("`{} = \"{}\";`", m.binding, m.from);
                match unique.len() {
                    0 => fail(
                        Phase::Writing,
                        format!("no .nix file holds {line} — the pin is not where the registry says"),
                    ),
                    1 if files.len() == 1 => Stage::Rewrite(i, unique.remove(0)),
                    1 => fail(
                        Phase::Writing,
                        format!("{line} appears more than once in {}", unique[0]),
                    ),
                    _ => fail(
                        Phase::Writing,
                        format!(
                            "{line} is in more than one file: {}",
                            unique.join(" ")
                        ),
                    ),
                }
            }
            // `grep -rl ... || true`: an error reads as no file.
            (Stage::Find(i), _) => {
                let m = &self.moves[i];
                fail(
                    Phase::Writing,
                    format!("no .nix file holds `{} = \"{}\";` — the pin is not where the registry says", m.binding, m.from),
                )
            }
            (Stage::Rewrite(i, file), Reply::Flag(true)) => {
                if !self.touched.contains(&file) {
                    self.touched.push(file);
                }
                if i + 1 < self.moves.len() {
                    Stage::Find(i + 1)
                } else {
                    Stage::Commit
                }
            }
            (Stage::Rewrite(i, file), Reply::Flag(false)) => {
                let m = &self.moves[i];
                fail(
                    Phase::Writing,
                    format!(
                        "after editing, {} is not \"{}\" in {file} — the rewrite did not land",
                        m.binding, m.to
                    ),
                )
            }
            // `sed -i` failing under `set -e`.
            (Stage::Rewrite(..), _) => Stage::End(Outcome::Died {
                phase: Phase::Writing,
            }),
            (Stage::Commit, Reply::Sha(sha)) => {
                self.commit = Some(sha);
                Stage::Build
            }
            (Stage::Commit, Reply::Err(e)) if e == "release candidate changed" =>
                fail(Phase::Committing, "Release candidate changed. No bindings published.".into()),
            (Stage::Commit, _) => fail(Phase::Committing, "git commit failed".into()),
            (Stage::Build, r) if r.is_ok() => Stage::Reboot,
            (Stage::Build, r) => Stage::Revert(Outcome::failed(Phase::Building, r.err_text())),
            (Stage::Reboot, Reply::Reboot(Some(reasons))) => Stage::Revert(Outcome::Done {
                phase: Done::RebootRequired,
                note: self.site.reboot_note(&reasons, "This computer is already waiting for a reboot, so nothing was activated and the version commit was reverted; update again after the reboot."),
            }),
            (Stage::Reboot, _) if self.dataset().is_some() => Stage::Snapshot,
            (Stage::Reboot, _) => Stage::Switch(1),
            (Stage::Snapshot, r) if r.is_ok() => {
                if let Effect::Snapshot { name } = effect {
                    self.snapshot = name.clone();
                }
                Stage::Switch(1)
            }
            (Stage::Snapshot, _) => Stage::Revert(Outcome::failed(
                Phase::Snapshotting,
                format!(
                    "could not snapshot {} — nothing was switched, and the commit is reverted",
                    self.dataset().unwrap_or_default()
                ),
            )),
            (Stage::Switch(_), r) if r.is_ok() => Stage::Verify,
            (Stage::Switch(1), _) => Stage::Switch(2),
            (Stage::Switch(_), r) => {
                self.roll_back(Outcome::failed(Phase::Switching, r.err_text()))
            }
            (Stage::Verify, r) => {
                let passed = match effect {
                    Effect::ContainerRunning { .. } => r == Reply::Flag(true),
                    _ => r.is_ok(),
                };
                if passed {
                    if self.snapshot.is_empty() {
                        Stage::Push
                    } else {
                        Stage::Prune
                    }
                } else if let Effect::ContainerRunning { container } = effect {
                    self.roll_back(Outcome::failed(
                        Phase::Verifying,
                        format!("{container} is not running after the switch — rolled back"),
                    ))
                } else {
                    let restored = if self.snapshot.is_empty() {
                        String::new()
                    } else {
                        format!(
                            ", {} restored to {}",
                            self.dataset().unwrap_or_default(),
                            self.snapshot
                        )
                    };
                    self.roll_back(Outcome::failed(
                        Phase::Verifying,
                        format!("the switch succeeded but {} did not come up on the new version (see the verifier's lines in the log) — rolled back{restored}", self.request.target),
                    ))
                }
            }
            // Pruning and pushing are logged when they fail, never fatal.
            (Stage::Prune, _) => Stage::Push,
            (Stage::Push, _) => Stage::End(Outcome::done(Done::Complete)),
            (Stage::Revert(then), _) => {
                self.commit = None;
                self.rolled_back = true;
                Stage::End(then)
            }
            (Stage::Stop(then), _) if !self.snapshot.is_empty() => Stage::Rollback(then),
            (Stage::Stop(then), _) | (Stage::Rollback(then), _) => Stage::RevertAll(then),
            (Stage::RevertAll(then), _) => {
                self.commit = None;
                Stage::SwitchBack(then)
            }
            (Stage::SwitchBack(then), _) => {
                self.rolled_back = true;
                Stage::End(then)
            }
            (Stage::End(o), _) => Stage::End(o),
        };
    }

    fn phase(&self) -> Phase {
        match &self.stage {
            Stage::Lock => Phase::Waiting,
            Stage::Find(_) | Stage::Rewrite(..) => Phase::Writing,
            Stage::Commit => Phase::Committing,
            Stage::Build | Stage::Reboot => Phase::Building,
            Stage::Snapshot => Phase::Snapshotting,
            Stage::Switch(_) => Phase::Switching,
            Stage::Verify | Stage::Prune => Phase::Verifying,
            Stage::Push => Phase::Pushing,
            Stage::Revert(then) => match then {
                Outcome::Failed { phase, .. } => *phase,
                _ => Phase::Building,
            },
            Stage::Stop(_) | Stage::Rollback(_) | Stage::RevertAll(_) | Stage::SwitchBack(_) => {
                Phase::RollingBack
            }
            Stage::End(_) => Phase::Validating,
        }
    }
}
