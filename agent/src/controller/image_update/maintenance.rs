//! Version updates and the Claude pin run inside the existing root units.
//! The latter still hands an acknowledged pin to the engine watchdog.
//! Keep a separate, root-only write-ahead journal even with tracing off.
//! A unit rerun never resubmits an interrupted effect.
use super::*;
use daedalus_updates::{claude, version};
use serde_json::Value;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

mod candidate;
#[cfg(test)]
mod tests;

struct Run<S> {
    candidate: Option<candidate::Guard>,
    host: StepHost<S>,
    journal: File,
    workspaces: PathBuf,
    workspace_lock: Option<File>,
    check_only: bool,
}

fn append(file: &mut File, value: &impl serde::Serialize) -> Result<()> {
    serde_json::to_writer(&mut *file, value)?;
    file.write_all(b"\n")?;
    file.sync_data()?;
    Ok(())
}

fn create_journal(dir: &Path, header: &Header, stamp: &str) -> Result<File> {
    let id = header.id();
    if !crate::controller::root::valid_id(id) {
        bail!("invalid update run ID");
    }
    let mut journal = File::options()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(dir.join(format!("maintenance-{id}.jsonl")))
        .context("cannot start update journal, check for a previous attempt")?;
    append(&mut journal, &json!({"header":header,"stamp":stamp}))?;
    File::open(dir)?.sync_all()?;
    Ok(journal)
}

impl<S: Steps> Run<S> {
    fn workspace(&mut self) -> Result<()> {
        // The shell creates this file as the operator. Keep a non-following,
        // read-only fd for the full mutation, across every shell callback.
        let file = File::options()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(self.workspaces.join(".lock"))?;
        if !file.metadata()?.is_file() {
            bail!("invalid lock file");
        }
        let since = Instant::now();
        loop {
            match file.try_lock() {
                Ok(()) => {
                    self.workspace_lock = Some(file);
                    return Ok(());
                }
                Err(std::fs::TryLockError::WouldBlock)
                    if since.elapsed() < Duration::from_secs(600) =>
                {
                    std::thread::sleep(Duration::from_millis(500))
                }
                Err(e) => return Err(e.into()),
            }
        }
    }

    fn publish(&mut self, mut data: Value, state: &str, phase: &str, error: &str) -> Result<()> {
        data["state"] = json!(state);
        data["phase"] = json!(phase);
        data["error"] = json!(error);
        if !self.host.steps.status(&data.to_string()) {
            bail!("failed to publish update status");
        }
        Ok(())
    }

    fn execute<M: Machine>(&mut self, machine: M, status: impl Fn(&M) -> Value) -> Result<()> {
        let mut driver = Driver::start(machine);
        let mut phase = Phase::Validating;
        self.publish(status(driver.machine()), "running", phase.as_str(), "")?;
        let outcome = loop {
            if phase == Phase::Validating && self.candidate.as_ref().is_some_and(|c| !c.matches()) {
                break Outcome::Failed {
                    phase,
                    error: "Missing or changed release candidate. Refresh before updating.".into(),
                };
            }
            if let Next::Do(effect) = driver.machine().next() {
                if self.check_only
                    && !matches!(effect, Effect::InspectClaude | Effect::LatestRelease)
                {
                    break Outcome::Failed {
                        phase: Phase::Resolving,
                        error: "The published Claude Code version differs from the pin. Verification only, nothing changed.".into(),
                    };
                }
                let next = driver.machine().phase();
                if next != phase {
                    phase = next;
                    self.publish(status(driver.machine()), "running", phase.as_str(), "")?;
                }
            }
            match driver.step(self) {
                None => {}
                Some(Progress::Finished(o)) => break o,
                Some(_) => {
                    self.publish(
                        status(driver.machine()),
                        "failed",
                        phase.as_str(),
                        "Update interrupted or recovery incomplete. Inspect the run journal, Git and running state before retrying.")?;
                    bail!("update needs reconciliation at {}", phase.as_str());
                }
            }
        };
        let (state, step, error) = status_line(Some(&outcome), phase);
        append(&mut self.journal, &json!({"outcome":outcome}))?;
        self.publish(status(driver.machine()), &state, &step, &error)?;
        if state != "done" {
            bail!("update failed at {step}");
        }
        Ok(())
    }
}

