//! Actions › Runners (app/src/modules/actions/data/runners.ts `loadRunners`):
//! the machines on this network as the runners they could be, against the
//! images the workflows ask for, and `here`, the runners this box starts.
//!
//! Node read GitHub from its own process (`collect`, its anonymous budget,
//! its memory cache). The controller holds no GitHub token and has no route
//! out, so both GitHub reads are the feed reader's, with the host's
//! read-only grant, its cache and its hourly allowance: the collection
//! (`Request::Actions`, what the Runs, Workflows and Minutes inputs read)
//! and each repository's registered runners (`Request::Runners`, which the
//! reader asks once more with no token where the grant does not reach, as
//! Node did). What the reader cannot say degrades per repository, never the
//! tab: one it did not answer for is `unreachable`, and workflow files not
//! published count none. The machines and `here` need no GitHub at all.
//!
//! `here` is the controller's own: its registry and runner tables
//! (`machines.rows`, as Node's repositories read them), each machine's
//! runner report (`nodes.runners`) and the last pass (`runner_notes`).
use super::super::feeds;
use super::super::machines::call;
use super::super::nodes;
use super::super::reports::{self, date_parse, decode, J, S};
use super::{arr, b, field, items, n, o, s, text, Facts, Load, NULL};
use crate::api::wire::{ApiRequest, MachineRowsTable, MachinesRowsAsk, MachinesWrite, NodeId};
use daedalus_queries::actions::tabs::{
    self, Collection, RepoActions, RepoRunners, RunnersCollection,
};
use daedalus_queries::release::wire::Request;
use std::collections::{HashMap, HashSet};

const DAY_MS: f64 = 86_400_000.0;
/// `MAX_PARALLEL` (lib/runners.ts).
const MAX_PARALLEL: f64 = 4.0;
const OSES: [&str; 4] = ["linux", "windows", "macos", "unknown"];

const NSTR: S = S::Nullable(&S::Str);
const NINT: S = S::Nullable(&S::Int);
/// `runnersReport` (lib/agent/status.ts), field for field.
const REPORT: S = S::Obj(&[
    ("enabled", S::Bool),
    ("slots", S::Int),
    ("blocked", NSTR),
    ("user", NSTR),
    ("version", NSTR),
    (
        "release",
        S::OneOf(&["none", "downloading", "ready", "failed", "unknown"]),
    ),
    ("release_message", S::Str),
    (
        "runs",
        S::Arr(&S::Obj(&[
            ("name", S::Str),
            ("repo", S::Optional(&S::Str, reports::Fallback::Empty)),
            ("job", S::Optional(&NSTR, reports::Fallback::Null)),
            ("step", S::Optional(&NSTR, reports::Fallback::Null)),
            ("cpu_percent", S::Optional(&NINT, reports::Fallback::Null)),
            ("memory_bytes", S::Optional(&NINT, reports::Fallback::Null)),
            (
                "phase",
                S::OneOf(&["preparing", "running", "finished", "failed"]),
            ),
            ("message", S::Str),
            ("exit", NINT),
            ("version", S::Str),
            ("started_at", S::Str),
            ("ended_at", NSTR),
            ("log_tail", S::Arr(&S::Str)),
        ])),
    ),
]);
/// The `nodes.runners` method's decoder.
const NODE_RUNNERS: S = S::Obj(&[
    ("id", S::Str),
    ("connected", S::Bool),
    ("runners", S::Nullable(&REPORT)),
    ("received_at", NSTR),
]);

fn at<'a>(v: &'a J, k: &str) -> &'a J {
    field(v, k).unwrap_or(&NULL)
}
/// `Math.max(0, x)`: NaN stays NaN.
fn max0(x: f64) -> f64 {
    if x.is_nan() {
        x
    } else {
        x.max(0.0)
    }
}
/// `Math.ceil(Math.max(0, ms) / 60_000)`.
fn minutes_of(ms: f64) -> f64 {
    (max0(ms) / 60_000.0).ceil()
}
/// A column read as its `Date`'s `getTime()`, NaN when absent.
fn time(v: &J) -> f64 {
    text(Some(v))
        .and_then(|t| date_parse(&t))
        .unwrap_or(f64::NAN)
}
fn is_null(v: &J) -> bool {
    matches!(v, J::Null)
}

