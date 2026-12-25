//! What a verified GitHub delivery means (app/src/lib/webhook-routing.ts and
//! lib/github-app.ts `classifyPush`). Edge verifies and types the delivery
//! (edge/src/webhook.rs); these are core's decisions over the typed value.
use crate::builds::{is_sha, Lane, Publish, Requester, Strategy};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Owner {
    pub id: i64,
    pub login: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Repository {
    pub id: i64,
    pub name: String,
    pub full_name: String,
    pub default_branch: String,
    pub fork: bool,
    pub owner: Owner,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Installation {
    pub id: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Author {
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HeadCommit {
    pub id: String,
    pub message: String,
    pub author: Author,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sender {
    pub login: String,
}

/// The fields of a push that classification and reporting read; edge's
/// decoder produces exactly this, `commits[]` never.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PushEvent {
    #[serde(rename = "ref")]
    pub git_ref: String,
    pub before: String,
    pub after: String,
    pub deleted: bool,
    pub forced: bool,
    pub repository: Repository,
    pub installation: Option<Installation>,
    pub head_commit: Option<HeadCommit>,
    pub sender: Option<Sender>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Ignore {
    Deleted,
    Tag,
    NonDefaultBranch,
    ZeroSha,
    InvalidSha,
    OwnerMismatch,
    Fork,
    InstallationMismatch,
    NoApp,
    RepoNotPinned,
    RepoMismatch,
    BoxBuildsOff,
    ManagedInNix,
    NotRegistryMode,
    InvalidBuildSettings,
    AlreadyRunning,
    AlreadyBuilt,
    /// Rust only: the late delivery of a push older than a build already
    /// queued or running for its lane (`Ledger::older_than_live`).
    OlderCommit,
}

impl Ignore {
    pub fn word(self) -> String {
        serde_json::to_value(self)
            .ok()
            .and_then(|v| v.as_str().map(str::to_owned))
            .expect("a word")
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Classified {
    Build {
        sha: String,
        #[serde(rename = "repoId")]
        repo_id: i64,
        #[serde(rename = "repoName")]
        repo_name: String,
    },
    Ignore {
        reason: Ignore,
    },
}

/// The app a push may become a build of, by its pinned repository.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PushApp {
    pub id: String,
    pub github_repo_id: Option<i64>,
    pub build_on_box: bool,
    pub managed_in_nix: bool,
    pub source_mode: String,
    pub build_strategy: String,
    pub build_publish: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PushContext {
    /// The App owner's numeric account id.
    pub owner_id: i64,
    /// The installation the token minter found; None when not known yet.
    pub installation_id: Option<i64>,
    pub app: Option<PushApp>,
}

const ZERO_SHA: &str = "0000000000000000000000000000000000000000";

/// Whether a push should build. The engine's filter, not the security
/// boundary: the host builds a sha only when it IS the default branch's tip.
pub fn classify_push(event: &PushEvent, ctx: &PushContext) -> Classified {
    let ignore = |reason| Classified::Ignore { reason };
    let repo = &event.repository;
    if event.deleted {
        return ignore(Ignore::Deleted);
    }
    if event.git_ref.starts_with("refs/tags/") {
        return ignore(Ignore::Tag);
    }
    if event.git_ref != format!("refs/heads/{}", repo.default_branch) {
        return ignore(Ignore::NonDefaultBranch);
    }
    if event.after == ZERO_SHA {
        return ignore(Ignore::ZeroSha);
    }
    if !is_sha(&event.after) {
        return ignore(Ignore::InvalidSha);
    }
    if repo.owner.id != ctx.owner_id {
        return ignore(Ignore::OwnerMismatch);
    }
    if repo.fork {
        return ignore(Ignore::Fork);
    }
    if let (Some(i), Some(known)) = (&event.installation, ctx.installation_id) {
        if i.id != known {
            return ignore(Ignore::InstallationMismatch);
        }
    }
    let Some(app) = &ctx.app else {
        return ignore(Ignore::NoApp);
    };
    let Some(pinned) = app.github_repo_id else {
        return ignore(Ignore::RepoNotPinned);
    };
    if pinned != repo.id {
        return ignore(Ignore::RepoMismatch);
    }
    Classified::Build {
        sha: event.after.clone(),
        repo_id: repo.id,
        repo_name: repo.name.to_lowercase(),
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildIntent {
    pub app_id: String,
    pub lane: Lane,
    pub sha: String,
    pub strategy: Strategy,
    pub publish: Publish,
    pub requested_by: Requester,
    pub actor: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum PushRoute {
    Queue { intent: BuildIntent },
    Ignore { reason: Ignore },
}

/// classifyPush, then the app's own gates.
pub fn route_push(event: &PushEvent, ctx: &PushContext) -> PushRoute {
    let sha = match classify_push(event, ctx) {
        Classified::Ignore { reason } => return PushRoute::Ignore { reason },
        Classified::Build { sha, .. } => sha,
    };
    let ignore = |reason| PushRoute::Ignore { reason };
    let Some(app) = &ctx.app else {
        return ignore(Ignore::NoApp);
    };
    if !app.build_on_box {
        return ignore(Ignore::BoxBuildsOff);
    }
    if app.managed_in_nix {
        return ignore(Ignore::ManagedInNix);
    }
    if app.source_mode != "registry" {
        return ignore(Ignore::NotRegistryMode);
    }
    let (Some(strategy), Some(publish)) = (
        Strategy::parse(&app.build_strategy),
        Publish::parse(&app.build_publish),
    ) else {
        return ignore(Ignore::InvalidBuildSettings);
    };
    PushRoute::Queue {
        intent: BuildIntent {
            app_id: app.id.clone(),
            lane: Lane::Main,
            sha,
            strategy,
            publish,
            requested_by: Requester::Webhook,
            actor: event.sender.as_ref().map(|s| s.login.clone()),
        },
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActiveBuild {
    pub app_id: String,
    pub lane: Lane,
    pub sha: String,
}

/// Whether the lane already has this sha in hand: building it, or its newest
/// success in the same publish mode.
pub fn already_handled(
    intent: &BuildIntent,
    active: &[ActiveBuild],
    last_succeeded_sha: Option<&str>,
) -> Option<Ignore> {
    if active
        .iter()
        .any(|b| b.app_id == intent.app_id && b.lane == intent.lane && b.sha == intent.sha)
    {
        return Some(Ignore::AlreadyRunning);
    }
    (last_succeeded_sha == Some(intent.sha.as_str())).then_some(Ignore::AlreadyBuilt)
}

/// A GUID: it becomes a primary key and a log token.
pub fn is_delivery_id(v: &str) -> bool {
    let b = v.as_bytes();
    b.len() == 36
        && b.iter().enumerate().all(|(i, c)| match i {
            8 | 13 | 18 | 23 => *c == b'-',
            _ => c.is_ascii_hexdigit(),
        })
}

/// `^[a-z_]{1,64}$`: an event name or an action word.
pub fn is_event_word(v: &str) -> bool {
    (1..=64).contains(&v.len()) && v.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EventKind {
    Ping,
    Installation,
    Push,
    Job,
    Other,
}

pub fn event_kind(event: &str) -> EventKind {
    match event {
        "ping" => EventKind::Ping,
        // `installation_target`: an account the App is on took another name.
        "installation" | "installation_repositories" | "installation_target" | "repository" => {
            EventKind::Installation
        }
        "push" => EventKind::Push,
        "workflow_job" => EventKind::Job,
        _ => EventKind::Other,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RepoMove {
    Renamed,
    Transferred,
    Deleted,
}

pub fn repo_move(event: &str, action: Option<&str>) -> Option<RepoMove> {
    if event != "repository" {
        return None;
    }
    match action? {
        "renamed" => Some(RepoMove::Renamed),
        "transferred" => Some(RepoMove::Transferred),
        "deleted" => Some(RepoMove::Deleted),
        _ => None,
    }
}

/// The operator's warning for apps pinned to a repository that moved.
pub fn repo_move_note(m: RepoMove, pinned: &[String]) -> String {
    let names = pinned.join(", ");
    match m {
        RepoMove::Renamed => format!("repository pinned by {names} was renamed; builds for {names} fail until the app is renamed to match or the repository is renamed back"),
        RepoMove::Transferred => format!("repository pinned by {names} was transferred; the pin is kept, and pushes from outside the App owner's account are ignored"),
        RepoMove::Deleted => format!("repository pinned by {names} was deleted; the pin is kept, and a repository recreated under that name does not build until it is re-pinned"),
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PinnedApp {
    pub name: String,
    pub github_repo_id: Option<i64>,
}

pub fn apps_pinned_to(apps: &[PinnedApp], repo_id: i64) -> Vec<String> {
    apps.iter()
        .filter(|a| a.github_repo_id == Some(repo_id))
        .map(|a| a.name.clone())
        .collect()
}
