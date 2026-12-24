//! The engine updater: host/engine-update.sh and the app's
//! host/engine-flow.ts, as one machine, and [`Watchdog`], the steps root's
//! unit runs for it.
//!
//! ```text
//! validate ─▶ lock ─▶ [clone] workspace lock ─▶ branch ─▶ fetch ─▶ ahead ─▶ fast-forward ─▶ release
//!                                     every refusal: failed/fetching
//! flake update ─fail▶ restore lock ─▶ failed/resolving
//!     │  lock or rev unmoved ─▶ restore lock ─▶ done/no-change
//! build ─fail▶ restore lock ─▶ failed/building
//!     │
//! commit ─▶ reboot check ─reboot▶ push (logged) ─▶ done/reboot-required (the commit stands)
//!     │
//! watchdog (root's unit: switch, retry, probe ≤ 120×, revert + switch back on failure)
//!     │ healthy ─▶ push (logged) ─▶ done/complete
//!     │ switch failed ─▶ failed/switching       unhealthy ─▶ failed/verifying
//! ```
//!
//! The update replaces the program running it: the switch restarts `core`.
//! So the switch and the probe after it are ONE effect, [`Effect::Watchdog`],
//! performed by root's unit, which outlives `core` and goes back to the
//! previous generation by itself. The rebuild lock is the unit's from the flake
//! update to the push, the watchdog included.
use crate::policy::{self, Site};
use crate::{asked_by, Done, Effect, Machine, Next, Outcome, Phase, Reply};
use serde::{Deserialize, Serialize};

/// The flake input this moves, read out of the lock by name.
pub const INPUT: &str = "daedalus";
/// Probes of the control plane after the switch, 5 s apart (ten minutes).
pub const PROBES: u32 = 120;

/// The lock's node for the input, as the verb reads it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputNode {
    /// `.locked.rev // ""`.
    pub rev: String,
    /// `.original.type`.
    pub kind: String,
    /// `.original.url`.
    pub url: String,
    /// `.original.ref`, absent meaning `main`.
    #[serde(default)]
    pub reference: Option<String>,
    /// For a `file://` url: whether the clone has a `.git`.
    #[serde(default)]
    pub clone_is_git: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Facts {
    pub lock_exists: bool,
    /// `git diff --quiet -- flake.lock`.
    pub lock_clean: bool,
    pub node: Option<InputNode>,
    pub follow: Follow,
}

/// What the configuration says this server follows (`fleet.daedalus.follow`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Follow {
    /// The newest published release, never an older one.
    Releases,
    /// The newest commit of the input's branch.
    Main,
}

/// What `nix flake update` left: the input's rev, and whether the lock file
/// differs from the index at all.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Locked {
    pub rev: String,
    pub lock_changed: bool,
    /// The release's tag, where this server follows releases.
    #[serde(default)]
    pub release: Option<String>,
}

/// Root's watchdog, as planned by `core`: what to probe, what to revert.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Watch {
    pub url: String,
    pub commit: String,
    pub from: String,
    pub probes: u32,
}

