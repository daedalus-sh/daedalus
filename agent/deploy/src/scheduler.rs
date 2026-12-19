//! The one build scheduler (app/src/core/builds/{scheduler,dispatch}.ts):
//! each tick reads the host's status and folds it into the running row,
//! fails what can no longer finish, cancels what can never build, and hands
//! the next queued build to the host when nothing is in flight.
//!
//! The decisions are here; every effect is `BuildHost`'s. The ledger's
//! claim is the only way out of `queued`, so a second scheduler, or a tick
//! racing this one, cannot start the same row twice; and a build that was
//! running when the box restarted is found by its durable id (an active row,
//! or the host's status file naming it) and settled before another is
//! claimed, because any active row holds the queue.
use crate::builds::{
    build_request, read_build_facts, BuildRequest, BuildState, BuildStatus, Publish, RequestInput,
    BUILD_STATUS_MAX_AGE_MS,
};
use crate::dispatch::{plan_dispatch, AppBuildFacts};
use crate::ledger::{Ledger, NewBuild, Source, StatusPatch};
use crate::queue::{
    apply_status, enqueue_skip, host_overrides_verdict, reconcile, BuildRow, EnqueueIntent,
    SkipReason,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

/// Tick cadence while a build is dispatched or running.
pub const ACTIVE_TICK_MS: i64 = 3_000;
/// Tick cadence otherwise.
pub const IDLE_TICK_MS: i64 = 30_000;
/// A tick or sweep still running after this is presumed hung.
pub const TICK_TIMEOUT_MS: i64 = 5 * 60_000;
pub const FIRST_SWEEP_MS: i64 = 60_000;
pub const SWEEP_EVERY_MS: i64 = 60 * 60_000;
pub const SWEEP_JITTER_MIN_MS: i64 = 30_000;
pub const SWEEP_JITTER_SPAN_MS: i64 = 60_000;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Dispatched {
    pub id: String,
    pub run: String,
    pub at: i64,
}

/// The scheduler's memory between ticks. Plain data; losing it (a restart)
/// costs at most one detection write and one late `interrupted`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SchedulerState {
    pub started_at: i64,
    pub last_tick_at: i64,
    pub active: bool,
    pub busy: Option<i64>,
    pub sweeping: Option<i64>,
    pub next_sweep_at: i64,
    pub dispatched: Option<Dispatched>,
    pub seen_status: Option<String>,
    pub detected_seen: Option<(String, String)>,
    pub github_backoff_until: i64,
}

impl SchedulerState {
    pub fn fresh(now: i64) -> Self {
        Self {
            started_at: now,
            last_tick_at: 0,
            active: false,
            busy: None,
            sweeping: None,
            next_sweep_at: now + FIRST_SWEEP_MS,
            dispatched: None,
            seen_status: None,
            detected_seen: None,
            github_backoff_until: 0,
        }
    }
}

/// What the 3-second beat does now.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Beat {
    pub sweep: bool,
    pub tick: bool,
}

/// The beat's decision: sweep when due and none is running; tick unless one
/// is running, and when idle only once per IDLE_TICK_MS (a second's slack,
/// since timers fire late, never early).
pub fn beat(state: &SchedulerState, now: i64) -> Beat {
    let sweep =
        now >= state.next_sweep_at && state.sweeping.is_none_or(|s| now - s >= TICK_TIMEOUT_MS);
    let busy = state.busy.is_some_and(|b| now - b < TICK_TIMEOUT_MS);
    let tick = !busy && (state.active || now - state.last_tick_at >= IDLE_TICK_MS - 1_000);
    Beat { sweep, tick }
}

/// When the next sweep is due; `jitter` in [0, 1) is the caller's.
pub fn next_sweep_at(now: i64, jitter: f64) -> i64 {
    now + SWEEP_EVERY_MS + SWEEP_JITTER_MIN_MS + (jitter * SWEEP_JITTER_SPAN_MS as f64) as i64
}

/// What the host's status file holds now.
#[derive(Clone, Debug, PartialEq)]
pub struct HostStatus {
    pub status: Option<BuildStatus>,
    pub stale: bool,
    pub error: Option<String>,
}

