//! The runner pass on the box: its thread, the [`World`] it runs in (the
//! controller's store, its own API, the root helper's `runner-github`
//! verb, Node's step door for the release, the run reader), and the two
//! doors Node calls at `rust`: a delivered job and the last pass's notes.
use super::{images, pass, record, Job, Judged, Machine, Put, Runner, Slot, World};
use crate::api::wire::{ApiRequest, NodeId, NodeRunnerStart, NodeRunnerStop, RootRun};
use crate::service::web::machines::call;
use anyhow::{Context, Result};
use daedalus_store::history::Table;
use daedalus_store::ownership::{Executor, Fence};
use daedalus_store::Store;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex};
use std::time::Duration;

/// The pass's beat (`TICK_MS`).
const TICK: Duration = Duration::from_secs(30);
const VERB: &str = "runner-github";

/// A wake asked for during a pass runs one more after it.
static WAKE: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());
/// The last pass: when it ran and what it could not do (`lastPass`).
static LAST: Mutex<(Option<String>, Vec<String>)> = Mutex::new((None, Vec::new()));

/// `wakeRunners`: a pass now.
pub(crate) fn wake() {
    let (lock, cv) = &WAKE;
    if let Ok(mut w) = lock.lock() {
        *w = true;
        cv.notify_one();
    }
}

/// `lastPass`, for the Runners tab.
pub(crate) fn last_pass() -> Value {
    let (at, notes) = LAST.lock().map(|l| l.clone()).unwrap_or_default();
    json!({ "at": at, "notes": notes })
}

/// Where the host's verb publishes a registration's config; None: this box
/// has no GitHub App (`runnersConfigured`).
fn jit_dir() -> Option<PathBuf> {
    std::env::var_os("DAEDALUS_RUNNER_JIT_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// Called once by the controller: the pass's thread, only while the
/// machines switch is set. It works only while Rust owns the machines,
/// unpaused, and Node's pass stands down then.
pub(in crate::service) fn start() {
    if std::env::var_os("DAEDALUS_MACHINES_OWNER").is_none_or(|v| v.is_empty()) {
        return;
    }
    let Some(file) = std::env::var_os("DAEDALUS_CONTROLLER_STORE").filter(|v| !v.is_empty()) else {
        return;
    };
    let spawned = std::thread::Builder::new()
        .name("runners".into())
        .spawn(move || {
            let runtime = match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                Ok(r) => r,
                Err(error) => {
                    tracing::error!(%error, "the runner pass has no runtime");
                    return;
                }
            };
            let mut slot = Slot::default();
            let mut last_error: Option<String> = None;
            loop {
                let turn = (|| -> Result<()> {
                    let Some(dir) = jit_dir() else {
                        return Ok(());
                    };
                    let mut store = Store::open(Path::new(&file))?;
                    let Some(owner) = store.machines_owner()? else {
                        return Ok(());
                    };
                    if owner.executor != Executor::Rust || owner.paused {
                        return Ok(());
                    }
                    let fence = owner.fence();
                    let mut world = Live {
                        store: &mut store,
                        fence,
                        runtime: &runtime,
                        dir,
                    };
                    pass(&mut world, &mut slot)?;
                    if let Ok(mut l) = LAST.lock() {
                        *l = (slot.at.clone(), slot.notes.clone());
                    }
                    Ok(())
                })();
                match turn {
                    Ok(()) => last_error = None,
                    Err(error) => {
                        let text = format!("{error:#}");
                        if last_error.as_deref() != Some(&text) {
                            tracing::warn!(error = %text, "runner pass failed");
                            last_error = Some(text);
                        }
                    }
                }
                let (lock, cv) = &WAKE;
                let Ok(woken) = lock.lock() else { return };
                let Ok((mut woken, _)) = cv.wait_timeout_while(woken, TICK, |w| !*w) else {
                    return;
                };
                *woken = false;
            }
        });
    if let Err(err) = spawned {
        tracing::error!(%err, "runner pass: the thread did not start");
    }
}

/// A delivered job (`recordJob` at `rust`), then a pass.
pub(crate) fn record_job(store: &mut Store, fence: Fence<'_>, input: &Value) -> Result<()> {
    record(store, fence, input)?;
    wake();
    Ok(())
}

struct Live<'a, 's> {
    store: &'a mut Store,
    fence: Fence<'s>,
    runtime: &'a tokio::runtime::Runtime,
    dir: PathBuf,
}

impl Live<'_, '_> {
    fn api(&self, request: ApiRequest) -> Result<Value, String> {
        match self.runtime.block_on(call(request)) {
            Ok(Ok(raw)) => serde_json::from_str(raw.get()).map_err(|e| e.to_string()),
            Ok(Err(e)) => Err(e.msg),
            Err(_) => Err("the controller could not be asked".into()),
        }
    }

    /// `run` (host/runners/github.ts): the verb, and its run's id when done.
    fn verb(&self, payload: &Value) -> Result<String, String> {
        let answer = self.api(ApiRequest::RootRun(RootRun {
            verb: VERB.into(),
            selectors: Default::default(),
            payload: Some(payload.to_string()),
            detach: None,
        }))?;
        if answer["outcome"] == json!("done") {
            return answer["run"]
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| "the host did not name its run".into());
        }
        let detail = answer["detail"].as_str().unwrap_or("");
        Err(if detail.is_empty() {
            "the host did not say why".into()
        } else {
            detail.to_owned()
        })
    }
}

