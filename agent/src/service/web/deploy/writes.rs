//! Deployment writes. In a comparison, use the copy taken before Node
//! answered and record only planned effects. Live handlers require an
//! authorized actor, the current writer generation and a durable request.
//! Never log inputs or registry values.
pub(in crate::service::web) mod github_live;
mod owned;
pub(in crate::service) mod registry_live;
pub(in crate::service::web) mod secret;
use std::cell::RefCell;
use std::time::Duration;

use daedalus_deploy::ojson::OJson;
use daedalus_deploy::projection::Copy;
use daedalus_deploy::{actions, registry, verbs};
use serde_json::Value;

use super::super::operations::{Context, OpError, Reply};
use super::Boxed;

/// Discard is live-only. The controller also serves the authorized phone
/// and MCP adapters through the same claim and preview.
pub(in crate::service::web) fn discard_entry(_: &Context, _: Value) -> Boxed<'_> {
    Box::pin(async {
        if super::comparing() {
            return Err(OpError::Failed);
        }
        let grant = crate::service::web::machine_writes::GRANT
            .try_with(Clone::clone)
            .map_err(|_| OpError::Failed)?;
        let api = crate::service::web::machines::api().ok_or(OpError::Failed)?;
        let actor = grant.actor.ok_or(OpError::Failed)?;
        let out = tokio::task::spawn_blocking(move || api.apply_discard(&actor, &grant.request))
            .await
            .map_err(|_| OpError::Failed)?
            .map_err(|_| OpError::Failed)?;
        let value = match out.reason {
            Some(reason) => refused(reason),
            None => ok(OJson::obj(vec![
                (
                    "discarded",
                    OJson::Array(out.discarded.into_iter().map(OJson::str).collect()),
                ),
                (
                    "kept",
                    OJson::Array(out.kept.into_iter().map(OJson::str).collect()),
                ),
            ])),
        };
        super::raw(&value)
    })
}

/// How long a deploy write at `both` waits for the copy before Node sees
/// the request. The request waits this long at most; behind still, the
/// comparison is `stale`.
const BEFORE_WAIT: Duration = Duration::from_millis(500);

/// Every deploy write for which a comparison needs the pre-write copy.
pub(in crate::service::web) const WRITES: &[&str] = &[
    "build.cancel",
    "build.now",
    "builds.retry_report",
    "builds.set_build_settings",
    "deploy.trigger",
    "registry.clone_workspace",
    "registry.create_app",
    "registry.delete_app",
    "registry.remove_app_secret",
    "registry.retry_app_setup",
    "registry.run_task_now",
    "registry.save_app",
    "registry.set_app_secret",
    "settings.discard_github_pending_apply",
    "settings.github_install_landed",
    "settings.paste_app_key",
    "settings.retry_github_apply",
    "settings.start_github_app",
    "settings.trust_account",
    "settings.trust_installation",
    "settings.untrust_account",
];

/// The copy as it stood before Node's write, and whether it had reached
/// the source's head by then.
pub(in crate::service::web) struct Before {
    copy: Copy,
    fresh: bool,
}

tokio::task_local! {
    static BEFORE: RefCell<Option<Before>>;
}

/// For a deploy write, the copy before Node sees the request; None for
/// anything else, or with no copy configured.
pub(in crate::service::web) async fn before(id: &str) -> Option<Before> {
    if !WRITES.contains(&id) {
        return None;
    }
    let door = crate::service::deploy::door()?;
    tokio::task::spawn_blocking(move || {
        let fresh = door.catch_up(BEFORE_WAIT);
        match door.copy() {
            Ok(Some(copy)) => Some(Before { copy, fresh }),
            Ok(None) => None,
            Err(error) => {
                tracing::warn!(
                    error = format!("{error:#}"),
                    "deploy copy read before a write"
                );
                None
            }
        }
    })
    .await
    .ok()
    .flatten()
}

/// `run` with `before` as the copy its write plans from.
pub(in crate::service::web) async fn scoped<F: std::future::Future>(
    before: Option<Before>,
    run: F,
) -> F::Output {
    BEFORE.scope(RefCell::new(before), run).await
}

/// What a plan would do outside the copy, by name: the verb, the call, the
/// line it would log. Never a value.
#[derive(Debug, Default)]
pub(super) struct Effects(Vec<String>);

impl Effects {
    pub(super) fn would(&mut self, what: impl Into<String>) {
        self.0.push(what.into());
    }
}

/// The current grant's actor (web/machine_writes.rs `GRANT`). At `both` Node
/// sends none (it ran the write itself), so a plan's actor is `"operator"`;
/// no answer carries it, only a would-be log line's name.
pub(super) fn actor() -> String {
    super::super::machine_writes::GRANT
        .try_with(|g| g.actor.clone())
        .ok()
        .flatten()
        .unwrap_or_else(|| "operator".into())
}

