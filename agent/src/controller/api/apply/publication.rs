//! A detached root start is not completion. One publication of the registry
//! at a time, an Apply or a direct registration: the controller's store
//! admits either only while neither is unsettled, in one write transaction
//! (store `apply_ops`), and checks the ledger's owner there and again
//! immediately before the start. Nothing settles on a timer: an Apply from
//! its status or its commit (`reconcile`), a registration from its status
//! file and the bytes on disk (`settle_registration`).
use super::*;
use daedalus_deploy::{
    apps::{self, App},
    desired,
    ledger::Ledger,
    ojson::OJson,
};
use daedalus_store::ownership::{Executor, Fence, Observation};
use sha2::{Digest, Sha256};
use std::sync::{Mutex, MutexGuard};

/// The helper's verb that writes and commits a new app's entry (host/register.sh).
const REGISTER_VERB: &str = "register";

static PUBLICATION: Mutex<()> = Mutex::new(());
pub(super) fn lock() -> Result<MutexGuard<'static, ()>, ApiError> {
    PUBLICATION.lock().map_err(|_| blocked())
}
fn blocked() -> ApiError {
    unavailable("the registry publication is paused, changed or awaiting reconciliation")
}

#[derive(Debug, PartialEq, Eq)]
pub(in crate::controller::api) struct Owner {
    generation: i64,
    epoch: Option<String>,
}
impl Owner {
    fn parse(
        mode: Option<&str>,
        generation: Option<&str>,
        epoch: Option<&str>,
    ) -> Result<Option<Self>, ApiError> {
        let (g, e) = match mode {
            None if generation.is_none() && epoch.is_none() => return Ok(None),
            Some("rust") => (
                generation.ok_or_else(blocked)?,
                Some(
                    epoch
                        .filter(|s| {
                            !s.is_empty() && s.len() <= 256 && !s.chars().any(char::is_control)
                        })
                        .ok_or_else(blocked)?
                        .to_string(),
                ),
            ),
            Some(g) => (g, None),
            None => return Err(blocked()),
        };
        let generation = g.parse::<i64>().map_err(|_| blocked())?;
        if !(1..=9007199254740991).contains(&generation) || generation.to_string() != g {
            return Err(blocked());
        }
        Ok(Some(Self {
            generation,
            epoch: e,
        }))
    }
    pub(in crate::controller::api) fn configured() -> Result<Option<Self>, ApiError> {
        let read = |key: &str| {
            std::env::var_os(key)
                .map(|v| v.into_string().map_err(|_| blocked()))
                .transpose()
        };
        Self::parse(
            read("DAEDALUS_DEPLOY_GENERATION")?.as_deref(),
            read("DAEDALUS_DEPLOY_WRITER_GENERATION")?.as_deref(),
            read("DAEDALUS_DEPLOY_EPOCH")?.as_deref(),
        )
    }
    pub(in crate::controller::api) fn fence(&self) -> Option<Fence<'_>> {
        Some(Fence {
            family: "deploy",
            epoch: self.epoch.as_deref()?,
            executor: Executor::Rust,
            generation: self.generation,
        })
    }
}
fn rows(f: Fence) -> Result<Vec<App>, ApiError> {
    let path = std::env::var_os("DAEDALUS_CONTROLLER_STORE").ok_or_else(blocked)?;
    Ledger::open_owned(Path::new(&path), f)
        .and_then(|l| l.owned_apps())
        .map_err(|_| blocked())
}
fn policy() -> Result<desired::PublicClientSettings, ApiError> {
    export_data("apps.json")
        .map(|v| desired::PublicClientSettings::from_export(&v))
        .ok_or_else(blocked)
}
fn render(
    rows: &[App],
    policy: &desired::PublicClientSettings,
) -> Result<(Value, String), ApiError> {
    let text = String::from_utf8(desired::export_with_policy(rows, policy).map_err(|_| blocked())?)
        .map_err(|_| blocked())?;
    let mut records = Vec::new();
    for app in rows {
        let mut value = serde_json::to_value(app).map_err(|_| blocked())?;
        let map = value.as_object_mut().ok_or_else(blocked)?;
        for key in [
            "id",
            "updatedAt",
            "githubRepoId",
            "buildOnBox",
            "buildStrategy",
            "buildPublish",
            "railpackEnv",
        ] {
            map.remove(key);
        }
        let OJson::Object(notes) = &app.notes else {
            return Err(blocked());
        };
        value["notes"] = serde_json::to_value(notes).map_err(|_| blocked())?;
        value["build"] = serde_json::json!({"buildOnBox":app.build_on_box,"buildStrategy":app.build_strategy,"buildPublish":app.build_publish,"railpackEnv":app.railpack_env.value()});
        records.push(value);
    }
    Ok((Value::Array(records), text))
}
pub(super) fn project(f: &mut Fetched) -> Result<(), ApiError> {
    let owner = Owner::configured()?;
    match owner.as_ref().and_then(Owner::fence) {
        Some(fence) if f.version == 2 && f.records.is_null() && f.registry.is_empty() => {
            (f.records, f.registry) = render(&rows(fence)?, &policy()?)?;
            Ok(())
        }
        None if f.version == if owner.is_some() { 3 } else { 1 } => Ok(()),
        _ => Err(blocked()),
    }
}

