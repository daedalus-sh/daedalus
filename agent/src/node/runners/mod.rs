//! GitHub Actions runners on this machine, one job each.
//!
//! The box decides and registers; this end holds GitHub's own runner
//! program ready and runs it. For every job a workflow queues for this
//! machine, the box asks GitHub for a just-in-time config — a credential
//! for one runner that takes one job and is then forgotten by GitHub — and
//! sends it here (`runner_start`). The agent unpacks a fresh copy of the
//! release, starts it as a job of the OS in the user's session
//! (`os::runner`), watches it to its end and removes what it left. Nothing
//! of GitHub's runs between jobs.
//!
//! ```text
//! runner_start ─→ preparing ─→ running ─→ finished   (the runner exited 0)
//!                     │           ├─────→ failed     (another status, or its job is gone)
//!                     └→ failed   └─────→ stopped    (runner_stop)
//! ```
//!
//! **The release.** The policy pins one (`runners.pin`): GitHub's archive
//! for this OS and processor, by URL, size and SHA-256, which the box moves
//! when a newer one is out (GitHub stops handing jobs to a runner release
//! two months old). It is downloaded when the pin changes, kept only when
//! it is exactly the pinned bytes (update/ `download_verified`), in
//! `<data>/runners/cache/`, and checked again when the agent starts. A
//! download that failed is tried again every `RETRY`.
//!
//! **A run outlives the agent.** It is the OS's job, not a child: an agent
//! that updates or restarts mid-job finds it again from
//! `<data>/runners/active.json` and goes on watching. A run whose job is
//! gone when it looks — the user logged out, the machine restarted — ended
//! `failed`.
//!
//! **What the box reads.** The `runners` document (link/wire.rs
//! `name::RUNNERS`): whether a runner can start now and why not, the
//! release held, and the runs — those going and the last `MAX_RUNS` that
//! ended — each with the last lines the runner itself printed. A job's own
//! output never passes here: the runner sends it to GitHub.
//!
//! While a run has a job the machine is held awake (power.rs); closing a
//! laptop's lid still puts it to sleep.
//!
//! A runner executes a repository's code as the machine's user, with what
//! that user can reach. That is the box's decision per machine
//! (`runners.enabled`, off unless it says so) and per repository; this end
//! only refuses what its policy does not allow.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::core::shared::Shared;
use crate::core::state::now_rfc3339;
use crate::jobs::JobState;
use crate::link::wire::{ProviderPin, RunnersPolicy};
use crate::os::runner as os;
use crate::util::{LockExt, Shutdown};

mod model;

pub use model::{
    check, check_name, check_pin, check_repo, clip, pin_digest, pin_file, ReleasePhase, RunPhase,
    RunnerRun, RunnerStartParams, RunnerStopParams, RunnersReport, MAX_ARCHIVE, MAX_JITCONFIG,
    MAX_LOG_LINE, MAX_LOG_LINES, MAX_NAME, MAX_REPO, MAX_RUNS, MAX_TEXT, RUNNER_RELEASES,
};

/// How often the loop looks at its runs and the policy.
const POLL: Duration = Duration::from_secs(2);
/// How long after a failed download the next one starts.
const RETRY: Duration = Duration::from_secs(300);
/// The most of a run's log read for its tail.
const TAIL_BYTES: u64 = 64 * 1024;
/// How often a run's processes are measured: each measure moves the
/// document, which the link then sends.
const COST_EVERY: Duration = Duration::from_secs(10);

/// The account a run executes as (`os::runner::account`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    pub uid: u32,
    pub gid: u32,
    pub name: String,
    pub home: PathBuf,
}

/// A run that has not ended, with whom it runs as.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Active {
    run: RunnerRun,
    account: Account,
}

/// Where the pinned release stands.
#[derive(Default)]
struct Release {
    /// The pin this is about.
    pin: Option<ProviderPin>,
    phase: ReleasePhase,
    message: String,
    /// The verified archive, once `Ready`.
    archive: Option<PathBuf>,
    failed_at: Option<Instant>,
}

