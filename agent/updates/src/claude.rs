//! The Claude Code updater: host/claude-code-update.sh (the pin in the
//! engine clone) followed, in the same run, by the engine update
//! (engine-update.sh runs the pin as its child and rebuilds only when it
//! moved), and the app's host/claude-code-flow.ts.
//!
//! ```text
//! validate ─▶ latest ─(same)▶ done/no-change
//!    │           │
//!    │        fetch manifest ─▶ fetch signature ─▶ fetch key ─▶ shape + version checks   (failed/resolving)
//!    │           │
//!    │        import key ─▶ fingerprints ─▶ verify signature                              (failed/verifying)
//!    │           │
//!    │        workspace lock ─▶ fetch ─▶ ahead ─▶ fast-forward ─▶ re-read version       (failed/committing)
//!    │           │
//!    │        write manifest ─fail▶ restore manifest ─▶ failed/committing
//!    │        commit ─fail▶ restore manifest ─▶ failed/committing
//!    │        push ─fail▶ HEAD still ours? ─yes▶ undo commit ─▶ restore ─▶ failed ("undone")
//!    │           │                         └no / undo failed▶ failed ("still in the clone")
//!    ▼        done/complete ─▶ the engine update, same run
//!  failed/validating
//! ```
use crate::engine::{self, EngineUpdate};
use crate::policy::{self, Site};
use crate::{Done, Effect, Machine, Next, Outcome, Phase, Reply};
use serde::{Deserialize, Serialize};

pub const MANIFEST_REL: &str = "nix/platform/claude-code/manifest.zst.json";
pub const MANIFEST_FILE: &str = "manifest.zst.json";
pub const RELEASES: &str = "https://downloads.claude.ai/claude-code-releases";
pub const RELEASE_KEY: &str = "https://downloads.claude.ai/keys/claude-code.asc";
pub const RELEASE_FPR: &str = "31DDDE24DDFAB679F42D7BD2BAA929FF1A7ECACE";

/// The lock's node for the engine input.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputNode {
    pub kind: String,
    pub url: String,
    #[serde(default)]
    pub reference: Option<String>,
}

/// What the committed manifest says.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    /// `.version // ""`.
    pub version: String,
    /// The first platform's `binary`.
    pub binary: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Facts {
    pub node: Option<InputNode>,
    pub clone_is_git: bool,
    /// `None`: the file is not in the clone.
    pub manifest: Option<Manifest>,
    /// `git rev-parse --abbrev-ref HEAD`, empty when git could not say.
    pub branch: String,
    /// `git diff --quiet HEAD -- <manifest>`.
    pub manifest_clean: bool,
}

/// The fetched release manifest.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Release {
    /// `.version // ""`, what the file says it is.
    pub version: String,
    pub binary: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    pub actor: String,
}

