//! host/mcp/server.ts deployment reads. Browser summaries omit columns,
//! the MCP build and deployment tools return the underlying rows.
use super::super::{
    daily, deploy,
    machines::s16,
    operations::{Context, OpError},
    reports::{self, J},
};
use super::{
    get, text,
    tools::{value, Run},
    Outcome,
};
use daedalus_deploy::ojson::OJson;
use serde_json::{json, Value};

fn required(args: &J, key: &str) -> Result<String, OpError> {
    text(get(args, key))
        .filter(|v| !v.is_empty())
        .ok_or(OpError::Invalid)
}
fn limit(args: &J, key: &str, default: usize, max: usize) -> Result<usize, OpError> {
    match get(args, key) {
        None => Ok(default),
        Some(J::Num(n)) if n.fract() == 0. && *n >= 1. && *n <= max as f64 => Ok(*n as usize),
        _ => Err(OpError::Invalid),
    }
}
fn answer(raw: &str, missing: &str) -> Result<Outcome, OpError> {
    match reports::parse(raw).ok_or(OpError::Failed)? {
        J::Null => Ok(Outcome::refuse(missing)),
        data => Ok(Outcome::value(&data)),
    }
}
fn missing(name: &str) -> String {
    format!("No app named {name}.")
}

/// The three existing /mcp doors. Only discard consumes a write grant.
pub(super) fn apply_preview(_: &Context, _: J, _: bool) -> Run<'_> {
    Box::pin(async {
        let api = super::super::machines::api().ok_or(OpError::Failed)?;
        let result = tokio::task::spawn_blocking(move || api.setup_preview())
            .await
            .map_err(|_| OpError::Failed)?
            .map_err(|_| OpError::Failed)?;
        let raw = serde_json::to_string(&result).map_err(|_| OpError::Failed)?;
        let J::Obj(mut plan) = reports::parse(&raw).ok_or(OpError::Failed)? else {
            return Err(OpError::Failed);
        };
        // How the last run ended, or where this one is: the only word an MCP
        // caller gets of it.
        let last = deploy::reads::apply_status().await.compact();
        plan.push((
            "last".encode_utf16().collect(),
            reports::parse(&last).ok_or(OpError::Failed)?,
        ));
        Ok(Outcome::value(&J::Obj(plan)))
    })
}

pub(super) fn site_get(_: &Context, _: J, _: bool) -> Run<'_> {
    Box::pin(async {
        let api = super::super::machines::api().ok_or(OpError::Failed)?;
        let raw = tokio::task::spawn_blocking(move || deploy::site_state::read(&api))
            .await
            .map_err(|_| OpError::Failed)?
            .ok_or(OpError::Failed)?;
        Ok(Outcome::value(
            &reports::parse(&raw).ok_or(OpError::Failed)?,
        ))
    })
}

pub(super) fn apply_discard(ctx: &Context, _: J, write: bool) -> Run<'_> {
    Box::pin(async move {
        super::tools::approved_write("apply.discard", write)?;
        result(value(ctx, "apply.discard", json!(null)).await?, None)
    })
}

pub(super) fn builds_list<'a>(_: &'a Context, args: J, _: bool) -> Run<'a> {
    history(args, false)
}
pub(super) fn deployments<'a>(_: &'a Context, args: J, _: bool) -> Run<'a> {
    history(args, true)
}
fn history(args: J, deployments: bool) -> Run<'static> {
    Box::pin(async move {
        let app = required(&args, "app")?;
        let why = missing(&app);
        let count = limit(&args, "limit", 25, 100)?;
        let raw = deploy::from_copy(move |copy| {
            copy.history_records(&app, deployments, count)
                .map_err(|_| OpError::Failed)
        })
        .await?;
        answer(raw.get(), &why)
    })
}
pub(super) fn builds_get<'a>(_: &'a Context, args: J, _: bool) -> Run<'a> {
    Box::pin(async move {
        let id = required(&args, "id")?;
        let raw =
            deploy::from_copy(move |copy| copy.build_record(&id).map_err(|_| OpError::Failed))
                .await?;
        answer(raw.get(), "No such build.")
    })
}
pub(super) fn builds_log<'a>(_: &'a Context, args: J, _: bool) -> Run<'a> {
    Box::pin(async move {
        let id = required(&args, "id")?;
        let n = limit(&args, "maxBytes", 64_000, 1_048_576)?;
        let log = tokio::task::spawn_blocking(move || {
            let path = std::env::var_os("DAEDALUS_DEPLOY_BUILD_LOGS").map(std::path::PathBuf::from);
            deploy::log_tail_bytes(path.as_deref(), &id, n as u64)
        })
        .await
        .map_err(|_| OpError::Failed)?;
        answer(&log.compact(), "")
    })
}
pub(super) fn offbox_get<'a>(_: &'a Context, args: J, _: bool) -> Run<'a> {
    Box::pin(async move {
        let id = required(&args, "id")?;
        let raw = deploy::sites::mcp_site(id).await?;
        answer(
            raw.get(),
            "Neither GitHub Pages nor Vercel lists a site by that id.",
        )
    })
}

