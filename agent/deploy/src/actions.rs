//! The deploy platform's mutations with more than one door — Build now,
//! Cancel and a manual deploy (app/src/core/builds/actions.ts and
//! lib/apps/deploy.ts). The doors (browser, MCP) resolve WHO; everything
//! after the actor is here once.
//!
//! A request may carry a durable key, scoped to (principal, operation,
//! target): the same key and intent answers with the build it made, a
//! changed intent is a conflict, and different keys still contend for the
//! lane through the queue's own index.
use crate::builds::{is_sha, Lane, Publish, Requester, Strategy};
use crate::ledger::{Admission, Ledger, NewBuild, RequestKey};
use crate::queue::{BuildRow, EnqueueIntent};
use serde::{Deserialize, Serialize};
use serde_json::json;

/// The app fields the actions read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActionApp {
    pub id: String,
    pub name: String,
    pub managed_in_nix: bool,
    pub source_mode: String,
    pub build_on_box: bool,
    pub build_strategy: String,
    pub build_publish: String,
}

/// GitHub as Build now reads it, through the installed App.
pub trait Github {
    /// Link (or read the pin of) the app's repository: its id.
    fn link(&mut self, app: &ActionApp) -> Result<i64, String>;
    /// The repository by id: its full name and default branch.
    fn repo_by_id(&mut self, id: i64) -> Result<(String, String), String>;
    /// The sha at the tip of `branch`, as GitHub named it (unchecked).
    fn tip(&mut self, full_name: &str, branch: &str) -> Result<Option<String>, String>;
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildNow {
    pub id: String,
    pub sha: String,
    pub existing: bool,
}

/// Build the default branch's tip now. The tip is asked of GitHub, never
/// taken from the caller. Always forced: a tip that built already builds
/// again; one already queued or running is the answer instead.
#[allow(clippy::too_many_arguments)]
pub fn build_now(
    ledger: &mut Ledger,
    github: &mut dyn Github,
    app: Option<&ActionApp>,
    name: &str,
    actor: &str,
    key: Option<&RequestKey>,
    now: i64,
    mint: &mut dyn FnMut() -> String,
) -> Result<Result<BuildNow, String>, rusqlite::Error> {
    let Some(app) = app else {
        return Ok(Err(format!("No app named {name}.")));
    };
    if app.managed_in_nix || app.source_mode == "local" {
        return Ok(Err(format!(
            "{name} runs its working tree; there is nothing to build."
        )));
    }
    if !app.build_on_box {
        return Ok(Err(format!(
            "Box builds are off for {name}. Turn on Build on this box in its settings."
        )));
    }
    if let Some(k) = key {
        match ledger.admit(k, &json!({ "app": name }), now)? {
            Admission::Conflict => {
                return Ok(Err("This request key was used for another request.".into()))
            }
            Admission::Replay {
                outcome: Some(outcome),
            } => {
                if let Ok(b) = serde_json::from_str::<BuildNow>(&outcome) {
                    return Ok(Ok(b));
                }
            }
            // An unsettled replay: the first attempt stopped before it queued.
            Admission::Replay { outcome: None } | Admission::New => {}
        }
    }
    let repo_id = match github.link(app) {
        Ok(id) => id,
        Err(e) => return Ok(Err(e)),
    };
    let (full_name, branch) = match github.repo_by_id(repo_id) {
        Ok(r) => r,
        Err(e) => return Ok(Err(e)),
    };
    let sha = match github.tip(&full_name, &branch) {
        Ok(Some(sha)) if is_sha(&sha) => sha,
        Ok(_) => {
            return Ok(Err(format!(
                "GitHub did not name a commit at the tip of {branch}."
            )))
        }
        Err(e) => return Ok(Err(e)),
    };
    let open = ledger
        .active_builds()?
        .into_iter()
        .chain(ledger.queued_builds()?)
        .find(|b| b.app_id == app.id && b.sha == sha);
    let answer = match open {
        Some(b) => BuildNow {
            id: b.id,
            sha,
            existing: true,
        },
        None => {
            let q = ledger.insert_or_supersede_queued(
                &NewBuild {
                    id: mint(),
                    intent: EnqueueIntent {
                        app_id: app.id.clone(),
                        app: app.name.clone(),
                        lane: Lane::Main,
                        pr_number: None,
                        sha: sha.clone(),
                        strategy: Strategy::parse(&app.build_strategy).unwrap_or(Strategy::Auto),
                        publish: Publish::parse(&app.build_publish).unwrap_or(Publish::Live),
                        requested_by: Requester::Operator,
                        actor: Some(actor.into()),
                        delivery_id: None,
                    },
                },
                now,
            )?;
            BuildNow {
                id: q.row.id,
                sha,
                existing: q.already_queued,
            }
        }
    };
    if let Some(k) = key {
        ledger.settle(k, &serde_json::to_string(&answer).expect("json"))?;
    }
    Ok(Ok(answer))
}

/// What the root helper's `build-cancel` answered.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CancelAnswer {
    pub outcome: String,
    pub detail: String,
}

