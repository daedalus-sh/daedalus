//! The runner queue's pass over the controller's `runner_jobs` and `runners`
//! (store history/own.rs), with the pure half of
//! lib/runners.ts beside it. Every thirty seconds, and at once after a
//! job's delivery, the pass:
//!
//!   1. once an hour, moves the machines' runner release
//!      (machines_owner/tail.rs) and drops what is stale or past history;
//!   2. asks GitHub what started each new job's run (the run reader,
//!      [`live`]), and holds a repository while any of its jobs is not
//!      known to be trusted;
//!   3. reads what every machine says of its runners (`nodes.runners`) and
//!      settles the rows it started: up, ended, lost;
//!   4. stops a runner that waited past `IDLE_MAX_MS` with no job left for
//!      it, or that waits on a held repository, and one a machine still runs
//!      with no job and no row here;
//!   5. registers a runner for each queued job no waiting runner covers and a
//!      machine can take (the host's `runner-github` verb), and hands it to
//!      the machine (`nodes.runner_start`).
//!
//! What it does is decided here, from the state now, and done through
//! [`World`]: the same turn the tests run without a machine. A delivered
//! job is written by the webhook's own transaction ([`webhook_job`]).
use super::games::jsonb;
use super::reports::{date_parse, parse};
use anyhow::{Context, Result};
use daedalus_store::history::{Change, Table};
use daedalus_store::Store;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};

pub(crate) mod live;
mod reader;
#[cfg(test)]
mod tests;

const RELEASE_EVERY_MS: f64 = 60.0 * 60_000.0;
/// How long a runner may wait for a job before it is stopped.
const IDLE_MAX_MS: f64 = 10.0 * 60_000.0;
/// A machine gets this long to show a runner it was handed before the row is called lost.
const START_GRACE_MS: f64 = 3.0 * 60_000.0;
/// A machine that left with a runner going is waited for this long.
const AWAY_MAX_MS: f64 = 6.0 * 60.0 * 60_000.0;
/// GitHub gives up on a queued job a self-hosted runner never took after a day.
const QUEUE_MAX_MS: f64 = 24.0 * 60.0 * 60_000.0;
const HISTORY_MS: f64 = 30.0 * 24.0 * 60.0 * 60_000.0;
/// After the host refuses a registration for a repository, it is not asked again this soon.
const REFUSED_HOLD_MS: f64 = 60_000.0;
/// The agent's MAX_PARALLEL_RUNNERS.
const MAX_PARALLEL: i64 = 4;
const SELF_HOSTED: &str = "self-hosted";
const TRUSTED_EVENTS: [&str; 4] = ["push", "workflow_dispatch", "schedule", "release"];

// ── the pure half (lib/runners.ts) ───────────────────────────────────────

/// `machineLabels`: GitHub's three for a self-hosted runner and the
/// machine's network name; empty where GitHub's runner does not run.
pub(in crate::service::web) fn machine_labels(os: &str, arch: &str, net_name: &str) -> Vec<String> {
    let cpu = match arch {
        "aarch64" | "arm64" => "ARM64",
        "x86_64" | "amd64" => "X64",
        _ => return vec![],
    };
    let os = match os {
        "macos" => "macOS",
        "linux" => "Linux",
        "windows" => "Windows",
        _ => return vec![],
    };
    let mut out = vec![SELF_HOSTED.to_owned(), os.to_owned(), cpu.to_owned()];
    if !net_name.is_empty() {
        out.push(net_name.to_owned());
    }
    out
}

fn wants_self_hosted(labels: &[String]) -> bool {
    labels.iter().any(|l| l.to_lowercase() == SELF_HOSTED)
}

/// `labelsCover`: every label the job names, whatever the case.
fn labels_cover(runner: &[String], job: &[String]) -> bool {
    let have: BTreeSet<String> = runner.iter().map(|l| l.to_lowercase()).collect();
    !job.is_empty() && job.iter().all(|l| have.contains(&l.to_lowercase()))
}

fn is_label(l: &str) -> bool {
    (1..=64).contains(&l.len())
        && l.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// What GitHub says started a run: the fields that say whose code it is.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct RunFacts {
    pub(super) event: String,
    pub(super) repository_id: i64,
    pub(super) head_repository_id: Option<i64>,
}