/// A write's plan over the copy before Node's write, off the runtime's
/// threads. Refused unless a `both` comparison; `stale` when the copy was
/// behind or missing.
pub(super) async fn plan<F>(id: &'static str, answer: F) -> Reply
where
    F: FnOnce(&mut Copy, &mut Effects, &str) -> Result<OJson, OpError> + Send + 'static,
{
    super::plan_only()?;
    let Some(Before { mut copy, fresh }) =
        BEFORE.try_with(|b| b.borrow_mut().take()).ok().flatten()
    else {
        super::mark_stale();
        return Err(OpError::Failed);
    };
    if !fresh {
        super::mark_stale();
    }
    let actor = actor();
    let (value, effects) = tokio::task::spawn_blocking(move || {
        let mut effects = Effects::default();
        let value = answer(&mut copy, &mut effects, &actor);
        (value, effects)
    })
    .await
    .map_err(|_| OpError::Failed)?;
    tracing::info!(operation = id, effects = ?effects.0, "deploy write planned, not performed");
    super::raw(&value?)
}

// ── the answers, as lib/result's `Result<T>` ────────────────────────────────

fn ok(value: OJson) -> OJson {
    OJson::obj(vec![("ok", OJson::Bool(true)), ("value", value)])
}

fn refused(reason: impl Into<String>) -> OJson {
    OJson::obj(vec![
        ("ok", OJson::Bool(false)),
        ("reason", OJson::str(reason)),
    ])
}

fn ledger<E: std::fmt::Display>(error: E) -> OpError {
    tracing::warn!(error = %error, "deploy write plan: the copy's ledger");
    OpError::Failed
}

// ── input decoders, as server/builds.ts decodes them ────────────────────────

/// `appRequest`: `{ app }`.
fn app_request(input: &Value) -> Result<String, OpError> {
    super::object(input)?;
    super::app_name(input)
}

/// `buildRequest`: `{ id: string, app }`, `id` checked first as `obj` does
/// in declaration order.
fn build_request(input: &Value) -> Result<(String, String), OpError> {
    super::object(input)?;
    let Value::String(id) = super::field(input, "id").clone() else {
        return Err(OpError::Invalid);
    };
    Ok((super::app_name(input)?, id))
}

// ── the builds' writes (server/builds.ts) ───────────────────────────────────

/// `builds.set_build_settings` (`setBuildSettingsFn`): the columns it would
/// set, on the copy alone.
pub(in crate::service::web) fn set_build_settings_entry(_: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        let ordered = serde_json::from_value::<registry::Ordered>(input.clone())
            .map_err(|_| OpError::Invalid)?;
        let (name, _) = registry::validate_build_settings(&input).map_err(|_| OpError::Invalid)?;
        if !super::comparing() {
            let request = input.clone();
            return owned::execute(
                "builds.set_build_settings",
                format!("deploy/app/{name}"),
                request,
                move |ledger, _| {
                    let apps = ledger.owned_apps()?;
                    let Some(app) = apps.iter().find(|a| a.name == name) else {
                        return Ok(Err(format!("No app named {name}.")));
                    };
                    if app.managed_in_nix || app.source_mode == "local" {
                        return Ok(Err(format!(
                            "{name} runs its working tree; it has no builds to set."
                        )));
                    }
                    let doc = super::files::snapshot(super::files::export("apps.json"), &[1.])
                        .ok_or_else(|| anyhow::anyhow!("missing registry policy"))?;
                    let policy =
                        daedalus_deploy::desired::PublicClientSettings::from_export(&doc.value());
                    ledger.set_owned_build_settings(&input, &policy)?;
                    Ok(Ok(OJson::Null))
                },
            )
            .await;
        }
        plan("builds.set_build_settings", move |copy, fx, actor| {
            let mut host = Settings { copy, fx };
            match actions::set_build_settings(&mut host, actor, &ordered) {
                Err(_) => Err(OpError::Invalid),
                Ok(Ok(())) => Ok(ok(OJson::Null)),
                Ok(Err(reason)) => Ok(refused(reason)),
            }
        })
        .await
    })
}

struct Settings<'a> {
    copy: &'a mut Copy,
    fx: &'a mut Effects,
}

impl actions::BuildSettingsHost for Settings<'_> {
    fn app(&mut self, name: &str) -> Option<(bool, String)> {
        self.copy
            .app(name)
            .map(|a| (a.managed_in_nix, a.source_mode.clone()))
    }
    fn update(&mut self, _: &str, _: &registry::BuildSettingsPatch) {
        self.fx.would("apps: update the build settings");
    }
    fn log(&mut self, _: &str) {
        self.fx.would("journal: the settings line");
    }
}

/// `builds.retry_report` (`retryReportFn`). The report itself is GitHub's
/// answer; the plan takes it as accepted.
pub(in crate::service::web) fn retry_report_entry(_: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        let (app, id) = build_request(&input)?;
        if !super::comparing() {
            return owned::execute(
                "builds.retry_report",
                format!("deploy/report/{id}"),
                input,
                move |ledger, _| {
                    let row = ledger.get_build(&id)?;
                    match actions::retry_report_target(row.as_ref(), &app) {
                        Err(reason) => Ok(Err(reason)),
                        Ok(None) => Ok(Ok(OJson::Null)),
                        Ok(Some(_)) => {
                            super::reporting::retry_report(&id)?;
                            Ok(Ok(OJson::Null))
                        }
                    }
                },
            )
            .await;
        }
        plan("builds.retry_report", move |copy, fx, _| {
            let row = copy.ledger.get_build(&id).map_err(ledger)?;
            match actions::retry_report_target(row.as_ref(), &app) {
                Err(reason) => Ok(refused(reason)),
                Ok(None) => Ok(ok(OJson::Null)),
                Ok(Some(_)) => {
                    fx.would("report: clear the failure and report to GitHub again");
                    fx.would("journal: the retry line");
                    Ok(ok(OJson::Null))
                }
            }
        })
        .await
    })
}

/// `build.cancel` (`cancelBuildFn`). The stop is the root helper's
/// `build-cancel`; the plan takes its answer as `done`.
pub(in crate::service::web) fn cancel_build_entry(_: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        let (app, id) = build_request(&input)?;
        if !super::comparing() {
            return owned::execute(
                "build.cancel",
                format!("deploy/cancel/{id}"),
                input,
                move |_, _| Ok(super::scheduler::cancel_build(&app, &id)?.map(|()| OJson::Null)),
            )
            .await;
        }
        plan("build.cancel", move |copy, fx, _| {
            let now = now_ms();
            let mut stop = |_: &str| {
                fx.would("verb: build-cancel");
                fx.would("journal: the cancel line");
                actions::CancelAnswer {
                    outcome: "done".into(),
                    detail: String::new(),
                }
            };
            match actions::cancel_build(&mut copy.ledger, &app, &id, &mut stop, now)
                .map_err(ledger)?
            {
                Ok(()) => Ok(ok(OJson::Null)),
                Err(reason) => Ok(refused(reason)),
            }
        })
        .await
    })
}

