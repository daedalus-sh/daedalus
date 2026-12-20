//! One scheduler per controller. Its sole admission is the store's fenced
//! dispatch slot. A timeout, missing heartbeat or restart cannot free it.
use super::{files, hook, reader::Reader, reporting, settlement};
use crate::service::{web::machines, webhook};
use anyhow::{ensure, Context, Result};
use daedalus_deploy::{
    actions::{self, CancelAnswer},
    apps::{App, SettleHost},
    builds::{self, BuildRequest, BuildStatus},
    deployments::parse_time,
    detect,
    dispatch::{self, AppBuildFacts},
    exporter::FAMILY,
    ledger::Ledger,
    offbox::OffboxHost,
    queue::BuildRow,
    scheduler::{self, BuildHost, Follow, HostStatus, SchedulerState, SetupUnavailable, Start},
    sweep::{self, GhAnswer, Listed, SweepHost},
};
use daedalus_store::ownership::{Executor, Fence};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    env,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

fn now() -> i64 {
    chrono::Utc::now().timestamp_millis()
}
fn open() -> Result<Ledger> {
    ensure!(
        env::var("DAEDALUS_DEPLOY_SCHEDULER").as_deref() == Ok("1")
            && env::var("DAEDALUS_DEPLOY_GENERATION").as_deref() == Ok("rust"),
        "scheduler not admitted"
    );
    let epoch = env::var("DAEDALUS_DEPLOY_EPOCH")?;
    let raw = env::var("DAEDALUS_DEPLOY_WRITER_GENERATION")?;
    let generation = raw.parse::<i64>()?;
    ensure!(
        !epoch.is_empty()
            && epoch.len() <= 256
            && !epoch.chars().any(char::is_control)
            && (1..=9_007_199_254_740_991).contains(&generation)
            && generation.to_string() == raw,
        "invalid deploy owner"
    );
    let path = files::path("DAEDALUS_CONTROLLER_STORE").context("missing controller store")?;
    Ledger::open_owned(
        &path,
        Fence {
            family: FAMILY,
            epoch: &epoch,
            executor: Executor::Rust,
            generation,
        },
    )
}

fn facts(app: &App) -> Result<AppBuildFacts> {
    Ok(AppBuildFacts {
        id: app.id.clone(),
        name: app.name.clone(),
        github_repo_id: app.github_repo_id,
        build_on_box: app.build_on_box,
        build_strategy: app.build_strategy.clone(),
        build_publish: app.build_publish.clone(),
        railpack_env: app
            .railpack_env
            .value()
            .as_object()
            .context("invalid build environment")?
            .clone(),
    })
}
fn manifest() -> Vec<String> {
    let Some((_, registry)) = files::committed_registry() else {
        return vec![];
    };
    let register = files::verb_status("register", files::REGISTER);
    let writing = files::str_of(register.get("state")) == Some("running");
    registry
        .value()
        .as_object()
        .map(|apps| dispatch::buildable_names(apps, writing))
        .unwrap_or_default()
}
fn read(path: Option<PathBuf>) -> HostStatus {
    let mut status = None;
    let snap = files::read_snapshot(path, &[], Some(builds::BUILD_STATUS_MAX_AGE_MS), |data| {
        status = Some(builds::decode_build_status(&data.value()).ok()?);
        Some(data.clone())
    });
    HostStatus {
        status,
        stale: snap.stale,
        error: snap.broken.then(|| "invalid build status".to_string()),
    }
}
fn status() -> HostStatus {
    read(files::path("DAEDALUS_DEPLOY_VERBS").map(|dir| dir.join("build-status.json")))
}

