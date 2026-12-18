//! Estimate Actions usage from the same sample as the Minutes tab. These
//! are weighted job minutes, not GitHub billing or repository visibility.
//! The transport supplies only projected pages from the same current grant.
use super::{Binding, Read};
use chrono::{DateTime, Datelike, Days, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

pub const WINDOW_DAYS: u64 = 30;
const OS: [&str; 4] = ["linux", "windows", "macos", "unknown"];
const MULTIPLIERS: [u64; 4] = [1, 2, 10, 1];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    App,
    Project,
    Engine,
}

pub struct Repository<'a> {
    pub binding: Binding<'a>,
    pub kind: Kind,
    /// A missing response is not a readable repository with zero runs.
    pub runs: Option<&'a Value>,
    /// Each projected page is keyed by the exact run and attempt requested.
    pub jobs: &'a BTreeMap<(u64, u32), Value>,
}

#[derive(Deserialize)]
struct Run<'a> {
    repo: &'a str,
    workflow: &'a str,
    id: u64,
    attempt: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Job<'a> {
    run_id: u64,
    name: &'a str,
    started_at: Option<&'a str>,
    completed_at: Option<&'a str>,
    #[serde(borrow)]
    labels: Vec<&'a str>,
}

impl Job<'_> {
    fn duration(&self, now_ms: i64) -> Option<(NaiveDate, u64)> {
        let start = DateTime::parse_from_rfc3339(self.started_at?).ok()?;
        let end = match self.completed_at {
            Some(t) => DateTime::parse_from_rfc3339(t).ok()?.timestamp_millis(),
            None => now_ms,
        };
        let elapsed = u64::try_from(end - start.timestamp_millis()).ok()?;
        (elapsed > 0).then(|| (start.date_naive(), elapsed.div_ceil(60_000)))
    }

    fn hosted_os(&self) -> Option<usize> {
        let labels: Vec<_> = self.labels.iter().map(|s| s.to_ascii_lowercase()).collect();
        if labels.iter().any(|l| l == "self-hosted") {
            return None;
        }
        Some(
            if labels
                .iter()
                .any(|l| l.starts_with("ubuntu") || l == "linux")
            {
                0
            } else if labels.iter().any(|l| l.starts_with("windows")) {
                1
            } else if labels.iter().any(|l| l.starts_with("macos")) {
                2
            } else {
                3
            },
        )
    }
}

fn per_os(values: [u64; 4]) -> Value {
    Value::Object(
        OS.into_iter()
            .zip(values)
            .map(|(k, v)| (k.into(), v.into()))
            .collect(),
    )
}

#[derive(Default)]
struct Usage {
    raw: [u64; 4],
    billed: u64,
    self_hosted: u64,
    jobs: u64,
    unread: u64,
}

// Preserve insertion order for ties, including the most expensive job.
#[derive(Default)]
struct Workflow<'a> {
    order: usize,
    billed: u64,
    jobs: BTreeMap<&'a str, (u64, usize)>,
}

impl<'a> Workflow<'a> {
    fn add(&mut self, job: &'a str, billed: u64) {
        self.billed += billed;
        let index = self.jobs.len();
        self.jobs.entry(job).or_insert((0, index)).0 += billed;
    }

    fn row(self, label: String) -> Value {
        let top = self
            .jobs
            .into_iter()
            .min_by_key(|(_, (cost, index))| (std::cmp::Reverse(*cost), *index));
        json!({"label":label,"billed":self.billed,"topJob":top.map(|v|v.0),"topJobBilled":top.map_or(0, |(_, (cost,_))|cost)})
    }
}