/// `build.now` (`buildNowFn`). The tip is GitHub's, asked through the
/// installed App: unsourced until the deploy reader, so past the app's own
/// refusals the plan fails rather than guess a commit.
pub(in crate::service::web) fn build_now_entry(_: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        let name = app_request(&input)?;
        if !super::comparing() {
            let grant = super::super::machine_writes::GRANT
                .try_with(Clone::clone)
                .map_err(|_| OpError::Failed)?;
            let actor = grant.actor.ok_or(OpError::Failed)?;
            let api = super::super::machines::api().ok_or(OpError::Failed)?;
            if grant.request.is_empty() {
                return Err(OpError::Failed);
            }
            let key = daedalus_deploy::ledger::RequestKey {
                principal: actor.clone(),
                operation: "build.now".into(),
                target: name.clone(),
                key: grant.request,
            };
            let value = tokio::task::spawn_blocking(move || {
                match super::settlement::build_now(&api, &name, &actor, Some(&key)) {
                    Ok(record) => ok(super::reads::ordered(&record)),
                    Err(reason) => refused(reason),
                }
            })
            .await
            .map_err(|_| OpError::Failed)?;
            return super::raw(&value);
        }
        plan("build.now", move |copy, fx, actor| {
            let app = copy.app(&name).map(|a| actions::ActionApp {
                id: a.id.clone(),
                name: a.name.clone(),
                managed_in_nix: a.managed_in_nix,
                source_mode: a.source_mode.clone(),
                build_on_box: a.build_on_box,
                build_strategy: a.build_strategy.clone(),
                build_publish: a.build_publish.clone(),
            });
            let mut github = NoGithub(false);
            let mut mint = || String::new();
            let answer = actions::build_now(
                &mut copy.ledger,
                &mut github,
                app.as_ref(),
                &name,
                actor,
                None,
                now_ms(),
                &mut mint,
            )
            .map_err(ledger)?;
            if github.0 {
                return Err(OpError::Failed);
            }
            match answer {
                Ok(b) => {
                    fx.would("builds: queue the tip");
                    Ok(ok(super::reads::ordered(&b)))
                }
                Err(reason) => Ok(refused(reason)),
            }
        })
        .await
    })
}

/// Both callers carry the original grant and nonce in GRANT. MCP's input
/// is any nonempty app string. The browser also checks appNameField.
pub(in crate::service::web) async fn manual_deploy(
    name: String,
) -> Result<Result<verbs::RootAnswer, String>, OpError> {
    owned::run_root(move |ledger, actor| {
        let apps = ledger.owned_apps().map_err(|_| OpError::Failed)?;
        let mode = apps
            .iter()
            .find(|app| app.name == name)
            .map(|a| a.source_mode.as_str());
        Ok(actions::deploy_request(&name, mode, actor).map(|request| {
            tracing::info!(
                "[deploy] {}: {}, asked by {}",
                request.app,
                request.reason,
                request.actor
            );
            verbs::RootCall {
                verb: "deploy",
                selectors: vec![("app", request.app)],
                payload: None,
                wait_ms: 620_000,
            }
        }))
    })
    .await
}

/// `deploy.trigger` (`triggerDeploy`, lib/apps/deploy.ts `requestManualDeploy`):
/// the request is the bare app name. A refusal is Node's throw (its 500, never
/// compared); otherwise the root helper's `deploy` verb would run, and the
/// plan answers it as run. Its words are the unit's (operations.rs `HOST_WORDS`).
pub(in crate::service::web) fn deploy_trigger_entry(_: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        let Value::String(name) = input else {
            return Err(OpError::Invalid);
        };
        if !daedalus_deploy::builds::is_app_name(&name) {
            return Err(OpError::Invalid);
        }
        if !super::comparing() {
            let answer = manual_deploy(name).await?.map_err(|_| OpError::Failed)?;
            return super::raw(&root_answer(&answer.outcome, &answer.detail));
        }
        plan("deploy.trigger", move |copy, fx, actor| {
            let mode = copy.app(&name).map(|a| a.source_mode.as_str());
            match actions::deploy_request(&name, mode, actor) {
                Err(_) => Err(OpError::Failed),
                Ok(_) => {
                    fx.would("journal: the deploy line");
                    fx.would("verb: deploy");
                    Ok(OJson::obj(vec![
                        ("outcome", OJson::str("done")),
                        ("detail", OJson::str("")),
                    ]))
                }
            }
        })
        .await
    })
}

// ── the registry's root verbs (server/registry.ts, lib/apps/*) ──────────────

/// A verb the plan takes as run: Node's `RootAnswer` with the verb's own
/// words left to Node (operations.rs `HOST_WORDS`).
fn ran(fx: &mut Effects, verb: &'static str) -> OJson {
    fx.would(format!("verb: {verb}"));
    root_answer("done", "")
}

fn root_answer(outcome: &str, detail: &str) -> OJson {
    OJson::obj(vec![
        ("outcome", OJson::str(outcome)),
        ("detail", OJson::str(detail)),
    ])
}

fn string(input: &Value, key: &str) -> Result<String, OpError> {
    match super::field(input, key) {
        Value::String(s) => Ok(s.clone()),
        _ => Err(OpError::Invalid),
    }
}

/// `name`, as `appNameField` decodes it.
fn named(input: &Value) -> Result<String, OpError> {
    match super::field(input, "name") {
        Value::String(s) if daedalus_deploy::builds::is_app_name(s) => Ok(s.clone()),
        _ => Err(OpError::Invalid),
    }
}

/// `writableSecretApps`: the applied registry's apps (the export Nix built
/// the verb's list from), and the control plane's own name.
fn writable_secret_apps() -> Result<Vec<String>, OpError> {
    let registry: Value = super::files::export("applied.json")
        .and_then(|p| super::files::text(&p))
        .and_then(|t| serde_json::from_str(&t).ok())
        .ok_or(OpError::Failed)?;
    if registry["schemaVersion"] != 2 {
        return Err(OpError::Failed);
    }
    let apps = registry["apps"].as_object().ok_or(OpError::Failed)?;
    Ok(apps.keys().cloned().chain(["daedalus".into()]).collect())
}

/// Seal only after the active writer and authenticated grant are checked.
/// A comparison drops the value before preparing any plan.
pub(in crate::service::web) fn set_app_secret_entry(_: &Context, mut input: Value) -> Boxed<'_> {
    Box::pin(async move {
        super::object(&input)?;
        let key = string(&input, "key")?;
        if registry::secret_key_error(input.get("key")).is_some() {
            return Err(OpError::Invalid);
        }
        let name = named(&input)?;
        let Some(Value::String(value)) = input.get_mut("value").map(Value::take) else {
            return Err(OpError::Invalid);
        };
        drop(input);
        if !super::comparing() {
            return secret::execute(name, key, Some(value)).await;
        }
        drop(value);
        let writable = writable_secret_apps()?;
        plan("registry.set_app_secret", move |_, fx, _| {
            Ok(match verbs::secret_request_error(&name, &key, &writable) {
                Some(bad) => root_answer("refused", &bad),
                None => {
                    fx.would("seal: the value, for the app's recipients");
                    ran(fx, "secret-set")
                }
            })
        })
        .await
    })
}

