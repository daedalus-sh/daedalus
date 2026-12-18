//! The Actions tabs as Node assembles them (`app/src/modules/actions/data/
//! {runs,workflows,minutes}.ts`), from one collection the feed reader makes
//! with its read-only `actions` grant (`edge/src/feed/live/actions.rs`).
//!
//! The collection is the projected pages of `super::Request::project`, per
//! watched repository, in the host's order (`knownRepos`). Nothing here reads
//! GitHub. Two things are not Node's: no read here is anonymous, so the runs
//! tab's `budget` (Node's own count of anonymous calls) is not assembled; and
//! no workflow file is read, because the grant carries no `contents`.
use super::minutes::{self, Kind, Repository};
use super::Binding;
use chrono::DateTime;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub const WINDOW_DAYS: i64 = 30;
const DAY_MS: i64 = 86_400_000;

/// How a repository's read went (`Access` in `github.ts`). The reader never
/// reads anonymously, so `public` never occurs here.
pub const ACCESS: [&str; 6] = [
    "app",
    "public",
    "needs-actions",
    "budget",
    "denied",
    "unreachable",
];

/// One run's jobs as the reader read them: the projected page of
/// `Read::Jobs { run, attempt }`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Jobs {
    pub run: u64,
    pub attempt: u32,
    pub page: Value,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RepoAccess {
    pub runs: String,
    pub workflows: String,
}

/// One watched repository's collection (`RepoActions` in `collect.ts`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct RepoActions {
    /// `owner/name`.
    pub full_name: String,
    pub kind: Kind,
    pub access: RepoAccess,
    /// The projected runs page, when it was read.
    pub runs: Option<Value>,
    /// The projected workflows page, when it was read.
    pub workflows: Option<Value>,
    #[serde(default)]
    pub jobs: Vec<Jobs>,
}

/// What the reader answers an Actions request with.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Collection {
    pub repos: Vec<RepoActions>,
}

/// A number as JavaScript writes it: an integral one without a fraction,
/// so `223` compares equal to Node's `223` and not to `223.0`.
pub fn js(n: f64) -> Value {
    if n.is_finite() && n.fract() == 0.0 && n.abs() < 9_007_199_254_740_992.0 {
        Value::from(n as i64)
    } else {
        serde_json::Number::from_f64(n).map_or(Value::Null, Value::Number)
    }
}

fn parse_ms(s: &str) -> Option<i64> {
    DateTime::parse_from_rfc3339(s)
        .ok()
        .map(|t| t.timestamp_millis())
}

/// `Date.parse` for a sort: NaN sorts as neither before nor after.
fn ms_or_nan(s: &str) -> f64 {
    parse_ms(s).map_or(f64::NAN, |t| t as f64)
}

/// A projected run, borrowed.
struct Run<'a>(&'a Value);
impl<'a> Run<'a> {
    fn s(&self, k: &str) -> Option<&'a str> {
        self.0.get(k).and_then(Value::as_str)
    }
    fn id(&self) -> u64 {
        self.0["id"].as_u64().unwrap_or(0)
    }
    fn status(&self) -> &'a str {
        self.s("status").unwrap_or("queued")
    }
    fn conclusion(&self) -> Option<&'a str> {
        self.s("conclusion")
    }
    fn failed(&self) -> bool {
        matches!(self.conclusion(), Some("failure" | "timed_out"))
    }
    fn completed(&self) -> bool {
        self.status() == "completed"
    }
    fn created(&self) -> &'a str {
        self.s("createdAt").unwrap_or("")
    }
    /// `runSeconds(run, now)`.
    fn seconds(&self, now: i64) -> Option<f64> {
        let start = parse_ms(self.s("startedAt").unwrap_or(self.created()))?;
        let end = if self.completed() {
            match parse_ms(self.s("updatedAt").unwrap_or("")) {
                Some(t) => t,
                // `Math.max(0, NaN)` is NaN, which `percentile` keeps.
                None => return Some(f64::NAN),
            }
        } else {
            now
        };
        Some(((end - start) as f64 / 1000.0).max(0.0))
    }
}

/// `percentile(values, p)`.
fn percentile(values: &[f64], p: f64) -> Value {
    if values.is_empty() {
        return Value::Null;
    }
    let mut sorted = values.to_vec();
    // `(a, b) => a - b` leaves a NaN where the sort put it; there are none
    // from a well-formed page.
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let i = ((p / 100.0 * sorted.len() as f64).ceil() as i64 - 1).clamp(0, sorted.len() as i64 - 1)
        as usize;
    js(sorted[i])
}

