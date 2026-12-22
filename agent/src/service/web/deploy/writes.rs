//! Deployment writes. Each requires an authorized actor, the current writer
//! generation and a durable request.
//! Never log inputs or registry values.
pub(in crate::service::web) mod github_live;
mod owned;
pub(in crate::service) mod registry_live;
pub(in crate::service::web) mod secret;

use daedalus_deploy::ojson::OJson;
use daedalus_deploy::{actions, registry, verbs};
use serde_json::Value;

use super::super::operations::{Context, OpError, Reply};
use super::Boxed;

/// Discard is live-only. The controller also serves the authorized phone
/// and MCP adapters through the same claim and preview.
pub(in crate::service::web) fn discard_entry(_: &Context, _: Value) -> Boxed<'_> {
    Box::pin(async {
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

/// `builds.set_build_settings` (`setBuildSettingsFn`).
pub(in crate::service::web) fn set_build_settings_entry(_: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        let (name, _) = registry::validate_build_settings(&input).map_err(|_| OpError::Invalid)?;
        let request = input.clone();
        owned::execute(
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
        .await
    })
}

/// `builds.retry_report` (`retryReportFn`).
pub(in crate::service::web) fn retry_report_entry(_: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        let (app, id) = build_request(&input)?;
        owned::execute(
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
        .await
    })
}

/// `build.cancel` (`cancelBuildFn`). The stop is the root helper's
/// `build-cancel`.
pub(in crate::service::web) fn cancel_build_entry(_: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        let (app, id) = build_request(&input)?;
        owned::execute(
            "build.cancel",
            format!("deploy/cancel/{id}"),
            input,
            move |_, _| Ok(super::scheduler::cancel_build(&app, &id)?.map(|()| OJson::Null)),
        )
        .await
    })
}

/// `build.now` (`buildNowFn`). The tip is GitHub's, asked through the
/// installed App.
pub(in crate::service::web) fn build_now_entry(_: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        let name = app_request(&input)?;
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
        super::raw(&value)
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
/// the request is the bare app name. A refusal is a failure with its reason; otherwise the
/// root helper's `deploy` verb runs.
pub(in crate::service::web) fn deploy_trigger_entry(_: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        let Value::String(name) = input else {
            return Err(OpError::Invalid);
        };
        if !daedalus_deploy::builds::is_app_name(&name) {
            return Err(OpError::Invalid);
        }
        let answer = manual_deploy(name).await?.map_err(|_| OpError::Failed)?;
        super::raw(&root_answer(&answer.outcome, &answer.detail))
    })
}

// ── the registry's root verbs (server/registry.ts, lib/apps/*) ──────────────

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

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

/// Seal only after the active writer and authenticated grant are checked.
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
        secret::execute(name, key, Some(value)).await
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
        secret::execute(name, key, None).await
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
        owned::execute_root(move |ledger, actor| {
            let apps = ledger.owned_apps().map_err(|_| OpError::Failed)?;
            let app = apps.iter().find(|app| app.name == name);
            let (call, line) =
                verbs::task_run(app, &name, &task, actor).map_err(|_| OpError::Failed)?;
            tracing::info!("{line}");
            Ok(Ok(call))
        })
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
        owned::execute_root(move |ledger, actor| {
            // A missing binding cannot authorize the fallback owner's repositories.
            let owner = std::env::var("DAEDALUS_DEPLOY_GITHUB_OWNER")
                .ok()
                .filter(|s| !s.is_empty())
                .ok_or(OpError::Failed)?;
            let sites = repos();
            let apps = ledger.owned_apps().map_err(|_| OpError::Failed)?;
            Ok(verbs::workspace_clone(&owner, &apps, &sites, &repo, actor))
        })
        .await
    })
}

// ── the registry's rows (lib/repo/apps.ts, lib/apps/setup.ts) ───────────────

/// `registry.delete_app` (`deleteAppFn`): a refusal is Node's throw. The
/// register after it is dropped by Node too.
pub(in crate::service::web) fn delete_app_entry(_: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        super::object(&input)?;
        let name = named(&input)?;
        registry_live::delete(input, name).await
    })
}