/// `registry.remove_app_secret` (`removeAppSecretFn`).
pub(in crate::service::web) fn remove_app_secret_entry(_: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        super::object(&input)?;
        let key = string(&input, "key")?;
        let name = named(&input)?;
        if registry::secret_key_error(input.get("key")).is_some() {
            return Err(OpError::Invalid);
        }
        if !super::comparing() {
            return secret::execute(name, key, None).await;
        }
        let writable = writable_secret_apps()?;
        plan("registry.remove_app_secret", move |_, fx, _| {
            Ok(match verbs::secret_request_error(&name, &key, &writable) {
                Some(bad) => root_answer("refused", &bad),
                None => ran(fx, "secret-set"),
            })
        })
        .await
    })
}

/// `registry.run_task_now` (`runTaskNow`, lib/apps/tasks.ts): a refusal is
/// Node's throw; otherwise the `task-run` verb.
pub(in crate::service::web) fn run_task_now_entry(_: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        super::object(&input)?;
        let name = named(&input)?;
        let task = string(&input, "task")?;
        if !registry::is_task_id(&task) {
            return Err(OpError::Invalid);
        }
        if !super::comparing() {
            return owned::execute_root(move |ledger, actor| {
                let apps = ledger.owned_apps().map_err(|_| OpError::Failed)?;
                let app = apps.iter().find(|app| app.name == name);
                let (call, line) =
                    verbs::task_run(app, &name, &task, actor).map_err(|_| OpError::Failed)?;
                tracing::info!("{line}");
                Ok(Ok(call))
            })
            .await;
        }
        plan(
            "registry.run_task_now",
            move |copy, fx, actor| match verbs::task_run(copy.app(&name), &name, &task, actor) {
                Err(_) => Err(OpError::Failed),
                Ok(_) => {
                    fx.would("journal: the task line");
                    Ok(ran(fx, "task-run"))
                }
            },
        )
        .await
    })
}

/// `registry.clone_workspace` (`cloneWorkspaceFn`): only a repo the Apps
/// page offers, the registry's and the off-box sites'.
pub(in crate::service::web) fn clone_workspace_entry(_: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        super::object(&input)?;
        let repo = string(&input, "repo")?;
        let repos = || {
            super::sites::cached()
                .sites
                .into_iter()
                .map(|s| s.repo)
                .collect::<Vec<_>>()
        };
        if !super::comparing() {
            return owned::execute_root(move |ledger, actor| {
                // A missing binding cannot authorize the fallback owner's repositories.
                let owner = std::env::var("DAEDALUS_DEPLOY_GITHUB_OWNER")
                    .ok()
                    .filter(|s| !s.is_empty())
                    .ok_or(OpError::Failed)?;
                let sites = repos();
                let apps = ledger.owned_apps().map_err(|_| OpError::Failed)?;
                Ok(verbs::workspace_clone(&owner, &apps, &sites, &repo, actor))
            })
            .await;
        }
        let sites = tokio::task::spawn_blocking(repos)
            .await
            .map_err(|_| OpError::Failed)?;
        let owner = super::site().owner;
        plan("registry.clone_workspace", move |copy, fx, actor| {
            Ok(
                match verbs::workspace_clone(&owner, &copy.apps, &sites, &repo, actor) {
                    Err(refusal) => root_answer(&refusal.outcome, &refusal.detail),
                    Ok(_) => ran(fx, "workspace-clone"),
                },
            )
        })
        .await
    })
}

// ── the registry's rows (lib/repo/apps.ts, lib/apps/setup.ts) ───────────────

/// The register as a plan: the committed file read, the verb not started.
struct Register<'a> {
    apps: Vec<daedalus_deploy::apps::App>,
    fx: &'a mut Effects,
}

impl daedalus_deploy::apps::RegisterHost for Register<'_> {
    fn public_client_settings(&self) -> daedalus_deploy::desired::PublicClientSettings {
        super::files::snapshot(super::files::export("apps.json"), &[1.])
            .map(|doc| daedalus_deploy::desired::PublicClientSettings::from_export(&doc.value()))
            .unwrap_or_default()
    }
    fn list_apps(&mut self) -> Vec<daedalus_deploy::apps::App> {
        self.apps.clone()
    }
    fn committed_registry(&mut self) -> Option<String> {
        super::files::committed_registry().map(|(text, _)| text)
    }
    fn commit_switch(&mut self) -> serde_json::Value {
        Value::Null
    }
    fn remember_register(&mut self, _: &str) {
        self.fx.would("register: remember the file");
    }
    fn start_register(
        &mut self,
        _: &daedalus_deploy::apps::RegisterRequest,
    ) -> Result<String, String> {
        self.fx.would("verb: register");
        Ok(String::new())
    }
}

/// `registry.delete_app` (`deleteAppFn`): a refusal is Node's throw. The
/// register after it is dropped by Node too.
pub(in crate::service::web) fn delete_app_entry(_: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        super::object(&input)?;
        let name = named(&input)?;
        if !super::comparing() {
            return registry_live::delete(input, name).await;
        }
        plan("registry.delete_app", move |copy, fx, actor| {
            let mut host = Delete {
                register: Register {
                    apps: copy.apps.clone(),
                    fx,
                },
            };
            match daedalus_deploy::apps::delete_app(&mut host, &name, actor) {
                Err(_) => Err(OpError::Failed),
                Ok(()) => Ok(OJson::obj(vec![("ok", OJson::Bool(true))])),
            }
        })
        .await
    })
}

struct Delete<'a> {
    register: Register<'a>,
}

impl daedalus_deploy::apps::RegisterHost for Delete<'_> {
    fn public_client_settings(&self) -> daedalus_deploy::desired::PublicClientSettings {
        self.register.public_client_settings()
    }
    fn list_apps(&mut self) -> Vec<daedalus_deploy::apps::App> {
        self.register.list_apps()
    }
    fn committed_registry(&mut self) -> Option<String> {
        self.register.committed_registry()
    }
    fn commit_switch(&mut self) -> serde_json::Value {
        self.register.commit_switch()
    }
    fn remember_register(&mut self, text: &str) {
        self.register.remember_register(text)
    }
    fn start_register(
        &mut self,
        request: &daedalus_deploy::apps::RegisterRequest,
    ) -> Result<String, String> {
        self.register.start_register(request)
    }
}