/// `judgeRun`.
fn judge_run(run: &RunFacts) -> (bool, Option<String>) {
    if run.head_repository_id != Some(run.repository_id) {
        return (false, Some("its code comes from a fork".into()));
    }
    if !TRUSTED_EVENTS.contains(&run.event.as_str()) {
        let event: String = js_slice(&run.event, 40);
        return (false, Some(format!("started by {event}, not by a push")));
    }
    (true, None)
}

/// `s.slice(0, n)` in UTF-16 units, as Node cuts a string.
fn js_slice(s: &str, n: usize) -> String {
    let units: Vec<u16> = s.encode_utf16().take(n).collect();
    String::from_utf16_lossy(&units)
}

/// `runnerName`: `dae-<machine>-<8 hex>`.
fn runner_name(net_name: &str, suffix: &str) -> String {
    let mut machine = String::new();
    for c in net_name.to_lowercase().chars() {
        let c = if c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' {
            c
        } else {
            '-'
        };
        if c == '-' && machine.ends_with('-') {
            continue;
        }
        machine.push(c);
    }
    let machine = machine.trim_matches('-');
    let machine: String = machine.chars().take(40).collect();
    let machine = if machine.is_empty() {
        "machine".to_owned()
    } else {
        machine
    };
    format!("dae-{machine}-{suffix}")
}

struct Candidate {
    node: String,
    labels: Vec<String>,
    free: i64,
}

struct Assignment {
    job: i64,
    owner: i64,
    repo: String,
    node: String,
    labels: Vec<String>,
}

/// A repository wherever its account's name went: GitHub's number for the
/// account, and the repository's own name.
type Place = (i64, String);

fn place(owner: i64, repo: &str) -> Place {
    let name = repo.rsplit_once('/').map_or(repo, |(_, name)| name);
    (owner, name.to_lowercase())
}

/// `plan`: oldest job first; a job an idle runner of its repository covers
/// starts nothing, and machines are taken in order, each to its free slots.
fn plan(queue: &[&Job], idle: &[(Place, Vec<String>)], machines: &[Candidate]) -> Vec<Assignment> {
    let mut spare: Vec<(Place, Vec<String>)> = idle.to_vec();
    let mut free: HashMap<&str, i64> = machines.iter().map(|m| (m.node.as_str(), m.free)).collect();
    let mut out = vec![];
    for job in queue {
        if let Some(i) = spare
            .iter()
            .position(|(at, labels)| *at == job.place() && labels_cover(labels, &job.labels))
        {
            spare.remove(i);
            continue;
        }
        let Some(m) = machines.iter().find(|m| {
            free.get(m.node.as_str()).copied().unwrap_or(0) > 0
                && labels_cover(&m.labels, &job.labels)
        }) else {
            continue;
        };
        *free.entry(m.node.as_str()).or_default() -= 1;
        out.push(Assignment {
            job: job.id,
            owner: job.owner,
            repo: job.repo.clone(),
            node: m.node.clone(),
            labels: m.labels.clone(),
        });
    }
    out
}

// ── the rows ─────────────────────────────────────────────────────────────

/// A `runner_jobs` row, and its image.
#[derive(Clone, Debug)]
pub(super) struct Job {
    id: i64,
    /// GitHub's number for the account. 0 on a row from before it was kept:
    /// history, never acted on.
    owner: i64,
    repo: String,
    run_id: i64,
    name: String,
    labels: Vec<String>,
    status: String,
    trusted: Option<bool>,
    trust_note: Option<String>,
    queued_ms: f64,
    image: Map<String, Value>,
}

/// A `runners` row, and its image.
#[derive(Clone, Debug)]
pub(super) struct Runner {
    name: String,
    node: String,
    /// As [`Job::owner`].
    owner: i64,
    repo: String,
    labels: Vec<String>,
    github_id: i64,
    state: String,
    job_id: Option<i64>,
    created_ms: f64,
    image: Map<String, Value>,
}

fn s(o: &Map<String, Value>, k: &str) -> Option<String> {
    o.get(k).and_then(Value::as_str).map(str::to_owned)
}
fn labels_of(o: &Map<String, Value>) -> Vec<String> {
    o.get("labels")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|l| l.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}
fn owner_of(o: &Map<String, Value>) -> i64 {
    o.get("owner_id").and_then(Value::as_i64).unwrap_or(0)
}
fn ms(o: &Map<String, Value>, k: &str) -> f64 {
    s(o, k).and_then(|t| date_parse(&t)).unwrap_or(f64::NAN)
}