/// How a started run ended, as the controller holds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Follow {
    Running,
    Ended {
        outcome: String,
        detail: String,
    },
    /// The controller restarted and no longer holds the run.
    Forgotten,
    /// The controller could not answer now.
    Unanswered,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Start {
    Started {
        run: String,
    },
    /// The host explicitly refused before starting.
    NotStarted {
        detail: String,
    },
    /// The call may have reached the host. Never repeat it on timeout.
    Unknown,
}

/// Setup inputs could not be obtained. No row or credential in the log.
#[derive(Clone, Copy, Debug)]
pub struct SetupUnavailable;

/// Every effect a tick has. The root verbs stay fixed (`build`,
/// `build-cancel`); GitHub reporting stays the reporter's.
pub trait BuildHost {
    /// Access the current registry after the queue fold, never a pre-tick
    /// snapshot. Failure is isolated like Node's quietly("setup", ...).
    fn setup_host(&mut self) -> Result<&mut dyn crate::apps::SettleHost, SetupUnavailable>;
    fn read_status(&mut self) -> HostStatus;
    fn follow(&mut self, run: &str) -> Follow;
    /// The root helper's `build` verb, with the request's exact bytes.
    fn start_build(&mut self, request: &BuildRequest) -> Start;
    /// False only on the minter's explicit "not installed".
    fn installed(&mut self) -> bool;
    fn apps(&mut self) -> BTreeMap<String, AppBuildFacts>;
    /// The registry-source entries of the committed apps.json.
    fn buildable_names(&mut self) -> Vec<String>;
    /// The detection's warnings, judged with the app's own row.
    fn warnings(&mut self, app: &str, status: &BuildStatus) -> Option<Value>;
    fn report(&mut self, row: &BuildRow);
    fn forget_icon(&mut self, app: &str);
    fn log(&mut self, key: &str, message: &str);
}

/// The sweep and a superseded build's tip share the same skip rules.
pub(crate) fn skip_reason(
    ledger: &Ledger,
    intent: &EnqueueIntent,
) -> Result<Option<SkipReason>, rusqlite::Error> {
    let mut rows = ledger.active_builds()?;
    rows.extend(ledger.queued_builds()?);
    rows.extend(ledger.latest_succeeded(&intent.app_id, intent.lane, intent.publish)?);
    rows.extend(ledger.builds_of_sha(&intent.app_id, intent.lane, intent.publish, &intent.sha)?);
    Ok(enqueue_skip(&rows, intent, false).map(|skip| skip.reason))
}

pub fn enqueue_checked(
    ledger: &mut Ledger,
    intent: &EnqueueIntent,
    now: i64,
    id: String,
) -> Result<Result<(), SkipReason>, rusqlite::Error> {
    if let Some(reason) = skip_reason(ledger, intent)? {
        return Ok(Err(reason));
    }
    let q = ledger.insert_or_supersede_queued(
        &NewBuild {
            id,
            intent: intent.clone(),
        },
        now,
    )?;
    Ok(if q.already_queued {
        Err(SkipReason::AlreadyQueued)
    } else {
        Ok(())
    })
}

fn status_key(s: &BuildStatus) -> String {
    format!("{} {} {} {}", s.id, s.state.word(), s.phase, s.updated_at)
}

fn moved(a: &BuildRow, b: &BuildRow) -> bool {
    a.state != b.state
        || a.phase != b.phase
        || a.error != b.error
        || a.resolved_strategy != b.resolved_strategy
        || a.digest != b.digest
        || a.image_ref != b.image_ref
        || a.size_bytes != b.size_bytes
        || a.started_at != b.started_at
        || a.updated_at != b.updated_at
}