pub(super) fn apps_list<'a>(ctx: &'a Context, _: J, _: bool) -> Run<'a> {
    Box::pin(async move { apps(ctx, "apps.list", Value::Null).await })
}
pub(super) fn apps_get<'a>(ctx: &'a Context, args: J, _: bool) -> Run<'a> {
    Box::pin(async move {
        let app = required(&args, "app")?;
        if !daedalus_deploy::builds::is_app_name(&app) {
            return Ok(Outcome::refuse(missing(&app)));
        }
        apps(ctx, "apps.get", json!({"name":app})).await
    })
}

async fn apps(ctx: &Context, id: &str, input: Value) -> Result<Outcome, OpError> {
    let mut data = value(ctx, id, input.clone()).await?;
    if data == J::Null {
        return Ok(Outcome::refuse(missing(
            input["name"].as_str().ok_or(OpError::Failed)?,
        )));
    }
    if id == "apps.get" {
        // The page asks for the variables by themselves; a tool answers at once.
        let ask = json!({"name": input["name"], "tab": "variables", "accessWindow": "7d"});
        let tab = value(ctx, "registry.app_tab", ask).await?;
        let vars = get(&tab, "vars").cloned().ok_or(OpError::Failed)?;
        let J::Obj(fields) = &mut data else {
            return Err(OpError::Failed);
        };
        let app = fields.iter_mut().find(|(k, _)| *k == s16("app"));
        let Some((_, J::Obj(app))) = app else {
            return Err(OpError::Failed);
        };
        app.push((s16("envVars"), vars));
    }
    if get(&data, "metricsState").is_none() {
        return Ok(Outcome::value(&data));
    }
    let mut ordered: OJson =
        serde_json::from_str(&reports::stringify(Some(&data))).map_err(|_| OpError::Failed)?;
    let filled = daily::mcp_roster(id, input, ordered.value())
        .await
        .map_err(|_| OpError::Failed)?;
    merge_status(&mut ordered, &filled)?;
    answer(&ordered.compact(), "")
}

/// Reuse the authorized roster and setup composition without reordering
/// original app keys or adding the browser's metrics bookkeeping to MCP.
fn merge_status(data: &mut OJson, filled: &Value) -> Result<(), OpError> {
    let OJson::Object(fields) = data else {
        return Err(OpError::Failed);
    };
    fields.retain(|(k, _)| k != "metricsState");
    if let Some((_, OJson::Array(apps))) = fields.iter_mut().find(|(k, _)| k == "apps") {
        let rows = filled["apps"]
            .as_array()
            .filter(|a| a.len() == apps.len())
            .ok_or(OpError::Failed)?;
        for (app, row) in apps.iter_mut().zip(rows) {
            if app.get("name").map(OJson::value).as_ref() != row.get("name") {
                return Err(OpError::Failed);
            }
            merge_status(app, row)?;
        }
    } else {
        let status = filled.get("status").ok_or(OpError::Failed)?;
        for (k, v) in fields {
            if k == "status" {
                *v = OJson::obj(
                    ["state", "containerUp", "healthy", "rpm", "spark"]
                        .into_iter()
                        .map(|key| (key, OJson::from(&status[key])))
                        .collect(),
                );
            } else if k == "setup" && matches!(v, OJson::Null) && filled["setup"].is_object() {
                *v = OJson::obj(
                    ["step", "failed", "note", "buildId"]
                        .into_iter()
                        .map(|key| (key, OJson::from(&filled["setup"][key])))
                        .collect(),
                );
            }
        }
    }
    Ok(())
}

/// Map a browser Result to the SDK's refusal or pretty-printed value.
fn result(reply: J, cancel: Option<String>) -> Result<Outcome, OpError> {
    match get(&reply, "ok") {
        Some(J::Bool(false)) => Ok(Outcome::refuse(
            text(get(&reply, "reason")).ok_or(OpError::Failed)?,
        )),
        Some(J::Bool(true)) => {
            let value = get(&reply, "value").ok_or(OpError::Failed)?;
            if let Some(id) = cancel {
                Ok(Outcome::value(&J::Obj(vec![(
                    "cancelled".encode_utf16().collect(),
                    J::Str(id.encode_utf16().collect()),
                )])))
            } else {
                Ok(Outcome::value(value))
            }
        }
        _ => Err(OpError::Failed),
    }
}