impl<S: Steps> Host for Run<S> {
    fn perform(&mut self, effect: &Effect) -> Result<Reply, Lost> {
        // Re-check immediately before publishing. A timer may have replaced
        // the resolver file while waiting for the lock or preparing bindings.
        if matches!(effect, Effect::Commit { .. })
            && self.candidate.as_ref().is_some_and(|c| !c.matches())
        {
            return Ok(Reply::Err("release candidate changed".into()));
        }
        let mut reply = self.host.perform(effect)?;
        if matches!(effect, Effect::AcquireWorkspaceLock)
            && reply.is_ok()
            && self.workspace().is_err()
        {
            reply = Reply::Err("workspace lock unavailable".into());
        }
        Ok(reply)
    }
    fn inspect(&mut self, _: &Effect) -> Observation {
        Observation::Unknown
    }
    fn record(&mut self, entry: &Entry) -> Result<(), Lost> {
        append(&mut self.journal, entry).map_err(|_| Lost)?;
        // The comparison machine mirrors bash even on failed recovery.
        // Never restore data after a failed stop, report a failed rollback
        // as successful, or erase a local commit on an uncertain push.
        let recovery_or_push = matches!(
            self.host.started.as_ref(),
            Some(
                Effect::StopContainer { .. }
                    | Effect::ZfsRollback { .. }
                    | Effect::Revert { .. }
                    | Effect::SwitchBack
                    | Effect::RestoreManifest
                    | Effect::Push { .. }
            )
        );
        let unsafe_to_continue = recovery_or_push && matches!(entry, Entry::Replied(Reply::Err(_)));
        self.host.record(entry)?;
        if unsafe_to_continue {
            return Err(Lost);
        }
        Ok(())
    }
}

fn anchored(pattern: &str, value: &str) -> bool {
    regex_automata::meta::Regex::new(&format!("^(?:{pattern})$")).is_ok_and(|r| r.is_match(value))
}

pub fn run(args: &[String]) -> Result<()> {
    let [kind, script, dir, mode] = args else {
        bail!("expected update kind, unit script and journal directory")
    };
    let Line::Header(header) = serde_json::from_reader(std::io::stdin().lock())? else {
        bail!("expected update request")
    };
    let site = match (&header, kind.as_str()) {
        (Header::Version { site, .. }, "version")
        | (Header::ClaudeCode { site, .. }, "claude-code") => site,
        _ => bail!("wrong request kind"),
    };
    let stamp = chrono::Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
    let trace = std::env::var_os("UPDATES_TRACE")
        .filter(|p| !p.is_empty())
        .map(PathBuf::from);
    let mut run = Run {
        candidate: candidate::Guard::from_header(&header),
        host: StepHost::new(Script(script.into()), site.lockfile.clone().into(), trace),
        journal: create_journal(Path::new(dir), &header, &stamp)?,
        workspaces: site.workspaces.clone().into(),
        workspace_lock: None,
        check_only: match (kind.as_str(), mode.as_str()) {
            ("claude-code", "check") => true,
            (_, "update") => false,
            _ => bail!("unknown maintenance mode"),
        },
    };
    match header {
        Header::Version {
            id,
            request,
            pins,
            site,
        } => {
            let target = request.target.clone();
            let machine = version::VersionUpdate::new(request, &pins, site, stamp, anchored);
            run.execute(machine, |m| {
                json!({
                    "id": id,
                    "target": target,
                    "moves": m.moves(),
                    "commit": m.commit().unwrap_or_default(),
                    "snapshot": m.snapshot(),
                    "rolledBack": m.rolled_back(),
                })
            })
        }
        Header::ClaudeCode {
            id, request, site, ..
        } => run.execute(claude::Pin::new(request, site), |m| {
            json!({
                "id": id,
                "from": m.from(),
                "to": m.to(),
                "commit": m.commit().unwrap_or_default(),
            })
        }),
        _ => unreachable!(),
    }
}