impl World for Live<'_, '_> {
    fn now_ms(&self) -> f64 {
        chrono::Utc::now().timestamp_millis() as f64
    }
    fn jobs(&mut self) -> Result<Vec<Job>> {
        images(self.store, Table::RunnerJobs)?
            .into_iter()
            .map(|i| Job::of(i).context("a runner_jobs row the pass cannot read"))
            .collect()
    }
    fn runners(&mut self) -> Result<Vec<Runner>> {
        images(self.store, Table::Runners)?
            .into_iter()
            .map(|i| Runner::of(i).context("a runners row the pass cannot read"))
            .collect()
    }
    fn write(&mut self, puts: &[Put]) -> Result<()> {
        super::write(self.store, self.fence, puts)
    }
    fn machines(&mut self) -> Result<Vec<Machine>> {
        Ok(self
            .store
            .machines()?
            .iter()
            .filter_map(|m| {
                let text = |k: &str| m.get(k).and_then(Value::as_str).map(str::to_owned);
                let policy = m.get("policy").and_then(Value::as_object);
                let hostname = text("hostname").unwrap_or_default();
                // `netNameOf`: the policy's label, else the hostname's slug.
                let name = policy
                    .and_then(|p| p.get("name"))
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                    .unwrap_or_else(|| daedalus_controller_core::nodes_file::slug(&hostname));
                Some(Machine {
                    id: text("id")?,
                    name,
                    os: text("os").unwrap_or_default(),
                    arch: text("arch").unwrap_or_default(),
                    approved: text("state").as_deref() == Some("approved"),
                    runners: policy.and_then(|p| p.get("runners")) == Some(&Value::Bool(true)),
                })
            })
            .collect())
    }
    fn report(&mut self, node: &str) -> Option<Value> {
        self.api(ApiRequest::NodesRunners(NodeId { id: node.into() }))
            .ok()
    }
    fn judge(&mut self, repo: &str, run: i64) -> Judged {
        super::reader::judge(repo, run)
    }
    fn register(
        &mut self,
        repo: &str,
        run: i64,
        name: &str,
        labels: &[String],
    ) -> Result<(i64, String), String> {
        let ran = self.verb(
            &json!({"op": "jit", "repo": repo, "run": run, "name": name, "labels": labels}),
        )?;
        let file = self.dir.join(format!("{ran}.json"));
        let raw: Value = std::fs::read(&file)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .ok_or("the host registered the runner but its config could not be read")?;
        match (
            raw["name"].as_str(),
            raw["runnerId"].as_i64(),
            raw["jitconfig"].as_str(),
        ) {
            (Some(n), Some(id), Some(jit)) if n == name && !jit.is_empty() => {
                Ok((id, jit.to_owned()))
            }
            _ => Err("the host’s answer is not a runner config".into()),
        }
    }
    fn remove(&mut self, repo: &str, github_id: i64) -> Result<(), String> {
        self.verb(&json!({"op": "remove", "repo": repo, "runner": github_id}))
            .map(drop)
    }
    fn start(&mut self, node: &str, name: &str, repo: &str, jitconfig: &str) -> Result<(), String> {
        self.api(ApiRequest::NodesRunnerStart(NodeRunnerStart {
            id: node.into(),
            name: name.into(),
            repo: repo.into(),
            jitconfig: jitconfig.into(),
        }))
        .map(drop)
    }
    fn stop(&mut self, node: &str, name: &str) -> Result<(), String> {
        self.api(ApiRequest::NodesRunnerStop(NodeRunnerStop {
            id: node.into(),
            name: name.into(),
        }))
        .map(drop)
    }
    fn refresh_pins(&mut self) -> Vec<(String, String)> {
        // Node resolves the release and writes the pins, as the
        // `RefreshRunnerPins` step at `rust` already has it do: a policy
        // write it makes goes through `machines.write`.
        match crate::service::web::machine_writes::post(&json!({"step": "refresh-runner-pins"})) {
            Ok(v) => v["failed"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|f| {
                            Some((
                                f["id"].as_str()?.to_owned(),
                                f["reason"].as_str()?.to_owned(),
                            ))
                        })
                        .collect()
                })
                .unwrap_or_default(),
            Err(e) => vec![(
                "the box".into(),
                format!("the app did not move the release: {e:#}"),
            )],
        }
    }
    fn suffix(&mut self) -> String {
        use rand_core::{OsRng, RngCore};
        format!("{:08x}", OsRng.next_u32())
    }
}
