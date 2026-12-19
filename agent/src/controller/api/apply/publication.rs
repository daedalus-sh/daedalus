//! A detached root start is not completion. The PG claim spans the old and
//! new owners, including rollback. Rust also checks the SQLite owner when it
//! pins the projected registry and checks it again immediately before start.
//! Uncertain results never release on a timer.
use super::*;
use daedalus_deploy::{
    apps::{self, App},
    desired,
    ledger::Ledger,
    ojson::OJson,
};
use daedalus_store::ownership::{Admission, Executor, Fence, Observation, Request};
use sha2::{Digest, Sha256};
use std::sync::{Mutex, MutexGuard};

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
    pub(super) fn gate(&self, id: &str, action: &str) -> Result<(), ApiError> {
        let body=serde_json::json!({"id":id,"action":action,"generation":self.generation.to_string(),"owner":if self.epoch.is_some() {"rust"} else {"legacy"}}).to_string();
        let wire=format!("POST {INPUTS_PATH} HTTP/1.0\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",body.len());
        if request(wire.as_bytes())? != br#"{"ok":true}"# {
            return Err(blocked());
        }
        Ok(())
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

pub(super) fn finish(id: &str) -> Result<(), ApiError> {
    if let Some(owner) = Owner::configured()? {
        owner.gate(id, "finish")?;
    }
    Ok(())
}

pub(in crate::controller::api) struct Lease {
    owner: Owner,
    id: String,
    planned: bool,
    activity: Option<i64>,
    register_digest: Option<String>,
}
impl Lease {
    /// A direct registration's durable admission and the root status file
    /// must identify the same run, including after a controller restart.
    pub(in crate::controller::api) fn registration_run(&self) -> Option<String> {
        self.register_digest.as_ref().map(|_| self.id.clone())
    }

    pub(super) fn planned(
        owner: Option<Owner>,
        id: &str,
        store: &mut Store,
        digest: &[u8; 32],
        base: &str,
        actor: &str,
        before: &Fetched,
    ) -> Result<Option<Self>, ApiError> {
        let Some(owner) = owner else {
            store
                .apply_op_intent(id, digest, base, actor)
                .map_err(|e| unavailable(format!("the operation was not recorded: {e}")))?;
            return Ok(None);
        };
        owner.gate(id, "claim")?;
        if store
            .apply_op_intent_with_registry(id, digest, base, actor, owner.fence())
            .is_err()
        {
            owner.gate(id, "finish")?;
            return Err(blocked());
        }
        // A plan read before the lock was taken cannot authorize a newer registry.
        match fetch() {
            Ok(after)
                if before.registry == after.registry
                    && before.records == after.records
                    && before.commit == after.commit =>
            {
                Ok(Some(Self {
                    owner,
                    id: id.to_string(),
                    planned: true,
                    activity: None,
                    register_digest: None,
                }))
            }
            _ => {
                store
                    .apply_op_settle(id, State::NotApplied, None)
                    .map_err(|_| blocked())?;
                owner.gate(id, "finish")?;
                Err(blocked())
            }
        }
    }
    pub(in crate::controller::api) fn direct(
        p: &wire::RootRun,
        id: &str,
        registration: bool,
    ) -> Result<Option<Self>, ApiError> {
        if !matches!(p.verb.as_str(), "apply" | "register") {
            return Ok(None);
        }
        let Some(owner) = Owner::configured()? else {
            return Ok(None);
        };
        let payload = p.payload.as_deref().ok_or_else(blocked)?;
        let mut activity = None;
        if let Some(f) = owner.fence() {
            if !registration && !secret_only(&p.verb, payload) {
                return Err(blocked());
            }
            let digest = Sha256::digest(payload.as_bytes()).into();
            let request = || Request {
                principal: "controller",
                operation: &p.verb,
                target: "site/apps.json",
                key: id,
                intent: &digest,
            };
            let mut store = open_store()?;
            owner.gate(id, "claim")?;
            let Ok(Admission::New(n)) = store.admit(f, request(), true) else {
                owner.gate(id, "finish")?;
                return Err(blocked());
            };
            store
                .begin_effect(f, n, request(), true)
                .map_err(|_| blocked())?;
            activity = Some(n);
        } else {
            if registration {
                return Err(blocked());
            }
            owner.gate(id, "claim")?;
        }
        Ok(Some(Self {
            owner,
            id: id.to_string(),
            planned: false,
            activity,
            register_digest: None,
        }))
    }
    pub(in crate::controller::api) fn check(&self) -> Result<(), ApiError> {
        if let Some(f) = self.owner.fence() {
            rows(f)?;
        }
        self.owner.gate(&self.id, "check")
    }
    pub(in crate::controller::api) fn completed(self, api: &Api, r: &wire::RootRunOk) {
        if self.complete(api, r).is_err() {
            tracing::warn!("registry publication awaits reconciliation");
        }
    }
    fn complete(self, api: &Api, r: &wire::RootRunOk) -> Result<(), ApiError> {
        let observed = match r.outcome {
            Some(wire::Outcome::Done) => Observation::Applied,
            Some(wire::Outcome::Refused) => Observation::NotApplied,
            _ => return Err(blocked()),
        };
        if self.planned {
            let _guard = lock()?;
            let mut store = open_store()?;
            if matches!(observed, Observation::Applied) {
                let status = fetch()?.status;
                if status.operation.as_deref() != Some(&self.id)
                    || status.id.as_deref() != Some(&r.run)
                    || status.state != "done"
                {
                    return Err(blocked());
                }
                if store
                    .apply_op_unsettled()
                    .map_err(|_| blocked())?
                    .is_some_and(|op| op.id == self.id)
                {
                    api.reconcile(&mut store, &status)?;
                }
                return Ok(());
            }
            if store
                .apply_op_unsettled()
                .map_err(|_| blocked())?
                .is_some_and(|op| op.id == self.id)
            {
                store
                    .apply_op_settle(&self.id, State::NotApplied, None)
                    .map_err(|_| blocked())?;
            }
        } else if let (Some(n), Some(f)) = (self.activity, self.owner.fence()) {
            if let (Observation::Applied, Some(digest)) = (&observed, &self.register_digest) {
                let bytes =
                    std::fs::read(api.site_dir()?.join("apps.json")).map_err(|_| blocked())?;
                if sha256_hex(&bytes) != *digest {
                    return Err(blocked());
                }
            }
            open_store()?
                .observe(f, n, observed)
                .map_err(|_| blocked())?;
        }
        self.owner.gate(&self.id, "finish")
    }
}