/// `archLabel`.
fn arch_label(arch: &J) -> J {
    let Some(a) = text(Some(arch)) else {
        return arch.clone();
    };
    let l = a.to_lowercase();
    if l.contains("aarch64") || l.contains("arm64") {
        s("ARM64")
    } else if l.contains("x86_64") || l.contains("amd64") || l.contains("x64") {
        s("X64")
    } else {
        s(&a)
    }
}
/// `osOf`.
fn os_of(v: &str) -> &'static str {
    let l = v.to_lowercase();
    if l.contains("windows") {
        "windows"
    } else if l.contains("mac") || l.contains("darwin") {
        "macos"
    } else if l.contains("linux") {
        "linux"
    } else {
        "unknown"
    }
}
fn os_index(os: &str) -> usize {
    OSES.iter().position(|o| *o == os).unwrap_or(3)
}
/// `parallelOf`.
fn parallel_of(v: Option<&J>) -> f64 {
    match v {
        Some(J::Num(x)) if x.is_finite() && x.fract() == 0.0 => x.clamp(1.0, MAX_PARALLEL),
        _ => 1.0,
    }
}
/// `s.trim()`, JavaScript's whitespace.
fn js_trim(v: &str) -> &str {
    v.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}')
}

/// `demandOf(repos, now)`: jobs and minutes by the OS they asked GitHub for.
fn demand_of(repos: &[RepoActions], now: f64) -> [(f64, f64); 4] {
    let mut d = [(0.0, 0.0); 4];
    for r in repos {
        if !matches!(r.access.runs.as_str(), "app" | "public") {
            continue;
        }
        let runs = r
            .runs
            .as_ref()
            .and_then(|p| p["workflow_runs"].as_array())
            .map_or(&[][..], Vec::as_slice);
        for run in runs {
            let (Some(id), attempt) = (run["id"].as_u64(), run["attempt"].as_u64().unwrap_or(1))
            else {
                continue;
            };
            let Some(page) = r
                .jobs
                .iter()
                .find(|j| j.run == id && u64::from(j.attempt) == attempt)
            else {
                continue;
            };
            for j in page.page["jobs"].as_array().map_or(&[][..], Vec::as_slice) {
                let labels: Vec<&str> = j["labels"]
                    .as_array()
                    .map(|a| a.iter().filter_map(|l| l.as_str()).collect())
                    .unwrap_or_default();
                let (os, hosted, _) = tabs::runs_on(&labels);
                let Some(started) = j["startedAt"].as_str() else {
                    continue;
                };
                if !hosted {
                    continue;
                }
                let end = match j["completedAt"].as_str() {
                    None => now,
                    Some(c) => date_parse(c).unwrap_or(f64::NAN),
                };
                let start = date_parse(started).unwrap_or(f64::NAN);
                let slot = &mut d[os_index(os)];
                slot.0 += 1.0;
                slot.1 += minutes_of(end - start);
            }
        }
    }
    d
}

/// `controllerRows(table)`: the controller's images, in its order. A refusal
/// is the `.catch(() => [])` every caller puts on it.
async fn rows(table: MachineRowsTable) -> Vec<J> {
    let asked = call(ApiRequest::MachinesRows(MachinesRowsAsk {
        table,
        only: None,
        omit: None,
        size_only: None,
    }))
    .await;
    let Ok(Ok(raw)) = asked else { return vec![] };
    reports::parse(raw.get())
        .map(|v| items(field(&v, "rows")).to_vec())
        .unwrap_or_default()
}

/// `ctx.controller.call('nodes.runners', {id})`: `(connected, report)`, both
/// null when it could not be asked or its answer did not decode.
async fn runners_of(id: &str) -> (J, J) {
    let asked = call(ApiRequest::NodesRunners(NodeId { id: id.to_owned() })).await;
    let decoded = match asked {
        Ok(Ok(raw)) => {
            reports::parse(raw.get()).and_then(|v| decode(&NODE_RUNNERS, Some(&v), "").ok())
        }
        _ => None,
    };
    decoded.map_or((NULL, NULL), |d| {
        (at(&d, "connected").clone(), at(&d, "runners").clone())
    })
}