impl daedalus_deploy::apps::DeleteHost for Delete<'_> {
    fn get_app(&mut self, name: &str) -> Option<daedalus_deploy::apps::App> {
        self.register.apps.iter().find(|a| a.name == name).cloned()
    }
    fn delete(&mut self, id: &str) {
        self.register.apps.retain(|a| a.id != id);
        self.register
            .fx
            .would("apps: delete the row with its env, tasks, builds and deployments");
    }
}

/// `registry.retry_app_setup` (`retryAppSetupFn`, `retrySetup`): the step
/// that failed, from the same setup reads as `apps.get`. Register is
/// planned whole. Build needs GitHub's tip and Apply the Apply bar's pending
/// changes: neither is sourced here, so those two fail rather than guess.
pub(in crate::service::web) fn retry_app_setup_entry(_: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        super::object(&input)?;
        let name = named(&input)?;
        if !super::comparing() {
            return registry_live::retry(input, name).await;
        }
        let facts = super::reads::Facts::read("registry.retry_app_setup", &input).await?;
        plan("registry.retry_app_setup", move |copy, fx, actor| {
            use daedalus_deploy::apps::{register_awaiting, retry_step, Retry};
            let manifest = facts.manifest.iter().find(|m| m.name == name).cloned();
            let step = {
                let mut reads = super::reads::Host {
                    copy: &*copy,
                    facts,
                };
                retry_step(&mut reads, copy.app(&name), &name, manifest.as_ref())
            };
            match step {
                Err(reason) => Ok(refused(reason)),
                Ok(Retry::Register) => {
                    let mut host = Register {
                        apps: copy.apps.clone(),
                        fx,
                    };
                    Ok(match register_awaiting(&mut host, actor) {
                        Ok(_) => ok(OJson::Null),
                        Err(reason) => refused(reason),
                    })
                }
                Ok(Retry::Build | Retry::Apply) => {
                    super::reads::Unsourced::note("setup-retry");
                    Err(OpError::Failed)
                }
            }
        })
        .await
    })
}

// ── the GitHub App (core/settings/github-app.ts, core/site/trusted-accounts.ts)

use daedalus_deploy::github_app::{self, Threw};

/// The App's planning host over the copy before Node's write.
async fn app_host() -> Result<super::github::Status, OpError> {
    let site = tokio::task::spawn_blocking(super::github::committed_site)
        .await
        .map_err(|_| OpError::Failed)?;
    Ok(super::github::Status {
        site,
        pending: None,
        effects: Vec::new(),
    })
}

/// `GithubAppApply` and friends: `Result<T>` with T in Node's key order.
fn app_result<T: serde::Serialize>(r: Result<T, String>) -> OJson {
    match r {
        Ok(value) => ok(super::reads::ordered(&value)),
        Err(reason) => refused(reason),
    }
}

/// One GitHub App write planned: `step` over the host with the copy's
/// pending Apply; a `Threw` (sealing, a secret Apply, GitHub) is Node's throw.
async fn app_plan<F>(id: &'static str, step: F) -> Reply
where
    F: FnOnce(&mut super::github::Status, &str) -> Result<OJson, Threw> + Send + 'static,
{
    let mut host = app_host().await?;
    plan(id, move |copy, fx, actor| {
        host.pending = copy.settings.get("github.app.pendingApply").cloned();
        let answer = step(&mut host, actor);
        for effect in host.effects.drain(..) {
            fx.would(effect);
        }
        answer.map_err(|Threw| OpError::Failed)
    })
    .await
}

/// `settings.discard_github_pending_apply`: input ignored.
pub(in crate::service::web) fn discard_github_pending_apply_entry(
    _: &Context,
    _input: Value,
) -> Boxed<'_> {
    if !super::comparing() {
        return Box::pin(github_live::discard());
    }
    Box::pin(app_plan(
        "settings.discard_github_pending_apply",
        |host, actor| github_app::discard(host, actor).map(app_result),
    ))
}

/// `settings.retry_github_apply`: input ignored. Past "none waiting" it is
/// the secret Apply, which is not planned here.
pub(in crate::service::web) fn retry_github_apply_entry(_: &Context, _input: Value) -> Boxed<'_> {
    if !super::comparing() {
        return Box::pin(github_live::retry());
    }
    Box::pin(app_plan("settings.retry_github_apply", |host, actor| {
        github_app::retry(host, actor).map(app_result)
    }))
}

/// `settings.paste_app_key`: the key and both secrets are decoded, checked
/// and dropped with the plan; none is logged, sealed or answered.
pub(in crate::service::web) fn paste_app_key_entry(_: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        let credentials = github_app::key_input(&input).map_err(|_| OpError::Invalid)?;
        drop(input);
        if !super::comparing() {
            return github_live::paste(credentials).await;
        }
        app_plan("settings.paste_app_key", move |host, actor| {
            github_app::paste_key(host, actor, &credentials).map(app_result)
        })
        .await
    })
}

/// `settings.start_github_app`: the name and the waiting Apply are checked
/// here; past them is the secret Apply's state and GitHub, not planned.
pub(in crate::service::web) fn start_github_app_entry(_: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        let start = github_app::start_input(&input).map_err(|_| OpError::Invalid)?;
        if !super::comparing() {
            return github_live::start(input, start).await;
        }
        app_plan("settings.start_github_app", move |host, actor| {
            github_app::start(host, actor, &start).map(app_result)
        })
        .await
    })
}

/// `settings.github_install_landed`: the minter is asked to look now.
pub(in crate::service::web) fn github_install_landed_entry(
    _: &Context,
    _input: Value,
) -> Boxed<'_> {
    if !super::comparing() {
        return Box::pin(github_live::landed());
    }
    Box::pin(plan("settings.github_install_landed", |_, fx, _| {
        let mut asked = || fx.would("verb: github-token");
        let _ = github_app::install_landed(&mut asked);
        Ok(ok(OJson::Null))
    }))
}

