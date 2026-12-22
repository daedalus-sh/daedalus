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
use daedalus_deploy::builds::{is_app_name, tail_from_bytes};
use daedalus_deploy::ojson::OJson;
use daedalus_deploy::projection::Copy;
use daedalus_deploy::views;
use serde_json::{value::RawValue, Value};

use super::operations::{Context, OpError, Reply};
use std::{future::Future, pin::Pin};

/// How long a comparison waits for the copy to reach Node's read.
const CATCH_UP: Duration = Duration::from_secs(1);

mod apply_inputs;
pub(super) mod builder;
pub(super) mod create;
mod files;
pub(super) mod github;
pub(in crate::service) mod hook;
mod reader;
pub(super) mod reads;
mod reporting;
pub(in crate::service) mod scheduler;
pub(super) mod served;
mod settlement;
pub(super) mod site_state;
pub(crate) use apply_inputs::read as apply_inputs;
/// The `register` verb's last word (host/register.sh): its run and its state.
pub(crate) fn register_status() -> (Option<String>, String) {
    let s = reads::run_status(&files::verb_status("register", files::REGISTER));
    (s.id, s.state)
}
pub(super) mod sites;
pub(super) mod tab;
pub(in crate::service) mod writes;

type Boxed<'a> = Pin<Box<dyn Future<Output = Reply> + Send + 'a>>;

/// Whether this handler runs as a `both` comparison (web/mod.rs `compared`).
pub(super) fn comparing() -> bool {
    super::COMPARING.try_with(|_| ()).is_ok()
}

/// The comparison's verdict is `stale`: the copy was behind Node.
fn mark_stale() {
    let _ = super::COMPARING.try_with(|stale| stale.set(true));
}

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
pub(super) async fn from_copy<F>(answer: F) -> Reply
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

/// `fetchBuild`'s log tail (server/builds.ts `LOG_TAIL_BYTES`).
const LOG_TAIL_BYTES: u64 = 64_000;

/// `builds.get` (`fetchBuild`): one build as its page shows it; null for an
/// unknown id, or another app's build under this app's URL. Beside the copy
/// it reads the build's log, as Node reads it through its mount of the
/// builder's log dir (`readBuildLogTail`).
pub(super) fn builds_get_entry(_: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        object(&input)?;
        let Value::String(id) = field(&input, "id").clone() else {
            return Err(OpError::Invalid);
        };
        let app = app_name(&input)?;
        let logs = std::env::var_os("DAEDALUS_DEPLOY_BUILD_LOGS").map(std::path::PathBuf::from);
        from_copy(move |copy| {
            let Some(row) = copy.ledger.get_build(&id).map_err(ledger_error)? else {
                return Ok(OJson::Null);
            };
            if row.app != app {
                return Ok(OJson::Null);
            }
            let deployment = match (views::wants_deployment(&row), row.digest.as_deref()) {
                (true, Some(digest)) => copy
                    .ledger
                    .deployment_of_digest(&row.app_id, digest)
                    .map_err(ledger_error)?,
                _ => None,
            };
            let report_failure = if row.reported {
                OJson::Null
            } else {
                report_failure(copy.settings.get("builds.reportFailures"), &row.id)
            };
            let facts = views::BuildPageFacts {
                app: copy.app(&app),
                log: log_tail(logs.as_deref(), &row.id),
                deployment,
                report_failure,
            };
            Ok(views::build_page(&app, Some(&row), facts))
        })
        .await
    })
}

/// `reportFailureOf`: the reporter's record for one build, its public fields
/// in `publicFailure`'s order; null when there is none.
fn report_failure(all: Option<&Value>, id: &str) -> OJson {
    let Some(Value::Object(f)) = all.and_then(|all| all.get(id)) else {
        return OJson::Null;
    };
    OJson::Object(
        ["step", "kind", "status", "attempts", "at", "gaveUp"]
            .into_iter()
            .filter_map(|k| f.get(k).map(|v| (k.to_owned(), OJson::from(v))))
            .collect(),
    )
}

