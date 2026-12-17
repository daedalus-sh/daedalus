//! The deploy platform's operations beside Node (card 6.8, wave 6.8.2).
//!
//! Every handler here answers from the passive copy of Node's deploy tables
//! (service/deploy.rs, daedalus-deploy `projection`) through the decisions
//! daedalus-deploy holds, after one bounded catch-up with the copy's
//! follower: Node has just read its tables, so the copy is first brought to
//! at least that point. A copy still behind after `CATCH_UP` marks the
//! comparison `stale` (web/mod.rs `COMPARING`), never a mismatch.
//!
//! The writes compute their plan only, and only under a `both` comparison:
//! Node stays the one writer until 6.8.4 (spec 4: "In `both` only Node
//! executes writes"). Served anywhere else, a write handler refuses.

use std::time::Duration;

use daedalus_deploy::apps::{App, Site};
use daedalus_deploy::builds::is_app_name;
use daedalus_deploy::ojson::OJson;
use daedalus_deploy::projection::Copy;
use daedalus_deploy::views;
use serde_json::{value::RawValue, Value};

use super::operations::{Context, OpError, Reply};
use std::{future::Future, pin::Pin};

/// How long a comparison waits for the copy to reach Node's read.
const CATCH_UP: Duration = Duration::from_secs(1);

type Boxed<'a> = Pin<Box<dyn Future<Output = Reply> + Send + 'a>>;

/// Whether this handler runs as a `both` comparison (web/mod.rs `compared`).
// Until the write plans land (the next commit), only the tests call these two.
#[allow(dead_code)]
pub(super) fn comparing() -> bool {
    super::COMPARING.try_with(|_| ()).is_ok()
}

/// The comparison's verdict is `stale`: the copy was behind Node.
fn mark_stale() {
    let _ = super::COMPARING.try_with(|stale| stale.set(true));
}

#[allow(dead_code)]
/// A write's guard: it plans beside Node only. Served at `rust` (or
/// anywhere but a comparison) it refuses, because before 6.8.4 the only
/// writer of the deploy platform is Node.
fn plan_only() -> Result<(), OpError> {
    if comparing() {
        Ok(())
    } else {
        tracing::warn!(
            "deploy write refused: it plans beside Node (both) only; Node is the writer until 6.8.4"
        );
        Err(OpError::Failed)
    }
}

/// The box's identity as Node's container reads it (host/site.ts `readSite`,
/// lib/site.ts `siteFrom`'s fallbacks), from the variables nix sets on both.
pub(super) fn site() -> Site {
    let bound = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
    let base_domain = bound("DAEDALUS_DEPLOY_BASE_DOMAIN").unwrap_or_else(|| "localhost".into());
    Site {
        owner: bound("DAEDALUS_DEPLOY_GITHUB_OWNER").unwrap_or_else(|| "unknown-owner".into()),
        registry_host: bound("DAEDALUS_DEPLOY_REGISTRY_HOST")
            .unwrap_or_else(|| format!("registry.{base_domain}")),
        base_domain,
    }
}

fn raw(value: &OJson) -> Reply {
    RawValue::from_string(value.compact()).map_err(|_| OpError::Failed)
}

/// `answer` over the copy, after one bounded catch-up, off the runtime's
/// threads (the catch-up waits, the copy is SQLite).
async fn from_copy<F>(answer: F) -> Reply
where
    F: FnOnce(&Copy) -> Result<OJson, OpError> + Send + 'static,
{
    let door = crate::service::deploy::door().ok_or(OpError::Failed)?;
    let (fresh, value) = tokio::task::spawn_blocking(move || {
        let fresh = door.catch_up(CATCH_UP);
        let copy = door
            .copy()
            .map_err(|error| {
                tracing::warn!(error = format!("{error:#}"), "deploy copy read");
                OpError::Failed
            })?
            .ok_or(OpError::Failed)?;
        Ok::<_, OpError>((fresh, answer(&copy)?))
    })
    .await
    .map_err(|_| OpError::Failed)??;
    if !fresh {
        mark_stale();
    }
    raw(&value)
}

// ── input decoders, as lib/contract decodes them ────────────────────────────