/// The trust list as `siteEdit(ctx).desired` holds it: the controller's own
/// draft when it plans the Apply (wave 6.5.4), as Node reads it then.
/// Before that the draft is Node's alone: None.
async fn desired_trust() -> Option<(
    Vec<github_app::TrustedAccount>,
    Option<github_app::SiteGithubApp>,
)> {
    let owner = tokio::task::spawn_blocking(|| {
        let path = super::files::export("apply.json")?;
        let doc: Value = serde_json::from_str(&super::files::text(&path)?).ok()?;
        doc.get("owner")?.as_str().map(str::to_owned)
    })
    .await
    .ok()
    .flatten();
    if owner.as_deref() != Some("rust") {
        return None;
    }
    let raw = super::super::machines::call(crate::api::wire::ApiRequest::ApplySite)
        .await
        .ok()?
        .ok()?;
    let doc: Value = serde_json::from_str(raw.get()).ok()?;
    let site: Value = serde_json::from_str(doc.get("desired")?.as_str()?).ok()?;
    let github = site.get("github");
    let list = match github.and_then(|g| g.get("trustedAccounts")) {
        None => Vec::new(),
        Some(t) => serde_json::from_value(t.clone()).ok()?,
    };
    let app = match github.and_then(|g| g.get("app")) {
        None | Some(Value::Null) => None,
        Some(a) => Some(serde_json::from_value(a.clone()).ok()?),
    };
    Some((list, app))
}

/// The trust edits as a plan: the draft read before, the save recorded.
/// Both GitHub lookups are read-only. No comparison writes a draft.
struct Trust<'a> {
    desired: Option<(
        Vec<github_app::TrustedAccount>,
        Option<github_app::SiteGithubApp>,
    )>,
    fx: &'a mut Effects,
}

impl github_app::TrustHost for Trust<'_> {
    fn other_installations(&mut self) -> github_app::Done<Vec<github_app::Installation>> {
        github_live::others()
    }
    fn desired(
        &mut self,
    ) -> github_app::Done<(
        Vec<github_app::TrustedAccount>,
        Option<github_app::SiteGithubApp>,
    )> {
        self.desired.clone().ok_or(Threw)
    }
    fn save_trusted(&mut self, _: &[github_app::TrustedAccount]) -> github_app::Done<()> {
        self.fx.would("site draft: save github.trustedAccounts");
        Ok(())
    }
    fn user(&mut self, login: &str) -> github_app::Done<(u16, Option<Value>)> {
        Ok(github_live::public_user(login))
    }
}

async fn trust_plan<F>(id: &'static str, step: F) -> Reply
where
    F: FnOnce(&mut Trust<'_>) -> github_app::Done<Result<(), String>> + Send + 'static,
{
    let desired = desired_trust().await;
    plan(id, move |_, fx, _| {
        let mut host = Trust { desired, fx };
        let answer = step(&mut host).map_err(|Threw| OpError::Failed)?;
        Ok(match answer {
            Ok(()) => OJson::obj(vec![("ok", OJson::Bool(true))]),
            Err(reason) => refused(reason),
        })
    })
    .await
}

/// `settings.trust_installation`: `{ installationId: int }`.
pub(in crate::service::web) fn trust_installation_entry(_: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        let id = github_app::int_field(&input, "installationId").map_err(|_| OpError::Invalid)?;
        if !super::comparing() {
            return github_live::trust(
                "settings.trust_installation",
                input,
                github_live::Edit::Installation(id),
            )
            .await;
        }
        trust_plan("settings.trust_installation", move |host| {
            github_app::trust_installation(host, id)
        })
        .await
    })
}

/// `settings.untrust_account`: `{ id: int }`.
pub(in crate::service::web) fn untrust_account_entry(_: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        let id = github_app::int_field(&input, "id").map_err(|_| OpError::Invalid)?;
        if !super::comparing() {
            return github_live::trust(
                "settings.untrust_account",
                input,
                github_live::Edit::Remove(id),
            )
            .await;
        }
        trust_plan("settings.untrust_account", move |host| {
            github_app::untrust_account(host, id)
        })
        .await
    })
}

/// `settings.trust_account`: `{ login: str }`.
pub(in crate::service::web) fn trust_account_entry(_: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        super::object(&input)?;
        let login = string(&input, "login")?;
        if !super::comparing() {
            return github_live::trust(
                "settings.trust_account",
                input,
                github_live::Edit::Account(login),
            )
            .await;
        }
        trust_plan("settings.trust_account", move |host| {
            github_app::trust_account(host, &login)
        })
        .await
    })
}

// ── the registry's edits (lib/repo/apps.ts `updateApp`, `createAppLinked`) ──

/// The registry as `save_app` plans over it: the row from the copy, the
/// write recorded. The sealed secrets' key names and the published
/// hostnames are not sourced here; both checks then pass, so the plan never
/// refuses a save Node made (a refusal is Node's throw, never compared).
struct Rows<'a> {
    copy: &'a Copy,
    fx: &'a mut Effects,
}

impl registry::Registry for Rows<'_> {
    fn app(&mut self, name: &str) -> Option<registry::AppRecord> {
        self.copy.app(name).map(|a| registry::AppRecord {
            id: a.id.clone(),
            name: a.name.clone(),
            managed_in_nix: a.managed_in_nix,
            source_mode: a.source_mode.clone(),
            stage: a.stage.clone(),
            auth_mode: a.auth_mode.clone(),
            auth_health_path: a.auth_health_path.clone(),
            hostname: a.hostname.clone(),
        })
    }
    fn secret_keys(&mut self, _: &str) -> Vec<String> {
        Vec::new()
    }
    fn hostname_error(&mut self, _: &registry::AppRecord, _: &str) -> Option<String> {
        None
    }
    fn write(&mut self, _: &str, _: &registry::AppPatch) -> Result<(), String> {
        self.fx
            .would("apps: the columns, env and task rows, in one transaction");
        Ok(())
    }
}

