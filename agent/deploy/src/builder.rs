//! Apps › Builder (`builds.builder_tab`): lib/apps/builder.ts `loadBuilder`
//! over lib/build-stats.ts and lib/build-display.ts `buildTimeline`.
//!
//! The builds, the deliveries and the reported builds are the ledger's. The
//! sections that belong to other areas arrive as the host read them and are
//! placed as they are: the manual pins and the image-update status (System ›
//! Updates), the builder snapshot (daedalus-builder-snapshot), the count of
//! refused signatures (Loki), the installation snapshot and GitHub's
//! `/rate_limit` answer.

use serde_json::{Number, Value};

use crate::builds::{iso, BuildState};
use crate::github_app::{public_installation, Snapshot};
use crate::ledger::Delivery;
use crate::ojson::OJson;
use crate::queue::BuildRow;
use crate::views::builder_now;

/// How far back History looks.
pub const HISTORY_DAYS: i64 = 30;
/// The rows History reads at most (`buildsSince`'s limit).
pub const HISTORY_ROWS: i64 = 500;
/// The manual pins that are the build toolchain.
pub const TOOLCHAIN_PINS: [&str; 2] = ["railpack", "build-checks-node"];
/// Failures History lists.
pub const FAILURE_LIMIT: usize = 8;

const ACTIVE: [BuildState; 5] = [
    BuildState::Cloning,
    BuildState::Detecting,
    BuildState::Checking,
    BuildState::Building,
    BuildState::Publishing,
];

/// `PHASE_KEYS`: the names the host may time a phase under, in preference.
fn phase_keys(phase: BuildState) -> &'static [&'static str] {
    match phase {
        BuildState::Cloning => &["cloning", "clone"],
        BuildState::Detecting => &["detecting", "detect", "prepare"],
        BuildState::Checking => &["checking", "checks", "check"],
        BuildState::Building => &["building", "build"],
        BuildState::Publishing => &["publishing", "publish", "push"],
        _ => &[],
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepStatus {
    Pending,
    Running,
    Done,
    Failed,
    Skipped,
}

/// One phase of a build's timeline.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub phase: String,
    pub ms: Option<f64>,
    pub status: StepStatus,
}

/// `buildTimeline`: the phases in order with their timings, then whatever
/// the host timed under names this does not know (in the map's order).
pub fn timeline(state: BuildState, timings: &serde_json::Map<String, Value>) -> Vec<Step> {
    let mut used = Vec::new();
    let mut steps: Vec<Step> = ACTIVE
        .iter()
        .map(|&phase| {
            let key = phase_keys(phase).iter().find(|k| timings.contains_key(**k));
            if let Some(k) = key {
                used.push(*k);
            }
            Step {
                phase: phase.word().to_owned(),
                ms: key.and_then(|k| timings[*k].as_f64()),
                status: if key.is_some() {
                    StepStatus::Done
                } else {
                    StepStatus::Pending
                },
            }
        })
        .collect();
    let first_untimed = steps.iter().position(|s| s.ms.is_none());
    if let Some(current) = steps.iter().position(|s| s.phase == state.word()) {
        steps[current].status = StepStatus::Running;
    } else if state == BuildState::Failed && first_untimed.is_some() {
        steps[first_untimed.unwrap_or_default()].status = StepStatus::Failed;
    } else if state == BuildState::Succeeded {
        for s in steps.iter_mut().filter(|s| s.ms.is_none()) {
            s.status = StepStatus::Skipped;
        }
    }
    for (k, v) in timings {
        if !used.contains(&k.as_str()) {
            steps.push(Step {
                phase: k.clone(),
                ms: v.as_f64(),
                status: StepStatus::Done,
            });
        }
    }
    steps
}

/// `median`.
pub fn median(values: &[f64]) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    let mut s = values.to_vec();
    s.sort_by(f64::total_cmp);
    let mid = s.len() / 2;
    Some(if s.len() % 2 == 1 {
        s[mid]
    } else {
        (s[mid - 1] + s[mid]) / 2.0
    })
}

fn rate(ok: usize, bad: usize) -> Option<f64> {
    (ok + bad > 0).then(|| ok as f64 / (ok + bad) as f64)
}

fn took_ms(r: &BuildRow) -> Option<f64> {
    let ms = r.updated_at - r.started_at?;
    (ms >= 0).then_some(ms as f64)
}

/// `firstLine`: the first non-blank line, trimmed.
pub fn first_line(text: Option<&str>) -> Option<String> {
    text.unwrap_or_default()
        .split('\n')
        .map(crate::js::trim)
        .find(|l| !l.is_empty())
        .map(str::to_owned)
}

fn failed_phase(r: &BuildRow) -> String {
    if BuildState::parse(&r.phase).is_some_and(BuildState::is_active) {
        return r.phase.clone();
    }
    timeline(r.state, &r.timings)
        .into_iter()
        .find(|s| s.status == StepStatus::Failed)
        .map_or_else(
            || {
                if r.phase.is_empty() {
                    "unknown".to_owned()
                } else {
                    r.phase.clone()
                }
            },
            |s| s.phase,
        )
}