/// One tick. Returns whether something is in flight, which sets the next
/// tick's cadence. `mint` makes ids for builds the tick queues.
pub fn run_tick(
    host: &mut dyn BuildHost,
    ledger: &mut Ledger,
    state: &mut SchedulerState,
    now: i64,
    mint: &mut dyn FnMut() -> String,
) -> Result<bool, rusqlite::Error> {
    // (a) the host's word
    let read = host.read_status();
    if let Some(e) = &read.error {
        host.log("status-decode", &format!("build status unreadable: {e}"));
    }
    let mut status = read.status.clone();
    let pending = ledger.pending_dispatch()?;
    if let Some((id, at, run)) = &pending {
        let row = ledger
            .get_build(id)?
            .ok_or(rusqlite::Error::QueryReturnedNoRows)?;
        if status
            .as_ref()
            .is_some_and(|s| s.id == *id && (s.app != row.app || s.sha != row.sha))
        {
            host.log("status-identity", "host build identity mismatch");
            status = None;
        }
        if state.dispatched.is_none() && row.state.is_active() {
            state.dispatched = run.as_ref().map(|run| Dispatched {
                id: id.clone(),
                at: *at,
                run: run.clone(),
            });
        }
    }
    if status.as_ref().map(|s| &s.id) == state.dispatched.as_ref().map(|d| &d.id)
        && status.is_some()
    {
        state.dispatched = None;
    }
    settle_dispatched(host, ledger, state, status.as_ref(), now)?;
    let rows = rows_to_fold(ledger, state, status.as_ref())?;

    // (b) reconcile, and write what moved
    let rec = reconcile(&rows, status.as_ref(), now);
    let mut superseded_here = BTreeSet::new();
    for (before, after) in rows.iter().zip(rec.rows.iter()) {
        if !rec.changed.contains(&before.id)
            || after.state == BuildState::Queued
            || !moved(before, after)
        {
            continue;
        }
        let Some(row) = fold_row(host, ledger, state, before, after, status.as_ref(), now)? else {
            continue;
        };
        if row.state == BuildState::Superseded && before.state != BuildState::Superseded {
            superseded_here.insert((row.app_id.clone(), row.lane));
        }
        if row.state == BuildState::Succeeded
            && before.state != BuildState::Succeeded
            && row.publish == Publish::Live
        {
            host.forget_icon(&row.app);
        }
        if row.state != before.state || row.phase != before.phase {
            host.report(&row);
        }
    }
    for intent in rec.intents {
        if !superseded_here.contains(&(intent.app_id.clone(), intent.lane)) {
            continue;
        }
        let intent = EnqueueIntent {
            requested_by: crate::builds::Requester::Sweep,
            ..intent
        };
        if enqueue_checked(ledger, &intent, now, mint())?.is_ok() {
            host.log(
                "enqueue-tip",
                &format!(
                    "{}: enqueued the branch tip {} after a superseded build",
                    intent.app,
                    &intent.sha[..7.min(intent.sha.len())]
                ),
            );
        }
    }

    if let Some((id, _, _)) = pending {
        if status
            .as_ref()
            .is_some_and(|s| s.id == id && s.state.is_terminal())
        {
            ledger.finish_dispatch(&id)?;
        }
    }

    // (c) the queue
    let host_busy = status
        .as_ref()
        .is_some_and(|s| !read.stale && !s.state.is_terminal());
    let in_flight = host_busy
        || ledger.pending_dispatch()?.is_some()
        || state.dispatched.is_some()
        || rec.rows.iter().any(|r| r.state.is_active());
    let dispatched = settle_queue(host, ledger, state, now, in_flight)?;
    // (d) The GitHub reporter owns its own rounds in Rust.
    // (e) Even a busy or empty queue takes this step. Its failures must
    // not replay the dispatched build or change the next tick's cadence.
    if host
        .setup_host()
        .and_then(|setup| crate::apps::settle_new_apps(setup, ledger).map_err(|_| SetupUnavailable))
        .is_err()
    {
        host.log("setup", "new app setup unavailable");
    }
    Ok(in_flight || dispatched)
}

fn fail(
    host: &mut dyn BuildHost,
    ledger: &mut Ledger,
    row: &BuildRow,
    state: BuildState,
    error: String,
    now: i64,
) -> Result<(), rusqlite::Error> {
    let patch = StatusPatch {
        state: Some(state),
        phase: Some(state.word().into()),
        error: Some(Some(error)),
        updated_at: Some(now),
        ..Default::default()
    };
    if let Some(written) = ledger.update_from_status(&row.id, &patch, Source::Engine, now)? {
        host.report(&written);
    }
    Ok(())
}

