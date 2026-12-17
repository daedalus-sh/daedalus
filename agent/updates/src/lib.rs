//! Area 6.7: the four updaters (image, version, Claude Code, engine) as
//! explicit state machines, and the update queue as one scheduler.
//!
//! Dormant (wave 6.7.1). Nothing calls this live: the bash verbs under
//! `nix/stacks/daedalus/host/` and the app's flows stay the executors until
//! 6.7.4–6.7.6 move them one kind at a time.
//!
//! The split is the one spec 6 sets ("Shell verbs shrink to steps with no
//! branches"): every decision the TypeScript flow and the bash verb take today
//! is here, pure; every effect (pull this, build this, switch to that) is an
//! [`Effect`] a [`Host`] performs and answers with a [`Reply`]. A machine only
//! says what it wants next and absorbs the answer, so it can be rebuilt from
//! its journal at any point. The [`Driver`] writes each step to the journal
//! before it starts, which is what lets `core` pick up a run in flight.
#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};

pub mod claude;
pub mod compare;
mod driver;
pub mod engine;
pub mod image;
pub mod policy;
pub mod queue;
pub mod version;

pub use driver::{Driver, Entry, Host, JournalError, Lost, Observation, Progress};

#[cfg(test)]
mod fake;
#[cfg(test)]
mod parity;
#[cfg(test)]
mod tests;

/// The four kinds of update.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    Image,
    Version,
    ClaudeCode,
    Engine,
}

/// Which checkout a git effect works in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Repo {
    /// The configuration checkout (`fleet.config.repo`).
    Config,
    /// The engine clone the configuration's `daedalus` input names.
    Engine,
}

/// A running phase, named exactly as the bash verbs write it to their status
/// files, so a status built from a machine reads like today's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Phase {
    Validating,
    Fetching,
    Resolving,
    Pulling,
    Waiting,
    Writing,
    Committing,
    Building,
    Snapshotting,
    Switching,
    Verifying,
    RollingBack,
    Pushing,
}

impl Phase {
    pub fn as_str(self) -> &'static str {
        match self {
            Phase::Validating => "validating",
            Phase::Fetching => "fetching",
            Phase::Resolving => "resolving",
            Phase::Pulling => "pulling",
            Phase::Waiting => "waiting",
            Phase::Writing => "writing",
            Phase::Committing => "committing",
            Phase::Building => "building",
            Phase::Snapshotting => "snapshotting",
            Phase::Switching => "switching",
            Phase::Verifying => "verifying",
            Phase::RollingBack => "rolling-back",
            Phase::Pushing => "pushing",
        }
    }
}

/// A run that ended well, by the phase today's status file names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Done {
    Complete,
    NoChange,
    /// The build needs a reboot to take: nothing was activated.
    RebootRequired,
}

impl Done {
    pub fn as_str(self) -> &'static str {
        match self {
            Done::Complete => "complete",
            Done::NoChange => "no-change",
            Done::RebootRequired => "reboot-required",
        }
    }
}

/// How a run ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Outcome {
    /// `state: done`, with the status's `error` text (the reboot note).
    Done { phase: Done, note: String },
    /// `state: failed`, with the sentence today's verb writes.
    Failed { phase: Phase, error: String },
    /// The verb would have exited under `set -e` without writing a result:
    /// what follows is the reaper's verdict ("the host agent died during
    /// <phase>"). Kept distinct so parity with today is exact; the effects
    /// that end a run this way are listed in the crate's tests.
    Died { phase: Phase },
}

impl Outcome {
    pub fn state(&self) -> &'static str {
        match self {
            Outcome::Done { .. } => "done",
            Outcome::Failed { .. } | Outcome::Died { .. } => "failed",
        }
    }
    pub fn phase(&self) -> &'static str {
        match self {
            Outcome::Done { phase, .. } => phase.as_str(),
            Outcome::Failed { phase, .. } | Outcome::Died { phase } => phase.as_str(),
        }
    }
    pub(crate) fn done(phase: Done) -> Self {
        Outcome::Done {
            phase,
            note: String::new(),
        }
    }
    pub(crate) fn failed(phase: Phase, error: impl Into<String>) -> Self {
        Outcome::Failed {
            phase,
            error: error.into(),
        }
    }
}

/// What a machine wants next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Next {
    Do(Effect),
    Finish(Outcome),
}

/// An updater: pure decisions over the replies it has absorbed. `next` must
/// be a function of the request and the replies alone, so replaying the
/// journal rebuilds the same machine.
pub trait Machine {
    fn next(&self) -> Next;
    /// The reply to the effect `next` asked for.
    fn absorb(&mut self, effect: &Effect, reply: Reply);
    /// The phase the status file names while the run goes on.
    fn phase(&self) -> Phase;
}

/// One effect on the host: a single step with no branch in it. Each carries
/// every argument it needs, so a plan is comparable command by command with
/// what the bash verb ran (6.7.2).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "effect", rename_all = "kebab-case")]
pub enum Effect {
    /// `flock -w 1200` on the shared rebuild lock.
    AcquireRebuildLock,
    /// The workspace lock (`lock_workspaces_root`).
    AcquireWorkspaceLock,
    /// `exec 8<&-`.
    ReleaseWorkspaceLock,