#[derive(Default)]
struct Hub {
    report: Option<RunnersReport>,
    active: Vec<Active>,
    /// Newest last, at most `MAX_RUNS`.
    ended: Vec<RunnerRun>,
    /// Runs the box asked to end.
    stops: Vec<String>,
    /// Each run's last measure: its processes' total processor time, and when.
    costs: std::collections::HashMap<String, (u64, Instant)>,
    release: Release,
    /// The runs changed since `active.json` was written.
    dirty: bool,
}

/// The runners' state, shared by their loop, the link's two verbs and the
/// link's push.
#[derive(Default)]
pub struct RunnersHub(Mutex<Hub>);

/// Why a verb was refused.
#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    /// Not possible now; the box may try again.
    Unavailable(String),
    /// Every slot is taken.
    Busy(String),
}

impl RunnersHub {
    /// The document as the loop last wrote it; None before its first look.
    pub fn get(&self) -> Option<RunnersReport> {
        self.0.lock_ok().report.clone()
    }

    /// Take a slot for `name`: the release must be ready, the name free and
    /// a slot open. Answers with the archive to unpack.
    fn claim(
        &self,
        name: &str,
        repo: &str,
        account: &Account,
        slots: usize,
    ) -> Result<PathBuf, Refused> {
        let mut h = self.0.lock_ok();
        let (Some(archive), Some(pin)) = (h.release.archive.clone(), h.release.pin.clone()) else {
            return Err(Refused::Unavailable(match h.release.phase {
                ReleasePhase::Downloading => "the runner release is still downloading".into(),
                ReleasePhase::Failed => format!(
                    "the runner release was not downloaded: {}",
                    h.release.message
                ),
                _ => "your home pinned no runner release for this computer".into(),
            }));
        };
        if h.active.iter().any(|a| a.run.name == name) {
            return Err(Refused::Unavailable(format!(
                "a runner named {name} is already running here"
            )));
        }
        if h.active.len() >= slots {
            return Err(Refused::Busy(format!(
                "this computer runs {slots} runner(s) at once, and all are taken"
            )));
        }
        h.active.push(Active {
            run: RunnerRun {
                name: name.to_string(),
                repo: repo.to_string(),
                phase: RunPhase::Preparing,
                message: "unpacking the runner".into(),
                version: pin.version,
                started_at: now_rfc3339(),
                ..Default::default()
            },
            account: account.clone(),
        });
        h.dirty = true;
        Ok(archive)
    }

    /// A preparing run is running.
    fn started(&self, name: &str) {
        let mut h = self.0.lock_ok();
        if let Some(a) = h.active.iter_mut().find(|a| a.run.name == name) {
            a.run.phase = RunPhase::Running;
            a.run.message = "started; waiting for its job".into();
            h.dirty = true;
        }
    }

    /// A run ended: out of the active ones, kept among the last.
    fn end(
        &self,
        name: &str,
        phase: RunPhase,
        message: &str,
        exit: Option<i32>,
        tail: Vec<String>,
    ) {
        let mut h = self.0.lock_ok();
        let Some(at) = h.active.iter().position(|a| a.run.name == name) else {
            return;
        };
        let mut run = h.active.remove(at).run;
        run.phase = phase;
        run.message = clip(message, MAX_TEXT);
        run.exit = exit;
        run.step = None;
        run.cpu_percent = None;
        run.memory_bytes = None;
        run.ended_at = Some(now_rfc3339());
        if !tail.is_empty() {
            run.log_tail = tail;
        }
        h.ended.push(run);
        let over = h.ended.len().saturating_sub(MAX_RUNS);
        h.ended.drain(..over);
        h.stops.retain(|s| s != name);
        h.costs.remove(name);
        h.dirty = true;
    }

    /// Ask the loop to end `name`; false when no such run is going.
    fn ask_stop(&self, name: &str) -> bool {
        let mut h = self.0.lock_ok();
        if !h.active.iter().any(|a| a.run.name == name) {
            return false;
        }
        if !h.stops.iter().any(|s| s == name) {
            h.stops.push(name.to_string());
        }
        true
    }
}

// ── the two verbs ─────────────────────────────────────────────────────────