/// Stop a running build: ask the host first, write after, and only on its
/// `done` (its reaper cannot tell a cancel from a crash). Idempotent.
pub fn cancel_build(
    ledger: &mut Ledger,
    app: &str,
    id: &str,
    stop: &mut dyn FnMut(&str) -> CancelAnswer,
    now: i64,
) -> Result<Result<(), String>, rusqlite::Error> {
    let Some(row) = ledger.get_build(id)?.filter(|r| r.app == app) else {
        return Ok(Err("No such build.".into()));
    };
    if row.state.is_terminal() {
        return Ok(Ok(()));
    }
    if !row.state.is_active() {
        return Ok(Err(
            "This build is still queued — nothing is running to stop.".into(),
        ));
    }
    let answer = stop(app);
    if answer.outcome != "done" {
        return Ok(Err(format!(
            "The host did not stop the build: {}",
            answer.detail
        )));
    }
    if ledger.mark_cancelled(&row.id, now)?.is_none() {
        return Ok(Err("The build finished before the stop reached it.".into()));
    }
    Ok(Ok(()))
}

/// The deploy trigger's guard (`requestManualDeploy`): the request the root
/// helper's `deploy` verb gets, or why there is none.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeployRequest {
    pub app: String,
    pub reason: String,
    pub actor: String,
}

pub fn deploy_request(
    name: &str,
    source_mode: Option<&str>,
    actor: &str,
) -> Result<DeployRequest, String> {
    match source_mode {
        None => Err(format!("no app named {name}")),
        Some("local") => Err(format!(
            "{name} builds from source in the flake repo — there is no image to pull"
        )),
        Some(_) => Ok(DeployRequest {
            app: name.into(),
            reason: "manual redeploy".into(),
            actor: actor.into(),
        }),
    }
}

/// Whether Retry report has anything to do (server/builds.ts `retryReportFn`).
pub fn retry_report_target<'a>(
    row: Option<&'a BuildRow>,
    app: &str,
) -> Result<Option<&'a BuildRow>, String> {
    match row.filter(|r| r.app == app) {
        None => Err("No such build.".into()),
        Some(r) if r.reported => Ok(None),
        Some(r) => Ok(Some(r)),
    }
}

/// What Set build settings reads and writes.
pub trait BuildSettingsHost {
    /// `(managedInNix, sourceMode)` of the app, or None for no such app.
    fn app(&mut self, name: &str) -> Option<(bool, String)>;
    fn update(&mut self, app: &str, patch: &crate::registry::BuildSettingsPatch);
    fn log(&mut self, line: &str);
}

/// `setBuildSettingsFn`. The outer Err is the validator's throw; the inner
/// result is the page's `{ok, reason}`.
pub fn set_build_settings(
    host: &mut dyn BuildSettingsHost,
    actor: &str,
    input: &crate::registry::Ordered,
) -> Result<Result<(), String>, String> {
    let as_value = serde_json::Value::Object(input.0.iter().cloned().collect());
    let (app, patch) = crate::registry::validate_build_settings(&as_value)?;
    let Some((managed, source)) = host.app(&app) else {
        return Ok(Err(format!("No app named {app}.")));
    };
    if managed || source == "local" {
        return Ok(Err(format!(
            "{app} runs its working tree; it has no builds to set."
        )));
    }
    host.update(&app, &patch);
    // `Object.keys(patch)`: the request's own order.
    let keys: Vec<&str> = input
        .0
        .iter()
        .map(|(k, _)| k.as_str())
        .filter(|k| *k != "app")
        .collect();
    host.log(&format!(
        "[builds] {actor} set {} on {app}",
        keys.join(", ")
    ));
    Ok(Ok(()))
}

/// The reporter's failure record for a build.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct ReportFailure {
    pub kind: String,
    pub status: Option<u16>,
}

pub trait RetryReportHost {
    fn build(&mut self, id: &str) -> Option<BuildRow>;
    /// `retryReport`: clear the failure record and report again.
    fn retry_report(&mut self, id: &str);
    fn report_failure(&mut self, id: &str) -> Option<ReportFailure>;
    fn log(&mut self, line: &str);
}

/// `retryReportFn`: Ok when the build is reported now (or already was).
pub fn retry_report(
    host: &mut dyn RetryReportHost,
    actor: &str,
    app: &str,
    id: &str,
) -> Result<(), String> {
    let row = host.build(id);
    let Some(row) = retry_report_target(row.as_ref(), app)? else {
        return Ok(());
    };
    let (sha, id) = (row.sha.clone(), row.id.clone());
    host.retry_report(&id);
    host.log(&format!(
        "[builds] {actor} retried the GitHub report of {app}@{} ({id})",
        &sha[..sha.len().min(7)]
    ));
    match host.report_failure(&id) {
        None => Ok(()),
        Some(f) => Err(format!(
            "GitHub refused it again: {}{}.",
            f.kind,
            f.status.map_or(String::new(), |s| format!(" (HTTP {s})"))
        )),
    }
}