/// A number as `JSON.stringify` writes it: whole values without a fraction.
pub fn num(f: f64) -> OJson {
    if f.fract() == 0.0 && f.abs() < 9e15 {
        OJson::int(f as i64)
    } else {
        Number::from_f64(f).map_or(OJson::Null, OJson::Number)
    }
}

fn opt_num(f: Option<f64>) -> OJson {
    f.map_or(OJson::Null, num)
}

/// `buildStats`, without History's `days`. `rows` newest first, as the
/// ledger's [`crate::ledger::Ledger::builds_since`] gives them.
pub fn build_stats(rows: &[BuildRow], failure_limit: usize) -> Vec<(&'static str, OJson)> {
    let mut by_app: Vec<(&str, Vec<&BuildRow>)> = Vec::new();
    for r in rows {
        match by_app.iter_mut().find(|(a, _)| *a == r.app) {
            Some((_, rs)) => rs.push(r),
            None => by_app.push((&r.app, vec![r])),
        }
    }
    let mut apps: Vec<(&str, usize, OJson)> = by_app
        .iter()
        .map(|(app, rs)| {
            let ok: Vec<&&BuildRow> = rs
                .iter()
                .filter(|r| r.state == BuildState::Succeeded)
                .collect();
            let failed = rs.iter().filter(|r| r.state == BuildState::Failed).count();
            let took: Vec<f64> = ok.iter().filter_map(|r| took_ms(r)).collect();
            let last = rs
                .iter()
                .map(|r| iso(r.created_at))
                .max()
                .unwrap_or_default();
            let o = OJson::obj(vec![
                ("app", OJson::str(*app)),
                ("total", OJson::int(rs.len() as i64)),
                ("succeeded", OJson::int(ok.len() as i64)),
                ("failed", OJson::int(failed as i64)),
                ("successRate", opt_num(rate(ok.len(), failed))),
                ("medianMs", opt_num(median(&took))),
                ("lastAt", OJson::str(last)),
            ]);
            (*app, rs.len(), o)
        })
        .collect();
    apps.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));

    let mut per_stage: Vec<(String, Vec<f64>)> = Vec::new();
    for r in rows {
        let died = (r.state == BuildState::Failed).then(|| failed_phase(r));
        for s in timeline(r.state, &r.timings) {
            let Some(ms) = s.ms else { continue };
            if s.status != StepStatus::Done || died.as_deref() == Some(s.phase.as_str()) {
                continue;
            }
            match per_stage.iter_mut().find(|(p, _)| *p == s.phase) {
                Some((_, v)) => v.push(ms),
                None => per_stage.push((s.phase, vec![ms])),
            }
        }
    }
    let stages = ACTIVE
        .iter()
        .map(|p| {
            let ms = per_stage
                .iter()
                .find(|(q, _)| q == p.word())
                .map(|(_, v)| v.as_slice())
                .unwrap_or_default();
            OJson::obj(vec![
                ("phase", OJson::str(p.word())),
                ("medianMs", opt_num(median(ms))),
                ("count", OJson::int(ms.len() as i64)),
            ])
        })
        .collect();

    let mut failed_rows: Vec<&BuildRow> = rows
        .iter()
        .filter(|r| r.state == BuildState::Failed)
        .collect();
    // Stable, as Array.prototype.sort is: equal times keep the ledger's order.
    failed_rows.sort_by_key(|r| std::cmp::Reverse(r.created_at));
    let failures = failed_rows
        .iter()
        .take(failure_limit)
        .map(|r| {
            OJson::obj(vec![
                ("id", OJson::str(&r.id)),
                ("app", OJson::str(&r.app)),
                ("sha", OJson::str(&r.sha)),
                ("at", OJson::str(iso(r.updated_at))),
                ("phase", OJson::str(failed_phase(r))),
                (
                    "error",
                    OJson::opt_str(first_line(r.error.as_deref()).as_deref()),
                ),
            ])
        })
        .collect();

    let ok: Vec<&BuildRow> = rows
        .iter()
        .filter(|r| r.state == BuildState::Succeeded)
        .collect();
    let failed = rows
        .iter()
        .filter(|r| r.state == BuildState::Failed)
        .count();
    let took: Vec<f64> = ok.iter().filter_map(|r| took_ms(r)).collect();
    vec![
        ("total", OJson::int(rows.len() as i64)),
        ("succeeded", OJson::int(ok.len() as i64)),
        ("failed", OJson::int(failed as i64)),
        ("successRate", opt_num(rate(ok.len(), failed))),
        ("medianMs", opt_num(median(&took))),
        (
            "apps",
            OJson::Array(apps.into_iter().map(|a| a.2).collect()),
        ),
        ("stages", OJson::Array(stages)),
        ("failures", OJson::Array(failures)),
    ]
}

