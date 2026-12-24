//! The Updates page's twelve operations (area 6.7, wave 6.7.7): the four
//! verb statuses, the image, engine, Claude Code and version updates, the
//! queue's three edits and the box's restart, as the browser calls them
//! (`server/updates.ts`, `versions.ts`, `claude.ts`, `host.ts`).
//!
//! They run the flows the MCP tools and the phone already run here
//! (`writes.rs`): one implementation, three doors, each wording the same
//! outcome its own way. The browser's words are Node's: a flow answers
//! `{ ok: true, id, ...value }` or `{ ok: false, code, reason }`; a thrown
//! error (an unreadable queue, a controller refusal the flow let through, a
//! validator that refused the input) is a failure with its reason.
//!
//! The actor of a write is the grant's (`machine_writes::GRANT`), never an
//! argument.
use super::super::{
    machine_writes::GRANT,
    machines,
    operations::{read_bounded, Context, OpError, Reply},
    reports::{self, J},
};
use super::{
    status,
    tools::{obj, s},
    writes::{self, Flow, Item, PinRun},
};
use crate::api::wire::{ApiRequest, RootRun};
use serde_json::{value::RawValue, Value};
use std::{future::Future, pin::Pin};

type Entry<'a> = Pin<Box<dyn Future<Output = Reply> + Send + 'a>>;

fn reply(value: &J) -> Reply {
    RawValue::from_string(reports::stringify(Some(value))).map_err(|_| OpError::Failed)
}

/// A flow's outcome as `defineFlow` returns it to the browser.
fn outcome(flow: Flow) -> Result<J, OpError> {
    match flow {
        Flow::Value(J::Obj(fields)) => {
            let mut out = vec![("ok".encode_utf16().collect(), J::Bool(true))];
            out.extend(fields);
            Ok(J::Obj(out))
        }
        Flow::Refused(code, reason) => Ok(refusal(&code, &reason)),
        Flow::Value(_) | Flow::Changed(..) | Flow::Threw(_) | Flow::Controller(..) => {
            Err(OpError::Failed)
        }
    }
}
fn refusal(code: &str, reason: &str) -> J {
    obj(vec![
        ("ok", J::Bool(false)),
        ("code", s(code)),
        ("reason", s(reason)),
    ])
}
/// A queue edit's answer: the queue as kept (`QueueItem[]`).
fn queue(flow: Flow) -> Result<J, OpError> {
    match flow {
        Flow::Value(v @ J::Arr(_)) => Ok(v),
        _ => Err(OpError::Failed),
    }
}

/// The write's actor, with the `[audit]` line.
fn writer(id: &str) -> Result<String, OpError> {
    let actor = GRANT
        .try_with(|g| g.actor.clone())
        .ok()
        .flatten()
        .ok_or(OpError::Failed)?;
    tracing::info!("[audit] {actor} {id}");
    Ok(actor)
}

// ── the statuses ────────────────────────────────────────────────────────────

/// A verb's status file, as `readStatus` gives it (`defineRootVerb`: a run
/// that ended without its last word reads as failed). Node declares no
/// input, and ignores what it is given.
async fn status_reply(verb: &str) -> Reply {
    reply(&status::read(&status::dir()?, verb).await)
}
pub(in crate::service::web) fn image_status_entry(_: &Context, _: Value) -> Entry<'_> {
    Box::pin(status_reply(status::IMAGE))
}
pub(in crate::service::web) fn engine_status_entry(_: &Context, _: Value) -> Entry<'_> {
    Box::pin(status_reply(status::ENGINE))
}
pub(in crate::service::web) fn claude_status_entry(_: &Context, _: Value) -> Entry<'_> {
    Box::pin(status_reply(status::CLAUDE))
}
pub(in crate::service::web) fn version_status_entry(_: &Context, _: Value) -> Entry<'_> {
    Box::pin(status_reply(status::VERSION))
}

// ── image.update (requestImageUpdateFn) ─────────────────────────────────────

