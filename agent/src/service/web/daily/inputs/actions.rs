//! The Actions tabs as tab inputs (`actions/data/{runs,workflows,minutes}.ts`):
//! the feed reader collects every watched repository's runs, workflows and
//! jobs with the host's read-only Actions grant (`Request::Actions`), and
//! `actions::tabs` assembles each tab as Node does. A reader with no answer
//! is a failed fill, which keeps the app's value.
//!
//! What a tab carries that this does not: the runs tab's `budget` (Node's
//! own count of its anonymous calls; nothing here is anonymous), and the
//! workflows tab's file fields (what each workflow file says), which need
//! `contents` and the grant carries none, so the workflows input owns only
//! the workflow count.
use super::feed;
use anyhow::{Context, Result};
use daedalus_queries::actions::tabs::{self, Collection};
use daedalus_queries::release::wire::Request;
use serde_json::Value;
use std::path::Path;

async fn collection() -> Result<Collection> {
    let reply = feed(&Request::Actions).await?;
    serde_json::from_value(reply).context("not an Actions collection")
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn copy(data: &mut Value, from: &Value, keys: &[&str]) -> Result<()> {
    for key in keys {
        let value = from.get(*key).with_context(|| format!("no {key}"))?;
        data[*key] = value.clone();
    }
    Ok(())
}

pub(super) const RUNS: &[&str] = &[
    "/windowDays",
    "/totals",
    "/running",
    "/recent",
    "/failures",
    "/days",
    "/byRepo",
    "/byWorkflow",
    "/byEvent",
    "/unreadable",
    "/publicRepos",
];

/// `assembleRuns(collect(), now)`, every field but `budget`.
pub(super) async fn runs(data: &mut Value, _socket: &Path) -> Result<()> {
    let c = collection().await?;
    let tab = tabs::runs(&c.repos, now_ms());
    let keys: Vec<&str> = RUNS.iter().map(|p| &p[1..]).collect();
    copy(data, &tab, &keys)
}

pub(super) const MINUTES: &[&str] = &[
    "/windowDays",
    "/month",
    "/allowance",
    "/totals",
    "/byRepo",
    "/byWorkflow",
    "/days",
    "/saving",
    "/multipliers",
];

/// `assembleMinutes(collect(), now)`.
pub(super) async fn minutes(data: &mut Value, _socket: &Path) -> Result<()> {
    let c = collection().await?;
    let tab = tabs::minutes(&c.repos, now_ms()).context("no minutes")?;
    let keys: Vec<&str> = MINUTES.iter().map(|p| &p[1..]).collect();
    copy(data, &tab, &keys)
}

pub(super) const WORKFLOWS: &[&str] = &["/totals/workflows"];

/// `assembleWorkflows(collect())`'s count of workflows: the one figure the
/// tab draws from the workflows list alone.
pub(super) async fn workflows(data: &mut Value, _socket: &Path) -> Result<()> {
    let c = collection().await?;
    let tab = tabs::workflows(&c.repos);
    let count = tab
        .pointer("/totals/workflows")
        .cloned()
        .context("no workflow count")?;
    anyhow::ensure!(data["totals"].is_object(), "no totals");
    data["totals"]["workflows"] = count;
    Ok(())
}