/// `readBuildLogTail(id, { maxBytes: LOG_TAIL_BYTES })`: the log's last
/// bytes, from the first whole line, redacted; unavailable for an id that
/// could name anything else, a missing file or a link.
fn log_tail(dir: Option<&std::path::Path>, id: &str) -> OJson {
    log_tail_bytes(dir, id, LOG_TAIL_BYTES)
}
pub(super) fn log_tail_bytes(dir: Option<&std::path::Path>, id: &str, limit: u64) -> OJson {
    use std::io::{Read, Seek, SeekFrom};
    use std::os::unix::fs::OpenOptionsExt;
    let none = || {
        OJson::obj(vec![
            ("available", OJson::Bool(false)),
            ("text", OJson::str("")),
            ("truncated", OJson::Bool(false)),
            ("sizeBytes", OJson::Null),
        ])
    };
    let valid =
        !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-');
    let Some(dir) = dir.filter(|_| valid) else {
        return none();
    };
    let read = || -> std::io::Result<(Vec<u8>, u64, u64)> {
        let mut file = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(dir.join(format!("{id}.log")))?;
        let meta = file.metadata()?;
        if !meta.is_file() {
            return Err(std::io::ErrorKind::InvalidInput.into());
        }
        let size = meta.len();
        let length = size.min(limit.clamp(1, 1_048_576));
        let start = size - length;
        file.seek(SeekFrom::Start(start))?;
        let mut bytes = Vec::with_capacity(length as usize);
        file.take(length).read_to_end(&mut bytes)?;
        Ok((bytes, start, size))
    };
    match read() {
        Ok((bytes, start, size)) => OJson::obj(vec![
            ("available", OJson::Bool(true)),
            (
                "text",
                OJson::str(daedalus_redact::redact(&tail_from_bytes(&bytes, start > 0))),
            ),
            ("truncated", OJson::Bool(start > 0)),
            ("sizeBytes", OJson::int(size as i64)),
        ]),
        Err(_) => none(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_log_tail_reads_as_read_build_log_tail_does() {
        let dir = std::env::temp_dir().join(format!("deploy-logs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir(&dir).unwrap();
        let id = "0f0f0f0f-0000-4000-8000-000000000001";
        let mut log = "x".repeat(70_000);
        log.push_str("\nlast line\n");
        std::fs::write(dir.join(format!("{id}.log")), &log).unwrap();
        let tail = log_tail(Some(&dir), id).value();
        assert_eq!(tail["available"], true);
        assert_eq!(tail["truncated"], true);
        assert_eq!(tail["text"], "last line\n");
        assert_eq!(tail["sizeBytes"], log.len());
        // A link is never followed, and an id that could name anything else
        // is never opened.
        std::os::unix::fs::symlink(dir.join(format!("{id}.log")), dir.join("aa.log")).unwrap();
        assert_eq!(log_tail(Some(&dir), "aa").value()["available"], false);
        assert_eq!(log_tail(Some(&dir), "../x").value()["available"], false);
        assert_eq!(log_tail(None, id).value()["sizeBytes"], Value::Null);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_report_failure_keeps_public_failures_order() {
        let all = serde_json::json!({"b1": {"gaveUp": false, "at": "t", "kind": "http",
            "attempts": 2, "step": "check-run", "status": 502, "nextAt": 9}});
        assert_eq!(
            report_failure(Some(&all), "b1").compact(),
            r#"{"step":"check-run","kind":"http","status":502,"attempts":2,"at":"t","gaveUp":false}"#
        );
        assert_eq!(report_failure(Some(&all), "b2"), OJson::Null);
        assert_eq!(report_failure(None, "b1"), OJson::Null);
    }

    #[test]
    fn the_deploy_of_a_digest_is_its_newest() {
        use daedalus_deploy::deployments::Deployment;
        let mut l = daedalus_deploy::ledger::Ledger::in_memory().unwrap();
        let d = |id: &str, digest: &str, at: i64, result: &str| Deployment {
            id: id.into(),
            app_id: "a".into(),
            digest: digest.into(),
            previous_digest: None,
            result: result.into(),
            http_code: Some("200".into()),
            started_at: at,
            finished_at: at,
            duration_ms: 0,
            revision: None,
            source_url: None,
            image_created_at: None,
        };
        l.insert_deployments(&[
            d("1", "sha256:aa", 1_000, "failed"),
            d("2", "sha256:aa", 2_000, "ok"),
            d("3", "sha256:bb", 3_000, "ok"),
        ])
        .unwrap();
        let got = l.deployment_of_digest("a", "aa").unwrap().unwrap();
        assert_eq!(
            (got.result.as_str(), got.started_at.as_str()),
            ("ok", "1970-01-01T00:00:02.000Z")
        );
        assert!(l.deployment_of_digest("b", "aa").unwrap().is_none());
    }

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