    // ── images ──
    /// `skopeo inspect --no-tags docker://<repo>:<tag>` → [`Reply::Text`] digest.
    ResolveDigest {
        repo: String,
        tag: String,
    },
    /// `podman pull <repo>:<tag>@<digest>`, as the operator.
    Pull {
        container: String,
        reference: String,
    },
    /// Read `site/images.lock.json` → [`Reply::Lock`].
    ReadImageLock,
    /// Publish the lock, refusing if it no longer reads `before`, and
    /// checking it reads `after` once written.
    PublishImageLock {
        before: String,
        after: String,
    },
    /// Prometheus `up == 1` and gatus, for these containers' stacks.
    HealthBaseline {
        containers: Vec<String>,
    },
    /// After a 15 s grace, what each moved container runs → [`Reply::List`]
    /// of the bad ones, rendered as the verb renders them.
    VerifyImages {
        checks: Vec<image::Check>,
    },
    /// Wait up to 300 s for the baseline to be healthy again → [`Reply::List`]
    /// of what is still pending (empty: healthy).
    AwaitHealth {
        baseline: image::Baseline,
        wait_secs: u32,
    },

    // ── versions ──
    /// The .nix files under the checkout with a line `<binding> = "<value>";`
    /// (an optional trailing comment allowed) → [`Reply::List`], one entry
    /// per matching line.
    FindBinding {
        binding: String,
        value: String,
    },
    /// `sed -i` the binding from `from` to `to` in `file` → [`Reply::Flag`]
    /// whether the new line is there afterwards.
    RewriteBinding {
        file: String,
        binding: String,
        from: String,
        to: String,
    },
    /// `zfs snapshot <name>`.
    Snapshot {
        name: String,
    },
    /// `systemctl stop podman-<container>.service`.
    StopContainer {
        container: String,
    },
    /// `zfs rollback -r <snapshot>`.
    ZfsRollback {
        snapshot: String,
    },
    /// `timeout 1200 env NEW_…=… <verifier>`.
    RunVerifier {
        verifier: String,
        env: Vec<(String, String)>,
    },
    /// After 15 s, `podman inspect -f {{.State.Running}}` → [`Reply::Flag`].
    ContainerRunning {
        container: String,
    },
    /// Destroy `<prefix>*` snapshots of `dataset`, except `keep`.
    PruneSnapshots {
        dataset: String,
        prefix: String,
        keep: String,
    },

    // ── the engine and Claude Code ──
    /// Read the configuration's lock and the input's clone → [`Reply::Engine`].
    InspectEngineInput,
    /// `git rev-parse --abbrev-ref HEAD` in the clone → [`Reply::Text`].
    CloneBranch {
        clone: String,
    },
    /// `git fetch --quiet --prune origin <branch>`.
    FetchClone {
        clone: String,
        branch: String,
    },
    /// `git rev-list --count origin/<b>..<b>` → [`Reply::Text`] (as printed,
    /// `?` when git could not say).
    Ahead {
        clone: String,
        branch: String,
    },
    /// `git merge --ff-only --quiet origin/<branch>`.
    FastForward {
        clone: String,
        branch: String,
    },
    /// `nix flake update <input>` → [`Reply::Locked`].
    FlakeUpdate {
        input: String,
    },
    /// `git checkout -- flake.lock`.
    RestoreLock,
    /// Hand the switch and the probe to root's unit, which outlives `core`
    /// and goes back to the previous generation by itself →
    /// [`Reply::Watch`]. Its own steps are [`engine::Watchdog`].
    Watchdog(engine::Watch),
    /// The facts the Claude Code pin validates → [`Reply::Claude`].
    InspectClaude,
    /// `curl <releases>/latest` → [`Reply::Text`].
    LatestRelease,
    /// The release's manifest → [`Reply::Release`].
    FetchManifest {
        version: String,
    },
    FetchSignature {
        version: String,
    },
    FetchKey,
    /// `gpg --batch --import` into a throwaway keyring.
    ImportKey,
    /// `gpg --with-colons --fingerprint` → [`Reply::List`].
    KeyFingerprints,
    /// `gpg --batch --verify`.
    VerifySignature,
    /// The committed manifest's version, re-read → [`Reply::Text`].
    ReadManifestVersion,
    WriteManifest,
    /// `git checkout --quiet HEAD -- <manifest>`.
    RestoreManifest,
    /// Whether HEAD is still `commit` → [`Reply::Flag`].
    HeadIs {
        commit: String,
    },
    /// `git reset --quiet --soft HEAD~1`, only of `commit`.
    UndoCommit {
        commit: String,
    },