/// `passHere()`: the last pass's time and notes.
async fn pass_here() -> J {
    let asked = call(ApiRequest::MachinesWrite(MachinesWrite {
        kind: "runner_notes".to_owned(),
        input: serde_json::json!({}),
    }))
    .await;
    let value = match asked {
        Ok(Ok(raw)) => reports::parse(raw.get()).and_then(|v| field(&v, "value").cloned()),
        _ => None,
    };
    let r = match value {
        Some(v @ J::Obj(_)) => v,
        _ => J::Obj(vec![]),
    };
    let notes = match field(&r, "notes") {
        Some(J::Arr(list)) => list
            .iter()
            .filter(|n| matches!(n, J::Str(_)))
            .cloned()
            .collect(),
        _ => vec![],
    };
    o(vec![
        (
            "at",
            match field(&r, "at") {
                Some(v @ J::Str(_)) => v.clone(),
                _ => NULL,
            },
        ),
        ("notes", J::Arr(notes)),
    ])
}

/// `loadHere(ctx, now)`.
async fn load_here(f: &Facts, now: f64) -> J {
    let registry = rows(MachineRowsTable::Nodes).await;
    let mut jobs = rows(MachineRowsTable::RunnerJobs).await;
    let mut runs = rows(MachineRowsTable::Runners).await;
    let policy = |n: &J| match field(n, "policy") {
        Some(p @ J::Obj(_)) => p.clone(),
        _ => J::Obj(vec![]),
    };
    let name_of: HashMap<String, String> = registry
        .iter()
        .filter_map(|n| {
            let id = text(field(n, "id"))?;
            let hostname = text(field(n, "hostname")).unwrap_or_default();
            let shown = text(field(&policy(n), "displayName"))
                .map(|d| js_trim(&d).to_owned())
                .filter(|d| !d.is_empty())
                .unwrap_or(hostname);
            Some((id, shown))
        })
        .collect();
    let mut machines = vec![];
    let mut reports_of = vec![];
    for node in &registry {
        let p = policy(node);
        if text(field(node, "state")).as_deref() != Some("approved")
            || !matches!(field(&p, "runners"), Some(J::Bool(true)))
        {
            continue;
        }
        let id = text(field(node, "id")).unwrap_or_default();
        let hostname = text(field(node, "hostname")).unwrap_or_default();
        let net = match field(&p, "name") {
            None | Some(J::Null) => daedalus_controller_core::nodes_file::slug(&hostname),
            Some(v) => text(Some(v)).unwrap_or_default(),
        };
        let labels = super::super::runners::machine_labels(
            &text(field(node, "os")).unwrap_or_default(),
            &text(field(node, "arch")).unwrap_or_default(),
            &net,
        );
        let (connected, report) = runners_of(&id).await;
        reports_of.push(report.clone());
        machines.push(o(vec![
            ("id", s(&id)),
            (
                "name",
                s(name_of.get(&id).map_or(hostname.as_str(), String::as_str)),
            ),
            ("labels", J::Arr(labels.iter().map(|l| s(l)).collect())),
            ("parallel", n(parallel_of(field(&p, "runnersParallel")))),
            ("connected", connected),
            ("report", report),
        ]));
    }
    // `jobsSince(now - 30 days)`, `queuedJobs()`, `recentRunners(30)`.
    let since = now - 30.0 * DAY_MS;
    let queued_at = |j: &J| time(at(j, "queued_at"));
    let id_of = |j: &J| crate_num(at(j, "id"));
    let mut queued: Vec<J> = jobs
        .iter()
        .filter(|j| text(field(j, "status")).as_deref() == Some("queued"))
        .cloned()
        .collect();
    queued.sort_by(|a, b| {
        let d = queued_at(a) - queued_at(b);
        let d = if d == 0.0 || d.is_nan() {
            id_of(a) - id_of(b)
        } else {
            d
        };
        d.partial_cmp(&0.0).unwrap_or(std::cmp::Ordering::Equal)
    });
    jobs.retain(|j| queued_at(j) >= since);
    let created = |r: &J| time(at(r, "created_at"));
    runs.sort_by(|a, b| {
        (created(b) - created(a))
            .partial_cmp(&0.0)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    runs.truncate(30);
    let job_by_id: HashMap<String, &J> = jobs
        .iter()
        .map(|j| (reports::stringify(Some(at(j, "id"))), j))
        .collect();
    let mut live: HashMap<String, J> = HashMap::new();
    for report in &reports_of {
        for x in items(field(report, "runs")) {
            if let Some(name) = text(field(x, "name")) {
                live.insert(name, x.clone());
            }
        }
    }
    let ours: HashSet<String> = runs.iter().filter_map(|r| text(field(r, "name"))).collect();
    let taken: Vec<&J> = jobs
        .iter()
        .filter(|j| {
            text(field(j, "status")).as_deref() == Some("completed")
                && text(field(j, "runner_name"))
                    .is_some_and(|r| ours.contains(&r) || r.starts_with("dae-"))
                && !is_null(at(j, "started_at"))
                && !is_null(at(j, "completed_at"))
        })
        .collect();
    let taken_minutes = |j: &J| minutes_of(time(at(j, "completed_at")) - time(at(j, "started_at")));
    let mut longest: Option<(String, f64)> = None;
    for j in &taken {
        let m = taken_minutes(j);
        if longest.as_ref().is_none_or(|(_, best)| m > *best) {
            longest = Some((
                format!(
                    "{} · {}",
                    text(field(j, "repo")).unwrap_or_default(),
                    text(field(j, "name")).unwrap_or_default()
                ),
                m,
            ));
        }
    }
    let queue: Vec<J> = queued
        .iter()
        .map(|j| {
            o(vec![
                ("id", at(j, "id").clone()),
                ("repo", at(j, "repo").clone()),
                ("name", at(j, "name").clone()),
                ("workflow", at(j, "workflow").clone()),
                ("labels", at(j, "labels").clone()),
                ("waitingSecs", n(max0((now - queued_at(j)) / 1000.0))),
                ("url", at(j, "html_url").clone()),
                (
                    "held",
                    if matches!(field(j, "trusted"), Some(J::Bool(false))) {
                        match at(j, "trust_note") {
                            J::Null => s("its run is not trusted"),
                            v => v.clone(),
                        }
                    } else {
                        NULL
                    },
                ),
            ])
        })
        .collect();
    let run_rows: Vec<J> = runs
        .iter()
        .map(|r| {
            let name = text(field(r, "name")).unwrap_or_default();
            let job = match at(r, "job_id") {
                J::Null => None,
                id => job_by_id.get(&reports::stringify(Some(id))).copied(),
            };
            let ended = text(field(r, "state")).as_deref() == Some("ended");
            let going = |k: &str| {
                if ended {
                    return NULL;
                }
                live.get(&name)
                    .and_then(|x| field(x, k))
                    .cloned()
                    .unwrap_or(NULL)
            };
            let node = text(field(r, "node_id")).unwrap_or_default();
            let end = at(r, "ended_at");
            o(vec![
                ("name", at(r, "name").clone()),
                (
                    "machine",
                    s(name_of.get(&node).map_or(node.as_str(), String::as_str)),
                ),
                ("repo", at(r, "repo").clone()),
                ("state", at(r, "state").clone()),
                (
                    "job",
                    job.map_or(NULL, |j| {
                        o(vec![
                            ("name", at(j, "name").clone()),
                            ("url", at(j, "html_url").clone()),
                            ("conclusion", at(j, "conclusion").clone()),
                        ])
                    }),
                ),
                ("outcome", at(r, "outcome").clone()),
                ("step", going("step")),
                ("cpuPercent", going("cpu_percent")),
                ("memoryBytes", going("memory_bytes")),
                ("version", at(r, "version").clone()),
                ("startedAgo", n((now - created(r)) / 1000.0)),
                (
                    "lasted",
                    if is_null(end) {
                        NULL
                    } else {
                        n((time(end) - created(r)) / 1000.0)
                    },
                ),
            ])
        })
        .collect();
    o(vec![
        ("configured", b(f.env("RUNNERS_CONFIGURED").is_some())),
        ("machines", J::Arr(machines)),
        ("queue", J::Arr(queue)),
        ("runs", J::Arr(run_rows)),
        (
            "month",
            o(vec![
                ("jobs", n(taken.len() as f64)),
                ("minutes", n(taken.iter().map(|j| taken_minutes(j)).sum())),
                (
                    "longest",
                    longest.map_or(NULL, |(name, minutes)| {
                        o(vec![("name", s(&name)), ("minutes", n(minutes))])
                    }),
                ),
            ]),
        ),
        ("pass", pass_here().await),
    ])
}

/// A bigint column as a number, NaN when it is not one.
fn crate_num(v: &J) -> f64 {
    match v {
        J::Num(x) => *x,
        _ => f64::NAN,
    }
}

/// `runnerHost(ctx)`: the controller's own system.info; a failed read never
/// invents a Linux/x86 runner.
async fn runner_host() -> (String, J, J, J, J) {
    let info = match call(ApiRequest::SystemInfo).await {
        Ok(Ok(raw)) => reports::parse(raw.get()),
        _ => None,
    };
    let Some(info) = info else {
        return ("unknown".into(), s("unknown"), s("this box"), NULL, NULL);
    };
    let os = field(&info, "os");
    let non_empty =
        |v: Option<String>, d: &str| s(&v.filter(|t| !t.is_empty()).unwrap_or(d.into()));
    (
        os_of(&text(os.and_then(|o| field(o, "os"))).unwrap_or_default()).to_owned(),
        non_empty(text(os.and_then(|o| field(o, "arch"))), "unknown"),
        non_empty(text(field(&info, "hostname")), "this box"),
        b(true),
        at(&info, "version").clone(),
    )
}

/// The collection and the runner lists, each on its own: a reader that is
/// down, or one of the two that failed, leaves the other.
async fn read(f: &Facts) -> (Vec<RepoActions>, Vec<RepoRunners>) {
    let Some(socket) = f.ctx.feeds.clone() else {
        return (vec![], vec![]);
    };
    let (collection, listed) = tokio::join!(
        feeds::ask::<Collection>(&socket, &Request::Actions),
        feeds::ask::<RunnersCollection>(&socket, &Request::Runners),
    );
    (
        collection.map(|c| c.repos).unwrap_or_default(),
        listed.map(|l| l.repos).unwrap_or_default(),
    )
}

pub(super) async fn load(f: &Facts) -> Load {
    let now = super::pages::now_ms() as f64;
    let (repos, listed_runners) = read(f).await;
    let listed = nodes::listed(&f.ctx).await.unwrap_or_default();
    let (host_os, host_arch, host_name, online, agent_version) = runner_host().await;
    let here = load_here(f, now).await;
    let demand = demand_of(&repos, now);
    let files = tabs::workflows(&repos).unwrap_or_default();
    let totals = &files["totals"];

    let os_label = match host_os.as_str() {
        "linux" => "Linux",
        "windows" => "Windows",
        "macos" => "macOS",
        _ => "",
    };
    let box_demand = demand[os_index(&host_os)];
    let mut machines = vec![o(vec![
        ("id", s("box")),
        ("os", s(&host_os)),
        ("arch", host_arch.clone()),
        ("name", host_name),
        ("online", online),
        ("agentVersion", agent_version),
        ("box", b(true)),
        ("lastSeenAgo", NULL),
        (
            "labels",
            if !os_label.is_empty() && text(Some(&host_arch)).as_deref() != Some("unknown") {
                J::Arr(vec![s("self-hosted"), s(os_label), arch_label(&host_arch)])
            } else {
                arr()
            },
        ),
        ("demand", n(box_demand.0)),
        ("minutes", n(box_demand.1)),
    ])];
    for node in listed.iter().filter(|r| {
        text(field(r, "state")).as_deref() == Some("approved")
            && !matches!(field(r, "light"), Some(J::Bool(true)))
    }) {
        let raw_os = text(field(node, "os")).unwrap_or_default();
        let os = os_of(&raw_os);
        let d = demand[os_index(os)];
        machines.push(o(vec![
            ("id", at(node, "id").clone()),
            ("name", at(node, "name").clone()),
            ("os", s(os)),
            ("arch", at(node, "arch").clone()),
            ("box", b(false)),
            ("online", at(node, "connected").clone()),
            ("agentVersion", at(node, "agentVersion").clone()),
            ("lastSeenAgo", at(node, "lastSeenAgo").clone()),
            (
                "labels",
                J::Arr(vec![
                    s("self-hosted"),
                    match os {
                        "macos" => s("macOS"),
                        "windows" => s("Windows"),
                        _ => at(node, "os").clone(),
                    },
                    arch_label(at(node, "arch")),
                ]),
            ),
            ("demand", n(d.0)),
            ("minutes", n(d.1)),
        ]));
    }

    let (registered, can_list) = registered(&repos, &listed_runners);
    let count = |os: &str| totals["images"][os].as_f64().unwrap_or(0.0);
    Ok(o(vec![
        ("here", here),
        ("machines", J::Arr(machines)),
        ("registered", registered),
        ("canListRunners", b(can_list)),
        (
            "demand",
            J::Arr(
                ["linux", "windows", "macos"]
                    .iter()
                    .map(|os| {
                        let d = demand[os_index(os)];
                        o(vec![
                            ("os", s(os)),
                            ("jobs", n(d.0)),
                            ("minutes", n(d.1)),
                            ("workflows", n(count(os))),
                        ])
                    })
                    .collect(),
            ),
        ),
        (
            "selfHostedInFiles",
            n(totals["selfHosted"].as_f64().unwrap_or(0.0)),
        ),
    ]))
}

/// GitHub's own list per watched repository, and whether any answered the
/// App. Every repository either read named is here, the collection's order
/// first; one whose list did not come is `unreachable`.
fn registered(repos: &[RepoActions], listed: &[RepoRunners]) -> (J, bool) {
    let mut names: Vec<&str> = repos.iter().map(|r| r.full_name.as_str()).collect();
    for l in listed {
        if !names.contains(&l.full_name.as_str()) {
            names.push(&l.full_name);
        }
    }
    let mut registered = vec![];
    for name in names {
        let read = listed.iter().find(|x| x.full_name == name);
        let list = read
            .and_then(|r| r.runners.as_ref())
            .and_then(|v| v["runners"].as_array())
            .map_or(&[][..], Vec::as_slice);
        let short = name.split('/').nth(1).unwrap_or(name);
        registered.push(o(vec![
            ("repo", s(short)),
            ("url", s(&format!("https://github.com/{name}"))),
            (
                "access",
                s(read.map_or("unreachable", |r| r.access.as_str())),
            ),
            (
                "runners",
                J::Arr(
                    list.iter()
                        .map(|x| {
                            let str_of = |k: &str| s(x[k].as_str().unwrap_or_default());
                            o(vec![
                                ("name", str_of("name")),
                                ("os", str_of("os")),
                                ("status", str_of("status")),
                                ("busy", b(x["busy"].as_bool().unwrap_or(false))),
                                (
                                    "labels",
                                    J::Arr(
                                        x["labels"]
                                            .as_array()
                                            .map_or(&[][..], Vec::as_slice)
                                            .iter()
                                            .map(|l| s(l["name"].as_str().unwrap_or_default()))
                                            .collect(),
                                    ),
                                ),
                            ])
                        })
                        .collect(),
                ),
            ),
        ]));
    }
    let can_list = listed.iter().any(|x| x.access == "app");
    (J::Arr(registered), can_list)
}

#[cfg(test)]
pub(super) fn tests_demand(repos: &[RepoActions], now: f64) -> [(f64, f64); 4] {
    demand_of(repos, now)
}
#[cfg(test)]
pub(super) fn tests_arch_os(arch: &J, os: &str) -> (J, &'static str) {
    (arch_label(arch), os_of(os))
}
#[cfg(test)]
pub(super) fn tests_parallel(v: Option<&J>) -> f64 {
    parallel_of(v)
}
#[cfg(test)]
pub(super) fn tests_registered(repos: &[RepoActions], listed: &[RepoRunners]) -> (J, bool) {
    registered(repos, listed)
}
