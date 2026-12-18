//! `daedalus-agent image-update`: the image machine (agent/updates, image.rs)
//! running a real image update (Daedalus 1.0 wave 6.7.4), behind
//! `fleet.daedalus.imageUpdater = "rust"`.
//!
//! It runs inside the root unit the bash verb runs in
//! (`daedalus-image-update@<run>`), started by host/image-run.sh, which reads
//! the run's request and hands over the header 6.7.2's comparison already
//! parses (`compare::Header::Image`) on stdin. From there every decision is
//! the machine's; this file only carries effects out and reports:
//!
//! - the rebuild lock it holds itself, `flock` on `fleet.rebuildLock` for up
//!   to 20 minutes, as the bash verb's `flock -w 1200 9`, kept until the
//!   process ends;
//! - every other effect is one call of host/image-run.sh `--step`, the effect
//!   on stdin and the reply on stdout, made of the bash verb's own helpers;
//! - the status file, written through `--status` whenever the machine's phase
//!   changes and once at the end, as the bash verb writes it.
//!
//! A run that ends without a result (a step that dies, an answer that does
//! not parse, a machine that would have died under `set -e`) exits 1 with the
//! status still `running` at its phase: the unit's reaper marks it failed and
//! closes the quiet window, as for the bash verb. Nothing is resumed: a
//! restarted unit is a new run, and the store's journal (`update-drives`)
//! waits for the controller to own these runs. With `UPDATES_TRACE` set the
//! steps are written there too, the lines the bash verb writes, so 6.7.2's
//! comparison keeps counting runs.
pub mod maintenance;
pub mod restart;
use anyhow::{bail, Context, Result};
use daedalus_updates::compare::{Header, Line};
use daedalus_updates::image::ImageUpdate;
use daedalus_updates::{
    status_line, Driver, Effect, Entry, Host, Lost, Machine, Next, Observation, Outcome, Phase,
    Progress, Reply,
};
use serde_json::json;
use std::fs::File;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// The bash verb's `flock -w 1200`.
const LOCK_WAIT: Duration = Duration::from_secs(1200);

/// How the host's half is reached: host/image-run.sh, or a test's stand-in.
pub trait Steps {
    /// One effect's reply line, or `None` when the step did not answer.
    fn step(&mut self, effect: &str, switched_at: Option<u64>) -> Option<String>;
    /// Publish the status file from the driver's view of the run.
    fn status(&mut self, status: &str) -> bool;
}

/// host/image-run.sh, called back with `--step` and `--status`.
pub struct Script(pub PathBuf);

impl Script {
    fn call(&self, mode: &str, input: &str, env: &[(&str, String)]) -> Option<String> {
        let mut cmd = Command::new(&self.0);
        cmd.arg(mode)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit());
        for (k, v) in env {
            cmd.env(k, v);
        }
        let mut child = cmd.spawn().ok()?;
        if let Some(mut stdin) = child.stdin.take() {
            // A step that exits without reading its input says so by its code.
            let _ = stdin.write_all(input.as_bytes());
            let _ = stdin.write_all(b"\n");
        }
        let out = child.wait_with_output().ok()?;
        out.status
            .success()
            .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
    }
}

impl Steps for Script {
    fn step(&mut self, effect: &str, switched_at: Option<u64>) -> Option<String> {
        let env: Vec<(&str, String)> = switched_at
            .map(|t| ("SWITCHED_AT", t.to_string()))
            .into_iter()
            .collect();
        self.call("--step", effect, &env)
    }
    fn status(&mut self, status: &str) -> bool {
        self.call("--status", status, &[]).is_some()
    }
}

/// The driver's host: the lock here, everything else through [`Steps`].
pub struct StepHost<S> {
    steps: S,
    lockfile: PathBuf,
    lock_wait: Duration,
    lock: Option<File>,
    switched_at: Option<u64>,
    trace: Option<PathBuf>,
    started: Option<Effect>,
}

impl<S: Steps> StepHost<S> {
    pub fn new(steps: S, lockfile: PathBuf, trace: Option<PathBuf>) -> Self {
        StepHost {
            steps,
            lockfile,
            lock_wait: LOCK_WAIT,
            lock: None,
            switched_at: None,
            trace,
            started: None,
        }
    }

    fn acquire(&mut self) -> Reply {
        if self.lock.is_some() {
            return Reply::Ok;
        }
        let file = match File::options()
            .write(true)
            .create(true)
            .truncate(false)
            .open(&self.lockfile)
        {
            Ok(f) => f,
            Err(e) => return Reply::Err(format!("{}: {e}", self.lockfile.display())),
        };
        let since = Instant::now();
        loop {
            match file.try_lock() {
                Ok(()) => {
                    self.lock = Some(file);
                    return Reply::Ok;
                }
                Err(std::fs::TryLockError::WouldBlock) => {
                    if since.elapsed() >= self.lock_wait {
                        return Reply::Err("timed out".into());
                    }
                    std::thread::sleep(Duration::from_millis(500).min(self.lock_wait));
                }
                Err(std::fs::TryLockError::Error(e)) => return Reply::Err(e.to_string()),
            }
        }
    }