impl Job {
    fn place(&self) -> Place {
        place(self.owner, &self.repo)
    }
    fn of(image: Map<String, Value>) -> Option<Self> {
        Some(Self {
            id: image.get("id")?.as_i64()?,
            owner: owner_of(&image),
            repo: s(&image, "repo")?,
            run_id: image.get("run_id")?.as_i64()?,
            name: s(&image, "name")?,
            labels: labels_of(&image),
            status: s(&image, "status")?,
            trusted: image.get("trusted").and_then(Value::as_bool),
            trust_note: s(&image, "trust_note"),
            queued_ms: ms(&image, "queued_at"),
            image,
        })
    }
}

impl Runner {
    fn place(&self) -> Place {
        place(self.owner, &self.repo)
    }
    fn of(image: Map<String, Value>) -> Option<Self> {
        Some(Self {
            name: s(&image, "name")?,
            node: s(&image, "node_id")?,
            owner: owner_of(&image),
            repo: s(&image, "repo")?,
            labels: labels_of(&image),
            github_id: image.get("github_id")?.as_i64()?,
            state: s(&image, "state")?,
            job_id: image.get("job_id").and_then(Value::as_i64),
            created_ms: ms(&image, "created_at"),
            image,
        })
    }
}

/// A time as `to_jsonb` prints a `timestamptz` in UTC.
fn stamp(ms: f64) -> Value {
    jsonb::timestamp_micros((ms.trunc() as i64).saturating_mul(1000))
        .map(Value::String)
        .unwrap_or(Value::Null)
}

/// Now, to the microsecond, as Postgres's `now()` writes it.
fn stamp_now() -> Value {
    jsonb::timestamp_micros(chrono::Utc::now().timestamp_micros())
        .map(Value::String)
        .unwrap_or(Value::Null)
}

/// A row image in `jsonb`'s own spelling, as the capture writes it.
fn canonical(image: &Map<String, Value>) -> Result<String> {
    let text = serde_json::to_string(image)?;
    Ok(jsonb::text(&parse(&text).context("a row image")?))
}

/// One write: an image to put, or a key to delete.
pub(super) enum Put {
    Row(Table, Map<String, Value>),
    Delete(Table, Map<String, Value>),
}

/// The copy's rows of a table, as images.
fn images(store: &Store, table: Table) -> Result<Vec<Map<String, Value>>> {
    store
        .game_images(table)?
        .iter()
        .map(|i| match serde_json::from_str(i)? {
            Value::Object(o) => Ok(o),
            _ => anyhow::bail!("a {} image is not an object", table.name()),
        })
        .collect()
}

/// Writes in one transaction.
fn write(store: &mut Store, puts: &[Put]) -> Result<()> {
    let texts: Vec<(Table, String, bool)> = puts
        .iter()
        .map(|p| {
            Ok(match p {
                Put::Row(t, image) => (*t, canonical(image)?, false),
                Put::Delete(t, key) => (*t, canonical(key)?, true),
            })
        })
        .collect::<Result<_>>()?;
    let changes: Vec<Change<'_>> = texts
        .iter()
        .map(|(table, json, delete)| Change {
            table: *table,
            json,
            delete: *delete,
        })
        .collect();
    store.write_games(&changes)
}

// ── a delivery (core/runners/jobs.ts) ────────────────────────────────────

/// How far a job has come: a delivery that arrives late never moves one back.
fn rank(status: &str) -> u8 {
    match status {
        "queued" => 0,
        "in_progress" => 1,
        _ => 2,
    }
}

/// A delivery, as Node's webhook read it (`readJob`) and hands it by column.
struct Delivery {
    id: i64,
    owner: i64,
    repo: String,
    run_id: i64,
    name: String,
    workflow: Option<String>,
    labels: Vec<String>,
    status: String,
    conclusion: Option<String>,
    runner_name: Option<String>,
    html_url: Option<String>,
    queued_ms: f64,
    started_ms: Option<f64>,
    completed_ms: Option<f64>,
}