pub(in crate::controller::api) struct Lease {
    owner: Owner,
    id: String,
    registration: bool,
}
impl Lease {
    /// A direct registration's durable admission and the root status file
    /// must identify the same run, including after a controller restart.
    pub(in crate::controller::api) fn registration_run(&self) -> Option<String> {
        self.registration.then(|| self.id.clone())
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn planned(
        owner: Option<Owner>,
        id: &str,
        store: &mut Store,
        digest: &[u8; 32],
        base: &str,
        actor: &str,
        before: &Fetched,
        commit: bool,
    ) -> Result<Option<Self>, ApiError> {
        store
            .apply_op_intent_with_registry(
                id,
                digest,
                base,
                actor,
                owner.as_ref().and_then(Owner::fence),
            )
            .map_err(|e| unavailable(format!("the operation was not recorded: {e}")))?;
        let Some(owner) = owner else {
            return Ok(None);
        };
        // A plan read before the operation was recorded cannot authorize a
        // newer registry, or a commit switch turned since (the store's,
        // bound into the plan).
        match fetch() {
            Ok(after)
                if before.registry == after.registry
                    && before.records == after.records
                    && site_edit::commit_switch().ok() == Some(commit) =>
            {
                Ok(Some(Self {
                    owner,
                    id: id.to_string(),
                    registration: false,
                }))
            }
            _ => {
                store
                    .apply_op_settle(id, State::NotApplied, None)
                    .map_err(|_| blocked())?;
                Err(blocked())
            }
        }
    }
    pub(in crate::controller::api) fn check(&self) -> Result<(), ApiError> {
        if let Some(f) = self.owner.fence() {
            rows(f)?;
        }
        Ok(())
    }
    /// The run ended, or its answer was lost (None).
    pub(in crate::controller::api) fn completed(self, api: &Api, r: Option<&wire::RootRunOk>) {
        if self.registration {
            api.settle_registration_until_done();
        } else if r.is_none_or(|r| self.complete(api, r).is_err()) {
            tracing::warn!("registry publication awaits reconciliation");
        }
    }
    fn complete(&self, api: &Api, r: &wire::RootRunOk) -> Result<(), ApiError> {
        let applied = match r.outcome {
            Some(wire::Outcome::Done) => true,
            Some(wire::Outcome::Refused) => false,
            _ => return Err(blocked()),
        };
        let _guard = lock()?;
        let mut store = open_store()?;
        let status = if applied {
            let status = fetch()?.status;
            if status.operation.as_deref() != Some(&self.id)
                || status.id.as_deref() != Some(&r.run)
                || status.state != "done"
            {
                return Err(blocked());
            }
            Some(status)
        } else {
            None
        };
        // apply.run may have settled a refused start already.
        if store
            .apply_op_unsettled()
            .map_err(|_| blocked())?
            .is_none_or(|op| op.id != self.id)
        {
            return Ok(());
        }
        match status {
            Some(status) => api.reconcile(&mut store, &status).map(drop),
            None => store
                .apply_op_settle(&self.id, State::NotApplied, None)
                .map_err(|_| blocked()),
        }
    }
}

/// What an ended registration did, by the bytes on disk and never by its answer.
fn written(apps: &[u8], sha256: &[u8; 32]) -> Observation {
    if Sha256::digest(apps).as_slice() == sha256 {
        Observation::Applied
    } else {
        Observation::NotApplied
    }
}

/// How often a registration whose end cannot be verified yet is asked after.
const SETTLE_RETRY: Duration = Duration::from_secs(15);

impl Api {
    /// Whether no run of `verb` is under way, by the runs this controller
    /// started and by the root unit itself.
    pub(super) fn verb_idle(&self, verb: &str) -> bool {
        if self.runs.of_verb(verb).iter().any(|s| s.outcome.is_none()) {
            return false;
        }
        let Ok(r) = self.root_run(wire::RootRun {
            verb: "status".into(),
            selectors: Default::default(),
            payload: None,
            detach: None,
        }) else {
            return false;
        };
        r.outcome == Some(wire::Outcome::Done)
            && r.verbs.unwrap_or_default().iter().any(|v| {
                v.verb == verb && matches!(v.active_state.as_deref(), Some("inactive" | "failed"))
            })
    }

