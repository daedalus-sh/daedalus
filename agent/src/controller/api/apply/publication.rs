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
    /// The publication fence on the shared cluster (deploy-gate.sql's
    /// `apply_gate`), called by this controller through its psql child as
    /// the machines role (wave 6.10.1; Node's `POST
    /// /api/controller/apply-inputs` made the same call before). Only the
    /// operation's id and the action reach SQL, both checked here first.
    pub(super) fn gate(&self, id: &str, action: &str) -> Result<(), ApiError> {
        let mut sql =
            crate::controller::decisions::exec::mirror::Psql::from_env().ok_or_else(blocked)?;
        self.gate_with(&mut sql, id, action)
    }
    pub(super) fn gate_with(
        &self,
        sql: &mut dyn crate::controller::decisions::exec::mirror::Sql,
        id: &str,
        action: &str,
    ) -> Result<(), ApiError> {
        sql.run(&self.gate_script(id, action)?)
            .map(drop)
            .map_err(|_| blocked())
    }
    /// The one script a gate call runs: read write (the role's sessions
    /// default to read only), read committed, as the function requires, and
    /// the two limits Node's client set on every session (host/db.ts:
    /// statement 15 s, idle in a transaction 30 s).
    pub(super) fn gate_script(&self, id: &str, action: &str) -> Result<String, ApiError> {
        if id.len() != 16 || !id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
            return Err(blocked());
        }
        if !matches!(action, "claim" | "check" | "finish" | "release") {
            return Err(blocked());
        }
        let owner = if self.epoch.is_some() {
            "rust"
        } else {
            "legacy"
        };
        Ok(format!(
            "BEGIN ISOLATION LEVEL READ COMMITTED READ WRITE;
SET LOCAL statement_timeout='15s';
SET LOCAL idle_in_transaction_session_timeout='30s';
SELECT deploy_history.apply_gate('{owner}',{}::bigint,'{action}','daeda1a500004000{id}'::uuid);
COMMIT;",
            self.generation
        ))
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

/// The PostgreSQL publication fence, as the controller drives it.
pub(super) trait Gate {
    fn act(&self, id: &str, action: &str) -> Result<(), ApiError>;
}
impl Gate for Owner {
    fn act(&self, id: &str, action: &str) -> Result<(), ApiError> {
        self.gate(id, action)
    }
}