// The host's stop selector is the app, so serialize it with the final
// admission and start. A late stop cannot hit the next build of that app.
static COMMAND: Mutex<()> = Mutex::new(());
fn verify(ledger: &Ledger, request: &BuildRequest) -> Result<()> {
    let (id, at, run) = ledger.pending_dispatch()?.context("missing claim")?;
    ensure!(id == request.id && run.is_none(), "dispatch claim changed");
    let row = ledger.get_build(&id)?.context("missing build")?;
    ensure!(row.state.is_active(), "not active");
    let app = ledger
        .owned_apps()?
        .into_iter()
        .find(|a| a.id == row.app_id && a.name == row.app && a.build_on_box)
        .context("app changed")?;
    let app = facts(&app)?;
    let expected = builds::build_request(&builds::RequestInput {
        id: &id,
        app: &row.app,
        sha: &row.sha,
        repo_id: app.github_repo_id.context("repository not pinned")?,
        strategy: row.strategy,
        publish: row.publish,
        requested_by: row.requested_by,
        at,
        railpack: &app.railpack_env,
    })?;
    ensure!(request == &expected, "build request changed");
    Ok(())
}
fn start(req: &BuildRequest) -> Result<Start> {
    let _guard = COMMAND
        .lock()
        .map_err(|_| anyhow::anyhow!("command unavailable"))?;
    let api = machines::api().context("controller unavailable")?;
    ensure!(manifest().contains(&req.app), "app unavailable");
    verify(&open()?, req)?;
    Ok(api.start_owned_build(req))
}
fn stop(app: &str, id: &str) -> Result<CancelAnswer> {
    let api = machines::api().context("controller unavailable")?;
    let host = status().status.context("no host status")?;
    ensure!(
        host.id == id && host.app == app && host.state.is_active(),
        "host build changed"
    );
    let ledger = open()?;
    let row = ledger.get_build(id)?.context("no build")?;
    ensure!(
        row.app == app
            && row.sha == host.sha
            && row.state.is_active()
            && ledger
                .pending_dispatch()?
                .is_some_and(|(slot, _, _)| slot == id),
        "dispatch changed"
    );
    Ok(api.stop_owned_build(&host))
}
pub(super) fn cancel_build(app: &str, id: &str) -> Result<Result<(), String>> {
    let _guard = COMMAND
        .lock()
        .map_err(|_| anyhow::anyhow!("command unavailable"))?;
    let mut ledger = open()?;
    let result = actions::cancel_build(
        &mut ledger,
        app,
        id,
        &mut |a| {
            stop(a, id).unwrap_or_else(|_| CancelAnswer {
                outcome: "refused".into(),
                detail: "the active build could not be verified".into(),
            })
        },
        now(),
    )?;
    webhook::wake_scheduler();
    Ok(result)
}

