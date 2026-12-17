//! The build queue's rules as a pure reducer over rows (app/src/lib/build-queue.ts).
//! One build runs on the box at a time; per (app, lane) at most one row is
//! `queued`, so a newer sha supersedes the waiting one. The ledger applies
//! these decisions; the rules live here once.
use crate::builds::{
    read_build_facts, BuildChecks, BuildState, BuildStatus, Lane, Publish, Requester, Strategy,
    BUILD_STATUS_MAX_AGE_MS,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// Past this since dispatch, a build is failed whatever its status says.
pub const BUILD_HARD_CAP_MS: i64 = 100 * 60_000;
pub const INTERRUPTED: &str = "interrupted";
pub const TIMED_OUT: &str = "timed out";
/// The failures reconcile decides for want of word from the host.
pub const ENGINE_VERDICTS: [&str; 2] = [INTERRUPTED, TIMED_OUT];
/// A person's cancel, which the host's reaper cannot tell from a crash.
pub const CANCELLED_BY_OPERATOR: &str = "cancelled by the operator";
/// More tries a sha gets after an engine verdict.
pub const ENGINE_VERDICT_RETRIES: usize = 1;

/// A builds row. Times are milliseconds since the epoch.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildRow {
    pub id: String,
    pub app_id: String,
    pub app: String,
    pub lane: Lane,
    pub pr_number: Option<i64>,
    pub sha: String,
    pub strategy: Strategy,
    pub resolved_strategy: Option<Strategy>,
    pub publish: Publish,
    pub requested_by: Requester,
    pub actor: Option<String>,
    pub delivery_id: Option<String>,
    pub state: BuildState,
    pub phase: String,
    pub error: Option<String>,
    pub detected: Value,
    pub warnings: Option<Value>,
    pub facts: Option<Value>,
    pub checks: Option<BuildChecks>,
    pub digest: Option<String>,
    pub image_ref: Option<String>,
    pub size_bytes: Option<f64>,
    pub timings: Map<String, Value>,
    pub check_run_id: Option<i64>,
    pub deployment_id: Option<i64>,
    pub reported: bool,
    pub created_at: i64,
    pub started_at: Option<i64>,
    pub updated_at: i64,
}