fn secret_only(verb: &str, payload: &str) -> bool {
    let Ok(value) = serde_json::from_str::<Value>(payload) else {
        return false;
    };
    let Some(files) = value.get("files").and_then(Value::as_object) else {
        return false;
    };
    let vault = |k: &str| k.starts_with("vault/") && k.ends_with(".sops");
    verb == "apply"
        && value.get("operation").is_none()
        && files.keys().filter(|k| vault(k)).count() == 1
        && files
            .keys()
            .all(|k| vault(k) || matches!(k.as_str(), "README.md" | "daedalus.json" | "site.json"))
}
impl Api {
    pub(super) fn apply_idle(&self) -> bool {
        if self
            .runs
            .of_verb(APPLY_VERB)
            .iter()
            .any(|s| s.outcome.is_none())
        {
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
                v.verb == APPLY_VERB
                    && matches!(v.active_state.as_deref(), Some("inactive" | "failed"))
            })
    }

    pub(crate) fn deploy_writer(&self) -> Result<Ledger, ApiError> {
        let owner = Owner::configured()?.ok_or_else(blocked)?;
        let path = std::env::var_os("DAEDALUS_CONTROLLER_STORE").ok_or_else(blocked)?;
        Ledger::open_owned(Path::new(&path), owner.fence().ok_or_else(blocked)?)
            .map_err(|_| blocked())
    }

    pub(crate) fn registration_commit(&self) -> Result<bool, ApiError> {
        self.has(Capability::Root)?;
        Ok(fetch()?.commit)
    }

    /// The deploy adapter passes only an approved typed registration. Rebuild
    /// the exact register file behind both fences. Never dispatch caller bytes
    /// through the generic root.run endpoint after ownership has moved.
    pub(crate) fn register_owned(
        &self,
        input: &apps::RegisterRequest,
    ) -> Result<wire::RootRunOk, ApiError> {
        self.has(Capability::Root)?;
        let _guard = lock()?;
        let site = self.site_dir()?;
        let prior = std::fs::read_to_string(site.join("apps.json")).map_err(|_| blocked())?;
        let revision = site.parent().and_then(head).ok_or_else(blocked)?;
        let p = wire::RootRun {
            verb: "register".into(),
            selectors: Default::default(),
            payload: Some(registration_payload(
                input,
                &revision,
                &sha256_hex(prior.as_bytes()),
            )),
            detach: Some(true),
        };
        let mut lease = Lease::direct(&p, &crate::util::mint_id(), true)?.ok_or_else(blocked)?;
        lease.register_digest = Some(sha256_hex(input.apps_json.as_bytes()));
        let checked = (|| {
            let f = lease.owner.fence().ok_or_else(blocked)?;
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
                || input.commit != Value::Bool(fetch()?.commit)
            {
                return Err(blocked());
            }
            Ok(())
        })();
        if let Err(e) = checked {
            if let (Some(n), Some(f)) = (lease.activity, lease.owner.fence()) {
                open_store()?
                    .observe(f, n, Observation::NotApplied)
                    .map_err(|_| blocked())?;
            }
            lease.owner.gate(&lease.id, "finish")?;
            return Err(e);
        }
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

    #[test]
    fn a_direct_rotation_cannot_publish_the_registry() {
        let mut value = json!({"files":{"vault/github-app.sops":"fixture","site.json":"fixture","README.md":"fixture"}});
        assert!(secret_only("apply", &value.to_string()));
        assert!(!secret_only("register", &value.to_string()));
        value["files"]["apps.json"] = "fixture".into();
        assert!(!secret_only("apply", &value.to_string()));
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