/// The watchdog's answer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "report", content = "detail", rename_all = "kebab-case")]
pub enum Report {
    Healthy,
    /// Both switches failed; reverted and switched back. The error tail.
    SwitchFailed(String),
    /// Never 200 within the budget; reverted and switched back. The last
    /// answer (empty: none).
    Unhealthy(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    pub actor: String,
}

/// The flow's refusal (host/engine-flow.ts): an override is refused before
/// the helper is asked.
pub fn check(site: &Site) -> Result<(), String> {
    if site.engine_override {
        return Err("clear the engine override first — the running system is built from the engine clone, not from the pinned engine".into());
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Stage {
    Inspect,
    Lock,
    WorkspaceLock,
    Branch,
    Fetch,
    Ahead,
    FastForward,
    Release,
    Update,
    Build,
    Commit,
    Reboot,
    CancelCommit,
    Watch,
    Push(Outcome),
    Restore(Outcome),
    End(Outcome),
}

#[derive(Clone, Debug)]
pub struct EngineUpdate {
    request: Request,
    site: Site,
    /// `https://<control plane host><health path>`.
    url: String,
    clone: Option<String>,
    reference: String,
    from: String,
    to: String,
    release: Option<String>,
    commit: Option<String>,
    stage: Stage,
}

impl EngineUpdate {
    pub fn new(request: Request, site: Site, control_plane_url: String) -> Self {
        let stage = if site.engine_override {
            Stage::End(Outcome::failed(Phase::Validating, policy::OVERRIDE))
        } else {
            Stage::Inspect
        };
        EngineUpdate {
            request,
            site,
            url: control_plane_url,
            clone: None,
            reference: "main".into(),
            from: String::new(),
            to: String::new(),
            release: None,
            commit: None,
            stage,
        }
    }

    pub fn from(&self) -> &str {
        &self.from
    }
    pub fn to(&self) -> &str {
        &self.to
    }
    pub fn commit(&self) -> Option<&str> {
        self.commit.as_deref()
    }

    fn validate(&mut self, facts: Facts) -> Result<(), String> {
        let flake = &self.site.flake;
        if !facts.lock_exists {
            return Err(format!("{flake} has no flake.lock"));
        }
        if !facts.lock_clean {
            return Err(format!(
                "{flake} is not clean (an uncommitted or untracked file, or an engine override): commit or remove what `git status` lists there first"
            ));
        }
        let Some(node) = facts.node else {
            return Err(format!("flake.lock in {flake} has no '{INPUT}' input"));
        };
        if node.rev.is_empty() {
            return Err(format!("the '{INPUT}' input is not locked to a rev"));
        }
        self.from = node.rev.clone();
        self.reference = node.reference.clone().unwrap_or_else(|| "main".into());
        match node.kind.as_str() {
            "git" if facts.follow == Follow::Releases => {
                return Err(format!("this server follows releases, and its '{INPUT}' input is a git repository ({}): point the input at github:, or set fleet.daedalus.follow = \"main\" to build what that repository holds", node.url))
            }
            "git" => {
                let Some(clone) = node.url.strip_prefix("file://") else {
                    return Err(format!("the '{INPUT}' input is a git url this agent does not fast-forward ({}); only a local clone (file://) or a github: input", node.url));
                };
                if !node.clone_is_git {
                    return Err(format!(
                        "{clone} (the '{INPUT}' input's clone) is not a git checkout"
                    ));
                }
                self.clone = Some(clone.to_string());
            }
            "github" => {}
            kind => {
                return Err(format!("the '{INPUT}' input is of type '{kind}'; this agent moves a git+file clone or a github: input"))
            }
        }
        Ok(())
    }

    pub fn message(&self) -> Vec<String> {
        let short = |r: &str| r.chars().take(7).collect::<String>();
        let to = self.release.clone().unwrap_or_else(|| short(&self.to));
        vec![
            format!("engine: {INPUT} {} → {to}", short(&self.from)),
            format!("flake.lock: '{INPUT}' {} → {}", self.from, self.to),
            format!(
                "Applied from daedalus by {}.",
                asked_by(&self.request.actor)
            ),
        ]
    }

    fn clone_dir(&self) -> String {
        self.clone.clone().unwrap_or_default()
    }
}

impl Machine for EngineUpdate {
    fn next(&self) -> Next {
        let (clone, branch) = (self.clone_dir(), self.reference.clone());
        Next::Do(match &self.stage {
            Stage::End(o) => return Next::Finish(o.clone()),
            Stage::Inspect => Effect::InspectEngineInput,
            Stage::Lock => Effect::AcquireRebuildLock,
            Stage::WorkspaceLock => Effect::AcquireWorkspaceLock,
            Stage::Branch => Effect::CloneBranch { clone },
            Stage::Fetch => Effect::FetchClone { clone, branch },
            Stage::Ahead => Effect::Ahead { clone, branch },
            Stage::FastForward => Effect::FastForward { clone, branch },
            Stage::Release => Effect::ReleaseWorkspaceLock,
            Stage::Update => Effect::FlakeUpdate {
                input: INPUT.into(),
            },
            Stage::Build => Effect::Build,
            Stage::Commit => Effect::Commit {
                repo: crate::Repo::Config,
                paths: vec!["flake.lock".into()],
                message: self.message(),
            },
            Stage::Reboot => Effect::RebootCheck,
            Stage::CancelCommit => Effect::Revert {
                commit: self.commit.clone().unwrap_or_default(),
            },
            Stage::Watch => Effect::Watchdog(Watch {
                url: self.url.clone(),
                commit: self.commit.clone().unwrap_or_default(),
                from: self.from.clone(),
                probes: PROBES,
            }),
            Stage::Push(_) => Effect::Push {
                repo: crate::Repo::Config,
                branch: None,
            },
            Stage::Restore(_) => Effect::RestoreLock,
        })
    }

    fn absorb(&mut self, _effect: &Effect, reply: Reply) {
        let stage = std::mem::replace(&mut self.stage, Stage::Lock);
        let fetching = |e: String| Stage::End(Outcome::failed(Phase::Fetching, e));
        let (clone, r#ref) = (self.clone_dir(), self.reference.clone());
        self.stage = match (stage, reply) {
            (Stage::Inspect, Reply::Engine(facts)) => match self.validate(facts) {
                Ok(()) => Stage::Lock,
                Err(e) => Stage::End(Outcome::failed(Phase::Validating, e)),
            },
            (Stage::Inspect, r) => Stage::End(Outcome::failed(Phase::Validating, r.err_text())),
            (Stage::Lock, r) if r.is_ok() => {
                if self.clone.is_some() {
                    Stage::WorkspaceLock
                } else {
                    Stage::Update
                }
            }
            (Stage::Lock, _) => Stage::End(Outcome::failed(
                Phase::Waiting,
                format!("another rebuild held {} for 20 minutes (flake-autoupgrade, or a manual nixos-rebuild). Nothing was changed.", self.site.lockfile),
            )),
            (Stage::WorkspaceLock, r) if r.is_ok() => Stage::Branch,
            (Stage::WorkspaceLock, _) => fetching(format!(
                "the workspace lock under {} was held for 10 minutes (a workspace sync or clone) — nothing was changed",
                self.site.workspaces
            )),
            (Stage::Branch, Reply::Text(b)) if b == r#ref => Stage::Fetch,
            (Stage::Branch, r) => {
                let b = match r {
                    Reply::Text(b) if !b.is_empty() => b,
                    _ => "?".into(),
                };
                fetching(format!("the clone {clone} is on '{b}', not '{}' (the branch the '{INPUT}' input names) — check it out first", r#ref))
            }
            (Stage::Fetch, r) if r.is_ok() => Stage::Ahead,
            (Stage::Fetch, r) => fetching(format!(
                "could not fetch origin/{} in {clone} — {}",
                r#ref,
                r.err_text()
            )),
            (Stage::Ahead, Reply::Text(n)) if n == "0" => Stage::FastForward,
            (Stage::Ahead, r) => {
                let n = match r {
                    Reply::Text(n) => n,
                    _ => "?".into(),
                };
                fetching(format!("the clone's {0} has {n} commit(s) that are not on origin/{0} — push them first (one branch, main, always), then update", r#ref))
            }
            (Stage::FastForward, r) if r.is_ok() => Stage::Release,
            (Stage::FastForward, r) => fetching(format!(
                "could not fast-forward {} in {clone} — {}",
                r#ref,
                r.err_text()
            )),
            (Stage::Release, _) => Stage::Update,
            (Stage::Update, Reply::Locked(l)) => {
                if !l.lock_changed || l.rev == self.from {
                    self.to = self.from.clone();
                    Stage::Restore(Outcome::done(Done::NoChange))
                } else {
                    self.to = l.rev;
                    self.release = l.release;
                    Stage::Build
                }
            }
            (Stage::Update, r) => {
                Stage::Restore(Outcome::failed(Phase::Resolving, r.err_text()))
            }
            (Stage::Build, r) if r.is_ok() => Stage::Commit,
            (Stage::Build, r) => {
                self.to.clear();
                Stage::Restore(Outcome::failed(Phase::Building, r.err_text()))
            }
            (Stage::Commit, Reply::Sha(sha)) => {
                self.commit = Some(sha);
                Stage::Reboot
            }
            (Stage::Commit, _) => {
                Stage::End(Outcome::failed(Phase::Committing, "git commit failed"))
            }
            (Stage::Reboot, Reply::Reboot(Some(reasons))) => Stage::Push(Outcome::Done {
                phase: Done::RebootRequired,
                note: self.site.reboot_note(
                    &reasons,
                    "Nothing was activated; the lock commit is built and pushed.",
                ),
            }),
            (Stage::Reboot, Reply::Reboot(None)) => Stage::Watch,
            (Stage::Reboot, _) => Stage::CancelCommit,
            (Stage::CancelCommit, r) if r.is_ok() => {
                self.commit = None;
                Stage::End(Outcome::failed(
                    Phase::Building,
                    "the committed build or switch guard failed, restored the previous configuration",
                ))
            }
            (Stage::CancelCommit, _) => Stage::End(Outcome::Died {
                phase: Phase::Committing,
            }),
            (Stage::Watch, Reply::Watch(Report::Healthy)) => {
                Stage::Push(Outcome::done(Done::Complete))
            }
            (Stage::Watch, Reply::Watch(Report::SwitchFailed(tail))) => {
                self.commit = None;
                Stage::End(Outcome::failed(Phase::Switching, tail))
            }
            (Stage::Watch, r) => {
                let last = match r {
                    Reply::Watch(Report::Unhealthy(l)) if !l.is_empty() => l,
                    _ => "none".into(),
                };
                self.commit = None;
                Stage::End(Outcome::failed(
                    Phase::Verifying,
                    format!("the switch succeeded but the control plane at {} did not answer 200 within ten minutes (last answer: {last}) — reverted to {}", self.url, self.from),
                ))
            }
            (Stage::Push(then), _) => Stage::End(then),
            // `git checkout -- flake.lock` is unguarded: under `set -e` a
            // failure ends the verb with no result written.
            (Stage::Restore(then), r) => {
                if r.is_ok() {
                    Stage::End(then)
                } else {
                    Stage::End(Outcome::Died {
                        phase: match &then {
                            Outcome::Failed { phase, .. } => *phase,
                            _ => Phase::Resolving,
                        },
                    })
                }
            }
            (Stage::End(o), _) => Stage::End(o),
        };
    }

    fn phase(&self) -> Phase {
        match &self.stage {
            Stage::Inspect => Phase::Validating,
            Stage::Lock => Phase::Waiting,
            Stage::WorkspaceLock
            | Stage::Branch
            | Stage::Fetch
            | Stage::Ahead
            | Stage::FastForward
            | Stage::Release => Phase::Fetching,
            Stage::Update => Phase::Resolving,
            Stage::Build => Phase::Building,
            Stage::Commit | Stage::Reboot | Stage::CancelCommit => Phase::Committing,
            Stage::Watch => Phase::Switching,
            Stage::Push(_) => Phase::Pushing,
            Stage::Restore(then) => match then {
                Outcome::Failed { phase, .. } => *phase,
                _ => Phase::Resolving,
            },
            Stage::End(_) => Phase::Validating,
        }
    }
}

// ── root's watchdog ───────────────────────────────────────────────────────

#[derive(Clone, Debug, PartialEq, Eq)]
enum WatchStage {
    Switch(u8),
    Probe(u32, String),
    Revert(Report),
    SwitchBack(Report),
    End(Report),
}

/// The steps root's unit takes for [`Effect::Watchdog`]: today's switch,
/// one retry, the probe loop and the revert, unchanged, in a process that
/// does not die with `core`. Runs on the same [`crate::Driver`].
#[derive(Clone, Debug)]
pub struct Watchdog {
    watch: Watch,
    stage: WatchStage,
}

impl Watchdog {
    pub fn new(watch: Watch) -> Self {
        Watchdog {
            watch,
            stage: WatchStage::Switch(1),
        }
    }
    /// The answer to hand back to `core`, once the steps are done.
    pub fn report(&self) -> Option<Report> {
        match &self.stage {
            WatchStage::End(r) => Some(r.clone()),
            _ => None,
        }
    }
}

impl Machine for Watchdog {
    fn next(&self) -> Next {
        Next::Do(match &self.stage {
            WatchStage::Switch(n) => Effect::Switch { attempt: *n },
            WatchStage::Probe(n, _) => Effect::Probe {
                url: self.watch.url.clone(),
                attempt: *n,
            },
            WatchStage::Revert(_) => Effect::Revert {
                commit: self.watch.commit.clone(),
            },
            WatchStage::SwitchBack(_) => Effect::SwitchBack,
            WatchStage::End(r) => {
                return Next::Finish(match r {
                    Report::Healthy => Outcome::done(Done::Complete),
                    Report::SwitchFailed(e) => Outcome::failed(Phase::Switching, e.clone()),
                    Report::Unhealthy(l) => Outcome::failed(Phase::Verifying, l.clone()),
                })
            }
        })
    }

    fn absorb(&mut self, _effect: &Effect, reply: Reply) {
        let stage = std::mem::replace(&mut self.stage, WatchStage::Switch(1));
        self.stage = match (stage, reply) {
            (WatchStage::Switch(_), r) if r.is_ok() => WatchStage::Probe(1, String::new()),
            (WatchStage::Switch(1), _) => WatchStage::Switch(2),
            (WatchStage::Switch(_), r) => WatchStage::Revert(Report::SwitchFailed(r.err_text())),
            (WatchStage::Probe(_, _), Reply::Text(code)) if code == "200" => {
                WatchStage::End(Report::Healthy)
            }
            (WatchStage::Probe(n, _), r) => {
                let last = match r {
                    Reply::Text(code) => code,
                    _ => String::new(),
                };
                if n < self.watch.probes {
                    WatchStage::Probe(n + 1, last)
                } else {
                    WatchStage::Revert(Report::Unhealthy(last))
                }
            }
            (WatchStage::Revert(r), _) => WatchStage::SwitchBack(r),
            (WatchStage::SwitchBack(r), _) => WatchStage::End(r),
            (WatchStage::End(r), _) => WatchStage::End(r),
        };
    }

    fn phase(&self) -> Phase {
        match &self.stage {
            WatchStage::Switch(_) => Phase::Switching,
            _ => Phase::Verifying,
        }
    }
}
