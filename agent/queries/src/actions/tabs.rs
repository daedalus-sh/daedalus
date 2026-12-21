//! The Actions tabs as Node assembles them (`app/src/modules/actions/data/
//! {runs,workflows,minutes}.ts`), from one collection the feed reader makes
//! with its read-only `actions` grant (`edge/src/feed/live/actions.rs`).
//!
//! The collection is the projected pages of `super::Request::project`, per
//! watched repository, in the host's order (`knownRepos`). Nothing here reads
//! GitHub. No read here is anonymous, so the runs tab's `budget` (Node's own
//! count of anonymous calls) is not assembled. The workflow files are not
//! the reader's read: the grant carries no `contents`. The host reads them
//! with the primary token (`daedalus-agent actions-files`) and publishes
//! their text beside the grant ([`FilesDoc`]); the reader scans them
//! ([`scan::scan_workflow`]) into each repository's `files`.
use super::minutes::{self, Kind, Repository};
use super::Binding;
use chrono::DateTime;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub mod scan;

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
    /// How the workflow directory's read went, when the host read it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files: Option<String>,
}

/// One workflow file as the reader scanned it: `files.get(path)` in
/// `readWorkflows`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scanned {
    pub path: String,
    /// `scanWorkflow(text)`.
    pub file: Value,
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
    /// The workflow files, in the directory's order, when the host
    /// published them. `None`: not published, and the workflows tab is not
    /// assembled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files: Option<Vec<Scanned>>,
}

/// What the reader answers an Actions request with.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Collection {
    pub repos: Vec<RepoActions>,
}

/// One watched repository's self-hosted runners as the reader read them:
/// the projected page of `Read::Runners`, through the same grant, cache and
/// allowance as the collection (`registered` in `runners.ts`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct RepoRunners {
    /// `owner/name`.
    pub full_name: String,
    pub kind: Kind,
    /// `ghRead`'s access for the read.
    pub access: String,
    /// The projected page, when it was read.
    pub runners: Option<Value>,
}

/// What the reader answers a Runners request with, in the host's order.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RunnersCollection {
    pub repos: Vec<RepoRunners>,
}

/// One workflow file's text as the host read it through `contents`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileText {
    pub path: String,
    /// The blob's sha, so the next read fetches only what changed.
    pub sha: String,
    /// `decodeContent(file)`.
    pub text: String,
}

/// One watched repository's workflow directory, as the host read it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct RepoFiles {
    pub full_name: String,
    /// `dir.access`: `app` (a missing directory is a repository with no
    /// workflows), `needs-actions`, `denied` or `unreachable`.
    pub access: String,
    pub files: Vec<FileText>,
}

/// What the host publishes as `actions-files.json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FilesDoc {
    pub version: u32,
    pub repos: Vec<RepoFiles>,
}