/// `{ targets: imageTargetField[], confirm?: string[], reviewed?: queueForm[] }`.
struct ImageInput {
    targets: Vec<(String, Option<String>)>,
    confirm: Vec<String>,
    reviewed: Vec<Item>,
}
fn strings(v: &Value) -> Option<Vec<String>> {
    v.as_array()?
        .iter()
        .map(|x| x.as_str().map(str::to_owned))
        .collect()
}
fn image_input(v: &Value) -> Option<ImageInput> {
    let o = v.as_object()?;
    let targets = o
        .get("targets")?
        .as_array()?
        .iter()
        .map(|t| {
            let t = t.as_object()?;
            let container = t.get("container")?.as_str().filter(|c| !c.is_empty())?;
            let to_tag = match t.get("toTag") {
                None => None,
                Some(v) => Some(v.as_str()?.to_owned()),
            };
            Some((container.to_owned(), to_tag))
        })
        .collect::<Option<_>>()?;
    let confirm = match o.get("confirm") {
        None => vec![],
        Some(v) => strings(v)?,
    };
    let reviewed = match o.get("reviewed") {
        None => vec![],
        Some(v) => v
            .as_array()?
            .iter()
            .map(Item::of_form)
            .collect::<Option<_>>()?,
    };
    Some(ImageInput {
        targets,
        confirm,
        reviewed,
    })
}
pub(in crate::service::web) fn image_update_entry(ctx: &Context, v: Value) -> Entry<'_> {
    Box::pin(async move {
        let input = image_input(&v).ok_or(OpError::Invalid)?;
        let actor = writer("image.update")?;
        let flow = if input.reviewed.is_empty() {
            writes::image_flow(ctx, input.targets, input.confirm, actor).await?
        } else {
            // The reviewed queue's run: the batch the page showed.
            writes::run_reviewed(ctx, actor, Some(&input.reviewed)).await?
        };
        reply(&outcome(flow)?)
    })
}

// ── the queue (queueUpdateFn, unqueueUpdateFn, clearUpdateQueueFn) ──────────

pub(in crate::service::web) fn queue_add_entry(ctx: &Context, v: Value) -> Entry<'_> {
    Box::pin(async move {
        let item = Item::of_form(&v).ok_or(OpError::Invalid)?;
        writer("updates.queue_add")?;
        reply(&queue(writes::put(ctx, item).await?)?)
    })
}
pub(in crate::service::web) fn queue_remove_entry(ctx: &Context, v: Value) -> Entry<'_> {
    Box::pin(async move {
        let container = v
            .get("container")
            .and_then(Value::as_str)
            .filter(|c| !c.is_empty())
            .ok_or(OpError::Invalid)?
            .to_owned();
        writer("updates.queue_remove")?;
        reply(&queue(writes::unqueue(ctx, container).await?)?)
    })
}
pub(in crate::service::web) fn queue_clear_entry(ctx: &Context, v: Value) -> Entry<'_> {
    Box::pin(async move {
        let o = v.as_object().ok_or(OpError::Invalid)?;
        let completed: Vec<Item> = match o.get("completed") {
            None => vec![],
            Some(c) => c
                .as_array()
                .ok_or(OpError::Invalid)?
                .iter()
                .map(Item::of_form)
                .collect::<Option<_>>()
                .ok_or(OpError::Invalid)?,
        };
        writer("updates.queue_clear")?;
        let flow = if completed.is_empty() {
            writes::clear(ctx).await?
        } else {
            // `settleBatch`: the store reconciles the run itself.
            writes::settled(ctx).await?
        };
        reply(&queue(flow)?)
    })
}

// ── the engine and Claude Code pins ─────────────────────────────────────────

pub(in crate::service::web) fn engine_update_entry(_: &Context, _: Value) -> Entry<'_> {
    Box::pin(async move {
        let actor = writer("engine.update")?;
        reply(&outcome(writes::pin_flow(PinRun::Engine, actor).await?)?)
    })
}
/// `updates.check`: the daily look for newer versions, now. It takes minutes, so
/// this answers once it started; the page's own `checkedAt` says when it is done.
pub(in crate::service::web) fn check_entry(_: &Context, _: Value) -> Entry<'_> {
    Box::pin(async move {
        let actor = writer("updates.check")?;
        tracing::info!("[updates] a look for newer versions asked by {actor}");
        let answer = machines::call(ApiRequest::RootRun(RootRun {
            verb: "updates-check".into(),
            selectors: Default::default(),
            payload: None,
            detach: Some(true),
        }))
        .await?;
        reply(&check_answer(answer))
    })
}
/// `RootAnswer`: a run that started has no outcome yet, and is `done` here.
fn check_answer(answer: Result<Box<RawValue>, crate::ipc::rpc::ApiError>) -> J {
    let said =
        |outcome: &str, detail: &str| obj(vec![("outcome", s(outcome)), ("detail", s(detail))]);
    match answer {
        Err(e) => said("failed", &e.msg),
        Ok(raw) => {
            let v: Value = serde_json::from_str(raw.get()).unwrap_or_default();
            let word = |k: &str, or| v[k].as_str().unwrap_or(or).to_owned();
            said(&word("outcome", "done"), &word("detail", ""))
        }
    }
}
pub(in crate::service::web) fn claude_code_update_entry(_: &Context, _: Value) -> Entry<'_> {
    Box::pin(async move {
        let actor = writer("claude_code.update")?;
        reply(&outcome(
            writes::pin_flow(PinRun::ClaudeCode, actor).await?,
        )?)
    })
}