fn delivery(o: &Map<String, Value>) -> Result<Delivery> {
    let text = |k: &str, max: usize| -> Result<Option<String>> {
        match o.get(k) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(v)) if v.encode_utf16().count() <= max && !v.contains('\0') => {
                Ok(Some(v.clone()))
            }
            _ => anyhow::bail!("`{k}` is a string of at most {max}"),
        }
    };
    let id = |k: &str| -> Result<i64> {
        o.get(k)
            .and_then(Value::as_i64)
            .filter(|n| (1..=9_007_199_254_740_991).contains(n))
            .with_context(|| format!("`{k}` is a positive integer"))
    };
    let time = |k: &str| -> Result<Option<f64>> {
        match text(k, 64)? {
            None => Ok(None),
            Some(t) => date_parse(&t)
                .filter(|m| m.is_finite())
                .map(Some)
                .with_context(|| format!("`{k}` is a time")),
        }
    };
    let status = text("status", 16)?.context("a status")?;
    anyhow::ensure!(
        matches!(status.as_str(), "queued" | "in_progress" | "completed"),
        "no status `{status}`"
    );
    let repo = text("repo", 201)?.context("a repository")?;
    anyhow::ensure!(
        repo.split_once('/')
            .is_some_and(|(a, n)| !a.is_empty() && !n.is_empty()),
        "a repository is `<account>/<name>`"
    );
    let labels: Vec<String> = match o.get("labels") {
        Some(Value::Array(a)) if a.len() <= 16 => a
            .iter()
            .map(|l| {
                l.as_str()
                    .filter(|l| l.encode_utf16().count() <= 64)
                    .map(str::to_owned)
                    .context("a label is a short string")
            })
            .collect::<Result<_>>()?,
        _ => anyhow::bail!("`labels` is at most 16 strings"),
    };
    Ok(Delivery {
        id: id("id")?,
        owner: id("owner_id")?,
        repo,
        run_id: id("run_id")?,
        name: text("name", 200)?.context("a name")?,
        workflow: text("workflow", 200)?,
        labels,
        status,
        conclusion: text("conclusion", 64)?,
        runner_name: text("runner_name", 64)?,
        html_url: text("html_url", 2048)?.filter(|u| u.starts_with("https://github.com/")),
        queued_ms: time("queued_at")?.context("a queued time")?,
        started_ms: time("started_at")?,
        completed_ms: time("completed_at")?,
    })
}

/// A delivered job (a row only moves forward), then the runner its delivery
/// names took it, planned for the hook to write. The rows are the ones selected
/// inside the delivery transaction, never an earlier passive snapshot.
pub(super) fn webhook_job(
    input: &Value,
    jobs: Vec<String>,
    runners: Vec<String>,
) -> Result<Vec<(Table, String)>> {
    let puts = job_update(input, |table| {
        let rows = match table {
            Table::RunnerJobs => &jobs,
            Table::Runners => &runners,
            _ => anyhow::bail!("not a runner table"),
        };
        rows.iter().map(|r| Ok(serde_json::from_str(r)?)).collect()
    })?;
    puts.into_iter()
        .map(|p| match p {
            Put::Row(t, m) => Ok((t, canonical(&m)?)),
            Put::Delete(_, _) => anyhow::bail!("unexpected runner deletion"),
        })
        .collect()
}

