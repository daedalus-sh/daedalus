//! The hourly sweep (core/builds/sweep.ts `runSweep`): retention, then the
//! GitHub pass, which pins each registry app to the repository the App sees
//! under its name and queues the default branch's head when no build of it
//! succeeded. The beat that decides when it runs is scheduler.rs's.

use serde_json::Value;

use crate::apps::App;
use crate::builds::{is_sha, iso, Lane, Publish, Requester, Strategy};
use crate::create::InstallationRepo;
use crate::js::encode_uri_component;
use crate::ledger::{Ledger, NewBuild};
use crate::queue::EnqueueIntent;
use crate::scheduler::{pruned_deliveries_log, retention, skip_reason, SchedulerState};

/// What one sweep did (`SweepRecord`), stored for the Builder's page.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct SweepRecord {
    pub at: String,
    pub pinned: Vec<String>,
    pub enqueued: Vec<String>,
    pub skipped: Option<String>,
}

/// A GitHub read as `ghApp` answers it.
#[derive(Clone, Debug, PartialEq)]
pub struct GhAnswer {
    pub status: u16,
    pub body: Option<Value>,
    /// `no-token`, `timeout`, `unreachable`, `invalid-path`, or none.
    pub error: Option<String>,
    pub retry_after_ms: Option<i64>,
}

/// `describeGhFailure`.
pub fn describe_gh_failure(r: &GhAnswer) -> String {
    match r.error.as_deref() {
        Some("no-token") => {
            return "The host has not published a usable installation token; a new one has been requested.".into()
        }
        Some("timeout") => return "GitHub did not answer within 10 seconds.".into(),
        Some("unreachable") => return "GitHub could not be reached.".into(),
        Some("invalid-path") => return "The request was not a GitHub API path.".into(),
        _ => {}
    }
    if r.status == 401 {
        return "GitHub refused the installation token; a new one has been requested.".into();
    }
    if let Some(ms) = r.retry_after_ms {
        let min = (ms as f64 / 60_000.0).ceil() as i64;
        return format!("GitHub's rate limit is spent; try again in {min} min.");
    }
    format!("GitHub answered {}.", r.status)
}

/// The installation's repositories, or why GitHub did not list them and
/// when to ask again (`retryAfterMs`).
pub type Listed = Result<Vec<InstallationRepo>, (String, Option<i64>)>;

/// The sweep's reads and writes beyond the ledger.
pub trait SweepHost {
    /// `tokenUsable(installationState)`: a token with five minutes left.
    fn token_usable(&mut self, now: i64) -> bool;
    /// The installation's repositories, or why not and when to ask again.
    fn list_repos(&mut self) -> Listed;
    fn apps(&mut self) -> Vec<App>;
    /// Pin the repository id when none is pinned yet; false when raced.
    fn pin_repo(&mut self, app_id: &str, repo_id: i64) -> bool;
    /// GET a GitHub API path as the App.
    fn github(&mut self, path: &str) -> GhAnswer;
    /// `logOnce`: at most once an hour per key, as `[builds] <message>`.
    fn log_once(&mut self, key: &str, message: &str);
    fn log(&mut self, line: &str);
    fn mint_id(&mut self) -> String;
}

/// `runSweep`. Each step's failure is logged once and the next still runs.
pub fn run_sweep(
    ledger: &mut Ledger,
    host: &mut impl SweepHost,
    state: &mut SchedulerState,
    now: i64,
) -> SweepRecord {
    let mut record = SweepRecord {
        at: iso(now),
        ..SweepRecord::default()
    };
    let (deliveries, rest) = retention(ledger, now);
    match deliveries {
        Ok(n) => {
            if let Some(line) = pruned_deliveries_log(n) {
                host.log(&line);
            }
        }
        Err(e) => host.log_once("prune-deliveries", &format!("prune-deliveries failed: {e}")),
    }
    match rest {
        Ok((slimmed, deploys)) if slimmed + deploys > 0 => host.log(&format!(
            "[builds] retention: {slimmed} builds slimmed, {deploys} deploys deleted"
        )),
        Ok(_) => {}
        Err(e) => host.log_once("retention", &format!("retention failed: {e}")),
    }
    record.skipped = match sweep_github(ledger, host, state, &mut record, now) {
        Ok(s) => s,
        Err(e) => {
            host.log_once("github", &format!("github failed: {e}"));
            None
        }
    };
    record
}

fn backoff(state: &mut SchedulerState, at: i64, retry_after_ms: Option<i64>) {
    if let Some(ms) = retry_after_ms {
        state.github_backoff_until = at + ms;
    }
}