    // ── shared ──
    /// `git add` + `git commit -- <paths>` → [`Reply::Sha`] or
    /// [`Reply::NothingStaged`].
    Commit {
        repo: Repo,
        paths: Vec<String>,
        message: Vec<String>,
    },
    /// `git revert --no-edit <commit>`.
    Revert {
        commit: String,
    },
    /// `nixos-rebuild build`.
    Build,
    /// The live-switch guard over the built toplevel → [`Reply::Reboot`].
    RebootCheck,
    /// `nixos-rebuild switch`; attempt 2 follows a 20 s pause.
    Switch {
        attempt: u8,
    },
    /// The switch back after a revert (`|| true`).
    SwitchBack,
    /// The control plane's health path, through the proxy → [`Reply::Text`]
    /// the HTTP code (empty: no answer). Attempt n of the budget.
    Probe {
        url: String,
        attempt: u32,
    },
    /// `git push` (the configuration), or `git push origin <branch>` (the
    /// engine clone).
    Push {
        repo: Repo,
        branch: Option<String>,
    },
}

impl Effect {
    /// Safe to send again after its reply was lost: it reads, waits, or
    /// writes the same bytes again. Everything else is inspected first.
    pub fn idempotent(&self) -> bool {
        use Effect::*;
        matches!(
            self,
            AcquireRebuildLock
                | AcquireWorkspaceLock
                | ReleaseWorkspaceLock
                | ResolveDigest { .. }
                | FindBinding { .. }
                | RewriteBinding { .. }
                | Pull { .. }
                | ReadImageLock
                | HealthBaseline { .. }
                | VerifyImages { .. }
                | AwaitHealth { .. }
                | StopContainer { .. }
                | RunVerifier { .. }
                | ContainerRunning { .. }
                | PruneSnapshots { .. }
                | InspectEngineInput
                | CloneBranch { .. }
                | FetchClone { .. }
                | Ahead { .. }
                | FastForward { .. }
                | RestoreLock
                | InspectClaude
                | LatestRelease
                | FetchManifest { .. }
                | FetchSignature { .. }
                | FetchKey
                | ImportKey
                | KeyFingerprints
                | VerifySignature
                | ReadManifestVersion
                | WriteManifest
                | RestoreManifest
                | HeadIs { .. }
                | Build
                | RebootCheck
                | Probe { .. }
        )
    }

    /// The locks today's verb holds while it runs this effect. A process
    /// lock dies with the process, so after a restart the driver takes them
    /// again before going on.
    pub fn locks(&self) -> (bool, bool) {
        use Effect::*;
        let rebuild = matches!(
            self,
            PublishImageLock { .. }
                | RewriteBinding { .. }
                | Snapshot { .. }
                | ZfsRollback { .. }
                | FlakeUpdate { .. }
                | RestoreLock
                | Revert { .. }
                | Build
                | Switch { .. }
                | SwitchBack
                | Commit {
                    repo: Repo::Config,
                    ..
                }
                | Push {
                    repo: Repo::Config,
                    ..
                }
        );
        let workspace = matches!(
            self,
            FetchClone { .. }
                | Ahead { .. }
                | FastForward { .. }
                | WriteManifest
                | RestoreManifest
                | UndoCommit { .. }
                | Commit {
                    repo: Repo::Engine,
                    ..
                }
                | Push {
                    repo: Repo::Engine,
                    ..
                }
        );
        (rebuild, workspace)
    }
}

/// A host's answer to one effect.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "reply", content = "value", rename_all = "kebab-case")]
pub enum Reply {
    Ok,
    /// The effect failed; the text is what the verb would quote (an error
    /// tail, git's reason).
    Err(String),
    Text(String),
    Flag(bool),
    List(Vec<String>),
    Sha(String),
    NothingStaged,
    /// The guard's reasons, or none when the build can be switched to.
    Reboot(Option<String>),
    Lock(image::LockFile),
    /// No Prometheus to ask is `None`: verify the images only.
    Baseline(Option<image::Baseline>),
    Engine(engine::Facts),
    Locked(engine::Locked),
    Watch(engine::Report),
    Claude(claude::Facts),
    Release(claude::Release),
}

impl Reply {
    pub fn is_ok(&self) -> bool {
        !matches!(self, Reply::Err(_))
    }
    pub(crate) fn err_text(&self) -> String {
        match self {
            Reply::Err(e) => e.clone(),
            other => format!("unexpected reply {other:?}"),
        }
    }
}

/// The status-file view of a run, field for field what today's verb writes
/// (less the id and the timestamps, which are the driver's).
pub fn status_line(outcome: Option<&Outcome>, running: Phase) -> (String, String, String) {
    match outcome {
        None => ("running".into(), running.as_str().into(), String::new()),
        Some(o) => (
            o.state().into(),
            o.phase().into(),
            match o {
                Outcome::Done { note, .. } => note.clone(),
                Outcome::Failed { error, .. } => error.clone(),
                Outcome::Died { .. } => String::new(),
            },
        ),
    }
}

/// Stable digest of a request, for durable request keys (handoff rule 2:
/// same key and intent returns the run; changed intent conflicts).
pub fn intent<T: Serialize>(kind: Kind, request: &T) -> Result<[u8; 32], serde_json::Error> {
    use sha2::{Digest, Sha256};
    Ok(Sha256::new()
        .chain_update(b"daedalus/updates/request/v1\0")
        .chain_update(serde_json::to_vec(&kind)?)
        .chain_update(b"\0")
        .chain_update(serde_json::to_vec(request)?)
        .finalize()
        .into())
}