    /// Settle the direct registration still open, with the publication lock
    /// held. Its run has ended when the status file says so of that run, or
    /// when no `register` runs; it was applied exactly when site/apps.json
    /// holds the bytes it was admitted for. Some(reason) while it runs or
    /// cannot be verified.
    pub(super) fn settle_registration(
        &self,
        store: &mut Store,
    ) -> Result<Option<String>, ApiError> {
        let owner = Owner::configured()?;
        let Some(f) = owner.as_ref().and_then(Owner::fence) else {
            return Ok(None);
        };
        let Some(open) = store.registration_unsettled(f).map_err(|_| blocked())? else {
            return Ok(None);
        };
        let (id, state) = crate::service::register_status();
        let reported =
            id.as_deref() == Some(&open.run) && matches!(state.as_str(), "done" | "failed");
        if !reported && !self.verb_idle(REGISTER_VERB) {
            return Ok(Some(
                "a registration is running or cannot be verified".into(),
            ));
        }
        let bytes = std::fs::read(self.site_dir()?.join("apps.json")).map_err(|_| blocked())?;
        store
            .observe(f, open.row, written(&bytes, &open.sha256))
            .map_err(|_| blocked())?;
        Ok(None)
    }

    /// At a registration's end and at the controller's start: a run that
    /// outlived the controller, or a helper that lost its answer, is asked
    /// after until it settles.
    pub(crate) fn settle_registration_until_done(&self) {
        let mut said = false;
        loop {
            let why = match lock().and_then(|_guard| self.settle_registration(&mut open_store()?)) {
                Ok(None) => return,
                Ok(Some(why)) => why,
                Err(e) => e.msg,
            };
            if !said {
                tracing::warn!(%why, "a registration is not settled yet");
                said = true;
            }
            std::thread::sleep(SETTLE_RETRY);
        }
    }

    pub(crate) fn deploy_writer(&self) -> Result<Ledger, ApiError> {
        let owner = Owner::configured()?.ok_or_else(blocked)?;
        let path = std::env::var_os("DAEDALUS_CONTROLLER_STORE").ok_or_else(blocked)?;
        Ledger::open_owned(Path::new(&path), owner.fence().ok_or_else(blocked)?)
            .map_err(|_| blocked())
    }

    pub(crate) fn registration_commit(&self) -> Result<bool, ApiError> {
        self.has(Capability::Root)?;
        site_edit::commit_switch()
    }