/// `runner_start`: checked against the policy, the account and the slots,
/// then unpacked and started on a thread of its own; the caller
/// acknowledges at once and the phases ride the document.
pub fn start(shared: &Arc<Shared>, params: RunnerStartParams) -> Result<(), Refused> {
    let policy = shared.settings.policy().runners;
    if !policy.enabled {
        return Err(Refused::Unavailable(
            "runners are off for this computer".into(),
        ));
    }
    let account = os::account().map_err(Refused::Unavailable)?;
    let archive = shared
        .runners
        .claim(&params.name, &params.repo, &account, policy.slots())?;
    tracing::info!(runner = %params.name, user = %account.name, "your home asked for a runner");
    let shared2 = Arc::clone(shared);
    let name = params.name.clone();
    let spawned = std::thread::Builder::new()
        .name("runner-start".into())
        .spawn(
            move || match os::launch(&account, &params.name, &archive, &params.jitconfig) {
                Ok(()) => {
                    tracing::info!(runner = %params.name, "runner started");
                    shared2.runners.started(&params.name);
                }
                Err(e) => {
                    tracing::warn!(runner = %params.name, error = %e, "runner not started");
                    os::clean(&account, &params.name);
                    shared2
                        .runners
                        .end(&params.name, RunPhase::Failed, &e, None, Vec::new());
                }
            },
        );
    if spawned.is_err() {
        let why = "could not start the runner's thread";
        shared
            .runners
            .end(&name, RunPhase::Failed, why, None, Vec::new());
        return Err(Refused::Unavailable(why.into()));
    }
    Ok(())
}

/// `runner_stop`: the loop ends the run at its next look.
pub fn stop(shared: &Arc<Shared>, params: &RunnerStopParams) -> Result<(), Refused> {
    if shared.runners.ask_stop(&params.name) {
        tracing::info!(runner = %params.name, "your home asked to stop a runner");
        Ok(())
    } else {
        Err(Refused::Unavailable(format!(
            "no runner named {} is running here",
            params.name
        )))
    }
}

// ── the files ─────────────────────────────────────────────────────────────

fn runners_dir() -> PathBuf {
    crate::core::paths::data_dir().join("runners")
}

fn cache_dir() -> PathBuf {
    runners_dir().join("cache")
}

fn active_path() -> PathBuf {
    runners_dir().join("active.json")
}

fn load_active() -> Vec<Active> {
    std::fs::read(active_path())
        .ok()
        .and_then(|b| serde_json::from_slice::<Vec<Active>>(&b).ok())
        .unwrap_or_default()
        .into_iter()
        .filter(|a| check_name(&a.run.name).is_ok())
        .collect()
}

fn save_active(active: &[Active]) {
    let path = active_path();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let bytes = serde_json::to_vec(active).unwrap_or_default();
    if let Err(e) = crate::util::write_atomic(&path, &bytes, crate::util::Access::Private) {
        tracing::warn!(error = %e, "the running runners were not recorded");
    }
}

/// Whether `path` is exactly `size` bytes of `sha256`.
fn is_release(path: &Path, size: u64, sha256: &[u8; 32]) -> bool {
    use sha2::Digest;
    use std::io::Read;
    let Ok(mut f) = std::fs::File::open(path) else {
        return false;
    };
    if f.metadata().map(|m| m.len()).ok() != Some(size) {
        return false;
    }
    let mut hash = sha2::Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        match f.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => hash.update(&buf[..n]),
            Err(_) => return false,
        }
    }
    hash.finalize().as_slice() == sha256
}

