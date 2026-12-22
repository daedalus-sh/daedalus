//! The off-box sites (core/offbox): the list, cached in the process and
//! served stale while a refresh runs behind the reply, as Node's `offbox`
//! does; `registry.offbox_site` and `offbox.get` read through it.
//!
//! Every source here is GitHub's or Vercel's, read through the deploy
//! reader (reader.rs). Without the reader the list is empty, so both reads
//! answer null, as Node answers with no token.
use std::sync::{LazyLock, Mutex, MutexGuard};

use daedalus_deploy::offbox::{self, Cache, Offbox};
use daedalus_deploy::ojson::OJson;
use serde_json::Value;

use super::super::operations::{Context, OpError, Reply};
use super::reader::Reader;
use super::reads::ordered;
use super::{field, raw, Boxed};

static CACHE: LazyLock<Mutex<Cache>> = LazyLock::new(Default::default);

fn cache() -> MutexGuard<'static, Cache> {
    CACHE.lock().unwrap_or_else(|p| p.into_inner())
}

// A background refresh must not hold the list lock across network I/O.
// Keep serving the previous snapshot until its replacement is complete.
fn replace_after_load(shared: &Mutex<Cache>, load: impl FnOnce(&mut Cache)) {
    let mut next = Cache::default();
    load(&mut next);
    *shared.lock().unwrap_or_else(|p| p.into_inner()) = next;
}

/// A list older than its TTL is refreshed behind the reply, once.
fn refresh_behind(stale: bool) {
    static RUNNING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    use std::sync::atomic::Ordering::SeqCst;
    if stale && !RUNNING.swap(true, SeqCst) {
        std::thread::spawn(|| {
            replace_after_load(&CACHE, |next| {
                next.refresh(&mut Reader::new());
            });
            RUNNING.store(false, SeqCst);
        });
    }
}

/// `offbox(ctx)`: the list, loaded now only when there is none yet.
pub(super) fn cached() -> Offbox {
    let (list, stale) = cache().read(&mut Reader::new());
    refresh_behind(stale);
    list
}

/// `offboxId`: `{ id: str }`.
fn site_id(input: &Value) -> Result<String, OpError> {
    match field(input, "id") {
        Value::String(id) => Ok(id.clone()),
        _ => Err(OpError::Invalid),
    }
}

async fn blocking(answer: impl FnOnce() -> Result<OJson, OpError> + Send + 'static) -> Reply {
    let value = tokio::task::spawn_blocking(answer)
        .await
        .map_err(|_| OpError::Failed)??;
    raw(&value)
}

/// `registry.offbox_site` (`fetchOffboxSite`): the row with whether it has
/// an icon; null when no platform lists it.
pub(in super::super) fn offbox_site_entry(_: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        let id = site_id(&input)?;
        blocking(move || {
            let Some(site) = cached().sites.into_iter().find(|s| s.id == id) else {
                return Ok(OJson::Null);
            };
            let icon = super::reader::site_has_icon(&site.id, &site.host);
            let mut row = ordered(&site);
            if let OJson::Object(pairs) = &mut row {
                pairs.push(("hasIcon".into(), OJson::Bool(icon)));
            }
            Ok(row)
        })
        .await
    })
}

/// MCP returns both site and detail, including a known site without detail.
pub(in super::super) async fn mcp_site(id: String) -> Reply {
    blocking(move || Ok(ordered(&lookup(&id)?))).await
}
fn lookup(id: &str) -> Result<Option<offbox::Found>, OpError> {
    let site = cached().sites.into_iter().find(|site| site.id == id);
    offbox::detail_for(&mut Reader::new(), site).map_err(|_| OpError::Failed)
}

/// `offbox.get` (`fetchOffboxDetail`): the site's platform asked afresh;
/// null when no platform lists it or answers for it.
pub(in super::super) fn offbox_get_entry(_: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        let id = site_id(&input)?;
        blocking(move || {
            let found = lookup(&id)?;
            Ok(found
                .and_then(|f| f.detail)
                .map_or(OJson::Null, |d| ordered(&d)))
        })
        .await
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn refresh_leaves_the_served_list_readable() {
        let shared = Mutex::new(Cache::default());
        replace_after_load(&shared, |_| {
            assert!(shared.try_lock().is_ok());
        });
    }

    #[tokio::test]
    async fn a_site_id_is_a_string() {
        let ctx = Context::configured();
        for input in [json!(null), json!({}), json!({"id": 3})] {
            assert!(matches!(
                offbox_site_entry(&ctx, input.clone()).await,
                Err(OpError::Invalid)
            ));
            assert!(matches!(
                offbox_get_entry(&ctx, input).await,
                Err(OpError::Invalid)
            ));
        }
    }

    #[tokio::test]
    async fn an_unlisted_site_is_null() {
        let ctx = Context::configured();
        let reply = offbox_site_entry(&ctx, json!({"id": "pages:nobody/nothing"}))
            .await
            .unwrap();
        assert_eq!(reply.get(), "null");
        let reply = offbox_get_entry(&ctx, json!({"id": "pages:nobody/nothing"}))
            .await
            .unwrap();
        assert_eq!(reply.get(), "null");
    }
}