pub(super) fn build_now<'a>(ctx: &'a Context, args: J, write: bool) -> Run<'a> {
    Box::pin(async move {
        let app = required(&args, "app")?;
        super::tools::approved_write("build.now", write)?;
        if !daedalus_deploy::builds::is_app_name(&app) {
            return Ok(Outcome::refuse(missing(&app)));
        }
        result(value(ctx, "build.now", json!({"app":app})).await?, None)
    })
}
/// build.cancel names a build the way getBuild finds one: an app name and a
/// UUID build id (the only shape a build row is minted in).
fn cancel_target(app: &str, id: &str) -> bool {
    daedalus_deploy::builds::is_app_name(app)
        && daedalus_deploy::projection::Copy::valid_build_id(id)
}
pub(super) fn build_cancel<'a>(ctx: &'a Context, args: J, write: bool) -> Run<'a> {
    Box::pin(async move {
        let app = required(&args, "app")?;
        let id = required(&args, "id")?;
        super::tools::approved_write("build.cancel", write)?;
        if !cancel_target(&app, &id) {
            return Ok(Outcome::refuse("No such build."));
        }
        result(
            value(
                ctx,
                "build.cancel",
                json!({"app":app,"id":id.to_ascii_lowercase()}),
            )
            .await?,
            Some(id),
        )
    })
}
pub(super) fn app_update<'a>(_: &'a Context, args: J, write: bool) -> Run<'a> {
    Box::pin(async move {
        let app = required(&args, "app")?;
        let patch = get(&args, "patch").ok_or(OpError::Invalid)?;
        super::tools::approved_write("app.update", write)?;
        // Do not round-trip through Value. Object.keys(patch) is observable.
        let patch = serde_json::from_str::<daedalus_deploy::registry::Ordered>(
            &reports::stringify(Some(patch)),
        )
        .map_err(|_| OpError::Invalid)?;
        if let Err(reason) = daedalus_deploy::registry::validate_app_patch(&patch) {
            return Ok(Outcome::refuse(reason));
        }
        if !daedalus_deploy::builds::is_app_name(&app) {
            return Ok(Outcome::refuse(format!("no app named {app}")));
        }
        let raw = deploy::writes::registry_live::update(app, patch).await?;
        result(reports::parse(raw.get()).ok_or(OpError::Failed)?, None)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn js(s: &str) -> J {
        reports::parse(s).unwrap()
    }
    #[test]
    fn build_actions_project_their_own_success_shapes() {
        let now = result(
            js(r#"{"ok":true,"value":{"id":"id","sha":"head","existing":true}}"#),
            None,
        )
        .unwrap();
        let cancel = result(js(r#"{"ok":true,"value":null}"#), Some("ABC".into())).unwrap();
        assert_eq!(
            now.result(),
            Outcome::value(&js(r#"{"id":"id","sha":"head","existing":true}"#)).result()
        );
        assert_eq!(
            cancel.result(),
            Outcome::value(&js(r#"{"cancelled":"ABC"}"#)).result()
        );
        assert!(result(js(r#"{"ok":true}"#), None).is_err());
    }
    #[test]
    fn build_cancel_takes_a_minted_build_id_and_refuses_a_request_id() {
        let id = crate::util::mint_uuid();
        assert!(cancel_target("demo", &id));
        assert!(cancel_target("demo", &id.to_ascii_uppercase()));
        assert!(!cancel_target("demo", "d6eb7a0e598bed84"));
        assert!(!cancel_target("demo", &crate::util::mint_id()));
        assert!(!cancel_target("Not An App", &id));
    }
    #[test]
    fn record_schema_accepts_only_objects_and_known_bounds() {
        // A value fits a rule when the door words no issue for it, and only
        // a rule the door knows can fit at all.
        let fits = |rule: &J, value: &J| {
            let schema = js(&format!(
                r#"{{"type":"object","properties":{{"v":{}}},"required":["v"]}}"#,
                reports::stringify(Some(rule))
            ));
            let args = js(&format!(r#"{{"v":{}}}"#, reports::stringify(Some(value))));
            super::super::door::known(&schema)
                && super::super::door::arguments(&schema, &args).is_empty()
        };
        let rule =
            js(r#"{"type":"object","propertyNames":{"type":"string"},"additionalProperties":{}}"#);
        let record = js(r#"{"postgres":false,"description":"demo"}"#);
        assert!(fits(&rule, &record));
        for bad in ["true", "null", "[]", "2"] {
            assert!(!fits(&rule, &js(bad)));
        }
        for bad in [
            r#"{"propertyNames":{"type":"integer"}}"#,
            r#"{"additionalProperties":{"type":"boolean"}}"#,
        ] {
            assert!(!fits(&js(bad), &record));
        }
        let patch: daedalus_deploy::registry::Ordered =
            serde_json::from_str(&reports::stringify(Some(&record))).unwrap();
        assert_eq!(
            daedalus_deploy::registry::validate_app_patch(&patch)
                .unwrap()
                .fields,
            ["postgres", "description"]
        );
    }
}