/// A build started and not yet in the status file: when its unit already
/// ended, the row fails with the run's own words.
fn settle_dispatched(
    host: &mut dyn BuildHost,
    ledger: &mut Ledger,
    state: &mut SchedulerState,
    status: Option<&BuildStatus>,
    now: i64,
) -> Result<(), rusqlite::Error> {
    let Some(d) = state.dispatched.clone() else {
        return Ok(());
    };
    if now - d.at >= BUILD_STATUS_MAX_AGE_MS {
        state.dispatched = None;
        return Ok(());
    }
    let (outcome, detail) = match host.follow(&d.run) {
        Follow::Forgotten => {
            state.dispatched = None;
            return Ok(());
        }
        Follow::Unanswered | Follow::Running => return Ok(()),
        Follow::Ended { outcome, detail } => (outcome, detail),
    };
    if status.is_some_and(|s| s.id == d.id) {
        return Ok(());
    }
    state.dispatched = None;
    let Some(row) = ledger.get_build(&d.id)? else {
        return Ok(());
    };
    if !row.state.is_active() {
        return Ok(());
    }
    let why = if detail.is_empty() {
        format!("its unit ended {outcome}")
    } else {
        detail
    };
    fail(
        host,
        ledger,
        &row,
        BuildState::Failed,
        format!("the build did not start: {why}"),
        now,
    )?;
    ledger.finish_dispatch(&d.id)
}

/// The running rows, plus a finished one the status has just answered for.
fn rows_to_fold(
    ledger: &Ledger,
    state: &mut SchedulerState,
    status: Option<&BuildStatus>,
) -> Result<Vec<BuildRow>, rusqlite::Error> {
    let mut rows = ledger.active_builds()?;
    let key = status.map(status_key);
    if let Some(s) = status {
        if key != state.seen_status && !rows.iter().any(|r| r.id == s.id) {
            if let Some(row) = ledger.get_build(&s.id)? {
                if host_overrides_verdict(
                    row.state,
                    row.error.as_deref(),
                    s.state,
                    s.error.as_deref(),
                ) {
                    rows.push(row);
                }
            }
        }
    }
    state.seen_status = key;
    Ok(rows)
}