/// Release a recorded operation's claim BEFORE its row is settled. A claim
/// already gone is no error: the operation was recorded before the gate, an
/// earlier release lost its settle, or the transfer operator reconciled it.
/// Settling first could strand a claim that no later Apply releases, and the
/// claim's unique effect would then refuse every later Apply.
pub(super) fn settle_released<G: Gate + ?Sized>(
    gate: Option<&G>,
    id: &str,
    settle: impl FnOnce() -> Result<(), ApiError>,
) -> Result<(), ApiError> {
    if let Some(gate) = gate {
        gate.act(id, "release")?;
    }
    settle()
}
pub(super) fn release(id: &str) -> Result<(), ApiError> {
    settle_released(Owner::configured()?.as_ref(), id, || Ok(()))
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
        // A plan read before the lock was taken cannot authorize a newer
        // registry, or a commit switch turned since (the store's, bound into
        // the plan).
        match fetch() {
            Ok(after)
                if before.registry == after.registry
                    && before.records == after.records
                    && site_edit::commit_switch().ok() == Some(commit) =>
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
                owner.gate(id, "release")?;
                store
                    .apply_op_settle(id, State::NotApplied, None)
                    .map_err(|_| blocked())?;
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
            // apply.run may have settled a refused start already. The
            // release is idempotent, so it always precedes any settle here.
            self.owner.gate(&self.id, "release")?;
            if store
                .apply_op_unsettled()
                .map_err(|_| blocked())?
                .is_some_and(|op| op.id == self.id)
            {
                store
                    .apply_op_settle(&self.id, State::NotApplied, None)
                    .map_err(|_| blocked())?;
            }
            return Ok(());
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
        site_edit::commit_switch()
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
                || input.commit != Value::Bool(site_edit::commit_switch()?)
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

    struct Script(Vec<String>, bool);
    impl crate::controller::decisions::exec::mirror::Sql for Script {
        fn run(&mut self, script: &str) -> anyhow::Result<Vec<String>> {
            self.0.push(script.to_owned());
            anyhow::ensure!(self.1, "apply fenced");
            Ok(vec![String::new()])
        }
    }

    #[test]
    fn the_gate_is_one_checked_call_on_the_cluster() {
        let rust = Owner::parse(Some("rust"), Some("3"), Some("deploy-1"))
            .unwrap()
            .unwrap();
        let legacy = Owner::parse(Some("7"), None, None).unwrap().unwrap();
        let mut sql = Script(Vec::new(), true);
        rust.gate_with(&mut sql, "0123456789abcdef", "claim")
            .unwrap();
        legacy
            .gate_with(&mut sql, "0123456789abcdef", "release")
            .unwrap();
        assert_eq!(
            sql.0[0],
            "BEGIN ISOLATION LEVEL READ COMMITTED READ WRITE;
SET LOCAL statement_timeout='15s';
SET LOCAL idle_in_transaction_session_timeout='30s';
SELECT deploy_history.apply_gate('rust',3::bigint,'claim','daeda1a5000040000123456789abcdef'::uuid);
COMMIT;"
        );
        assert!(sql.0[1].contains("apply_gate('legacy',7::bigint,'release',"));
        // Nothing unchecked reaches SQL, and a refusal is the fence's.
        for (id, action) in [
            ("0123456789ABCDEF", "claim"),
            ("0123456789abcde", "claim"),
            ("0123456789abcdef'", "claim"),
            ("0123456789abcdef", "drop"),
        ] {
            assert!(rust.gate_with(&mut sql, id, action).is_err());
        }
        assert_eq!(sql.0.len(), 2);
        let mut fenced = Script(Vec::new(), false);
        assert!(rust
            .gate_with(&mut fenced, "0123456789abcdef", "check")
            .is_err());
    }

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

    /// deploy-gate.sql's apply_gate, row for row: one `effect.registry` row
    /// at a time (deploy_active_effect), `check` and `finish` refuse a
    /// missing claim, `release` does not. `down` is a gate that cannot be
    /// reached for that many calls.
    #[derive(Default)]
    struct Pg {
        claims: std::cell::RefCell<Vec<String>>,
        down: std::cell::Cell<u32>,
    }
    impl Gate for Pg {
        fn act(&self, id: &str, action: &str) -> Result<(), ApiError> {
            if self.down.get() > 0 {
                self.down.set(self.down.get() - 1);
                return Err(blocked());
            }
            let mut claims = self.claims.borrow_mut();
            let held = claims.iter().position(|c| c == id);
            match (action, held) {
                ("claim", _) if !claims.is_empty() => Err(blocked()),
                ("claim", _) => {
                    claims.push(id.into());
                    Ok(())
                }
                ("finish" | "release", Some(i)) => {
                    claims.remove(i);
                    Ok(())
                }
                ("check", Some(_)) | ("release", None) => Ok(()),
                _ => Err(blocked()),
            }
        }
    }
    fn store(name: &str) -> (std::path::PathBuf, Store) {
        let dir = std::env::temp_dir().join(format!("publication-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir(&dir).unwrap();
        let s = Store::open(&dir.canonicalize().unwrap().join("core.sqlite")).unwrap();
        (dir, s)
    }
    const OLD: &str = "c6e2ff7ddd52bd29";
    const NEW: &str = "0123456789abcdef";
    const NEXT: &str = "fedcba9876543210";
    fn settle(store: &mut Store, id: &str, state: State) -> Result<(), ApiError> {
        store
            .apply_op_settle(id, state, None)
            .map_err(|_| blocked())
    }
    fn unsettled(store: &Store) -> Option<String> {
        store.apply_op_unsettled().unwrap().map(|op| op.id)
    }

    /// 2026-12-19 14:16:39: the box's first Apply at legacy generation 1
    /// reconciled an operation recorded on 2026-12-18, before the gate
    /// existed, so no claim was ever made for it. Settling it and then
    /// `finish`ing raised `apply claim changed` and failed the Apply.
    #[test]
    fn an_operation_recorded_before_the_gate_settles_and_the_next_apply_runs() {
        let (dir, mut s) = store("pre-gate");
        s.apply_op_intent(OLD, &[1; 32], "base", "op").unwrap();
        s.apply_op_started(OLD, "42077b1c7429d3cf").unwrap();
        let pg = Pg::default();
        assert!(pg.act(OLD, "finish").is_err(), "the old order's refusal");
        settle_released(Some(&pg), OLD, || settle(&mut s, OLD, State::Applied)).unwrap();
        assert_eq!(unsettled(&s), None);
        assert_eq!(s.apply_op_last().unwrap().unwrap().state, State::Applied);
        // The next Apply claims, records, checks before its start, settles.
        pg.act(NEW, "claim").unwrap();
        s.apply_op_intent(NEW, &[2; 32], "base", "op").unwrap();
        pg.act(NEW, "check").unwrap();
        settle_released(Some(&pg), NEW, || settle(&mut s, NEW, State::Applied)).unwrap();
        assert!(pg.claims.borrow().is_empty());
        assert_eq!(unsettled(&s), None);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_lost_release_or_settle_is_repeated_and_never_strands_a_claim() {
        let (dir, mut s) = store("retry");
        let pg = Pg::default();
        // The app is unreachable: nothing settles, the claim is still held,
        // and the next Apply's reconcile repeats the release.
        pg.act(NEW, "claim").unwrap();
        s.apply_op_intent(NEW, &[1; 32], "base", "op").unwrap();
        pg.down.set(1);
        assert!(
            settle_released(Some(&pg), NEW, || settle(&mut s, NEW, State::NotApplied)).is_err()
        );
        assert_eq!(unsettled(&s).as_deref(), Some(NEW));
        assert_eq!(*pg.claims.borrow(), [NEW]);
        settle_released(Some(&pg), NEW, || settle(&mut s, NEW, State::NotApplied)).unwrap();
        assert!(pg.claims.borrow().is_empty());
        // Released, then the settle is lost: the next reconcile releases
        // nothing and settles; only then is a new claim admitted.
        pg.act(NEXT, "claim").unwrap();
        s.apply_op_intent(NEXT, &[2; 32], "base", "op").unwrap();
        assert!(settle_released(Some(&pg), NEXT, || Err(blocked())).is_err());
        assert_eq!(unsettled(&s).as_deref(), Some(NEXT));
        assert!(pg.claims.borrow().is_empty());
        settle_released(Some(&pg), NEXT, || settle(&mut s, NEXT, State::Applied)).unwrap();
        assert_eq!(unsettled(&s), None);
        pg.act(OLD, "claim").unwrap();
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Why the order matters: settled first, a lost `finish` leaves a claim
    /// no operation owns, and its unique effect refuses every later claim.
    #[test]
    fn settling_before_the_release_would_strand_the_registry() {
        let (dir, mut s) = store("strand");
        let pg = Pg::default();
        pg.act(NEW, "claim").unwrap();
        s.apply_op_intent(NEW, &[1; 32], "base", "op").unwrap();
        settle(&mut s, NEW, State::Applied).unwrap();
        pg.down.set(1);
        assert!(pg.act(NEW, "finish").is_err());
        assert_eq!(unsettled(&s), None);
        assert!(pg.act(NEXT, "claim").is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn no_owner_settles_without_a_gate() {
        let (dir, mut s) = store("ungated");
        s.apply_op_intent(OLD, &[1; 32], "base", "op").unwrap();
        settle_released(None::<&Pg>, OLD, || settle(&mut s, OLD, State::NotApplied)).unwrap();
        assert_eq!(unsettled(&s), None);
        std::fs::remove_dir_all(dir).unwrap();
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