#[derive(Default)]
struct Notices(BTreeMap<String, Instant>);
impl Notices {
    fn once(&mut self, key: &str) {
        // Decode and network failures can carry upstream bodies. Only emit a
        // known operation name, never the detail or caller-supplied identifier.
        self.0
            .retain(|_, t| t.elapsed() < Duration::from_secs(3600));
        if !self.0.contains_key(key) {
            let op = key.split(':').next().unwrap_or_default();
            tracing::warn!(operation = op, "deploy scheduler warning");
            self.0.insert(key.to_string(), Instant::now());
        }
    }
}
struct Host<'a> {
    apps: Vec<App>,
    facts: BTreeMap<String, AppBuildFacts>,
    reader: Reader,
    setup: Option<Box<dyn SettleHost + Send>>,
    notices: &'a mut Notices,
}
impl<'a> Host<'a> {
    fn new(ledger: &Ledger, notices: &'a mut Notices) -> Result<Self> {
        // An unavailable registry is not an empty one. The latter would cancel
        // every queued build.
        let apps = ledger.owned_apps()?;
        let mut map = BTreeMap::new();
        for app in &apps {
            ensure!(
                map.insert(app.name.clone(), facts(app)?).is_none(),
                "duplicate registration"
            );
        }
        Ok(Self {
            apps,
            facts: map,
            reader: Reader::new(),
            setup: None,
            notices,
        })
    }
}
impl BuildHost for Host<'_> {
    fn setup_host(&mut self) -> Result<&mut dyn SettleHost, SetupUnavailable> {
        let setup = settlement::new().map_err(|_| SetupUnavailable)?;
        Ok(self.setup.insert(Box::new(setup)).as_mut())
    }
    fn read_status(&mut self) -> HostStatus {
        status()
    }
    fn follow(&mut self, run: &str) -> Follow {
        machines::api().map_or(Follow::Unanswered, |api| api.follow_owned_build(run))
    }
    fn start_build(&mut self, req: &BuildRequest) -> Start {
        start(req).unwrap_or_else(|_| Start::NotStarted {
            detail: "the dispatch could not be verified".into(),
        })
    }
    fn installed(&mut self) -> bool {
        let s = self.reader.owner_installation();
        !(s.available && s.data.state == "not-installed")
    }
    fn apps(&mut self) -> BTreeMap<String, AppBuildFacts> {
        self.facts.clone()
    }
    fn buildable_names(&mut self) -> Vec<String> {
        manifest()
    }
    fn warnings(&mut self, app: &str, status: &BuildStatus) -> Option<Value> {
        detect::status_warnings(
            &status.detected,
            &status.repo,
            self.apps.iter().find(|a| a.name == app),
        )
    }
    fn report(&mut self, row: &BuildRow) {
        reporting::report(row)
    }
    fn forget_icon(&mut self, app: &str) {
        reporting::forget_icon(app)
    }
    fn log(&mut self, key: &str, _: &str) {
        self.notices.once(key)
    }
}
impl SweepHost for Host<'_> {
    fn token_usable(&mut self, now: i64) -> bool {
        let s = self.reader.owner_installation();
        s.available
            && s.data.state == "ok"
            && s.data.token.is_some()
            && s.data
                .expires_at
                .as_deref()
                .and_then(parse_time)
                .is_some_and(|at| at > now + 300_000)
    }
    fn list_repos(&mut self) -> Listed {
        let mut failure = None;
        hook::listed(|path| {
            let r = self.github(path);
            if r.status != 200 || r.error.is_some() {
                failure = Some((sweep::describe_gh_failure(&r), r.retry_after_ms));
                anyhow::bail!("listing unavailable");
            }
            r.body
                .filter(|v| v["repositories"].is_array())
                .context("invalid listing")
        })
        .map_err(|_| failure.unwrap_or_else(|| ("Invalid installation listing.".into(), None)))
    }
    fn apps(&mut self) -> Vec<App> {
        self.apps.clone()
    }
    fn pin_repo(&mut self, id: &str, repo: i64) -> bool {
        open()
            .and_then(|mut l| l.pin_repository(id, repo))
            .unwrap_or(false)
    }
    fn github(&mut self, path: &str) -> GhAnswer {
        self.reader.gh(path, None)
    }
    fn log_once(&mut self, key: &str, _: &str) {
        self.notices.once(key)
    }
    fn log(&mut self, _: &str) {
        tracing::info!("deploy scheduler sweep activity")
    }
    fn mint_id(&mut self) -> String {
        crate::util::mint_uuid()
    }
}

fn tick(state: &mut SchedulerState, notices: &mut Notices, at: i64) -> Result<bool> {
    let mut ledger = open()?;
    let mut host = Host::new(&ledger, notices)?;
    let active = scheduler::run_tick(
        &mut host,
        &mut ledger,
        state,
        at,
        &mut crate::util::mint_uuid,
    )?;
    reporting::report_tick();
    Ok(active)
}
fn scheduled_sweep(state: &mut SchedulerState, notices: &mut Notices, at: i64) -> Result<()> {
    let mut ledger = open()?;
    let mut host = Host::new(&ledger, notices)?;
    let record = sweep::run_sweep(&mut ledger, &mut host, state, at);
    if !record.enqueued.is_empty() {
        webhook::wake_scheduler();
    }
    ledger.write_owned_setting(
        "builds.lastSweep",
        Some(&serde_json::to_value(record)?),
        now(),
    )
}

fn ticks(stop: &AtomicBool) {
    let mut state = SchedulerState::fresh(now());
    let mut notices = Notices::default();
    let mut wake = true;
    while !stop.load(Ordering::Acquire) {
        let at = now();
        if wake || scheduler::beat(&state, at).tick {
            state.last_tick_at = at;
            state.active = tick(&mut state, &mut notices, at).unwrap_or_else(|_| {
                notices.once("tick");
                true
            });
        }
        wake = webhook::wait_scheduler(Duration::from_millis(scheduler::ACTIVE_TICK_MS as u64));
    }
}
// The sweep can involve many bounded GitHub reads. Give it one independent
// lane so it never blocks the active build heartbeat or a webhook wake.
fn sweeps(stop: &AtomicBool) {
    use rand_core::{OsRng, RngCore};
    let mut state = SchedulerState::fresh(now());
    let mut notices = Notices::default();
    while !stop.load(Ordering::Acquire) {
        let at = now();
        if scheduler::beat(&state, at).sweep {
            state.next_sweep_at =
                scheduler::next_sweep_at(at, f64::from(OsRng.next_u32()) / 4_294_967_296.0);
            if scheduled_sweep(&mut state, &mut notices, at).is_err() {
                notices.once("sweep");
            }
        }
        if !stop.load(Ordering::Acquire) {
            thread::park_timeout(Duration::from_millis(
                (state.next_sweep_at - now()).clamp(1, 30_000) as u64,
            ));
        }
    }
}