/// `runsOnOf(labels)`: (os, hosted, label).
pub fn runs_on(labels: &[&str]) -> (&'static str, bool, String) {
    let lower: Vec<String> = labels.iter().map(|l| l.to_lowercase()).collect();
    let hosted = !lower.iter().any(|l| l == "self-hosted");
    let os = if lower
        .iter()
        .any(|l| l.starts_with("ubuntu") || l == "linux")
    {
        "linux"
    } else if lower.iter().any(|l| l.starts_with("windows")) {
        "windows"
    } else if lower.iter().any(|l| l.starts_with("macos")) {
        "macos"
    } else {
        "unknown"
    };
    let label = lower
        .iter()
        .find(|l| l.starts_with("ubuntu") || l.starts_with("windows") || l.starts_with("macos"))
        .cloned()
        .or_else(|| {
            labels
                .iter()
                .find(|l| l.to_lowercase() != "self-hosted")
                .map(|l| (*l).to_owned())
        })
        .or_else(|| labels.first().map(|l| (*l).to_owned()))
        .unwrap_or_default();
    (os, hosted, label)
}

fn short(full: &str) -> &str {
    full.split_once('/').map_or(full, |(_, n)| n)
}

fn kind_word(k: Kind) -> Value {
    serde_json::to_value(k).unwrap_or(Value::Null)
}

impl RepoActions {
    fn run_rows(&self) -> &[Value] {
        self.runs
            .as_ref()
            .and_then(|p| p["workflow_runs"].as_array())
            .map_or(&[], Vec::as_slice)
    }
    fn total(&self) -> u64 {
        self.runs
            .as_ref()
            .and_then(|p| p["total_count"].as_u64())
            .unwrap_or(0)
    }
    /// The jobs read for run `id` (`repo.jobs.get(r.id)`).
    fn jobs_of(&self, run: &Run<'_>) -> Option<&[Value]> {
        let attempt = run.0["attempt"].as_u64().unwrap_or(1);
        self.jobs
            .iter()
            .find(|j| j.run == run.id() && u64::from(j.attempt) == attempt)
            .and_then(|j| j.page["jobs"].as_array())
            .map(Vec::as_slice)
    }
    fn readable(&self) -> bool {
        matches!(self.access.runs.as_str(), "app" | "public")
    }
    fn url(&self) -> String {
        format!("https://github.com/{}", self.full_name)
    }
}

fn labels(job: &Value) -> Vec<&str> {
    job["labels"]
        .as_array()
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default()
}

/// `ranOn(jobs)`.
fn ran_on(jobs: Option<&[Value]>) -> Value {
    let mut seen: Vec<String> = Vec::new();
    for j in jobs.unwrap_or(&[]) {
        let (os, hosted, label) = runs_on(&labels(j));
        let word = if hosted {
            label
        } else if os == "unknown" {
            "self-hosted".to_owned()
        } else {
            format!("self-hosted {os}")
        };
        if !seen.contains(&word) {
            seen.push(word);
        }
    }
    json!(seen)
}

/// `failedOf(jobs)`.
fn failed_of(jobs: Option<&[Value]>) -> Value {
    jobs.unwrap_or(&[])
        .iter()
        .find(|j| matches!(j["conclusion"].as_str(), Some("failure" | "timed_out")))
        .map_or(
            Value::Null,
            |j| json!({"job": j["name"], "step": j["failedStep"], "url": j["url"]}),
        )
}

/// `rowOf(run, repo, now)`.
fn row(run: &Run<'_>, repo: &RepoActions, now: i64) -> Value {
    let jobs = repo.jobs_of(run);
    let sha = run.s("sha").unwrap_or("");
    json!({
        "id": run.0["id"],
        "repo": short(&repo.full_name),
        "repoKind": kind_word(repo.kind),
        "workflow": run.0["workflow"],
        "branch": run.0["branch"],
        "event": run.0["event"],
        "status": run.status(),
        "conclusion": run.0["conclusion"],
        "actor": run.0["actor"],
        "sha7": sha.chars().take(7).collect::<String>(),
        "seconds": run.seconds(now).map_or(Value::Null, js),
        "createdAt": run.0["createdAt"],
        "url": run.0["url"],
        "ranOn": ran_on(jobs),
        "failed": failed_of(jobs),
    })
}

fn seconds_of<'a>(runs: impl Iterator<Item = &'a Run<'a>>, now: i64) -> Vec<f64> {
    runs.filter_map(|r| r.seconds(now)).collect()
}