/// `readWorkflows`'s `files`: each repository's published files, scanned,
/// with the directory's access. A repository the document does not name
/// keeps `None`, and so does every one when the document is not version 1
/// or names an access `ghRead` never answers.
pub fn with_files(repos: &mut [RepoActions], doc: &FilesDoc) {
    if doc.version != 1 {
        return;
    }
    for r in repos {
        let Some(read) = doc
            .repos
            .iter()
            .find(|d| d.full_name.eq_ignore_ascii_case(&r.full_name))
            .filter(|d| ACCESS.contains(&d.access.as_str()))
        else {
            continue;
        };
        r.access.files = Some(read.access.clone());
        r.files = Some(
            read.files
                .iter()
                .map(|f| Scanned {
                    path: f.path.clone(),
                    file: scan::scan_workflow(&f.text),
                })
                .collect(),
        );
    }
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

/// The Runs tab without `budget`, as the app's `assembleRuns(repos, now)` built
/// it before 6.1.6 (`git show f5ec0709:app/src/modules/actions/data/runs.ts`).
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

/// One row of the tab (`WorkflowRow`): its listing, its file, and how its
/// runs in the window went.
fn workflow_row(
    (id, name, path, url, state): (String, String, Value, Value, Value),
    file: Option<&Value>,
    runs: &[Run<'_>],
) -> Value {
    let mine: Vec<&Run<'_>> = runs
        .iter()
        .filter(|x| {
            x.0["workflowId"].as_u64().map(|n| n.to_string()).as_deref() == Some(id.as_str())
                || x.s("workflow") == Some(name.as_str())
        })
        .collect();
    let last = mine.first().map_or(Value::Null, |l| {
        json!({"at": l.0["createdAt"], "conclusion": l.0["conclusion"], "status": l.status(), "url": l.0["url"]})
    });
    let field = |k: &str| file.map_or(json!([]), |f| f[k].clone());
    let schedules: Vec<String> = file
        .and_then(|f| f["crons"].as_array())
        .map_or(&[][..], Vec::as_slice)
        .iter()
        .map(|c| scan::cron_words(c.as_str().unwrap_or("")))
        .collect();
    json!({
        "id": id,
        "name": name,
        "path": path,
        "url": url,
        "state": state,
        "triggers": field("triggers"),
        "schedules": schedules,
        "runsOn": field("runsOn"),
        "uses": field("uses"),
        "jobs": file.map_or(json!(0), |f| f["jobs"].clone()),
        "runs": mine.len(),
        "failed": mine.iter().filter(|x| x.failed()).count(),
        // Completed runs only, so the clock does not enter.
        "p50": percentile(&seconds_of(mine.iter().copied().filter(|x| x.completed()), 0), 50.0),
        "lastRun": last,
    })
}

fn strings(v: &Value) -> impl Iterator<Item = &str> {
    v.as_array()
        .map_or(&[][..], Vec::as_slice)
        .iter()
        .filter_map(Value::as_str)
}

/// `assembleWorkflows(repos)`, the rows as `readWorkflows` builds them: from
/// the API's list with each row's file, or, when the API lists none, from the
/// files themselves. `None` when a repository's files were not published.
pub fn workflows(repos: &[RepoActions]) -> Option<Value> {
    let mut images: BTreeMap<&str, u64> = ["linux", "windows", "macos", "unknown"]
        .into_iter()
        .map(|os| (os, 0))
        .collect();
    let (mut self_hosted, mut count) = (0_u64, 0_u64);
    let (mut scheduled, mut dispatchable, mut on_push, mut on_pull) = (0_u64, 0_u64, 0_u64, 0_u64);
    // Insertion order, so the stable sort below ties as Node's Map does.
    let mut actions: Vec<(String, u64)> = Vec::new();
    let mut out = Vec::new();
    for r in repos {
        let files = r.files.as_ref()?;
        let access_files = r.access.files.clone()?;
        let runs: Vec<Run<'_>> = r.run_rows().iter().map(Run).collect();
        let listed = r
            .workflows
            .as_ref()
            .and_then(|p| p["workflows"].as_array())
            .map_or(&[][..], Vec::as_slice);
        let file_of = |path: &str| files.iter().find(|f| f.path == path).map(|f| &f.file);
        let rows: Vec<(_, Option<&Value>)> = if listed.is_empty() {
            files
                .iter()
                .map(|f| {
                    let name = f.file["name"].as_str().map_or_else(
                        || {
                            f.path
                                .strip_prefix(".github/workflows/")
                                .unwrap_or(&f.path)
                                .to_owned()
                        },
                        str::to_owned,
                    );
                    let url = format!("{}/blob/HEAD/{}", r.url(), f.path);
                    (
                        (
                            f.path.clone(),
                            name,
                            json!(f.path),
                            json!(url),
                            json!("unknown"),
                        ),
                        Some(&f.file),
                    )
                })
                .collect()
        } else {
            listed
                .iter()
                .map(|w| {
                    let id = w["id"].as_u64().map(|n| n.to_string()).unwrap_or_default();
                    let name = w["name"].as_str().unwrap_or("").to_owned();
                    let file = w["path"].as_str().and_then(file_of);
                    (
                        (
                            id,
                            name,
                            w["path"].clone(),
                            w["url"].clone(),
                            w["state"].clone(),
                        ),
                        file,
                    )
                })
                .collect()
        };
        let mut built = Vec::new();
        for (listing, file) in rows {
            count += 1;
            if let Some(f) = file {
                let has = |t: &str| strings(&f["triggers"]).any(|x| x == t);
                scheduled += u64::from(has("schedule"));
                dispatchable += u64::from(has("workflow_dispatch"));
                on_push += u64::from(has("push"));
                on_pull += u64::from(has("pull_request"));
                for label in strings(&f["runsOn"]) {
                    let parts: Vec<&str> = label.split(',').map(scan::js_trim).collect();
                    let (os, hosted, _) = runs_on(&parts);
                    if hosted {
                        *images.entry(os).or_default() += 1;
                    } else {
                        self_hosted += 1;
                    }
                }
                for u in strings(&f["uses"]) {
                    match actions.iter_mut().find(|(l, _)| l == u) {
                        Some((_, n)) => *n += 1,
                        None => actions.push((u.to_owned(), 1)),
                    }
                }
            }
            built.push(workflow_row(listing, file, &runs));
        }
        out.push(json!({
            "repo": short(&r.full_name),
            "kind": kind_word(r.kind),
            "url": r.url(),
            "access": {"runs": r.access.runs, "workflows": r.access.workflows, "files": access_files},
            "workflows": built,
        }));
    }
    actions.sort_by_key(|a| std::cmp::Reverse(a.1));
    Some(json!({
        "repos": out,
        "totals": {
            "workflows": count,
            "scheduled": scheduled,
            "dispatchable": dispatchable,
            "onPush": on_push,
            "onPullRequest": on_pull,
            "images": images,
            "selfHosted": self_hosted,
            "actions": actions.iter().map(|(l, v)| json!({"label": l, "value": v})).collect::<Vec<_>>(),
        },
    }))
}

/// The Minutes tab, as the app's `assembleMinutes(repos, now)` built it before
/// 6.1.6 (`git show f5ec0709:app/src/modules/actions/data/minutes.ts`), through
/// `minutes::assemble`: a repository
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