// ── version.update (requestVersionUpdateFn) ─────────────────────────────────

/// What a T3 Code Update sends, held to the offer the host published:
/// `confirmedT3Pin` against the status file read now.
async fn t3_pin(values: &[(String, String)]) -> Result<Option<Vec<(String, String)>>, OpError> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|_| OpError::Failed)?
        .as_millis() as f64;
    let bytes = match std::env::var_os("DAEDALUS_T3CODE_STATUS_FILE")
        .map(std::path::PathBuf::from)
        .filter(|p| p.is_absolute())
    {
        Some(path) => read_bounded(&path, reports::MAX_FILE).await,
        None => None,
    };
    Ok(reports::t3::confirmed_pin(bytes.as_deref(), now, values))
}
pub(in crate::service::web) fn version_update_entry(_: &Context, v: Value) -> Entry<'_> {
    Box::pin(async move {
        // `{ target: str, values: stringMapField }`.
        let o = v.as_object().ok_or(OpError::Invalid)?;
        let target = o
            .get("target")
            .and_then(Value::as_str)
            .ok_or(OpError::Invalid)?
            .to_owned();
        let values: Vec<(String, String)> = o
            .get("values")
            .and_then(Value::as_object)
            .ok_or(OpError::Invalid)?
            .iter()
            .map(|(k, v)| v.as_str().map(|v| (k.clone(), v.to_owned())))
            .collect::<Option<_>>()
            .ok_or(OpError::Invalid)?;
        let actor = writer("version.update")?;
        let values = if target == "t3code" {
            match t3_pin(&values).await? {
                Some(values) => values,
                None => {
                    return reply(&refusal(
                        "refused",
                        "Refresh the T3 Code release before updating.",
                    ))
                }
            }
        } else {
            values
        };
        reply(&outcome(
            writes::version_flow(&target, &values, &actor).await?,
        )?)
    })
}

// ── host.request_reboot (requestRebootFn, host/power.ts) ────────────────────

/// The helper's own words for an answer that a shutdown cut off.
const BROKE_OFF: &str = "the root helper's answer broke off:";

pub(in crate::service::web) fn reboot_entry(_: &Context, _: Value) -> Entry<'_> {
    Box::pin(async move {
        let actor = writer("host.request_reboot")?;
        tracing::info!("[power] restart asked by {actor}");
        let answer = machines::call(ApiRequest::RootRun(RootRun {
            verb: "reboot".into(),
            selectors: Default::default(),
            payload: None,
            detach: None,
        }))
        .await?;
        reply(&reboot_answer(answer))
    })
}
/// `RebootAnswer`: `rebooting` once the helper reports the reboot started,
/// `unconfirmed` when the answer was lost (a shutdown can close the
/// connection before its last word), else `refused` with the reason.
fn reboot_answer(answer: Result<Box<RawValue>, crate::ipc::rpc::ApiError>) -> J {
    let refused = |reason: &str| obj(vec![("state", s("refused")), ("reason", s(reason))]);
    match answer {
        Err(e) => {
            let code = serde_json::to_value(e.code)
                .ok()
                .and_then(|c| c.as_str().map(str::to_owned))
                .unwrap_or_default();
            // Node also read a lost socket (`closed`, `timeout`, `protocol`)
            // as unconfirmed; the controller's API is in process here, so
            // the helper's broken-off answer is the one way it is lost.
            let lost = code == "unavailable" && e.msg.contains(BROKE_OFF);
            if lost {
                obj(vec![("state", s("unconfirmed"))])
            } else {
                refused(&e.msg)
            }
        }
        Ok(raw) => {
            #[derive(serde::Deserialize)]
            struct Answer {
                outcome: Option<String>,
                #[serde(default)]
                detail: String,
            }
            match serde_json::from_str::<Answer>(raw.get()) {
                Ok(a) if a.outcome.as_deref() == Some("done") => {
                    obj(vec![("state", s("rebooting")), ("detail", s(&a.detail))])
                }
                Ok(a) if a.detail.is_empty() => refused(&format!(
                    "the restart {}",
                    a.outcome.as_deref().unwrap_or("null")
                )),
                Ok(a) => refused(&a.detail),
                Err(_) => refused("the controller's answer is unreadable"),
            }
        }
    }
}

#[cfg(test)]
mod tests;