fn job_update(
    input: &Value,
    rows: impl Fn(Table) -> Result<Vec<Map<String, Value>>>,
) -> Result<Vec<Put>> {
    let o = input.as_object().context("a job is an object")?;
    let d = delivery(o)?;
    let opt = |v: &Option<String>| v.clone().map_or(Value::Null, Value::String);
    let opt_time = |v: Option<f64>| v.map_or(Value::Null, stamp);
    let mut puts = vec![];
    let jobs = rows(Table::RunnerJobs)?;
    let held = jobs
        .into_iter()
        .find(|j| j.get("id").and_then(Value::as_i64) == Some(d.id));
    match held {
        None => {
            let mut row = Map::new();
            row.insert("id".into(), json!(d.id));
            row.insert("owner_id".into(), json!(d.owner));
            row.insert("repo".into(), json!(d.repo));
            row.insert("run_id".into(), json!(d.run_id));
            row.insert("name".into(), json!(d.name));
            row.insert("workflow".into(), opt(&d.workflow));
            row.insert("labels".into(), json!(d.labels));
            row.insert("status".into(), json!(d.status));
            row.insert("conclusion".into(), opt(&d.conclusion));
            row.insert("runner_name".into(), opt(&d.runner_name));
            row.insert("trusted".into(), Value::Null);
            row.insert("trust_note".into(), Value::Null);
            row.insert("html_url".into(), opt(&d.html_url));
            row.insert("queued_at".into(), stamp(d.queued_ms));
            row.insert("started_at".into(), opt_time(d.started_ms));
            row.insert("completed_at".into(), opt_time(d.completed_ms));
            row.insert("updated_at".into(), stamp_now());
            puts.push(Put::Row(Table::RunnerJobs, row));
        }
        Some(mut row) => {
            let now = s(&row, "status").map_or(0, |st| rank(&st));
            if now <= rank(&d.status) {
                row.insert("owner_id".into(), json!(d.owner));
                row.insert("repo".into(), json!(d.repo));
                row.insert("status".into(), json!(d.status));
                row.insert("conclusion".into(), opt(&d.conclusion));
                row.insert("runner_name".into(), opt(&d.runner_name));
                row.insert("html_url".into(), opt(&d.html_url));
                row.insert("started_at".into(), opt_time(d.started_ms));
                row.insert("completed_at".into(), opt_time(d.completed_ms));
                row.insert("updated_at".into(), stamp_now());
                puts.push(Put::Row(Table::RunnerJobs, row));
            }
        }
    }
    if let (Some(runner), true) = (&d.runner_name, d.status != "queued") {
        for mut r in rows(Table::Runners)? {
            if s(&r, "name").as_deref() == Some(runner.as_str())
                && r.get("job_id").is_none_or(Value::is_null)
            {
                r.insert("job_id".into(), json!(d.id));
                puts.push(Put::Row(Table::Runners, r));
            }
        }
    }
    Ok(puts)
}

// ── the pass ─────────────────────────────────────────────────────────────

/// A machine of the registry, as the pass reads it.
#[derive(Clone, Debug)]
pub(super) struct Machine {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) os: String,
    pub(super) arch: String,
    pub(super) approved: bool,
    pub(super) runners: bool,
}

/// What GitHub could say of a run.
pub(super) enum Judged {
    Facts(RunFacts),
    /// No token for the repository's account: the job waits.
    NoToken(String),
    /// GitHub did not say.
    NoAnswer,
}

/// Everything the pass reads and does outside its own reasoning.
pub(super) trait World {
    fn now_ms(&self) -> f64;
    fn jobs(&mut self) -> Result<Vec<Job>>;
    fn runners(&mut self) -> Result<Vec<Runner>>;
    fn write(&mut self, puts: &[Put]) -> Result<()>;
    fn machines(&mut self) -> Result<Vec<Machine>>;
    /// `nodes.runners` for one machine; None when the controller could not
    /// be asked.
    fn report(&mut self, node: &str) -> Option<Value>;
    fn judge(&mut self, owner: i64, repo: &str, run: i64) -> Judged;
    fn register(
        &mut self,
        owner: i64,
        repo: &str,
        run: i64,
        name: &str,
        labels: &[String],
    ) -> Result<(i64, String), String>;
    fn remove(&mut self, owner: i64, repo: &str, github_id: i64) -> Result<(), String>;
    fn start(&mut self, node: &str, name: &str, repo: &str, jitconfig: &str) -> Result<(), String>;
    fn stop(&mut self, node: &str, name: &str) -> Result<(), String>;
    /// `refreshRunnerPins`: the machines it could not move, and why.
    fn refresh_pins(&mut self) -> Vec<(String, String)>;
    /// Eight random hex digits.
    fn suffix(&mut self) -> String;
}

/// What lasts between passes.
#[derive(Default)]
pub(super) struct Slot {
    release_at: f64,
    held: HashMap<Place, f64>,
    pub(super) notes: Vec<String>,
    pub(super) at: Option<String>,
}