/// `loadGithub`'s `rateLimit`: the core budget from GitHub's `/rate_limit`.
pub fn rate_limit(status: Option<u16>, body: Option<&Value>) -> OJson {
    let core = match (status, body) {
        (Some(200), Some(b)) => b.pointer("/resources/core"),
        _ => None,
    };
    let Some(core) = core.and_then(Value::as_object) else {
        return OJson::Null;
    };
    let (Some(limit), Some(remaining)) = (core.get("limit"), core.get("remaining")) else {
        return OJson::Null;
    };
    let reset_at = core
        .get("reset")
        .and_then(Value::as_f64)
        .map_or_else(String::new, |r| iso((r * 1000.0) as i64));
    OJson::obj(vec![
        ("limit", OJson::from(limit)),
        ("remaining", OJson::from(remaining)),
        ("resetAt", OJson::str(reset_at)),
    ])
}

/// A delivery as the tab lists it.
pub fn delivery(d: &Delivery) -> OJson {
    OJson::obj(vec![
        ("id", OJson::str(&d.id)),
        ("event", OJson::str(&d.event)),
        ("action", OJson::opt_str(d.action.as_deref())),
        ("outcome", OJson::str(&d.outcome)),
        ("receivedAt", OJson::str(iso(d.received_at))),
    ])
}

/// `ReportedBuild`.
pub fn reported(r: &BuildRow) -> OJson {
    let id = |n: Option<i64>| n.map_or(OJson::Null, OJson::int);
    OJson::obj(vec![
        ("id", OJson::str(&r.id)),
        ("app", OJson::str(&r.app)),
        ("sha", OJson::str(&r.sha)),
        ("state", OJson::str(r.state.word())),
        ("checkRunId", id(r.check_run_id)),
        ("deploymentId", id(r.deployment_id)),
        ("reported", OJson::Bool(r.reported)),
        ("createdAt", OJson::str(iso(r.created_at))),
    ])
}

/// Everything the tab is drawn from.
pub struct BuilderFacts<'a> {
    /// The registry's app names.
    pub apps: Vec<String>,
    /// [`crate::ledger::Ledger::live_builds`].
    pub live: &'a [BuildRow],
    /// [`crate::ledger::Ledger::builds_since`] over [`HISTORY_DAYS`].
    pub history: &'a [BuildRow],
    /// System › Updates' manual rows, every one (`manualRows`).
    pub manual_rows: &'a [OJson],
    /// `readImageUpdateStatus`.
    pub image_status: OJson,
    /// `readBuilderFacts`.
    pub machinery: OJson,
    /// `None` while the controller owns the count of refused signatures
    /// (`logState: pending`); else Loki's answer, `None` inside when it did
    /// not answer.
    pub rejected_24h: Option<Option<f64>>,
    pub deliveries: &'a [Delivery],
    pub installation: &'a Snapshot,
    /// GitHub's `/rate_limit`, as the App: the status (None when nothing
    /// answered) and the body.
    pub rate_limit: (Option<u16>, Option<&'a Value>),
    /// [`crate::ledger::Ledger::reported_builds`] (10).
    pub reported: &'a [BuildRow],
}

/// `loadBuilder`.
pub fn builder_tab(f: BuilderFacts<'_>) -> OJson {
    let mut history = build_stats(f.history, FAILURE_LIMIT);
    history.push(("days", OJson::int(HISTORY_DAYS)));
    let rows = f
        .manual_rows
        .iter()
        .filter(|r| {
            matches!(r.get("container"), Some(OJson::String(c)) if TOOLCHAIN_PINS.contains(&c.as_str()))
        })
        .cloned()
        .collect();
    let installation = public_installation(f.installation).map_or(OJson::Null, |p| {
        serde_json::from_str(&serde_json::to_string(&p).unwrap_or_default()).unwrap_or(OJson::Null)
    });
    let github = OJson::obj(vec![
        (
            "deliveries",
            OJson::Array(f.deliveries.iter().map(delivery).collect()),
        ),
        ("rejected24h", opt_num(f.rejected_24h.flatten())),
        ("installation", installation),
        ("rateLimit", rate_limit(f.rate_limit.0, f.rate_limit.1)),
        (
            "reported",
            OJson::Array(f.reported.iter().map(reported).collect()),
        ),
    ]);
    let mut out = Vec::new();
    if f.rejected_24h.is_none() {
        out.push(("logState", OJson::str("pending")));
    }
    out.extend([
        ("now", builder_now(f.live)),
        ("history", OJson::obj(history)),
        (
            "toolchain",
            OJson::obj(vec![
                ("rows", OJson::Array(rows)),
                ("status", f.image_status),
                (
                    "apps",
                    OJson::Array(f.apps.iter().map(OJson::str).collect()),
                ),
            ]),
        ),
        ("machinery", f.machinery),
        ("github", github),
    ]);
    OJson::obj(out)
}
