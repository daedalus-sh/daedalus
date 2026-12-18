//! Actions API projections. The transport resolves a trusted installation
//! before fetching and again before returning a page. No anonymous retry,
//! arbitrary URL, raw job logs, credentials or workflow file contents here.
pub mod minutes;
pub mod tabs;
mod workflow;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeSet;
pub use workflow::Workflow as WorkflowFile;

const LIMIT: usize = 4 * 1024 * 1024;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Binding<'a> {
    pub repo: &'a str,
    pub installation: u64,
    pub generation: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Read {
    Runs { since: [u16; 3] },
    Jobs { run: u64, attempt: u32 },
    Workflows,
    Runners,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Request<'a> {
    binding: Binding<'a>,
    read: Read,
}
fn id(n: u64) -> bool {
    (1..=9_007_199_254_740_991).contains(&n)
}
fn segment(s: &str) -> bool {
    !matches!(s, "" | "." | "..")
        && s.len() <= 100
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}
impl<'a> Binding<'a> {
    pub fn request(self, read: Read) -> Option<Request<'a>> {
        let (owner, repo) = self.repo.split_once('/')?;
        if !segment(owner) || !segment(repo) || !id(self.installation) || self.generation == 0 {
            return None;
        }
        match read {
            Read::Runs {
                since: [year, month, day],
            } => {
                let leap = year.is_multiple_of(4)
                    && (!year.is_multiple_of(100) || year.is_multiple_of(400));
                let days = match month {
                    2 => {
                        if leap {
                            29
                        } else {
                            28
                        }
                    }
                    4 | 6 | 9 | 11 => 30,
                    1..=12 => 31,
                    _ => return None,
                };
                if !(2000..=9999).contains(&year) || day == 0 || day > days {
                    return None;
                }
            }
            Read::Jobs { run, attempt } if !id(run) || attempt == 0 => return None,
            _ => {}
        }
        Some(Request {
            binding: self,
            read,
        })
    }
}
#[derive(Deserialize)]
struct Runs {
    total_count: u64,
    workflow_runs: Vec<Run>,
}
#[derive(Deserialize)]
struct Jobs {
    total_count: u64,
    jobs: Vec<Job>,
}
#[derive(Deserialize)]
struct Workflows {
    total_count: u64,
    workflows: Vec<Workflow>,
}
#[derive(Deserialize)]
struct Name {
    login: String,
}
#[derive(Deserialize)]
struct Repo {
    full_name: String,
}
fn first_attempt() -> u32 {
    1
}
#[derive(Deserialize)]
struct Run {
    id: u64,
    name: Option<String>,
    workflow_id: u64,
    head_branch: Option<String>,
    event: String,
    status: Option<String>,
    conclusion: Option<String>,
    #[serde(default = "first_attempt")]
    run_attempt: u32,
    head_sha: String,
    created_at: String,
    run_started_at: Option<String>,
    updated_at: String,
    html_url: String,
    actor: Option<Name>,
    repository: Repo,
}
#[derive(Deserialize)]
struct Step {
    name: String,
    conclusion: Option<String>,
}
#[derive(Deserialize)]
struct Job {
    id: u64,
    run_id: u64,
    run_attempt: Option<u32>,
    name: String,
    status: String,
    conclusion: Option<String>,
    started_at: Option<String>,
    completed_at: Option<String>,
    #[serde(default)]
    labels: Vec<String>,
    runner_name: Option<String>,
    runner_group_name: Option<String>,
    html_url: Option<String>,
    #[serde(default)]
    steps: Vec<Step>,
}
#[derive(Deserialize)]
struct Workflow {
    id: u64,
    name: String,
    path: String,
    state: String,
    html_url: String,
}
impl Request<'_> {
    pub fn path(self) -> String {
        let suffix = match self.read {
            Read::Runs { since: [y, m, d] } => {
                format!("runs?per_page=100&created=%3E%3D{y:04}-{m:02}-{d:02}")
            }
            Read::Jobs { run, attempt } => {
                format!("runs/{run}/attempts/{attempt}/jobs?per_page=100")
            }
            Read::Workflows => "workflows?per_page=100".into(),
            Read::Runners => "runners?per_page=100".into(),
        };
        format!("/repos/{}/actions/{suffix}", self.binding.repo)
    }
    /// The caller supplies the current grant, never a cached authorization.
    pub fn project(self, current: Option<Binding<'_>>, bytes: &[u8]) -> Option<Value> {
        if current != Some(self.binding) || bytes.len() > LIMIT {
            return None;
        }
        let mut seen = BTreeSet::new();
        let mut rows = Vec::new();
        let repo = self.binding.repo;
        let prefix = format!("https://github.com/{repo}/").to_ascii_lowercase();
        let valid_link = |s: &str| {
            s.len() <= 2048
                && s.to_ascii_lowercase().starts_with(&prefix)
                && !s.chars().any(char::is_control)
                && !s.contains(['\\', '#', '%', '?'])
                && !s.split('/').any(|p| matches!(p, "." | ".."))
        };
        let (field, total) = match self.read {
            Read::Runs { .. } => {
                let page: Runs = serde_json::from_slice(bytes).ok()?;
                for r in page.workflow_runs {
                    if !id(r.id)
                        || !id(r.workflow_id)
                        || r.run_attempt == 0
                        || !seen.insert(r.id)
                        || !valid_link(&r.html_url)
                        || !repo.eq_ignore_ascii_case(&r.repository.full_name)
                    {
                        return None;
                    }
                    rows.push(json!({"id":r.id,"repo":r.repository.full_name,"workflow":r.name.unwrap_or_else(||format!("workflow {}",r.workflow_id)),
                       "workflowId":r.workflow_id,"branch":r.head_branch,"event":r.event,"status":r.status.as_deref().unwrap_or("queued"),
                       "conclusion":r.conclusion,"attempt":r.run_attempt,"actor":r.actor.map(|a|a.login),"sha":r.head_sha,
                       "createdAt":r.created_at,"startedAt":r.run_started_at,"updatedAt":r.updated_at,"url":r.html_url}));
                }
                ("workflow_runs", page.total_count)
            }
            Read::Jobs { run, attempt } => {
                let page: Jobs = serde_json::from_slice(bytes).ok()?;
                for j in page.jobs {
                    if !id(j.id)
                        || !seen.insert(j.id)
                        || j.run_id != run
                        || j.run_attempt.is_some_and(|a| a != attempt)
                        || j.html_url.as_deref().is_some_and(|s| !valid_link(s))
                    {
                        return None;
                    }
                    rows.push(json!({"id":j.id,"runId":j.run_id,"name":j.name,"status":j.status,"conclusion":j.conclusion,
                       "startedAt":j.started_at,"completedAt":j.completed_at,"labels":j.labels,"runnerName":j.runner_name,
                       "runnerGroup":j.runner_group_name,"url":j.html_url.unwrap_or_default(),
                       "failedStep":j.steps.iter().find(|s|s.conclusion.as_deref()==Some("failure")).map(|s|&s.name)}));
                }
                ("jobs", page.total_count)
            }
            Read::Runners => {
                #[derive(Deserialize)]
                struct Runners {
                    total_count: u64,
                    runners: Vec<Runner>,
                }
                #[derive(Deserialize)]
                struct Runner {
                    id: u64,
                    name: String,
                    os: String,
                    status: String,
                    #[serde(default)]
                    busy: bool,
                    #[serde(default)]
                    labels: Vec<Label>,
                }
                #[derive(Deserialize)]
                struct Label {
                    name: String,
                }
                let page: Runners = serde_json::from_slice(bytes).ok()?;
                for r in page.runners {
                    if !id(r.id) || !seen.insert(r.id) || r.labels.len() > 100 {
                        return None;
                    }
                    let labels: Vec<_> = r
                        .labels
                        .into_iter()
                        .map(|l| json!({"name":l.name}))
                        .collect();
                    rows.push(json!({"name":r.name,"os":r.os,"status":r.status,"busy":r.busy,"labels":labels}));
                }
                ("runners", page.total_count)
            }
            Read::Workflows => {
                let page: Workflows = serde_json::from_slice(bytes).ok()?;
                for w in page.workflows {
                    if !id(w.id) || !seen.insert(w.id) || !valid_link(&w.html_url) {
                        return None;
                    }
                    rows.push(json!({"id":w.id,"name":w.name,"path":w.path,"state":w.state,"url":w.html_url}));
                }
                ("workflows", page.total_count)
            }
        };
        if rows.len() > 100 || rows.len() as u64 > total {
            return None;
        }
        Some(json!({"total_count":total,(field):rows}))
    }
}
#[cfg(test)]
mod tests;