fn field<'a>(input: &'a Value, key: &str) -> &'a Value {
    input.get(key).unwrap_or(&Value::Null)
}

/// `appNameField`: refused (Node's validator throws) unless an app name.
fn app_name(input: &Value) -> Result<String, OpError> {
    match field(input, "app") {
        Value::String(s) if is_app_name(s) => Ok(s.clone()),
        _ => Err(OpError::Invalid),
    }
}

/// `pageSizeField(max, fallback)`: an integer is clamped to 1..=max,
/// anything else is the fallback.
fn page_size(v: &Value, max: i64, fallback: i64) -> i64 {
    match v.as_f64() {
        Some(n) if n.fract() == 0.0 && n.is_finite() => (n.clamp(1.0, max as f64)) as i64,
        _ => fallback,
    }
}

/// `obj(...)`: Node's object decoder refuses anything but an object.
fn object(input: &Value) -> Result<(), OpError> {
    if input.is_object() {
        Ok(())
    } else {
        Err(OpError::Invalid)
    }
}

fn ledger_error<E>(_: E) -> OpError {
    OpError::Failed
}

fn registered<'a>(copy: &'a Copy, name: &str) -> Option<&'a App> {
    copy.app(name)
}

// ── reads ───────────────────────────────────────────────────────────────────

/// `builds.list` (server/builds.ts `fetchBuilds`): an app's recent builds,
/// newest first; null for an app the registry does not know.
pub(super) fn builds_list_entry(_: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        object(&input)?;
        let app = app_name(&input)?;
        let limit = page_size(field(&input, "limit"), 50, 10);
        from_copy(move |copy| {
            let Some(record) = registered(copy, &app) else {
                return Ok(OJson::Null);
            };
            let rows = copy
                .ledger
                .recent_builds(&record.id, limit)
                .map_err(ledger_error)?;
            Ok(views::recent(Some(record), &rows))
        })
        .await
    })
}

/// `builds.builder_now` (`fetchBuilderNow`): every queued and running build.
/// Node declares no input and reads none.
pub(super) fn builder_now_entry(_: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        super::operations::ignored(input);
        from_copy(|copy| {
            let rows = copy.ledger.live_builds().map_err(ledger_error)?;
            Ok(views::builder_now(&rows))
        })
        .await
    })
}

/// `builds.build_app` (`fetchBuildApp`): the app around a build page.
pub(super) fn build_app_entry(_: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        object(&input)?;
        let app = app_name(&input)?;
        let site = site();
        from_copy(move |copy| Ok(views::build_app(&site, registered(copy, &app)))).await
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_sizes_clamp_as_node_does() {
        assert_eq!(page_size(&Value::from(500), 50, 10), 50);
        assert_eq!(page_size(&Value::from(0), 50, 10), 1);
        assert_eq!(page_size(&Value::from(7.0), 50, 10), 7);
        assert_eq!(page_size(&Value::from(7.5), 50, 10), 10);
        assert_eq!(page_size(&Value::from("7"), 50, 10), 10);
        assert_eq!(page_size(&Value::Null, 50, 10), 10);
    }

    #[test]
    fn an_app_name_is_checked_before_anything_is_read() {
        assert_eq!(
            app_name(&serde_json::json!({"app": "Not A Name"})),
            Err(OpError::Invalid)
        );
        assert_eq!(
            app_name(&serde_json::json!({"app": "iris"})),
            Ok("iris".into())
        );
        assert_eq!(object(&serde_json::json!([])), Err(OpError::Invalid));
    }

    #[tokio::test]
    async fn a_write_refuses_outside_a_comparison() {
        assert_eq!(plan_only(), Err(OpError::Failed));
        let inside = super::super::COMPARING
            .scope(std::cell::Cell::new(false), async { plan_only() })
            .await;
        assert_eq!(inside, Ok(()));
    }

    #[tokio::test]
    async fn a_stale_copy_marks_the_comparison() {
        let stale = super::super::COMPARING
            .scope(std::cell::Cell::new(false), async {
                mark_stale();
                super::super::COMPARING.with(std::cell::Cell::get)
            })
            .await;
        assert!(stale);
        // Outside a comparison it marks nothing, and does not panic.
        mark_stale();
    }
}