    fn trace(&self, effect: &Effect, reply: &Reply) {
        let Some(path) = &self.trace else { return };
        let line = Line::Step {
            effect: effect.clone(),
            reply: reply.clone(),
        };
        // As host/update-trace.sh: a line not written is a trace the
        // comparison calls cut, never a run that stops.
        if let Ok(text) = serde_json::to_string(&line) {
            if let Ok(mut f) = File::options().append(true).create(true).open(path) {
                let _ = writeln!(f, "{text}");
            }
        }
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

impl<S: Steps> Host for StepHost<S> {
    fn perform(&mut self, effect: &Effect) -> Result<Reply, Lost> {
        if let Effect::AcquireRebuildLock = effect {
            return Ok(self.acquire());
        }
        let input = serde_json::to_string(effect).map_err(|_| Lost)?;
        let out = self.steps.step(&input, self.switched_at).ok_or(Lost)?;
        let line = out
            .lines()
            .rev()
            .find(|l| !l.trim().is_empty())
            .ok_or(Lost)?;
        let reply: Reply = serde_json::from_str(line).map_err(|_| Lost)?;
        if matches!(effect, Effect::Switch { .. }) && reply.is_ok() {
            self.switched_at = Some(now());
        }
        Ok(reply)
    }

    /// Never asked: a run here is never resumed.
    fn inspect(&mut self, _effect: &Effect) -> Observation {
        Observation::Unknown
    }

    fn record(&mut self, entry: &Entry) -> Result<(), Lost> {
        match entry {
            Entry::Started(effect) => self.started = Some(effect.clone()),
            Entry::Replied(reply) => {
                if let Some(effect) = self.started.take() {
                    self.trace(&effect, reply);
                }
            }
        }
        Ok(())
    }
}

/// The status file's content, less the dates (host/image-run.sh adds them).
fn status_json(id: &str, run: &ImageUpdate, state: &str, phase: &str, error: &str) -> String {
    json!({
        "id": id,
        "targets": run.targets(),
        "state": state,
        "phase": phase,
        "error": error,
        "moves": run.moves(),
        "commit": run.commit().unwrap_or(""),
    })
    .to_string()
}

/// Drive one run to its end. The exit code: 0 when it ended `done`, 1
/// otherwise (a `failed` status written, or none for the reaper to write).
pub fn drive<S: Steps>(header: Header, host: &mut StepHost<S>) -> Result<i32> {
    let Header::Image {
        id,
        request,
        pins,
        site,
    } = header
    else {
        bail!("not an image update's header");
    };
    let mut driver = Driver::start(ImageUpdate::new(request, pins, site));
    let mut shown = Phase::Validating;
    let report = |host: &mut StepHost<S>, d: &Driver<ImageUpdate>, state, phase: &str, error| {
        if !host
            .steps
            .status(&status_json(&id, d.machine(), state, phase, error))
        {
            eprintln!("image update: could not write the status file ({state} {phase})");
        }
    };
    report(host, &driver, "running", shown.as_str(), "");
    let progress = loop {
        if let Next::Do(_) = driver.machine().next() {
            let phase = driver.machine().phase();
            if phase != shown {
                shown = phase;
                report(host, &driver, "running", shown.as_str(), "");
            }
        }
        if let Some(p) = driver.step(host) {
            break p;
        }
    };
    match progress {
        Progress::Finished(Outcome::Died { phase }) => {
            if phase != shown {
                report(host, &driver, "running", phase.as_str(), "");
            }
            eprintln!(
                "image update: no result at {} (the bash verb would have stopped here)",
                phase.as_str()
            );
            Ok(1)
        }
        Progress::Finished(outcome) => {
            let (state, phase, error) = status_line(Some(&outcome), shown);
            report(host, &driver, &state, &phase, &error);
            if state == "done" {
                Ok(0)
            } else {
                eprintln!("image update failed at {phase}: {error}");
                Ok(1)
            }
        }
        Progress::Halted => {
            eprintln!(
                "image update: a step gave no answer during {}",
                shown.as_str()
            );
            Ok(1)
        }
        Progress::Blocked(effect) | Progress::Waiting(effect) => {
            eprintln!("image update: stopped before {effect:?}");
            Ok(1)
        }
    }
}

/// `daedalus-agent image-update --step SCRIPT`, the header on stdin.
pub fn run(args: &[String]) -> Result<i32> {
    let [flag, step] = args else {
        bail!("usage: daedalus-agent image-update --step SCRIPT < header.json");
    };
    if flag != "--step" {
        bail!("usage: daedalus-agent image-update --step SCRIPT < header.json");
    }
    let mut text = String::new();
    std::io::stdin()
        .read_to_string(&mut text)
        .context("reading the header")?;
    let Line::Header(header) = serde_json::from_str(text.trim()).context("parsing the header")?
    else {
        bail!("the first line is not a header");
    };
    let Header::Image { site, .. } = &header else {
        bail!("not an image update's header");
    };
    let lockfile = PathBuf::from(&site.lockfile);
    let trace = std::env::var_os("UPDATES_TRACE")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from);
    let mut host = StepHost::new(Script(PathBuf::from(step)), lockfile, trace);
    drive(header, &mut host)
}

#[cfg(test)]
mod tests;