/// `registry.save_app` (`saveApp`): `{ patch: record, name }`, `{ok:true}`.
pub(in crate::service::web) fn save_app_entry(_: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        super::object(&input)?;
        let patch = match super::field(&input, "patch") {
            p @ Value::Object(_) => serde_json::from_value::<registry::Ordered>(p.clone())
                .map_err(|_| OpError::Invalid)?,
            _ => return Err(OpError::Invalid),
        };
        let name = named(&input)?;
        if !super::comparing() {
            return registry_live::save(input, name, patch).await;
        }
        plan("registry.save_app", move |copy, fx, _| {
            let mut rows = Rows { copy: &*copy, fx };
            match registry::save_app(&mut rows, &name, &patch) {
                Ok(_) => Ok(OJson::obj(vec![("ok", OJson::Bool(true))])),
                Err(_) => Err(OpError::Failed),
            }
        })
        .await
    })
}

/// `registry.create_app` (`createAppFn`, `{ app: record }`): the new entry is validated as Node
/// validates it (its refusal is Node's throw). Its answer carries the link
/// to the app's repository, which is GitHub's to say: unsourced here, so
/// past validation the plan fails rather than guess the link.
pub(in crate::service::web) fn create_app_entry(_: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        super::object(&input)?;
        let Value::Object(fields) = super::field(&input, "app").clone() else {
            return Err(OpError::Invalid);
        };
        if !super::comparing() {
            return registry_live::create(input, fields).await;
        }
        plan("registry.create_app", move |copy, fx, _| {
            let new = registry::validate_new_app(&fields).map_err(|_| OpError::Failed)?;
            if copy.app(&new.name).is_some() {
                return Err(OpError::Failed);
            }
            fx.would("apps: create the row, awaiting its image");
            super::reads::Unsourced::note("github");
            Err(OpError::Failed)
        })
        .await
    })
}

/// GitHub, unsourced: any ask marks the plan as unable to answer.
struct NoGithub(bool);