/// `registry.retry_app_setup` (`retryAppSetupFn`, `retrySetup`): the step
/// that failed, from the same setup reads as `apps.get`. Register is
/// planned whole. Build needs GitHub's tip and Apply the Apply bar's pending
/// changes: neither is sourced here, so those two fail rather than guess.
pub(in crate::service::web) fn retry_app_setup_entry(_: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        super::object(&input)?;
        let name = named(&input)?;
        registry_live::retry(input, name).await
    })
}

// ── the GitHub App (core/settings/github-app.ts, core/site/trusted-accounts.ts)

use daedalus_deploy::github_app;

/// `settings.discard_github_pending_apply`: input ignored.
pub(in crate::service::web) fn discard_github_pending_apply_entry(
    _: &Context,
    _input: Value,
) -> Boxed<'_> {
    Box::pin(github_live::discard())
}

/// `settings.retry_github_apply`: input ignored. Past "none waiting" it is
/// the secret Apply, which is not planned here.
pub(in crate::service::web) fn retry_github_apply_entry(_: &Context, _input: Value) -> Boxed<'_> {
    Box::pin(github_live::retry())
}

/// `settings.paste_app_key`: the key and both secrets are decoded, checked
/// and dropped with the plan; none is logged, sealed or answered.
pub(in crate::service::web) fn paste_app_key_entry(_: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        let credentials = github_app::key_input(&input).map_err(|_| OpError::Invalid)?;
        drop(input);
        github_live::paste(credentials).await
    })
}

/// `settings.start_github_app`: the name and the waiting Apply are checked
/// here; past them is the secret Apply's state and GitHub, not planned.
pub(in crate::service::web) fn start_github_app_entry(_: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        let start = github_app::start_input(&input).map_err(|_| OpError::Invalid)?;
        github_live::start(input, start).await
    })
}

/// `settings.github_install_landed`: the minter is asked to look now.
pub(in crate::service::web) fn github_install_landed_entry(
    _: &Context,
    _input: Value,
) -> Boxed<'_> {
    Box::pin(github_live::landed())
}

/// `settings.trust_installation`: `{ installationId: int }`.
pub(in crate::service::web) fn trust_installation_entry(_: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        let id = github_app::int_field(&input, "installationId").map_err(|_| OpError::Invalid)?;
        github_live::trust(
            "settings.trust_installation",
            input,
            github_live::Edit::Installation(id),
        )
        .await
    })
}

/// `settings.untrust_account`: `{ id: int }`.
pub(in crate::service::web) fn untrust_account_entry(_: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        let id = github_app::int_field(&input, "id").map_err(|_| OpError::Invalid)?;
        github_live::trust(
            "settings.untrust_account",
            input,
            github_live::Edit::Remove(id),
        )
        .await
    })
}

/// `settings.trust_account`: `{ login: str }`.
pub(in crate::service::web) fn trust_account_entry(_: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        super::object(&input)?;
        let login = string(&input, "login")?;
        github_live::trust(
            "settings.trust_account",
            input,
            github_live::Edit::Account(login),
        )
        .await
    })
}

// ── the registry's edits (lib/repo/apps.ts `updateApp`, `createAppLinked`) ──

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
        registry_live::save(input, name, patch).await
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
        registry_live::create(input, fields).await
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const WRITES: &[&str] = &[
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

    /// With no owner grant, every write refuses.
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
            let answer = handler(&ctx, sample(id)).await;
            assert!(
                matches!(answer, Err(OpError::Failed)),
                "{id} answered without a grant"
            );
        }
    }

    #[tokio::test]
    async fn a_malformed_request_is_refused_before_anything_is_read() {
        use serde_json::json;
        let ctx = Context::configured();
        for (id, input) in [
            ("build.cancel", json!({"app": "iris"})),
            ("deploy.trigger", json!({"app": "iris"})),
            ("settings.paste_app_key", json!({"pem": "x"})),
            // A secret request without its value, or with one not a string.
            (
                "registry.set_app_secret",
                json!({"key": "A", "name": "iris"}),
            ),
            (
                "registry.set_app_secret",
                json!({"key": "A", "value": 1, "name": "iris"}),
            ),
        ] {
            let handler = super::super::super::operations::handler(id).unwrap();
            assert!(
                matches!(handler(&ctx, input).await, Err(OpError::Invalid)),
                "{id}"
            );
        }
    }
}