/// A build the reducer wants queued; the caller mints the id and time.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnqueueIntent {
    pub app_id: String,
    pub app: String,
    pub lane: Lane,
    pub pr_number: Option<i64>,
    pub sha: String,
    pub strategy: Strategy,
    pub publish: Publish,
    pub requested_by: Requester,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actor: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delivery_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnqueueRequest {
    pub id: String,
    #[serde(flatten)]
    pub intent: EnqueueIntent,
    pub at: i64,
    #[serde(default)]
    pub force: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SkipReason {
    AlreadyQueued,
    AlreadyRunning,
    AlreadyBuilt,
    AlreadyFailed,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Skip {
    pub reason: SkipReason,
    pub existing_id: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[allow(clippy::large_enum_variant)]
pub enum EnqueueResult {
    Enqueued {
        row: BuildRow,
        superseded: Vec<String>,
    },
    Skipped {
        reason: SkipReason,
        #[serde(rename = "existingId")]
        existing_id: String,
    },
}

fn same_lane(r: &BuildRow, app_id: &str, lane: Lane) -> bool {
    r.app_id == app_id && r.lane == lane
}

fn is_engine_verdict(r: &BuildRow) -> bool {
    r.state == BuildState::Failed
        && r.error
            .as_deref()
            .is_some_and(|e| ENGINE_VERDICTS.contains(&e))
}

/// Newest first, keeping the input order among equals (a stable sort, as
/// Array.prototype.sort is).
fn newest_first(mut rows: Vec<&BuildRow>) -> Vec<&BuildRow> {
    rows.sort_by_key(|b| std::cmp::Reverse(b.created_at));
    rows
}

/// The sha's newest finished build in this lane and publish mode, when it
/// ended failed or cancelled and must not be tried again unasked. Engine
/// verdicts buy ENGINE_VERDICT_RETRIES more tries.
pub fn failed_tip<'a>(
    rows: &'a [BuildRow],
    app_id: &str,
    lane: Lane,
    sha: &str,
    publish: Publish,
) -> Option<&'a BuildRow> {
    let of_sha = newest_first(
        rows.iter()
            .filter(|r| {
                same_lane(r, app_id, lane)
                    && r.sha == sha
                    && r.publish == publish
                    && r.state.is_terminal()
            })
            .collect(),
    );
    let newest = *of_sha.first()?;
    if newest.state != BuildState::Failed && newest.state != BuildState::Cancelled {
        return None;
    }
    if is_engine_verdict(newest)
        && of_sha.iter().filter(|r| is_engine_verdict(r)).count() <= ENGINE_VERDICT_RETRIES
    {
        return None;
    }
    Some(newest)
}

/// Why a build of this sha need not be queued — the one skip rule every
/// door shares. `force` lifts the built and failed rules; the failed rule
/// binds only the sweep.
pub fn enqueue_skip(rows: &[BuildRow], intent: &EnqueueIntent, force: bool) -> Option<Skip> {
    let lane: Vec<&BuildRow> = rows
        .iter()
        .filter(|r| same_lane(r, &intent.app_id, intent.lane))
        .collect();
    let skip = |reason, r: &BuildRow| {
        Some(Skip {
            reason,
            existing_id: r.id.clone(),
        })
    };
    if let Some(r) = lane
        .iter()
        .find(|r| r.state.is_active() && r.sha == intent.sha)
    {
        return skip(SkipReason::AlreadyRunning, r);
    }
    if let Some(r) = lane
        .iter()
        .find(|r| r.state == BuildState::Queued && r.sha == intent.sha)
    {
        return skip(SkipReason::AlreadyQueued, r);
    }
    if !force {
        let built = newest_first(
            lane.iter()
                .copied()
                .filter(|r| r.state == BuildState::Succeeded && r.publish == intent.publish)
                .collect(),
        );
        if let Some(r) = built.first().filter(|r| r.sha == intent.sha) {
            return skip(SkipReason::AlreadyBuilt, r);
        }
        if intent.requested_by == Requester::Sweep {
            let lane_rows: Vec<BuildRow> = lane.iter().map(|r| (*r).clone()).collect();
            if let Some(r) = failed_tip(
                &lane_rows,
                &intent.app_id,
                intent.lane,
                &intent.sha,
                intent.publish,
            ) {
                return skip(SkipReason::AlreadyFailed, r);
            }
        }
    }
    None
}

fn sha7(sha: &str) -> &str {
    sha.get(..7).unwrap_or(sha)
}

/// A fresh queued row for a request.
pub fn queued_row(req: &EnqueueRequest) -> BuildRow {
    let i = &req.intent;
    BuildRow {
        id: req.id.clone(),
        app_id: i.app_id.clone(),
        app: i.app.clone(),
        lane: i.lane,
        pr_number: i.pr_number,
        sha: i.sha.clone(),
        strategy: i.strategy,
        resolved_strategy: None,
        publish: i.publish,
        requested_by: i.requested_by,
        actor: i.actor.clone(),
        delivery_id: i.delivery_id.clone(),
        state: BuildState::Queued,
        phase: String::new(),
        error: None,
        detected: Value::Null,
        warnings: None,
        facts: None,
        checks: None,
        digest: None,
        image_ref: None,
        size_bytes: None,
        timings: Map::new(),
        check_run_id: None,
        deployment_id: None,
        reported: false,
        created_at: req.at,
        started_at: None,
        updated_at: req.at,
    }
}

/// The phase a superseded row is left with.
pub fn superseded_phase(sha: &str) -> String {
    format!("superseded by {}", sha7(sha))
}

pub fn enqueue(rows: &[BuildRow], req: &EnqueueRequest) -> (Vec<BuildRow>, EnqueueResult) {
    if let Some(s) = enqueue_skip(rows, &req.intent, req.force) {
        return (
            rows.to_vec(),
            EnqueueResult::Skipped {
                reason: s.reason,
                existing_id: s.existing_id,
            },
        );
    }
    let mut superseded = Vec::new();
    let mut next: Vec<BuildRow> = rows
        .iter()
        .map(|r| {
            if !same_lane(r, &req.intent.app_id, req.intent.lane) || r.state != BuildState::Queued {
                return r.clone();
            }
            superseded.push(r.id.clone());
            BuildRow {
                state: BuildState::Superseded,
                phase: superseded_phase(&req.intent.sha),
                updated_at: req.at,
                ..r.clone()
            }
        })
        .collect();
    let row = queued_row(req);
    next.push(row.clone());
    (next, EnqueueResult::Enqueued { row, superseded })
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Held {
    pub row: BuildRow,
    pub reason: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NextBuild {
    pub row: Option<BuildRow>,
    pub held: Vec<Held>,
    pub blocked_by: Option<String>,
}

pub fn not_registered(app: &str) -> String {
    format!("{app} is not in the committed app registry yet; it builds once it is registered.")
}

/// Main before pr, oldest first, then by id; held when not in the manifest;
/// nothing while anything is in flight.
pub fn next_to_run(rows: &[BuildRow], in_manifest: &[String], in_flight: bool) -> NextBuild {
    let mut queued: Vec<&BuildRow> = rows
        .iter()
        .filter(|r| r.state == BuildState::Queued)
        .collect();
    queued.sort_by(|a, b| {
        (a.lane != Lane::Main)
            .cmp(&(b.lane != Lane::Main))
            .then(a.created_at.cmp(&b.created_at))
            .then(a.id.cmp(&b.id))
    });
    let mut held = Vec::new();
    let mut runnable = Vec::new();
    for r in queued {
        if in_manifest.contains(&r.app) {
            runnable.push(r);
        } else {
            held.push(Held {
                row: r.clone(),
                reason: not_registered(&r.app),
            });
        }
    }
    if in_flight || rows.iter().any(|r| r.state.is_active()) {
        return NextBuild {
            row: None,
            held,
            blocked_by: Some("in-flight".into()),
        };
    }
    NextBuild {
        row: runnable.first().map(|r| (*r).clone()),
        held,
        blocked_by: None,
    }
}

/// Whether the host's status may replace a finished row: only an engine
/// verdict, by a different terminal word.
pub fn host_overrides_verdict(
    row_state: BuildState,
    row_error: Option<&str>,
    status_state: BuildState,
    status_error: Option<&str>,
) -> bool {
    row_state == BuildState::Failed
        && row_error.is_some_and(|e| ENGINE_VERDICTS.contains(&e))
        && status_state.is_terminal()
        && (status_state != row_state || status_error != row_error)
}

/// Fold the host's status into its row. None when the status leaves the row
/// as it is (another id, or a final row it may not override): Node returns
/// the same object then, and `reconcile` counts only rows it replaced.
pub fn apply_status(row: &BuildRow, status: Option<&BuildStatus>) -> Option<BuildRow> {
    let status = status.filter(|s| s.id == row.id)?;
    let overrides = host_overrides_verdict(
        row.state,
        row.error.as_deref(),
        status.state,
        status.error.as_deref(),
    );
    if row.state.is_terminal() && !overrides {
        return None;
    }
    let state = if status.state == BuildState::Queued {
        if row.state == BuildState::Queued {
            BuildState::Cloning
        } else {
            row.state
        }
    } else {
        status.state
    };
    let updated_at = crate::builds::parse_time(&status.updated_at).unwrap_or(row.updated_at);
    Some(BuildRow {
        state,
        phase: status.phase.clone(),
        resolved_strategy: if status.strategy == Strategy::Auto {
            row.resolved_strategy
        } else {
            Some(status.strategy)
        },
        error: status.error.clone(),
        digest: status.digest.clone().or_else(|| row.digest.clone()),
        image_ref: status.image_ref.clone().or_else(|| row.image_ref.clone()),
        size_bytes: status.size_bytes.or(row.size_bytes),
        detected: if status.detected.is_null() {
            row.detected.clone()
        } else {
            status.detected.clone()
        },
        facts: read_build_facts(&status.image, &status.build).or_else(|| row.facts.clone()),
        checks: status.checks.clone().or_else(|| row.checks.clone()),
        timings: if status.timings.is_empty() {
            row.timings.clone()
        } else {
            status.timings.clone()
        },
        reported: if overrides { false } else { row.reported },
        started_at: row.started_at.or(Some(updated_at)),
        updated_at,
        ..row.clone()
    })
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Reconciled {
    pub rows: Vec<BuildRow>,
    pub intents: Vec<EnqueueIntent>,
    pub changed: Vec<String>,
}

/// One tick's bookkeeping: apply the status, then fail what can no longer
/// finish; a row the status just moved to `superseded` with a tip yields an
/// intent to build that tip.
pub fn reconcile(rows: &[BuildRow], status: Option<&BuildStatus>, now: i64) -> Reconciled {
    let mut intents = Vec::new();
    let mut changed = Vec::new();
    let next = rows
        .iter()
        .map(|row| {
            let applied = apply_status(row, status);
            let mut touched = applied.is_some();
            let mut r = applied.unwrap_or_else(|| row.clone());
            if let Some(s) = status {
                if s.id == row.id
                    && r.state == BuildState::Superseded
                    && row.state != BuildState::Superseded
                {
                    if let Some(tip) = s.tip.as_ref().filter(|t| **t != row.sha) {
                        intents.push(EnqueueIntent {
                            app_id: row.app_id.clone(),
                            app: row.app.clone(),
                            lane: row.lane,
                            pr_number: row.pr_number,
                            sha: tip.clone(),
                            strategy: row.strategy,
                            publish: row.publish,
                            requested_by: row.requested_by,
                            actor: None,
                            delivery_id: None,
                        });
                    }
                }
            }
            if r.state.is_active() {
                let started = r.started_at.unwrap_or(r.created_at);
                if now - started > BUILD_HARD_CAP_MS {
                    r.state = BuildState::Failed;
                    r.error = Some(TIMED_OUT.into());
                    r.updated_at = now;
                    touched = true;
                } else if now - r.updated_at > BUILD_STATUS_MAX_AGE_MS {
                    r.state = BuildState::Failed;
                    r.error = Some(INTERRUPTED.into());
                    r.updated_at = now;
                    touched = true;
                }
            }
            if touched {
                changed.push(row.id.clone());
            }
            r
        })
        .collect();
    Reconciled {
        rows: next,
        intents,
        changed,
    }
}