    /// The deploy adapter passes only an approved typed registration. Rebuild
    /// the exact register file behind both fences. Never dispatch caller bytes
    /// through the generic root.run endpoint, which refuses the verb.
    pub(crate) fn register_owned(
        &self,
        input: &apps::RegisterRequest,
    ) -> Result<wire::RootRunOk, ApiError> {
        self.has(Capability::Root)?;
        let _guard = lock()?;
        let site = self.site_dir()?;
        let mut store = open_store()?;
        if let Some(reason) = self.reconcile(&mut store, &fetch()?.status)? {
            return Err(unavailable(reason));
        }
        let prior = std::fs::read_to_string(site.join("apps.json")).map_err(|_| blocked())?;
        let revision = site.parent().and_then(head).ok_or_else(blocked)?;
        let p = wire::RootRun {
            verb: REGISTER_VERB.into(),
            selectors: Default::default(),
            payload: Some(registration_payload(
                input,
                &revision,
                &sha256_hex(prior.as_bytes()),
            )),
            detach: Some(true),
        };
        let owner = Owner::configured()?.ok_or_else(blocked)?;
        let f = owner.fence().ok_or_else(blocked)?;
        let id = crate::util::mint_id();
        let digest = Sha256::digest(input.apps_json.as_bytes()).into();
        let row = store
            .registration_begin(f, &id, &digest)
            .map_err(|_| blocked())?;
        let checked = (|| {
            let text = std::fs::read_to_string(self.site_dir()?.join("apps.json"))
                .map_err(|_| blocked())?;
            let committed =
                apps::parse_committed_with_policy(&text, policy()?).ok_or_else(blocked)?;
            let file = apps::register_file(&rows(f)?, &committed).ok_or_else(blocked)?;
            if text != prior
                || site.parent().and_then(head).as_ref() != Some(&revision)
                || !text.starts_with(render::registry::MANAGED)
                || !file.changed
                || file.text != input.apps_json
                || input.commit != Value::Bool(site_edit::commit_switch()?)
            {
                return Err(blocked());
            }
            Ok(())
        })();
        if let Err(e) = checked {
            store
                .observe(f, row, Observation::NotApplied)
                .map_err(|_| blocked())?;
            return Err(e);
        }
        let lease = Lease {
            owner,
            id,
            registration: true,
        };
        self.root_run_as(p, None, Some(lease))
    }
}

fn registration_payload(input: &apps::RegisterRequest, head: &str, sha256: &str) -> String {
    serde_json::json!({"base":{"head":head,"apps":sha256},"actor":input.actor,"summary":input.summary,"commit":input.commit,"files":{"apps.json":input.apps_json}}).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn unconfigured_is_distinct_from_paused_or_incomplete() {
        assert_eq!(Owner::parse(None, None, None).unwrap(), None);
        for args in [
            (None, Some("2"), None),
            (Some("paused"), None, None),
            (Some("rust"), None, None),
            (Some("rust"), Some("2"), None),
            (Some("rust"), Some("0"), Some("e")),
            (Some("01"), None, None),
        ] {
            assert!(Owner::parse(args.0, args.1, args.2).is_err())
        }
        let legacy = Owner::parse(Some("1"), None, None).unwrap().unwrap();
        assert_eq!(legacy.fence(), None);
        let rust = Owner::parse(Some("rust"), Some("2"), Some("e"))
            .unwrap()
            .unwrap();
        assert_eq!(
            rust.fence(),
            Some(Fence {
                family: "deploy",
                epoch: "e",
                executor: Executor::Rust,
                generation: 2
            })
        );
    }

    const RUST: Fence = Fence {
        family: "deploy",
        epoch: "fixture",
        executor: Executor::Rust,
        generation: 1,
    };
    const RUN: &str = "0123456789abcdef";
    const NEXT: &str = "fedcba9876543210";
    const NEW: &str = "the registry with the new app";

    /// The registration through the real relay, store and status file, with
    /// a helper of the test's own. In a process of its own: the controller
    /// reads its paths from the environment.
    #[test]
    fn a_registration_nobody_saw_end_is_settled() {
        let name = "controller::api::apply::publication::tests::settles_in_its_own_process";
        let dir = std::env::temp_dir().join(format!("registration-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir(&dir).unwrap();
        let dir = dir.canonicalize().unwrap();
        for sub in ["site", "verbs"] {
            std::fs::create_dir(dir.join(sub)).unwrap();
        }
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", name, "--ignored", "--nocapture"])
            .env("DAEDALUS_TEST_REGISTRATION", &dir)
            .env("DAEDALUS_CONTROLLER_STORE", dir.join("core.sqlite"))
            .env("DAEDALUS_CONTROLLER_SITE", dir.join("site"))
            .env("DAEDALUS_DEPLOY_VERBS", dir.join("verbs"))
            .env("DAEDALUS_DEPLOY_GENERATION", "rust")
            .env("DAEDALUS_DEPLOY_WRITER_GENERATION", "1")
            .env("DAEDALUS_DEPLOY_EPOCH", "fixture")
            .output()
            .unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(
            out.status.success() && text.contains("1 passed"),
            "{text}{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    #[test]
    #[ignore = "run by a_registration_nobody_saw_end_is_settled"]
    fn settles_in_its_own_process() {
        use std::io::{BufRead, BufReader, Write};
        let dir = std::path::PathBuf::from(std::env::var_os("DAEDALUS_TEST_REGISTRATION").unwrap());
        let sock = dir.join("root.sock");
        let listener = std::os::unix::net::UnixListener::bind(&sock).unwrap();
        // What the helper answers `register` with ("" hangs up), and what
        // systemd says of its unit.
        let answers = std::sync::Arc::new(Mutex::new((String::new(), "inactive")));
        let said = answers.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut s = stream.unwrap();
                let mut line = String::new();
                BufReader::new(&s).read_line(&mut line).unwrap();
                let ask: Value = serde_json::from_str(&line).unwrap();
                let (register, unit) = said.lock().unwrap().clone();
                writeln!(s, "{}", json!({"t":"started","unit":"u"})).unwrap();
                if ask["verb"] == "register" {
                    if !register.is_empty() {
                        writeln!(
                            s,
                            "{}",
                            json!({"t":"result","outcome":register,"detail":"x"})
                        )
                        .unwrap();
                    }
                    continue;
                }
                assert_eq!(ask["verb"], "status");
                let verb = json!({"verb":"register","unit":"u","description":"","selectors":{},"patterns":{},"payload_max":null,"active_state":unit});
                writeln!(
                    s,
                    "{}",
                    json!({"t":"result","outcome":"done","detail":"","verbs":[verb]})
                )
                .unwrap();
            }
        });
        let api = || {
            let cfg: crate::core::config::Config = toml::from_str(&format!(
                "mode=\"controller\"\n[controller]\nroot_socket={sock:?}"
            ))
            .unwrap();
            let shared = std::sync::Arc::new(crate::core::shared::Shared::new(
                cfg.role(),
                Default::default(),
                Default::default(),
                cfg.initial_policy(),
                crate::util::Shutdown::new(),
            ));
            Api::new(shared, &cfg)
        };
        let apps = dir.join("site/apps.json");
        std::fs::write(&apps, "the old registry").unwrap();
        assert!(Ledger::begin_owned(&dir.join("core.sqlite"), RUST).unwrap());
        let sha: [u8; 32] = Sha256::digest(NEW.as_bytes()).into();
        // One registration, admitted and asked for as register_owned does.
        let register = |api: &Api, id: &str| {
            open_store()
                .unwrap()
                .registration_begin(RUST, id, &sha)
                .unwrap();
            let lease = Lease {
                owner: Owner::configured().unwrap().unwrap(),
                id: id.into(),
                registration: true,
            };
            let p = wire::RootRun {
                verb: "register".into(),
                selectors: Default::default(),
                payload: Some("{}".into()),
                detach: Some(true),
            };
            let _ = api.root_run_as(p, None, Some(lease));
        };
        let open = || {
            open_store()
                .unwrap()
                .registration_unsettled(RUST)
                .unwrap()
                .map(|r| r.run)
        };
        let settled = || {
            for _ in 0..100 {
                if open().is_none() {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            false
        };

        // The host refused it and said so: the next one is admitted.
        *answers.lock().unwrap() = ("failed".into(), "failed");
        register(&api(), RUN);
        assert!(settled(), "a failed registration blocks every later one");

        // The helper went away without an answer, the file was written.
        std::fs::write(&apps, NEW).unwrap();
        *answers.lock().unwrap() = (String::new(), "inactive");
        register(&api(), NEXT);
        assert!(settled(), "a lost answer blocks every later one");

        // The controller restarted while it ran: a new one knows no run. It
        // waits for the unit, then for the status file's own word on it.
        let run = "00000000000000aa";
        open_store()
            .unwrap()
            .registration_begin(RUST, run, &sha)
            .unwrap();
        *answers.lock().unwrap() = (String::new(), "activating");
        let next = api();
        let settle = || {
            next.settle_registration(&mut open_store().unwrap())
                .unwrap()
        };
        let status = |id: &str, state: &str| {
            std::fs::write(
                dir.join("verbs/register-status.json"),
                json!({"id":id,"state":state}).to_string(),
            )
            .unwrap();
        };
        assert!(settle().is_some());
        status("00000000000000bb", "done");
        assert!(settle().is_some(), "another run's status is no evidence");
        status(run, "running");
        assert!(settle().is_some());
        status(run, "failed");
        std::fs::write(&apps, "the old registry").unwrap();
        next.settle_registration_until_done();
        assert_eq!(open(), None);
        assert_eq!(written(b"the old registry", &sha), Observation::NotApplied);
        assert_eq!(written(NEW.as_bytes(), &sha), Observation::Applied);
    }

    #[test]
    fn a_registration_is_the_file_and_its_base() {
        let req = apps::RegisterRequest {
            apps_json: "fixture".into(),
            actor: "operator".into(),
            summary: "add".into(),
            commit: true.into(),
        };
        let wire: Value = serde_json::from_str(&registration_payload(&req, "head", "sha")).unwrap();
        assert_eq!(wire["files"]["apps.json"], "fixture");
        assert_eq!(wire["base"], json!({"head":"head","apps":"sha"}));
        assert!(wire.get("appsJson").is_none());
    }

    fn app(name: &str, id: &str) -> String {
        json!({
            "id": id, "name": name, "stage": "lab", "awaiting_image": false,
            "managed_in_nix": false, "source_mode": "registry", "image": null,
            "hostname": null, "postgres": true, "object_storage": false, "litellm": false,
            "prometheus": false, "mail": false, "deploy_enable": true, "auth_mode": "none",
            "auth_health_path": null, "auth_isolated": false, "auth_allowed_groups": ["admins"],
            "auth_bypass_rule": null, "egress_container": null, "egress_host_port": null,
            "limit_cpus": 1.5, "limit_memory_mb": 512, "limit_pids": null, "description": "",
            "notes": {"b": "2", "aa": "1"}, "github_repo_id": 42, "build_strategy": "auto",
            "build_publish": "live", "railpack_env": {}, "build_on_box": true,
            "created_at": "2026-12-01T10:00:00.123456+00:00",
            "updated_at": "2026-12-02T10:00:00.987654+00:00"
        })
        .to_string()
    }

    #[test]
    fn owned_records_render_the_same_managed_bytes_without_storage_metadata() {
        let apps = daedalus_deploy::projection::registry(
            &[app("demo", "6f0d1c1e-0000-4000-8000-000000000001")],
            &[],
            &[],
        )
        .unwrap();
        let (records, text) = render(&apps, &Default::default()).unwrap();
        assert!(records[0].get("id").is_none());
        assert!(records[0].get("githubRepoId").is_none());
        assert!(text.starts_with(render::registry::MANAGED));
        assert_eq!(render::registry::render(&records).unwrap(), text.as_bytes());
    }
}