fn iso(ms: f64) -> Option<String> {
    chrono::DateTime::from_timestamp_millis(ms as i64)
        .map(|t| t.to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
}

fn update(image: &Map<String, Value>, set: &[(&str, Value)]) -> Map<String, Value> {
    let mut row = image.clone();
    for (k, v) in set {
        row.insert((*k).to_owned(), v.clone());
    }
    row
}

fn key(table: Table, image: &Map<String, Value>) -> Map<String, Value> {
    table
        .key_columns()
        .iter()
        .filter_map(|c| image.get(*c).map(|v| ((*c).to_owned(), v.clone())))
        .collect()
}

/// One pass. A failure of the copy stops it; what GitHub or a machine
/// refuses is a note.
pub(super) fn pass(w: &mut dyn World, s: &mut Slot) -> Result<()> {
    let now = w.now_ms();
    let mut notes: Vec<String> = vec![];

    if now >= s.release_at {
        s.release_at = now + RELEASE_EVERY_MS;
        for (id, reason) in w.refresh_pins() {
            notes.push(format!("runner release for {id}: {reason}"));
        }
        let mut puts = vec![];
        for j in w.jobs()? {
            let stale = j.status == "queued" && j.queued_ms < now - QUEUE_MAX_MS;
            let old = j.status != "queued" && j.queued_ms < now - HISTORY_MS;
            if stale || old {
                puts.push(Put::Delete(
                    Table::RunnerJobs,
                    key(Table::RunnerJobs, &j.image),
                ));
            }
        }
        for r in w.runners()? {
            if r.state == "ended" && r.created_ms < now - HISTORY_MS {
                puts.push(Put::Delete(Table::Runners, key(Table::Runners, &r.image)));
            }
        }
        if !puts.is_empty() {
            w.write(&puts)?;
        }
    }

    judge_new(w, &mut notes)?;
    let queued = queued_jobs(w.jobs()?);
    let mut live: Vec<Runner> = w
        .runners()?
        .into_iter()
        .filter(|r| r.state == "starting" || r.state == "up")
        .collect();
    live.sort_by(|a, b| a.created_ms.total_cmp(&b.created_ms));
    let held: BTreeMap<Place, String> = queued
        .iter()
        .filter(|j| j.trusted != Some(true))
        .map(|j| (j.place(), j.repo.to_lowercase()))
        .collect();
    for j in &queued {
        if j.trusted == Some(false) {
            let why = j
                .trust_note
                .clone()
                .unwrap_or_else(|| "its run is not trusted".into());
            notes.push(format!("{} · {}: no runner, {why}", j.repo, j.name));
        }
    }
    for r in held.values() {
        notes.push(format!("{r}: no runner starts while that job waits"));
    }
    if queued.is_empty() && live.is_empty() {
        s.notes = notes;
        s.at = iso(now);
        return Ok(());
    }

    // ── the machines ─────────────────────────────────────────────────────
    struct Seen {
        m: Machine,
        labels: Vec<String>,
        doc: Option<Value>,
    }
    let mut machines: Vec<Seen> = vec![];
    for m in w.machines()? {
        if !(m.approved && (m.runners || live.iter().any(|r| r.node == m.id))) {
            continue;
        }
        let doc = w.report(&m.id);
        let labels = if m.runners {
            machine_labels(&m.os, &m.arch, &m.name)
        } else {
            vec![]
        };
        machines.push(Seen { m, labels, doc });
    }
    let find = |id: &str| machines.iter().find(|x| x.m.id == id);
    let connected =
        |doc: &Value| doc["connected"] == Value::Bool(true) && doc["runners"].is_object();

    // ── settle what was started ──────────────────────────────────────────
    let mut still: Vec<Runner> = vec![];
    for r in live {
        let age = now - r.created_ms;
        let outcome: Option<String> = match find(&r.node) {
            None => Some("the computer is no longer approved".into()),
            Some(seen) => match &seen.doc {
                Some(doc) if connected(doc) => {
                    let runs = doc["runners"]["runs"]
                        .as_array()
                        .cloned()
                        .unwrap_or_default();
                    match runs
                        .iter()
                        .find(|x| x["name"].as_str() == Some(r.name.as_str()))
                    {
                        None => {
                            let received = doc["received_at"]
                                .as_str()
                                .and_then(date_parse)
                                .unwrap_or(f64::NAN);
                            if received <= now && received > r.created_ms + START_GRACE_MS {
                                Some("the computer has no record of it".into())
                            } else if age > AWAY_MAX_MS {
                                Some("the computer did not report back".into())
                            } else {
                                None
                            }
                        }
                        Some(run) => {
                            let phase = run["phase"].as_str().unwrap_or("");
                            if matches!(phase, "finished" | "failed" | "stopped") {
                                let message = run["message"].as_str().unwrap_or("");
                                Some(if message.is_empty() { phase } else { message }.to_owned())
                            } else {
                                if phase == "running" && r.state == "starting" {
                                    let up = update(&r.image, &[("state", json!("up"))]);
                                    w.write(&[Put::Row(Table::Runners, up)])?;
                                }
                                None
                            }
                        }
                    }
                }
                _ => (age > AWAY_MAX_MS).then(|| "the computer did not come back".into()),
            },
        };
        let Some(outcome) = outcome else {
            still.push(r);
            continue;
        };
        // A runner that took a job removed itself; one that did not is still
        // listed on the repository: the row stays until removal succeeds.
        if r.job_id.is_none() && r.owner != 0 {
            if let Err(reason) = w.remove(r.owner, &r.repo, r.github_id) {
                notes.push(format!(
                    "{} is still registered on {}: {reason}",
                    r.name, r.repo
                ));
                still.push(r);
                continue;
            }
        }
        let ended = update(
            &r.image,
            &[
                ("state", json!("ended")),
                ("outcome", json!(outcome)),
                ("ended_at", stamp(now)),
            ],
        );
        w.write(&[Put::Row(Table::Runners, ended)])?;
    }

    // ── end what a machine still runs and no row tracks ──────────────────
    // A machine that slept through its runner's row keeps the runner, and the
    // runner keeps the slot: nothing else would ever end it. One that has a
    // job is left to finish it. Until they are gone they fill their slots.
    let mut untracked: HashMap<String, i64> = HashMap::new();
    for seen in &machines {
        let Some(doc) = seen.doc.as_ref().filter(|d| connected(d)) else {
            continue;
        };
        for run in doc["runners"]["runs"].as_array().into_iter().flatten() {
            let name = run["name"].as_str().unwrap_or("");
            if !matches!(run["phase"].as_str(), Some("preparing" | "running"))
                || still.iter().any(|r| r.name == name)
            {
                continue;
            }
            *untracked.entry(seen.m.id.clone()).or_default() += 1;
            if run["job"].is_null() {
                if let Err(e) = w.stop(&seen.m.id, name) {
                    notes.push(format!("{name} could not be stopped: {e}"));
                }
            }
        }
    }

    let queue: Vec<&Job> = queued
        .iter()
        .filter(|j| {
            !held.contains_key(&j.place())
                && !still.iter().any(|r| r.job_id == Some(j.id))
                && wants_self_hosted(&j.labels)
                && j.labels.iter().all(|l| is_label(l))
        })
        .collect();

    // ── stop what waits for nothing ──────────────────────────────────────
    let mut waiting: Vec<&Runner> = vec![];
    for r in &still {
        if r.job_id.is_some() {
            continue;
        }
        let wanted = queue
            .iter()
            .any(|j| j.place() == r.place() && labels_cover(&r.labels, &j.labels));
        if held.contains_key(&r.place()) || (!wanted && now - r.created_ms > IDLE_MAX_MS) {
            if let Err(e) = w.stop(&r.node, &r.name) {
                notes.push(format!("{} could not be stopped: {e}", r.name));
            }
            // The machine's next document says `stopped`, and the next pass ends the row.
            continue;
        }
        waiting.push(r);
    }

    // ── start what the queue needs ───────────────────────────────────────
    let idle: Vec<(Place, Vec<String>)> = waiting
        .iter()
        .map(|r| (r.place(), r.labels.clone()))
        .collect();
    let mut candidates = vec![];
    for seen in &machines {
        let Some(doc) = seen.doc.as_ref().filter(|d| connected(d)) else {
            continue;
        };
        if seen.labels.is_empty() {
            continue;
        }
        let runners = &doc["runners"];
        if runners["enabled"] != Value::Bool(true) {
            continue;
        }
        if let Some(blocked) = runners["blocked"].as_str() {
            if queue.iter().any(|j| labels_cover(&seen.labels, &j.labels)) {
                notes.push(format!("{}: {blocked}", seen.m.name));
            }
            continue;
        }
        let going = still.iter().filter(|r| r.node == seen.m.id).count() as i64
            + untracked.get(&seen.m.id).copied().unwrap_or(0);
        let slots = runners["slots"].as_i64().unwrap_or(0);
        candidates.push(Candidate {
            node: seen.m.id.clone(),
            labels: seen.labels.clone(),
            free: (slots.min(MAX_PARALLEL) - going).max(0),
        });
    }

    let ready: Vec<&Job> = queue
        .iter()
        .copied()
        .filter(|j| s.held.get(&j.place()).copied().unwrap_or(0.0) <= now)
        .collect();
    for a in plan(&ready, &idle, &candidates) {
        let at = place(a.owner, &a.repo);
        if s.held.get(&at).copied().unwrap_or(0.0) > now {
            continue;
        }
        let Some(seen) = find(&a.node) else { continue };
        let name = runner_name(&seen.m.name, &w.suffix());
        let Some(run) = queued.iter().find(|j| j.id == a.job).map(|j| j.run_id) else {
            continue;
        };
        let (github_id, jitconfig) = match w.register(a.owner, &a.repo, run, &name, &a.labels) {
            Ok(r) => r,
            Err(reason) => {
                s.held.insert(at, now + REFUSED_HOLD_MS);
                notes.push(format!("{}: {reason}", a.repo));
                continue;
            }
        };
        let version = seen
            .doc
            .as_ref()
            .and_then(|d| d["runners"]["version"].as_str())
            .map_or(Value::Null, |v| json!(v));
        let mut row = Map::new();
        row.insert("name".into(), json!(name));
        row.insert("node_id".into(), json!(a.node));
        row.insert("owner_id".into(), json!(a.owner));
        row.insert("repo".into(), json!(a.repo));
        row.insert("labels".into(), json!(a.labels));
        row.insert("github_id".into(), json!(github_id));
        row.insert("state".into(), json!("starting"));
        row.insert("job_id".into(), Value::Null);
        row.insert("outcome".into(), Value::Null);
        row.insert("version".into(), version);
        row.insert("created_at".into(), stamp(now));
        row.insert("ended_at".into(), Value::Null);
        w.write(&[Put::Row(Table::Runners, row)])?;
        if let Err(e) = w.start(&a.node, &name, &a.repo, &jitconfig) {
            // The machine may already be running it. Keep the durable
            // starting row, never replay the credential, and reconcile
            // against its next report.
            notes.push(format!(
                "{} did not confirm {name} ({e}). Waiting for its report.",
                seen.m.name
            ));
        }
    }

    for j in &queue {
        if !machines.iter().any(|m| labels_cover(&m.labels, &j.labels)) {
            notes.push(format!(
                "{} job {}: no machine carries {}",
                j.repo,
                j.id,
                j.labels.join(", ")
            ));
        }
    }
    let mut seen = BTreeSet::new();
    notes.retain(|n| seen.insert(n.clone()));
    notes.truncate(20);
    s.notes = notes;
    s.at = iso(now);
    Ok(())
}

/// `queuedJobs`: the queue, oldest first.
fn queued_jobs(jobs: Vec<Job>) -> Vec<Job> {
    let mut q: Vec<Job> = jobs
        .into_iter()
        .filter(|j| j.status == "queued" && j.owner != 0)
        .collect();
    q.sort_by(|a, b| a.queued_ms.total_cmp(&b.queued_ms).then(a.id.cmp(&b.id)));
    q
}

/// `judgeNew`: ask GitHub what started the run of each queued job not yet
/// judged, once per run.
fn judge_new(w: &mut dyn World, notes: &mut Vec<String>) -> Result<()> {
    let fresh: Vec<Job> = queued_jobs(w.jobs()?)
        .into_iter()
        .filter(|j| j.trusted.is_none())
        .collect();
    let mut seen = BTreeSet::new();
    for j in &fresh {
        if !seen.insert(j.run_id) {
            continue;
        }
        let facts = match w.judge(j.owner, &j.repo, j.run_id) {
            Judged::Facts(f) => f,
            Judged::NoToken(account) => {
                notes.push(format!(
                    "{} · {}: the GitHub App has no token for {account}, so it waits",
                    j.repo, j.name
                ));
                continue;
            }
            Judged::NoAnswer => {
                notes.push(format!(
                    "{} · {}: GitHub did not say what started its run, so it waits",
                    j.repo, j.name
                ));
                continue;
            }
        };
        let (trusted, note) = judge_run(&facts);
        // `setTrust`: every job of the run.
        let puts: Vec<Put> = w
            .jobs()?
            .into_iter()
            .filter(|x| x.run_id == j.run_id)
            .map(|x| {
                Put::Row(
                    Table::RunnerJobs,
                    update(
                        &x.image,
                        &[
                            ("trusted", json!(trusted)),
                            (
                                "trust_note",
                                note.clone().map_or(Value::Null, Value::String),
                            ),
                        ],
                    ),
                )
            })
            .collect();
        if !puts.is_empty() {
            w.write(&puts)?;
        }
    }
    Ok(())
}