fn fold_row(
    host: &mut dyn BuildHost,
    ledger: &mut Ledger,
    state: &mut SchedulerState,
    before: &BuildRow,
    after: &BuildRow,
    status: Option<&BuildStatus>,
    now: i64,
) -> Result<Option<BuildRow>, rusqlite::Error> {
    let host_view = apply_status(before, status);
    let heard = host_view.is_some().then_some(status).flatten();
    let view = host_view.as_ref().unwrap_or(before);
    let source = if after.state == view.state && after.error == view.error {
        Source::Host
    } else {
        Source::Engine
    };
    let mut patch = StatusPatch {
        state: Some(after.state),
        phase: Some(after.phase.clone()),
        error: Some(after.error.clone()),
        resolved_strategy: Some(after.resolved_strategy),
        digest: Some(after.digest.clone()),
        image_ref: Some(after.image_ref.clone()),
        size_bytes: Some(after.size_bytes),
        started_at: Some(after.started_at),
        updated_at: Some(after.updated_at),
        ..Default::default()
    };
    let mut seen = None;
    if let Some(s) = heard {
        if let Some(c) = &s.checks {
            patch.checks = Some(c.clone());
        }
        if !s.timings.is_empty() {
            patch.timings = Some(s.timings.clone());
        }
        if let Some(f) = read_build_facts(&s.image, &s.build) {
            patch.facts = Some(f);
        }
        if !s.detected.is_null() {
            let hash = hex(&Sha256::digest(
                serde_json::to_string(&serde_json::json!([s.detected, s.repo])).expect("json"),
            ));
            let known = state
                .detected_seen
                .as_ref()
                .is_some_and(|(id, h)| *id == before.id && *h == hash);
            if !known {
                patch.detected = Some(s.detected.clone());
                patch.warnings = Some(host.warnings(&before.app, s));
                seen = Some((before.id.clone(), hash));
            }
        }
    }
    let written = ledger.update_from_status(&before.id, &patch, source, now)?;
    if written.is_some() && seen.is_some() {
        state.detected_seen = seen;
    }
    Ok(written)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Cancel what cannot build; when nothing is in flight, dispatch the next.
fn settle_queue(
    host: &mut dyn BuildHost,
    ledger: &mut Ledger,
    state: &mut SchedulerState,
    now: i64,
    in_flight: bool,
) -> Result<bool, rusqlite::Error> {
    let queued = ledger.queued_builds()?;
    if queued.is_empty() {
        return Ok(false);
    }
    let installed = host.installed();
    let apps = host.apps();
    let manifest = (!in_flight && installed).then(|| host.buildable_names());
    let plan = plan_dispatch(&queued, &apps, manifest.as_deref(), installed);
    for c in &plan.cancel {
        host.log(
            "cancel",
            &format!(
                "{}: cancelled queued {} ({})",
                c.row.app,
                &c.row.sha[..7.min(c.row.sha.len())],
                c.error
            ),
        );
        fail(
            host,
            ledger,
            &c.row,
            BuildState::Cancelled,
            c.error.clone(),
            now,
        )?;
    }
    for h in &plan.held {
        host.log(&format!("held:{}", h.row.app), &h.reason);
    }
    if in_flight {
        return Ok(false);
    }
    let Some(row) = plan.next else {
        return Ok(false);
    };
    let Some(app) = apps.get(&row.app) else {
        return Ok(false);
    };
    let Some(repo_id) = app.github_repo_id else {
        return Ok(false);
    };
    let request = match build_request(&RequestInput {
        id: &row.id,
        app: &row.app,
        sha: &row.sha,
        repo_id,
        strategy: row.strategy,
        publish: row.publish,
        requested_by: row.requested_by,
        at: now,
        railpack: &app.railpack_env,
    }) {
        Ok(r) => r,
        Err(e) => {
            let words = error_text(&e.to_string());
            fail(
                host,
                ledger,
                &row,
                BuildState::Failed,
                format!("request refused: {words}"),
                now,
            )?;
            return Ok(false);
        }
    };
    let Some(claimed) = ledger.claim_dispatch(&row.id, now)? else {
        return Ok(false);
    };
    match host.start_build(&request) {
        Start::Unknown => {
            host.log(
                "dispatch",
                "build acknowledgement missing; reconcile by build id",
            );
            Ok(true)
        }
        Start::NotStarted { detail } => {
            fail(
                host,
                ledger,
                &claimed,
                BuildState::Failed,
                format!("the build did not start: {detail}"),
                now,
            )?;
            ledger.finish_dispatch(&row.id)?;
            Ok(false)
        }
        Start::Started { run } => {
            ledger.record_start(&row.id, &run)?;
            state.dispatched = Some(Dispatched {
                id: row.id.clone(),
                run,
                at: now,
            });
            host.report(&claimed);
            Ok(true)
        }
    }
}

/// lib/redact.ts `errorText`: the first line, redacted, at most 300 UTF-16
/// units (a cut never splits a character here, where Node's could).
pub fn error_text(raw: &str) -> String {
    let first = raw.split('\n').next().unwrap_or("");
    let red = daedalus_redact::redact(first);
    let mut out = String::new();
    let mut units = 0;
    for c in red.chars() {
        units += c.len_utf16();
        if units > 300 {
            break;
        }
        out.push(c);
    }
    out
}

const DAY_MS: i64 = 24 * 60 * 60_000;
/// How long a webhook delivery is kept.
pub const DELIVERY_RETENTION_MS: i64 = 7 * DAY_MS;
/// How long a finished build keeps its detail.
pub const BUILD_DETAIL_RETENTION_MS: i64 = 30 * DAY_MS;
/// How long a deploy is kept.
pub const DEPLOYMENT_RETENTION_MS: i64 = 365 * DAY_MS;

/// The sweep's two retention steps (core/builds/sweep.ts `runSweep`):
/// deliveries past a week go, then finished builds past a month are
/// slimmed and deploys past a year go. The enroll codes Node prunes in the
/// same step are not the deploy platform's. Each step's failure is the
/// caller's to log and is no reason to skip the next, as `quietly` does.
pub fn retention(
    ledger: &mut Ledger,
    now: i64,
) -> (rusqlite::Result<usize>, rusqlite::Result<(usize, usize)>) {
    let deliveries = ledger.prune_deliveries(now - DELIVERY_RETENTION_MS);
    let rest = ledger
        .slim_finished_builds(now - BUILD_DETAIL_RETENTION_MS)
        .and_then(|s| Ok((s, ledger.prune_deployments(now - DEPLOYMENT_RETENTION_MS)?)));
    (deliveries, rest)
}

/// The sweep's log line for pruned deliveries, when any went.
pub fn pruned_deliveries_log(n: usize) -> Option<String> {
    (n > 0).then(|| format!("[builds] pruned {n} webhook deliveries older than 7 days"))
}