/// `dayBuckets(runs, WINDOW_DAYS, now)`.
fn day_buckets(runs: &[Run<'_>], now: i64) -> Value {
    let start = now.div_euclid(DAY_MS) * DAY_MS - (WINDOW_DAYS - 1) * DAY_MS;
    let mut out: Vec<(String, u64, u64)> = (0..WINDOW_DAYS)
        .map(|i| {
            let d = DateTime::from_timestamp_millis(start + i * DAY_MS)
                .map(|d| d.date_naive())
                .unwrap_or_default();
            use chrono::Datelike;
            (format!("{}/{}", d.month(), d.day()), 0, 0)
        })
        .collect();
    for r in runs {
        let Some(t) = parse_ms(r.created()) else {
            continue;
        };
        let i = (t - start).div_euclid(DAY_MS);
        let Some(b) = usize::try_from(i).ok().and_then(|i| out.get_mut(i)) else {
            continue;
        };
        b.1 += 1;
        if r.failed() {
            b.2 += 1;
        }
    }
    json!(out
        .into_iter()
        .map(|(label, value, failed)| json!({"label": label, "value": value, "failed": failed}))
        .collect::<Vec<_>>())
}

/// `assembleRuns(repos, now)` without `budget`.
pub fn runs(repos: &[RepoActions], now: i64) -> Value {
    let mut all: Vec<(Run<'_>, &RepoActions)> = repos
        .iter()
        .flat_map(|repo| repo.run_rows().iter().map(move |r| (Run(r), repo)))
        .collect();
    // `Date.parse(b) - Date.parse(a)`, stable: equal or unparseable keep order.
    all.sort_by(|(a, _), (b, _)| {
        let d = ms_or_nan(b.created()) - ms_or_nan(a.created());
        d.partial_cmp(&0.0).unwrap_or(std::cmp::Ordering::Equal)
    });
    let runs: Vec<&Run<'_>> = all.iter().map(|(r, _)| r).collect();
    let done: Vec<&Run<'_>> = runs.iter().copied().filter(|r| r.completed()).collect();
    let count = |f: &dyn Fn(&Run<'_>) -> bool| runs.iter().filter(|r| f(r)).count();
    let rows = |xs: &mut dyn Iterator<Item = &(Run<'_>, &RepoActions)>| -> Vec<Value> {
        xs.map(|(r, repo)| row(r, repo, now)).collect()
    };

    let mut workflows: Vec<(String, Vec<&Run<'_>>)> = Vec::new();
    let mut events: Vec<(String, u64)> = Vec::new();
    for r in &runs {
        let repo = r.s("repo").unwrap_or("");
        let key = format!(
            "{} · {}",
            repo.split('/').nth(1).unwrap_or(repo),
            r.s("workflow").unwrap_or("")
        );
        match workflows.iter_mut().find(|(k, _)| *k == key) {
            Some((_, v)) => v.push(r),
            None => workflows.push((key, vec![r])),
        }
        let event = r.s("event").unwrap_or("").to_owned();
        match events.iter_mut().find(|(k, _)| *k == event) {
            Some((_, n)) => *n += 1,
            None => events.push((event, 1)),
        }
    }
    let mut by_workflow: Vec<Value> = workflows
        .iter()
        .map(|(label, rs)| {
            json!({
                "label": label,
                "runs": rs.len(),
                "failed": rs.iter().filter(|r| r.failed()).count(),
                "p50": percentile(&seconds_of(rs.iter().copied().filter(|r| r.completed()), now), 50.0),
            })
        })
        .collect();
    by_workflow.sort_by_key(|w| std::cmp::Reverse(w["runs"].as_u64()));
    by_workflow.truncate(12);
    events.sort_by_key(|(_, n)| std::cmp::Reverse(*n));

    let mut by_repo: Vec<Value> = repos
        .iter()
        .map(|repo| {
            let rs: Vec<Run<'_>> = repo.run_rows().iter().map(Run).collect();
            json!({
                "repo": short(&repo.full_name),
                "kind": kind_word(repo.kind),
                "url": repo.url(),
                "access": repo.access.runs,
                "runs": rs.len(),
                "failed": rs.iter().filter(|r| r.failed()).count(),
                "total": repo.total(),
                "p50": percentile(&seconds_of(rs.iter().filter(|r| r.completed()), now), 50.0),
            })
        })
        .collect();
    by_repo.sort_by_key(|r| std::cmp::Reverse(r["runs"].as_u64()));

    let all_runs: Vec<Run<'_>> = runs.iter().map(|r| Run(r.0)).collect();
    json!({
        "windowDays": WINDOW_DAYS,
        "totals": {
            "runs": runs.len(),
            "ok": count(&|r| r.conclusion() == Some("success")),
            "failed": count(&|r| r.failed()),
            "cancelled": count(&|r| r.conclusion() == Some("cancelled")),
            "running": count(&|r| r.status() == "in_progress"),
            "queued": count(&|r| matches!(r.status(), "queued" | "waiting" | "pending")),
            "p50": percentile(&seconds_of(done.iter().copied(), now), 50.0),
            "p95": percentile(&seconds_of(done.iter().copied(), now), 95.0),
            "readable": repos.iter().filter(|r| r.readable()).count(),
            "watched": repos.len(),
        },
        "running": rows(&mut all.iter().filter(|(r, _)| !r.completed())),
        "recent": rows(&mut all.iter().take(40)),
        "failures": rows(&mut all.iter().filter(|(r, _)| r.failed()).take(12)),
        "days": day_buckets(&all_runs, now),
        "byRepo": by_repo,
        "byWorkflow": by_workflow,
        "byEvent": events.into_iter().map(|(label, value)| json!({"label": label, "value": value})).collect::<Vec<_>>(),
        "unreadable": repos.iter().filter(|r| !r.readable())
            .map(|r| json!({"repo": short(&r.full_name), "url": r.url(), "access": r.access.runs}))
            .collect::<Vec<_>>(),
        "publicRepos": repos.iter().filter(|r| r.access.runs == "public").count(),
    })
}

/// `assembleWorkflows(repos)` with no workflow file: every row's file
/// fields are those of a workflow whose file was not read.
pub fn workflows(repos: &[RepoActions]) -> Value {
    let mut count = 0_u64;
    let out: Vec<Value> = repos
        .iter()
        .map(|r| {
            let runs: Vec<Run<'_>> = r.run_rows().iter().map(Run).collect();
            let listed = r
                .workflows
                .as_ref()
                .and_then(|p| p["workflows"].as_array())
                .map_or(&[][..], Vec::as_slice);
            let rows: Vec<Value> = listed
                .iter()
                .map(|w| {
                    count += 1;
                    let id = w["id"].as_u64().map(|n| n.to_string()).unwrap_or_default();
                    let name = w["name"].as_str().unwrap_or("");
                    let mine: Vec<&Run<'_>> = runs
                        .iter()
                        .filter(|x| {
                            x.0["workflowId"].as_u64().map(|n| n.to_string()).as_deref()
                                == Some(id.as_str())
                                || x.s("workflow") == Some(name)
                        })
                        .collect();
                    let last = mine.first().map_or(Value::Null, |l| {
                        json!({"at": l.0["createdAt"], "conclusion": l.0["conclusion"], "status": l.status(), "url": l.0["url"]})
                    });
                    json!({
                        "id": id,
                        "name": name,
                        "path": w["path"],
                        "url": w["url"],
                        "state": w["state"],
                        "triggers": [],
                        "schedules": [],
                        "runsOn": [],
                        "uses": [],
                        "jobs": 0,
                        "runs": mine.len(),
                        "failed": mine.iter().filter(|x| x.failed()).count(),
                        // Completed runs only, so the clock does not enter.
                        "p50": percentile(&seconds_of(mine.iter().copied().filter(|x| x.completed()), 0), 50.0),
                        "lastRun": last,
                    })
                })
                .collect();
            json!({
                "repo": short(&r.full_name),
                "kind": kind_word(r.kind),
                "url": r.url(),
                "workflows": rows,
            })
        })
        .collect();
    json!({
        "repos": out,
        "totals": {
            "workflows": count,
            "scheduled": 0, "dispatchable": 0, "onPush": 0, "onPullRequest": 0,
            "images": {"linux": 0, "windows": 0, "macos": 0, "unknown": 0},
            "selfHosted": 0,
            "actions": [],
        },
    })
}

/// `assembleMinutes(repos, now)`, through `minutes::assemble`: a repository
/// whose runs were not readable has no runs page.
pub fn minutes(repos: &[RepoActions], now: i64) -> Option<Value> {
    let jobs: Vec<BTreeMap<(u64, u32), Value>> = repos
        .iter()
        .map(|r| {
            r.jobs
                .iter()
                .map(|j| ((j.run, j.attempt), j.page.clone()))
                .collect()
        })
        .collect();
    let list: Vec<Repository<'_>> = repos
        .iter()
        .zip(&jobs)
        .map(|(r, jobs)| Repository {
            // Only shape-checked by `assemble`: a name, an id, a generation.
            binding: Binding {
                repo: &r.full_name,
                installation: 1,
                generation: 1,
            },
            kind: r.kind,
            runs: r.runs.as_ref().filter(|_| r.readable()),
            jobs,
        })
        .collect();
    minutes::assemble(&list, now)
}

#[cfg(test)]
mod tests;