impl actions::Github for NoGithub {
    fn link(&mut self, _: &actions::ActionApp) -> Result<i64, String> {
        super::reads::Unsourced::note("github");
        self.0 = true;
        Err(String::new())
    }
    fn repo_by_id(&mut self, _: i64) -> Result<(String, String), String> {
        self.0 = true;
        Err(String::new())
    }
    fn tip(&mut self, _: &str, _: &str) -> Result<Option<String>, String> {
        self.0 = true;
        Err(String::new())
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use daedalus_deploy::ledger::Ledger;
    use daedalus_deploy::mirror::Checkpoint;

    /// The evaluation lets exactly these writes run at `both`.
    #[test]
    fn writes_are_the_catalog() {
        let mut ids: Vec<String> =
            serde_json::from_str(daedalus_controller_core::operations::PLANNED_WRITES).unwrap();
        let mut writes: Vec<String> = WRITES.iter().map(|w| (*w).to_owned()).collect();
        writes.push("modules.action_run".into());
        ids.sort();
        writes.sort();
        assert_eq!(writes, ids);
    }

    fn empty() -> Before {
        Before {
            copy: Copy {
                records: Default::default(),
                at: Checkpoint {
                    epoch: [0; 16],
                    position: 0,
                },
                apps: Vec::new(),
                ledger: Ledger::in_memory().unwrap(),
                settings: Default::default(),
            },
            fresh: true,
        }
    }

    /// The write under a `both` comparison, from `before`: its answer, and
    /// whether the comparison was marked stale.
    async fn compared(
        entry: fn(&Context, Value) -> Boxed<'_>,
        input: Value,
        before: Option<Before>,
    ) -> (Reply, bool) {
        let ctx = Context::configured();
        super::super::super::COMPARING
            .scope(std::cell::Cell::new(false), async {
                let answer = scoped(before, entry(&ctx, input)).await;
                (
                    answer,
                    super::super::super::COMPARING.with(std::cell::Cell::get),
                )
            })
            .await
    }

    /// A copy cannot authorize a live write. With no owner grant, refuse.
    #[tokio::test]
    async fn every_write_without_authority_is_refused() {
        use serde_json::json;
        let ctx = Context::configured();
        let sample = |id: &str| match id {
            "build.now" => json!({"app": "iris"}),
            "build.cancel" | "builds.retry_report" => json!({"app": "iris", "id": "b1"}),
            "builds.set_build_settings" => json!({"app": "iris", "buildOnBox": true}),
            "deploy.trigger" => json!("iris"),
            "registry.clone_workspace" => json!({"repo": "o/iris"}),
            "registry.create_app" => {
                json!({"app":{"name":"iris","stage":"lab","description":"","postgres":false,"objectStorage":false,"litellm":false,"prometheus":false}})
            }
            "registry.delete_app" | "registry.retry_app_setup" => json!({"name": "iris"}),
            "registry.remove_app_secret" => json!({"key": "A", "name": "iris"}),
            "registry.set_app_secret" => json!({"key": "A", "value": "v", "name": "iris"}),
            "registry.run_task_now" => json!({"name": "iris", "task": "t"}),
            "registry.save_app" => json!({"patch": {}, "name": "iris"}),
            "settings.paste_app_key" => {
                json!({"pem": "p", "webhookSecret": "w", "clientSecret": "c"})
            }
            "settings.start_github_app" => json!({"name": "box"}),
            "settings.trust_account" => json!({"login": "someone"}),
            "settings.trust_installation" => json!({"installationId": 1}),
            "settings.untrust_account" => json!({"id": 1}),
            _ => Value::Null,
        };
        assert_eq!(WRITES.len(), 21);
        for id in WRITES {
            let handler = super::super::super::operations::handler(id)
                .unwrap_or_else(|| panic!("{id} has no handler"));
            for before in [Some(empty()), None] {
                let answer = scoped(before, handler(&ctx, sample(id))).await;
                assert!(
                    matches!(answer, Err(OpError::Failed)),
                    "{id} answered without a grant"
                );
            }
        }
    }

    #[tokio::test]
    async fn no_copy_from_before_node_s_write_is_stale() {
        let (answer, stale) =
            compared(build_now_entry, serde_json::json!({"app": "iris"}), None).await;
        assert!(matches!(answer, Err(OpError::Failed)));
        assert!(stale);
    }

    #[tokio::test]
    async fn the_plans_answer_as_node_refuses() {
        let cases = [
            (
                build_now_entry as fn(&Context, Value) -> Boxed<'_>,
                serde_json::json!({"app": "iris"}),
                r#"{"ok":false,"reason":"No app named iris."}"#,
            ),
            (
                cancel_build_entry,
                serde_json::json!({"app": "iris", "id": "b1"}),
                r#"{"ok":false,"reason":"No such build."}"#,
            ),
            (
                retry_report_entry,
                serde_json::json!({"app": "iris", "id": "b1"}),
                r#"{"ok":false,"reason":"No such build."}"#,
            ),
            (
                set_build_settings_entry,
                serde_json::json!({"app": "iris", "buildOnBox": true}),
                r#"{"ok":false,"reason":"No app named iris."}"#,
            ),
        ];
        for (entry, input, want) in cases {
            let (answer, stale) = compared(entry, input, Some(empty())).await;
            assert_eq!(answer.unwrap().get(), want);
            assert!(!stale);
        }
    }

    #[tokio::test]
    async fn a_manual_deploy_is_compared_on_its_outcome_not_the_unit_s_words() {
        use super::super::super::operations::{envelope, verdict};
        // No such app: Node throws (its 500 is never compared); the plan fails.
        let (answer, _) = compared(
            deploy_trigger_entry,
            serde_json::json!("iris"),
            Some(empty()),
        )
        .await;
        assert!(matches!(answer, Err(OpError::Failed)));
        let (bad, _) = compared(
            deploy_trigger_entry,
            serde_json::json!({"app": "iris"}),
            Some(empty()),
        )
        .await;
        assert!(matches!(bad, Err(OpError::Invalid)));

        let ours =
            || {
                Ok(serde_json::value::RawValue::from_string(
                    r#"{"outcome":"done","detail":""}"#.into(),
                )
                .unwrap())
            };
        let node = |value: &str| {
            envelope(
                "r1",
                &serde_json::value::RawValue::from_string(value.into()).unwrap(),
            )
            .unwrap()
        };
        let done = node(r#"{"outcome":"done","detail":"iris: deployed \"sha256:ab\""}"#);
        assert_eq!(verdict("deploy.trigger", &done, "r1", ours()), "match");
        let failed = node(r#"{"outcome":"failed","detail":"iris: pull failed"}"#);
        assert_eq!(verdict("deploy.trigger", &failed, "r1", ours()), "mismatch");
        // Only this id's words are taken as Node's.
        assert_eq!(verdict("build.now", &done, "r1", ours()), "mismatch");
    }

    #[tokio::test]
    async fn the_registry_plans_refuse_as_node_does() {
        // Node throws for these: its 500 is never compared, and the plan fails.
        let (delete, _) = compared(
            delete_app_entry,
            serde_json::json!({"name": "iris"}),
            Some(empty()),
        )
        .await;
        assert!(matches!(delete, Err(OpError::Failed)));
        let (task, _) = compared(
            run_task_now_entry,
            serde_json::json!({"name": "iris", "task": "backup"}),
            Some(empty()),
        )
        .await;
        assert!(matches!(task, Err(OpError::Failed)));
        // A repo the page does not offer is a refusal Node answers in words.
        let (clone, _) = compared(
            clone_workspace_entry,
            serde_json::json!({"repo": "someone/else"}),
            Some(empty()),
        )
        .await;
        assert_eq!(
            clone.unwrap().get(),
            r#"{"outcome":"refused","detail":"someone/else is not one of this box's project repos"}"#
        );
        // A secret request without its value, or with a value not a string,
        // is refused before anything is read.
        for input in [
            serde_json::json!({"key": "A", "name": "iris"}),
            serde_json::json!({"key": "A", "value": 1, "name": "iris"}),
        ] {
            let (secret, _) = compared(set_app_secret_entry, input, Some(empty())).await;
            assert!(matches!(secret, Err(OpError::Invalid)));
        }
    }

    #[tokio::test]
    async fn the_github_app_plans_answer_from_the_copy_s_pending_apply() {
        let none = r#"{"ok":false,"reason":"No created App is waiting for an Apply."}"#;
        let (discard, _) = compared(
            discard_github_pending_apply_entry,
            Value::Null,
            Some(empty()),
        )
        .await;
        assert_eq!(discard.unwrap().get(), none);
        let (retry, _) = compared(retry_github_apply_entry, Value::Null, Some(empty())).await;
        assert_eq!(retry.unwrap().get(), none);

        let mut waiting = empty();
        waiting.copy.settings.insert(
            "github.app.pendingApply".into(),
            serde_json::json!({
                "ciphertext": "sealed", "at": "2026-12-17T00:00:00.000Z", "reason": "r",
                "replace": false, "priorAppId": null,
                "github": {"id": 1, "slug": "box", "clientId": "c", "htmlUrl": "https://github.com/apps/box", "owner": "o", "ownerId": 7},
            }),
        );
        let (discard, _) = compared(
            discard_github_pending_apply_entry,
            Value::Null,
            Some(waiting),
        )
        .await;
        assert_eq!(
            discard.unwrap().get(),
            r#"{"ok":true,"value":{"slug":"box","htmlUrl":"https://github.com/apps/box"}}"#
        );

        let (landed, _) = compared(github_install_landed_entry, Value::Null, Some(empty())).await;
        assert_eq!(landed.unwrap().get(), r#"{"ok":true,"value":null}"#);
        // No draft to read the trust list from: the plan fails, as unsourced.
        let (untrust, _) = compared(
            untrust_account_entry,
            serde_json::json!({"id": 5}),
            Some(empty()),
        )
        .await;
        assert!(matches!(untrust, Err(OpError::Failed)));
        // A login that is no login is refused before GitHub is asked.
        let (trust, _) = compared(
            trust_account_entry,
            serde_json::json!({"login": "-bad"}),
            Some(empty()),
        )
        .await;
        assert_eq!(
            trust.unwrap().get(),
            r#"{"ok":false,"reason":"not a GitHub account name"}"#
        );
        // The key's fields are decoded first; a missing one is the validator's throw.
        let (paste, _) = compared(
            paste_app_key_entry,
            serde_json::json!({"pem": "x"}),
            Some(empty()),
        )
        .await;
        assert!(matches!(paste, Err(OpError::Invalid)));
    }

    #[tokio::test]
    async fn a_malformed_request_is_refused_before_any_plan() {
        let (answer, _) = compared(
            cancel_build_entry,
            serde_json::json!({"app": "iris"}),
            Some(empty()),
        )
        .await;
        assert!(matches!(answer, Err(OpError::Invalid)));
    }
}