/// Match the existing board: unread counts sampled runs lacking a jobs
/// response, not unseen runs beyond GitHub's first page. The caller retains
/// page totals separately to report truncated responses.
pub fn assemble(repos: &[Repository<'_>], now_ms: i64) -> Option<Value> {
    let today = DateTime::<Utc>::from_timestamp_millis(now_ms)?.date_naive();
    let from = today.with_day(1)?;
    let mut by_repo = Vec::new();
    let mut workflows = BTreeMap::<String, Workflow>::new();
    let mut days = BTreeMap::<NaiveDate, u64>::new();
    let mut total = Usage::default();
    let mut hosted_jobs = [0_u64; 4];
    let mut month = 0;
    let mut seen = BTreeSet::new();
    for repo in repos {
        repo.binding.request(Read::Workflows)?;
        let full = repo.binding.repo;
        if !seen.insert(full.to_ascii_lowercase()) {
            return None;
        }
        let short = full.split_once('/')?.1;
        let Some(page) = repo.runs else { continue };
        let mut usage = Usage::default();
        for row in page["workflow_runs"].as_array()? {
            let run = Run::deserialize(row).ok()?;
            if !full.eq_ignore_ascii_case(run.repo) {
                return None;
            }
            let Some(jobs) = repo.jobs.get(&(run.id, run.attempt)) else {
                usage.unread += 1;
                continue;
            };
            for job in jobs["jobs"].as_array()? {
                let job = Job::deserialize(job).ok()?;
                if job.run_id != run.id {
                    return None;
                }
                let Some((day, raw)) = job.duration(now_ms) else {
                    continue;
                };
                usage.jobs += 1;
                let Some(os) = job.hosted_os() else {
                    usage.self_hosted += raw;
                    continue;
                };
                let billed = raw * MULTIPLIERS[os];
                usage.raw[os] += raw;
                hosted_jobs[os] += 1;
                usage.billed += billed;
                *days.entry(day).or_default() += billed;
                if day >= from {
                    month += billed;
                }
                let order = workflows.len();
                workflows
                    .entry(format!("{short} · {}", run.workflow))
                    .or_insert_with(|| Workflow {
                        order,
                        ..Workflow::default()
                    })
                    .add(job.name, billed);
            }
        }
        total.billed += usage.billed;
        total.jobs += usage.jobs;
        total.self_hosted += usage.self_hosted;
        total.unread += usage.unread;
        for (sum, value) in total.raw.iter_mut().zip(usage.raw) {
            *sum += value;
        }
        if usage.jobs + usage.unread != 0 {
            by_repo.push(json!({"repo":short,"kind":repo.kind,"url":format!("https://github.com/{full}"),
                "raw":per_os(usage.raw),"billed":usage.billed,"selfHosted":usage.self_hosted,"jobs":usage.jobs,"unread":usage.unread}));
        }
    }
    by_repo.sort_by_key(|r| std::cmp::Reverse(r["billed"].as_u64()));
    let mut workflows: Vec<_> = workflows.into_iter().collect();
    workflows.sort_by_key(|(_, w)| (std::cmp::Reverse(w.billed), w.order));
    let top: Vec<_> = workflows
        .into_iter()
        .take(12)
        .map(|(name, w)| w.row(name))
        .collect();
    let billed = std::array::from_fn(|i| total.raw[i] * MULTIPLIERS[i]);
    let saving: Vec<_> = (0..3)
        .filter(|&i| hosted_jobs[i] > 0)
        .map(|i| {
            json!({
        "os":OS[i],"billed":billed[i],"raw":total.raw[i],"jobs":hosted_jobs[i]})
        })
        .collect();
    let mut series = Vec::new();
    for ago in (0..WINDOW_DAYS).rev() {
        let d = today.checked_sub_days(Days::new(ago))?;
        series.push(json!({"label":format!("{}/{}",d.month(),d.day()),"value":days.get(&d).copied().unwrap_or(0),"failed":0}));
    }
    Some(
        json!({"windowDays":WINDOW_DAYS,"month":{"label":from.format("%B %Y").to_string(),"from":from.to_string()},
        "allowance":2000,"totals":{"billed":total.billed,"billedThisMonth":month,"raw":per_os(total.raw),
        "billedByOs":per_os(billed),"selfHosted":total.self_hosted,"jobs":total.jobs,"unread":total.unread,
        "readableRepos":repos.iter().filter(|r|r.runs.is_some()).count()},
        "byRepo":by_repo,"byWorkflow":top,"days":series,"saving":saving,"multipliers":per_os(MULTIPLIERS)}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now() -> i64 {
        DateTime::parse_from_rfc3339("2024-03-01T00:02:00Z")
            .unwrap()
            .timestamp_millis()
    }
    fn repo<'a>(runs: &'a Value, jobs: &'a BTreeMap<(u64, u32), Value>) -> Repository<'a> {
        Repository {
            binding: Binding {
                repo: "org/app",
                installation: 1,
                generation: 2,
            },
            kind: Kind::App,
            runs: Some(runs),
            jobs,
        }
    }

    #[test]
    fn rounded_per_job_and_bucketed_by_start_with_utc_month_boundary() {
        let runs = json!({"workflow_runs":[
            {"repo":"ORG/app","id":1,"attempt":2,"workflow":"Main"},
            {"repo":"org/app","id":2,"attempt":1,"workflow":"Unread"}
        ]});
        let jobs = [((1,2),json!({"jobs":[
            {"runId":1,"name":"Mac","startedAt":"2024-02-29T23:59:00Z","completedAt":"2024-03-01T00:00:00.001Z","labels":["macOS-14"]},
            {"runId":1,"name":"Windows","startedAt":"2024-03-01T00:00:00Z","completedAt":null,"labels":["WINDOWS-latest"]},
            {"runId":1,"name":"Build","startedAt":"2024-03-01T00:01:00Z","completedAt":null,"labels":["ubuntu"]},
            {"runId":1,"name":"Build","startedAt":"2024-03-01T00:01:59Z","completedAt":null,"labels":["Linux"]},
            {"runId":1,"name":"Other","startedAt":"2024-03-01T00:01:59Z","completedAt":null,"labels":[]},
            {"runId":1,"name":"Local","startedAt":"2024-03-01T00:00:00Z","completedAt":null,"labels":["macOS","SELF-HOSTED"]},
            {"runId":1,"name":"Queue","startedAt":null,"completedAt":null,"labels":[]},
            {"runId":1,"name":"Broken","startedAt":"???","completedAt":null,"labels":[]},
            {"runId":1,"name":"Reversed","startedAt":"2024-03-01T00:03:00Z","completedAt":null,"labels":[]}
        ]}))].into();
        let page = assemble(&[repo(&runs, &jobs)], now()).unwrap();
        assert_eq!(
            page["totals"],
            json!({"billed":27,"billedThisMonth":7,
            "raw":{"linux":2,"windows":2,"macos":2,"unknown":1},
            "billedByOs":{"linux":2,"windows":4,"macos":20,"unknown":1},
            "selfHosted":2,"jobs":6,"unread":1,"readableRepos":1})
        );
        assert_eq!(
            page["month"],
            json!({"label":"March 2024","from":"2024-03-01"})
        );
        assert_eq!(
            page["days"][28],
            json!({"label":"2/29","value":20,"failed":0})
        );
        assert_eq!(
            page["days"][29],
            json!({"label":"3/1","value":7,"failed":0})
        );
        assert_eq!(
            page["byWorkflow"],
            json!([{"label":"app · Main","billed":27,"topJob":"Mac","topJobBilled":20}])
        );
        assert_eq!(
            page["saving"],
            json!([
                {"os":"linux","billed":2,"raw":2,"jobs":2},
                {"os":"windows","billed":4,"raw":2,"jobs":1},
                {"os":"macos","billed":20,"raw":2,"jobs":1}
            ])
        );
    }

    #[test]
    fn isolate_attempts_and_repositories_and_preserve_ties() {
        let runs =
            json!({"workflow_runs":[{"repo":"org/app","id":1,"attempt":2,"workflow":"Build"}]});
        let page = json!({"jobs":[
            {"runId":1,"name":"Zulu","startedAt":"2024-03-01T00:01:00Z","labels":[]},
            {"runId":1,"name":"Alpha","startedAt":"2024-03-01T00:01:00Z","labels":[]}
        ]});
        let mut jobs = BTreeMap::from([((1, 1), page.clone())]);
        let out = assemble(&[repo(&runs, &jobs)], now()).unwrap();
        assert_eq!(out["byRepo"][0]["unread"], 1);
        assert_eq!(out["totals"]["jobs"], 0);
        jobs.insert((1, 2), page);
        let out = assemble(&[repo(&runs, &jobs)], now()).unwrap();
        assert_eq!(out["byWorkflow"][0]["topJob"], "Zulu");
        assert!(assemble(&[repo(&runs, &jobs), repo(&runs, &jobs)], now()).is_none());
        let mut other = repo(&runs, &jobs);
        other.binding.repo = "org/other";
        assert!(assemble(&[other], now()).is_none());
        jobs.get_mut(&(1, 2)).unwrap()["jobs"][0]["runId"] = json!(2);
        assert!(assemble(&[repo(&runs, &jobs)], now()).is_none());
    }
}