/// `sweepGithub`: why GitHub was skipped, or `None`.
pub fn sweep_github(
    ledger: &mut Ledger,
    host: &mut impl SweepHost,
    state: &mut SchedulerState,
    record: &mut SweepRecord,
    now: i64,
) -> rusqlite::Result<Option<String>> {
    if now < state.github_backoff_until {
        return Ok(Some("rate limited".into()));
    }
    if !host.token_usable(now) {
        host.log_once(
            "github:no-token",
            "sweep: no usable installation token; GitHub skipped",
        );
        return Ok(Some("no usable installation token".into()));
    }
    let repos = match host.list_repos() {
        Ok(r) => r,
        Err((reason, retry)) => {
            host.log_once(
                "github:list-repos",
                &format!("sweep: listing repositories failed: {reason}"),
            );
            backoff(state, now, retry);
            return Ok(Some(reason));
        }
    };
    let apps: Vec<App> = host
        .apps()
        .into_iter()
        .filter(|a| !a.managed_in_nix && a.source_mode == "registry")
        .collect();
    for app in &apps {
        let want = app.name.to_lowercase();
        // The last repository of a name wins, as Node's Map does.
        let named = repos.iter().rev().find(|r| r.name.to_lowercase() == want);
        let repo_id = match (app.github_repo_id, named) {
            (None, Some(n)) => {
                if !host.pin_repo(&app.id, n.id) {
                    continue;
                }
                host.log(&format!(
                    "[builds] pinned {} to {} (repository id {})",
                    app.name, n.full_name, n.id
                ));
                record.pinned.push(app.name.clone());
                Some(n.id)
            }
            (Some(id), Some(n)) if n.id != id => {
                host.log_once(
                    &format!("pin-mismatch:{}", app.name),
                    &format!(
                        "{} is pinned to repository id {id}, but {} is {}; the pin is kept",
                        app.name, n.full_name, n.id
                    ),
                );
                Some(id)
            }
            (pinned, _) => pinned,
        };
        let Some(repo_id) = repo_id.filter(|_| app.build_on_box) else {
            continue;
        };
        let Some(target) = repos.iter().rev().find(|r| r.id == repo_id) else {
            host.log_once(
                &format!("repo-missing:{}", app.name),
                &format!(
                    "sweep: {}'s repository {repo_id} is not in the installation",
                    app.name
                ),
            );
            continue;
        };
        if let Some(stop) = enqueue_unbuilt_head(ledger, host, state, record, app, target, now)? {
            return Ok(Some(stop));
        }
    }
    Ok(None)
}

/// `segments`: each path segment URI-encoded.
fn segments(s: &str) -> String {
    s.split('/')
        .map(encode_uri_component)
        .collect::<Vec<_>>()
        .join("/")
}

fn enqueue_unbuilt_head(
    ledger: &mut Ledger,
    host: &mut impl SweepHost,
    state: &mut SchedulerState,
    record: &mut SweepRecord,
    app: &App,
    target: &InstallationRepo,
    now: i64,
) -> rusqlite::Result<Option<String>> {
    // `const [owner = '', name = ''] = fullName.split('/')`.
    let mut parts = target.full_name.split('/');
    let (owner, name) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    let before = ledger.lane_revision(&app.id, Lane::Main)?;
    let head = host.github(&format!(
        "/repos/{}/{}/commits/{}",
        encode_uri_component(owner),
        encode_uri_component(name),
        segments(&target.default_branch)
    ));
    let sha = (head.status == 200)
        .then(|| head.body.as_ref()?.get("sha")?.as_str().map(str::to_owned))
        .flatten()
        .filter(|s| is_sha(s));
    let Some(sha) = sha else {
        let key = head
            .error
            .clone()
            .unwrap_or_else(|| head.status.to_string());
        host.log_once(
            &format!("github:head:{key}"),
            &format!(
                "sweep: reading {}'s {} failed: {}",
                target.full_name,
                target.default_branch,
                describe_gh_failure(&head)
            ),
        );
        if head.retry_after_ms.is_some() {
            backoff(state, now, head.retry_after_ms);
            return Ok(Some("rate limited".into()));
        }
        return Ok(None);
    };
    let publish = Publish::parse(&app.build_publish).unwrap_or(Publish::Live);
    if ledger
        .latest_succeeded(&app.id, Lane::Main, publish)?
        .is_some_and(|b| b.sha == sha)
    {
        return Ok(None);
    }
    let intent = EnqueueIntent {
        app_id: app.id.clone(),
        app: app.name.clone(),
        lane: Lane::Main,
        pr_number: None,
        sha: sha.clone(),
        strategy: Strategy::parse(&app.build_strategy).unwrap_or(Strategy::Auto),
        publish,
        requested_by: Requester::Sweep,
        actor: None,
        delivery_id: None,
    };
    let id = host.mint_id();
    if skip_reason(ledger, &intent)?.is_none()
        && ledger.insert_swept(&NewBuild { id, intent }, now, before)?
    {
        host.log(&format!(
            "[builds] sweep: enqueued {} {} ({} HEAD, not built)",
            app.name,
            &sha[..7],
            target.default_branch
        ));
        record.enqueued.push(app.name.clone());
    }
    Ok(None)
}