/// The pinned archive on disk: the one already there when it is the pinned
/// bytes, a fresh download otherwise; every other file in the cache goes.
fn fetch(pin: &ProviderPin) -> Result<PathBuf, String> {
    let digest = pin_digest(pin).ok_or("the pin's sha256 is not 32 bytes of hex")?;
    let dir = cache_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let path = dir.join(pin_file(pin));
    if !is_release(&path, pin.size, &digest) {
        tracing::info!(version = %pin.version, bytes = pin.size, "downloading the runner release");
        crate::node::update::download_verified(&pin.url, &path, pin.size, &digest)
            .map_err(|e| format!("{e:#}"))?;
    }
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for e in entries.flatten() {
            if e.path() != path {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    Ok(path)
}

/// The last lines of a run's log, each cut to its bound.
fn log_tail(path: &Path) -> Vec<String> {
    tail_lines(&read_tail(path))
}

/// The end of a file a run wrote. It is the user's file: never followed
/// through a link.
fn read_tail(path: &Path) -> String {
    use std::io::{Read, Seek, SeekFrom};
    let mut opts = std::fs::OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NOFOLLOW);
    }
    let Ok(mut f) = opts.open(path) else {
        return String::new();
    };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    if f.seek(SeekFrom::Start(len.saturating_sub(TAIL_BYTES)))
        .is_err()
    {
        return String::new();
    }
    let mut bytes = Vec::new();
    if f.take(TAIL_BYTES).read_to_end(&mut bytes).is_err() {
        return String::new();
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// The job a runner took, from what it printed (`Running job: <name>`).
pub fn job_of(lines: &[String]) -> Option<String> {
    const MARK: &str = "Running job: ";
    lines.iter().rev().find_map(|l| {
        let at = l.find(MARK)?;
        let name = l[at + MARK.len()..].trim();
        (!name.is_empty()).then(|| clip(name, MAX_TEXT))
    })
}

/// The step a job is on, from the end of the runner's worker log
/// (`Processing step: DisplayName='<name>'`).
pub fn step_of(text: &str) -> Option<String> {
    const MARK: &str = "Processing step: DisplayName='";
    text.lines().rev().find_map(|l| {
        let at = l.find(MARK)?;
        let rest = &l[at + MARK.len()..];
        let name = rest[..rest.rfind('\'')?].trim();
        (!name.is_empty()).then(|| clip(name, MAX_TEXT))
    })
}

/// Processor use as a percentage of one core, from two measures of total
/// processor time. Processes that ended between them take their time with
/// them, so a total may fall: that reads as nothing used.
pub fn cpu_percent(before_ms: u64, now_ms: u64, elapsed: Duration) -> u32 {
    let wall = elapsed.as_millis().max(1);
    let used = u128::from(now_ms.saturating_sub(before_ms));
    u32::try_from(used * 100 / wall).unwrap_or(u32::MAX)
}

/// The last `MAX_LOG_LINES` lines of `text` that say something.
pub fn tail_lines(text: &str) -> Vec<String> {
    let lines: Vec<String> = text
        .lines()
        .map(|l| clip(l.trim_end(), MAX_LOG_LINE))
        .filter(|l| !l.trim().is_empty())
        .collect();
    let from = lines.len().saturating_sub(MAX_LOG_LINES);
    lines[from..].to_vec()
}

/// How a runner that left by itself ended, from its job's exit status.
pub fn outcome(status: &str) -> (RunPhase, String, Option<i32>) {
    match status.parse::<i32>() {
        Ok(0) => (RunPhase::Finished, "the runner finished".into(), Some(0)),
        Ok(code) => (
            RunPhase::Failed,
            format!("the runner exited with status {code}"),
            Some(code),
        ),
        Err(_) => (
            RunPhase::Failed,
            format!("the runner ended: {status}"),
            None,
        ),
    }
}

// ── the loop ──────────────────────────────────────────────────────────────

/// Why no runner can start here now; None when one can.
fn blocked(
    policy: &RunnersPolicy,
    release: ReleasePhase,
    release_message: &str,
    account: &Result<Account, String>,
) -> Option<String> {
    if !os::SUPPORTED {
        return account.as_ref().err().cloned();
    }
    if !policy.enabled {
        return Some("runners are off for this computer".into());
    }
    match release {
        ReleasePhase::Ready => {}
        ReleasePhase::Downloading => return Some("the runner release is downloading".into()),
        ReleasePhase::Failed => {
            return Some(clip(
                &format!("the runner release was not downloaded: {release_message}"),
                MAX_TEXT,
            ))
        }
        _ => return Some("your home pinned no runner release for this computer".into()),
    }
    account.as_ref().err().map(|e| clip(e, MAX_TEXT))
}

/// Bring the release to what the policy pins, starting a download on a
/// thread of its own when one is due.
fn converge_release(shared: &Arc<Shared>, policy: &RunnersPolicy) {
    let want = policy.enabled.then(|| policy.pin.clone()).flatten();
    let mut h = shared.runners.0.lock_ok();
    if h.release.phase == ReleasePhase::Downloading {
        return;
    }
    if h.release.pin != want {
        h.release = Release {
            pin: want.clone(),
            ..Default::default()
        };
        if want.is_none() && h.active.is_empty() {
            let _ = std::fs::remove_dir_all(cache_dir());
        }
    }
    let Some(pin) = want else {
        return;
    };
    let due = match h.release.phase {
        ReleasePhase::None => true,
        ReleasePhase::Failed => h.release.failed_at.is_none_or(|at| at.elapsed() >= RETRY),
        _ => false,
    };
    if !due {
        return;
    }
    if let Err(why) = check_pin(&pin) {
        h.release.phase = ReleasePhase::Failed;
        h.release.message = clip(&why, MAX_TEXT);
        h.release.failed_at = Some(Instant::now());
        return;
    }
    h.release.phase = ReleasePhase::Downloading;
    h.release.message = format!("downloading {}", pin.version);
    drop(h);
    let shared2 = Arc::clone(shared);
    let spawned = std::thread::Builder::new()
        .name("runner-release".into())
        .spawn(move || {
            let got = fetch(&pin);
            let mut h = shared2.runners.0.lock_ok();
            match got {
                Ok(path) => {
                    tracing::info!(version = %pin.version, "the runner release is ready");
                    h.release.phase = ReleasePhase::Ready;
                    h.release.message = String::new();
                    h.release.archive = Some(path);
                    h.release.failed_at = None;
                }
                Err(e) => {
                    tracing::warn!(version = %pin.version, error = %e, "the runner release was not downloaded");
                    h.release.phase = ReleasePhase::Failed;
                    h.release.message = clip(&e, MAX_TEXT);
                    h.release.failed_at = Some(Instant::now());
                }
            }
        });
    if spawned.is_err() {
        let mut h = shared.runners.0.lock_ok();
        h.release.phase = ReleasePhase::Failed;
        h.release.message = "could not start the download's thread".into();
        h.release.failed_at = Some(Instant::now());
    }
}

/// Look at every running run: end those whose job left or that the box
/// asked to stop, and refresh the others' last lines.
fn watch(shared: &Arc<Shared>) {
    let (running, stops): (Vec<Active>, Vec<String>) = {
        let h = shared.runners.0.lock_ok();
        (
            h.active
                .iter()
                .filter(|a| a.run.phase == RunPhase::Running)
                .cloned()
                .collect(),
            h.stops.clone(),
        )
    };
    for a in running {
        let name = &a.run.name;
        let log = os::log_path(&a.account, name);
        if stops.contains(name) {
            let stopped = os::stop(&a.account, name);
            let tail = log_tail(&log);
            os::clean(&a.account, name);
            let message = match stopped {
                Ok(()) => "stopped by your home".to_string(),
                Err(e) => format!("stopped by your home ({e})"),
            };
            tracing::info!(runner = %name, "runner stopped");
            shared
                .runners
                .end(name, RunPhase::Stopped, &message, None, tail);
            continue;
        }
        match os::show(&a.account, name) {
            Ok(JobState::Running { pid, .. }) => {
                let tail = log_tail(&log);
                let job = job_of(&tail);
                let step = job.as_ref().and_then(|_| {
                    os::worker_log(&a.account, name).and_then(|p| step_of(&read_tail(&p)))
                });
                let due = shared
                    .runners
                    .0
                    .lock_ok()
                    .costs
                    .get(name)
                    .is_none_or(|(_, at)| at.elapsed() >= COST_EVERY);
                let cost = (due).then(|| pid.and_then(os::cost)).flatten();
                let mut h = shared.runners.0.lock_ok();
                let before = cost
                    .and_then(|(cpu_ms, _)| h.costs.insert(name.clone(), (cpu_ms, Instant::now())));
                if let Some(run) = h
                    .active
                    .iter_mut()
                    .map(|a| &mut a.run)
                    .find(|r| &r.name == name)
                {
                    if let Some(last) = tail.last() {
                        run.message = clip(last, MAX_TEXT);
                    }
                    run.log_tail = tail;
                    run.job = job;
                    run.step = step;
                    if let Some((cpu_ms, rss)) = cost {
                        run.memory_bytes = Some(rss);
                        run.cpu_percent =
                            before.map(|(was, at)| cpu_percent(was, cpu_ms, at.elapsed()));
                    }
                }
            }
            Ok(JobState::Exited(status)) => {
                let tail = log_tail(&log);
                os::clean(&a.account, name);
                let (phase, message, exit) = outcome(&status);
                tracing::info!(runner = %name, status = %status, "runner ended");
                shared.runners.end(name, phase, &message, exit, tail);
            }
            Ok(JobState::Gone) => {
                let tail = log_tail(&log);
                os::clean(&a.account, name);
                tracing::warn!(runner = %name, "a runner's job is gone");
                shared.runners.end(
                    name,
                    RunPhase::Failed,
                    "its job is gone: the session ended or the computer restarted",
                    None,
                    tail,
                );
            }
            // Not knowing is not gone: look again.
            Err(e) => {
                tracing::debug!(runner = %name, error = %e, "a runner's job could not be read")
            }
        }
    }
}

/// Write the document from what the hub holds, and `active.json` when the
/// runs changed.
fn publish(shared: &Arc<Shared>, policy: &RunnersPolicy) {
    let account = os::account();
    let mut h = shared.runners.0.lock_ok();
    let mut runs: Vec<RunnerRun> = h.ended.clone();
    runs.extend(h.active.iter().map(|a| a.run.clone()));
    let over = runs.len().saturating_sub(MAX_RUNS);
    runs.drain(..over);
    let report = RunnersReport {
        enabled: policy.enabled,
        slots: policy.slots() as u32,
        blocked: blocked(policy, h.release.phase, &h.release.message, &account),
        user: account.as_ref().ok().map(|a| clip(&a.name, MAX_TEXT)),
        version: h.release.pin.as_ref().map(|p| p.version.clone()),
        release: h.release.phase,
        release_message: h.release.message.clone(),
        runs,
    };
    h.report = Some(report);
    if std::mem::take(&mut h.dirty) {
        let active = h.active.clone();
        drop(h);
        save_active(&active);
    }
}

/// The runners' thread: the runs an earlier agent left are picked up, then
/// every `POLL` the release is converged, the runs watched and the document
/// written.
pub fn run_loop(shared: Arc<Shared>, stop: Shutdown) {
    if os::SUPPORTED {
        let mut left = load_active();
        if !left.is_empty() {
            tracing::info!(
                runs = left.len(),
                "picking up the runners an earlier agent started"
            );
        }
        // One that was still unpacking never started; `watch` finds the
        // others' jobs, or finds them gone.
        for a in &mut left {
            a.run.phase = RunPhase::Running;
        }
        shared.runners.0.lock_ok().active = left;
    }
    let mut hold = None;
    loop {
        let policy = shared.settings.policy().runners;
        if os::SUPPORTED {
            converge_release(&shared, &policy);
            watch(&shared);
            keep_awake(&shared, &mut hold);
        }
        publish(&shared, &policy);
        if stop.wait(POLL) {
            return;
        }
    }
}

/// Hold the machine awake while a run has a job: a machine that sleeps midway
/// loses it, and GitHub calls the job failed. A runner that only waits holds
/// nothing, or it would keep a laptop up all night.
fn keep_awake(shared: &Arc<Shared>, hold: &mut Option<crate::node::power::Hold>) {
    let wanted = works(&shared.runners.0.lock_ok().active);
    if !wanted {
        *hold = None;
    } else if hold.is_none() {
        match crate::node::power::Hold::acquire("Daedalus: a GitHub job is running") {
            Ok(h) => *hold = Some(h),
            Err(e) => tracing::debug!(error = %e, "the computer is not held awake for its job"),
        }
    }
}

/// Whether any of the runs has taken a job.
fn works(active: &[Active]) -> bool {
    active.iter().any(|a| a.run.job.is_some())
}

/// The document without what moves by itself: nothing does, so the document.
pub fn digest(r: &RunnersReport) -> String {
    serde_json::to_string(r).unwrap_or_default()
}

#[cfg(test)]
mod tests;