pub(in crate::service) struct Worker {
    stop: Arc<AtomicBool>,
    workers: Vec<thread::JoinHandle<()>>,
}
impl Worker {
    pub(in crate::service) fn start(ready: bool) -> Result<Option<Self>> {
        if env::var_os("DAEDALUS_DEPLOY_SCHEDULER").is_none() {
            return Ok(None);
        }
        ensure!(
            ready
                && super::reader::configured()
                && files::path("DAEDALUS_DEPLOY_VERBS").is_some()
                && files::path("DAEDALUS_CONTROLLER_SITE").is_some()
                && machines::api().is_some(),
            "deploy scheduler inputs unavailable"
        );
        open()?.owned_apps()?;
        // The workspace icon export, the deploy platform's other loop (6.8.6).
        super::served::start_export();
        let mut worker = Self {
            stop: Arc::new(AtomicBool::new(false)),
            workers: vec![],
        };
        for (name, run) in [
            ("deploy-scheduler", ticks as fn(&AtomicBool)),
            ("deploy-sweep", sweeps),
        ] {
            let stop = Arc::clone(&worker.stop);
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;
            worker
                .workers
                .push(thread::Builder::new().name(name.into()).spawn(move || {
                    let _guard = rt.enter();
                    run(&stop)
                })?);
        }
        Ok(Some(worker))
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        webhook::wake_scheduler();
        for handle in self.workers.drain(..) {
            handle.thread().unpark();
            let _ = handle.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn host_status_age_and_corruption_are_distinct() {
        let path = env::temp_dir().join(format!("scheduler-{}", crate::util::mint_uuid()));
        let load = || read(Some(path.clone()));
        assert_eq!(
            load(),
            HostStatus {
                status: None,
                stale: false,
                error: None
            }
        );
        let body = json!({"version":1,"id":"a11","app":"widget","sha":"a".repeat(40),"state":"building","updatedAt":"2026-11-19T14:00:00.000Z"});
        std::fs::write(&path, body.to_string()).unwrap();
        let live = load();
        assert_eq!(live.status.unwrap().id, "a11");
        assert!(!live.stale);
        let old = json!({"daedalusExport":1,"schemaVersion":1,"generatedAt":"2000-01-01T00:00:00.000Z","data":body});
        std::fs::write(&path, old.to_string()).unwrap();
        let stale = load();
        assert!(stale.stale && stale.status.is_some() && stale.error.is_none());
        std::fs::write(&path, b"{").unwrap();
        let bad = load();
        assert!(bad.status.is_none() && bad.error.is_some());
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn no_root_dispatch_without_a_matching_unanswered_slot() {
        let mut ledger = Ledger::in_memory().unwrap();
        let sha = "a".repeat(40);
        let spec = json!({"id":"a11","appId":"a1","app":"widget","sha":sha,"strategy":"auto","lane":"main","publish":"live","requestedBy":"operator"});
        ledger
            .insert_or_supersede_queued(&serde_json::from_value(spec).unwrap(), 1)
            .unwrap();
        let request = builds::build_request(&builds::RequestInput {
            id: "a11",
            app: "widget",
            sha: &sha,
            repo_id: 1,
            strategy: builds::Strategy::Auto,
            publish: builds::Publish::Live,
            requested_by: builds::Requester::Operator,
            at: 2,
            railpack: &Default::default(),
        })
        .unwrap();
        assert!(verify(&ledger, &request).is_err());
        ledger.claim_dispatch("a11", 2).unwrap().unwrap();
        let mut other = request.clone();
        other.id = "b22".into();
        assert_eq!(
            verify(&ledger, &other).unwrap_err().to_string(),
            "dispatch claim changed"
        );
        // A local slot alone never proves controller ownership.
        assert!(verify(&ledger, &request).is_err());
    }
}