/// The flow's refusals (host/claude-code-flow.ts), after its own busy check.
pub fn check(site: &Site, engine_running: Option<&str>) -> Result<(), String> {
    engine::check(site)?;
    if let Some(phase) = engine_running {
        return Err(format!("an engine update is already running ({phase}) — this pin ends by asking for one, so wait for it to finish"));
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Stage {
    Inspect,
    Latest,
    FetchManifest,
    FetchSignature,
    FetchKey,
    Import,
    Fingerprints,
    Verify,
    WorkspaceLock,
    Fetch,
    Ahead,
    FastForward,
    Reread,
    Write,
    Commit,
    Push,
    HeadIs(String),
    Undo(String),
    Restore(Outcome),
    End(Outcome),
}

/// The pin half on its own.
#[derive(Clone, Debug)]
pub struct Pin {
    request: Request,
    site: Site,
    clone: String,
    reference: String,
    from: String,
    to: String,
    pinned_binary: String,
    release: Option<Release>,
    commit: Option<String>,
    /// The refused push's error tail, for the sentence after the undo.
    push_error: String,
    stage: Stage,
}

impl Pin {
    pub fn new(request: Request, site: Site) -> Self {
        let stage = if site.engine_override {
            Stage::End(Outcome::failed(Phase::Validating, policy::OVERRIDE))
        } else {
            Stage::Inspect
        };
        Pin {
            request,
            site,
            clone: String::new(),
            reference: "main".into(),
            from: String::new(),
            to: String::new(),
            pinned_binary: String::new(),
            release: None,
            commit: None,
            push_error: String::new(),
            stage,
        }
    }
    pub fn from(&self) -> &str {
        &self.from
    }
    pub fn to(&self) -> &str {
        &self.to
    }
    /// The manifest commit, short, as the status names it.
    pub fn commit(&self) -> Option<String> {
        self.commit.as_ref().map(|c| c.chars().take(7).collect())
    }

    fn validate(&mut self, facts: Facts) -> Result<(), String> {
        let Some(node) = facts.node else {
            return Err(format!(
                "flake.lock in {} has no 'daedalus' input",
                self.site.flake
            ));
        };
        self.reference = node.reference.unwrap_or_else(|| "main".into());
        if node.kind != "git" {
            return Err(format!("the 'daedalus' input is of type '{}'; this agent writes to a local clone (git+file) and cannot edit a remote engine", node.kind));
        }
        let Some(clone) = node.url.strip_prefix("file://") else {
            return Err(format!(
                "the 'daedalus' input is not a local clone ({})",
                node.url
            ));
        };
        self.clone = clone.into();
        if !facts.clone_is_git {
            return Err(format!(
                "{clone} (the 'daedalus' input's clone) is not a git checkout"
            ));
        }
        let Some(manifest) = facts.manifest else {
            return Err(format!(
                "{clone} has no {MANIFEST_REL} — this engine does not pin Claude Code"
            ));
        };
        if manifest.version.is_empty() {
            return Err(format!("{MANIFEST_REL} has no version"));
        }
        self.from = manifest.version;
        self.pinned_binary = manifest.binary;
        if facts.branch != self.reference {
            let b = if facts.branch.is_empty() {
                "?"
            } else {
                &facts.branch
            };
            return Err(format!(
                "the clone {clone} is on '{b}', not '{}' — check it out first",
                self.reference
            ));
        }
        if !facts.manifest_clean {
            return Err(format!(
                "{MANIFEST_REL} has uncommitted changes in {clone} — commit or restore it first"
            ));
        }
        Ok(())
    }

    /// The release checks, once the three files are in.
    fn release_checks(&self) -> Result<(), String> {
        let release = self.release.as_ref().cloned().unwrap_or(Release {
            version: String::new(),
            binary: String::new(),
        });
        let ext = |b: &str| b.rsplit('.').next().unwrap_or(b).to_string();
        let (want, got) = (&self.pinned_binary, &release.binary);
        if !want.is_empty() && !got.is_empty() && ext(want) != ext(got) {
            return Err(format!("the pinned manifest names '{want}' and {}'s names '{got}' — pinning it would make the engine's override unreachable and change nothing. platform/claude-code/claude-code.nix has the argument.", self.to));
        }
        if release.version != self.to {
            let said = if release.version.is_empty() {
                "<none>"
            } else {
                &release.version
            };
            return Err(format!(
                "the manifest at {} says it is version '{said}'",
                self.to
            ));
        }
        Ok(())
    }

    pub fn message(&self) -> Vec<String> {
        vec![
            format!("claude-code: pin {} → {}", self.from, self.to),
            format!(
                "The release manifest for {}, signature-verified against\n{RELEASE_FPR} before it was written.",
                self.to
            ),
            format!("Pinned from daedalus by {}.", self.request.actor),
        ]
    }
}

impl Machine for Pin {
    fn next(&self) -> Next {
        let (clone, branch) = (self.clone.clone(), self.reference.clone());
        Next::Do(match &self.stage {
            Stage::End(o) => return Next::Finish(o.clone()),
            Stage::Inspect => Effect::InspectClaude,
            Stage::Latest => Effect::LatestRelease,
            Stage::FetchManifest => Effect::FetchManifest {
                version: self.to.clone(),
            },
            Stage::FetchSignature => Effect::FetchSignature {
                version: self.to.clone(),
            },
            Stage::FetchKey => Effect::FetchKey,
            Stage::Import => Effect::ImportKey,
            Stage::Fingerprints => Effect::KeyFingerprints,
            Stage::Verify => Effect::VerifySignature,
            Stage::WorkspaceLock => Effect::AcquireWorkspaceLock,
            Stage::Fetch => Effect::FetchClone { clone, branch },
            Stage::Ahead => Effect::Ahead { clone, branch },
            Stage::FastForward => Effect::FastForward { clone, branch },
            Stage::Reread => Effect::ReadManifestVersion,
            Stage::Write => Effect::WriteManifest,
            Stage::Commit => Effect::Commit {
                repo: crate::Repo::Engine,
                paths: vec![MANIFEST_REL.into()],
                message: self.message(),
            },
            Stage::Push => Effect::Push {
                repo: crate::Repo::Engine,
                branch: Some(branch),
            },
            Stage::HeadIs(c) => Effect::HeadIs { commit: c.clone() },
            Stage::Undo(c) => Effect::UndoCommit { commit: c.clone() },
            Stage::Restore(_) => Effect::RestoreManifest,
        })
    }

    fn absorb(&mut self, _effect: &Effect, reply: Reply) {
        let stage = std::mem::replace(&mut self.stage, Stage::Inspect);
        let end = |phase, e: String| Stage::End(Outcome::failed(phase, e));
        let (clone, r#ref) = (self.clone.clone(), self.reference.clone());
        self.stage = match (stage, reply) {
            (Stage::Inspect, Reply::Claude(facts)) => match self.validate(facts) {
                Ok(()) => Stage::Latest,
                Err(e) => end(Phase::Validating, e),
            },
            (Stage::Inspect, r) => end(Phase::Validating, r.err_text()),
            (Stage::Latest, Reply::Text(v)) => {
                let v: String = v.chars().filter(|c| !c.is_whitespace()).collect();
                self.to = v.clone();
                if !policy::release_version(&v) {
                    let shown = if v.is_empty() { "<empty>" } else { &v };
                    end(
                        Phase::Resolving,
                        format!("{RELEASES}/latest answered '{shown}', which is not a version"),
                    )
                } else if v == self.from {
                    Stage::End(Outcome::done(Done::NoChange))
                } else {
                    Stage::FetchManifest
                }
            }
            (Stage::Latest, _) => end(
                Phase::Resolving,
                format!("could not ask {RELEASES}/latest what the current release is"),
            ),
            (Stage::FetchManifest, Reply::Release(r)) => {
                self.release = Some(r);
                Stage::FetchSignature
            }
            (Stage::FetchManifest, _) => end(
                Phase::Resolving,
                format!("could not fetch {MANIFEST_FILE} for {}", self.to),
            ),
            (Stage::FetchSignature, r) if r.is_ok() => Stage::FetchKey,
            (Stage::FetchSignature, _) => end(
                Phase::Resolving,
                format!(
                    "could not fetch the signature for {} (signatures exist from 2.1.89 onward)",
                    self.to
                ),
            ),
            (Stage::FetchKey, r) if r.is_ok() => match self.release_checks() {
                Ok(()) => Stage::Import,
                Err(e) => end(Phase::Resolving, e),
            },
            (Stage::FetchKey, _) => end(
                Phase::Resolving,
                format!("could not fetch the release signing key from {RELEASE_KEY}"),
            ),
            (Stage::Import, r) if r.is_ok() => Stage::Fingerprints,
            (Stage::Import, r) => end(
                Phase::Verifying,
                format!("could not import the release signing key — {}", r.err_text()),
            ),
            (Stage::Fingerprints, Reply::List(fprs)) if fprs.iter().any(|f| f == RELEASE_FPR) => {
                Stage::Verify
            }
            (Stage::Fingerprints, _) => end(
                Phase::Verifying,
                format!("the key served by {RELEASE_KEY} is not {RELEASE_FPR} — refusing to trust this manifest"),
            ),
            (Stage::Verify, r) if r.is_ok() => Stage::WorkspaceLock,
            (Stage::Verify, r) => end(
                Phase::Verifying,
                format!(
                    "the manifest for {} is not signed by {RELEASE_FPR} — {}",
                    self.to,
                    r.err_text()
                ),
            ),
            (Stage::WorkspaceLock, r) if r.is_ok() => Stage::Fetch,
            (Stage::WorkspaceLock, _) => end(
                Phase::Committing,
                format!("the workspace lock under {} was held for 10 minutes (a workspace sync or clone) — nothing was changed", self.site.workspaces),
            ),
            (Stage::Fetch, r) if r.is_ok() => Stage::Ahead,
            (Stage::Fetch, r) => end(
                Phase::Committing,
                format!("could not fetch origin/{} in {clone} — {}", r#ref, r.err_text()),
            ),
            (Stage::Ahead, Reply::Text(n)) if n == "0" => Stage::FastForward,
            (Stage::Ahead, r) => {
                let n = match r {
                    Reply::Text(n) => n,
                    _ => "?".into(),
                };
                end(
                    Phase::Committing,
                    format!("{clone} has {n} commit(s) on '{}' that are not on origin — push them first", r#ref),
                )
            }
            (Stage::FastForward, r) if r.is_ok() => Stage::Reread,
            (Stage::FastForward, r) => end(
                Phase::Committing,
                format!(
                    "could not fast-forward {clone} to origin/{} — {}",
                    r#ref,
                    r.err_text()
                ),
            ),
            (Stage::Reread, Reply::Text(now)) if now == self.from => Stage::Write,
            (Stage::Reread, r) => {
                let now = match r {
                    Reply::Text(n) if !n.is_empty() => n,
                    _ => "?".into(),
                };
                end(
                    Phase::Committing,
                    format!("origin moved {MANIFEST_REL} to '{now}' while this ran — press Update again"),
                )
            }
            (Stage::Write, r) if r.is_ok() => Stage::Commit,
            (Stage::Write, _) => Stage::Restore(Outcome::failed(
                Phase::Committing,
                format!("could not write {MANIFEST_REL} in {clone}"),
            )),
            (Stage::Commit, Reply::Sha(full)) => {
                self.commit = Some(full);
                Stage::Push
            }
            (Stage::Commit, r) => Stage::Restore(Outcome::failed(
                Phase::Committing,
                format!("could not commit {MANIFEST_REL} in {clone} — {}", r.err_text()),
            )),
            (Stage::Push, r) if r.is_ok() => Stage::End(Outcome::done(Done::Complete)),
            (Stage::Push, r) => {
                let full = self.commit.clone().unwrap_or_default();
                self.push_error = r.err_text();
                Stage::HeadIs(full)
            }
            (Stage::HeadIs(full), Reply::Flag(true)) => Stage::Undo(full),
            (Stage::HeadIs(_), _) => self.left_in_clone(),
            (Stage::Undo(_), r) if r.is_ok() => {
                self.commit = None;
                Stage::Restore(Outcome::failed(
                    Phase::Committing,
                    format!("could not push {} to origin — {}. The pin commit was undone; nothing is pinned and nothing else in {clone} was touched.", r#ref, self.push_error),
                ))
            }
            (Stage::Undo(_), _) => self.left_in_clone(),
            // A failed restore is logged; the run's answer stands.
            (Stage::Restore(then), _) => Stage::End(then),
            (Stage::End(o), _) => Stage::End(o),
        };
    }

    fn phase(&self) -> Phase {
        match &self.stage {
            Stage::Inspect => Phase::Validating,
            Stage::Latest | Stage::FetchManifest | Stage::FetchSignature | Stage::FetchKey => {
                Phase::Resolving
            }
            Stage::Import | Stage::Fingerprints | Stage::Verify => Phase::Verifying,
            _ => Phase::Committing,
        }
    }
}

impl Pin {
    fn left_in_clone(&self) -> Stage {
        Stage::End(Outcome::failed(
            Phase::Committing,
            format!("could not push {} to origin — {}. The pin commit {} is still in {} (HEAD moved under this run, so it was left alone) — push or drop it by hand.",
                self.reference, self.push_error, self.commit().unwrap_or_default(), self.clone),
        ))
    }
}

/// The whole `claude-code-update` verb: the pin, then — only when the pin
/// moved — the engine update, in the same run.
#[derive(Clone, Debug)]
pub struct ClaudeCodeUpdate {
    pub pin: Pin,
    pub engine: EngineUpdate,
}

impl ClaudeCodeUpdate {
    pub fn new(request: Request, site: Site, control_plane_url: String) -> Self {
        ClaudeCodeUpdate {
            engine: EngineUpdate::new(
                engine::Request {
                    actor: request.actor.clone(),
                },
                site.clone(),
                control_plane_url,
            ),
            pin: Pin::new(request, site),
        }
    }
    fn pinned(&self) -> Option<Outcome> {
        match self.pin.next() {
            Next::Finish(o) => Some(o),
            Next::Do(_) => None,
        }
    }
}

impl Machine for ClaudeCodeUpdate {
    fn next(&self) -> Next {
        match self.pinned() {
            None => self.pin.next(),
            Some(Outcome::Done {
                phase: Done::Complete,
                ..
            }) => self.engine.next(),
            Some(o) => Next::Finish(o),
        }
    }
    fn absorb(&mut self, effect: &Effect, reply: Reply) {
        if self.pinned().is_none() {
            self.pin.absorb(effect, reply)
        } else {
            self.engine.absorb(effect, reply)
        }
    }
    fn phase(&self) -> Phase {
        match self.pinned() {
            None => self.pin.phase(),
            Some(_) => self.engine.phase(),
        }
    }
}
