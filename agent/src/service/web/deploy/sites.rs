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

// ── the comparison at `both` ───────────────────────────────────────────────

/// The operations whose `offboxStatus` rows Node pushes in completion order:
/// `discoverPages` adds each installation's row when its own requests finish
/// (`Promise.all`), so the order is whichever GitHub answered first. Rust
/// asks one installation after another, in `installations()` order, the
/// owner's first. The rows are compared as a set; everything else as sent.
const STATUS_IN_ANY_ORDER: &[&str] = &["apps.list"];
const STATUS_KEY: &[u8] = b"\"offboxStatus\":";

/// The span of the JSON array that starts at `from` (its `[`), end exclusive.
fn array_span(body: &[u8], from: usize) -> Option<std::ops::Range<usize>> {
    if body.get(from) != Some(&b'[') {
        return None;
    }
    let (mut depth, mut in_str, mut escaped) = (0usize, false, false);
    for (i, &b) in body.iter().enumerate().skip(from) {
        if in_str {
            match (escaped, b) {
                (true, _) => escaped = false,
                (false, b'\\') => escaped = true,
                (false, b'"') => in_str = false,
                _ => {}
            }
            continue;
        }
        match b {
            b'"' => in_str = true,
            b'[' | b'{' => depth += 1,
            b']' | b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(from..i + 1);
                }
            }
            _ => {}
        }
    }
    None
}

/// The `offboxStatus` array of a reply's top-level value: one occurrence.
fn status_span(body: &[u8]) -> Option<std::ops::Range<usize>> {
    let mut found = body
        .windows(STATUS_KEY.len())
        .enumerate()
        .filter(|(_, w)| *w == STATUS_KEY)
        .map(|(i, _)| i);
    let at = found.next()?;
    if found.next().is_some() {
        return None;
    }
    array_span(body, at + STATUS_KEY.len())
}

/// Rust's reply with its `offboxStatus` rows put in Node's order, when the
/// two hold the same rows, is Node's byte for byte.
pub(in super::super) fn status_rows_in_any_order(id: &str, rust: &[u8], legacy: &[u8]) -> bool {
    if !STATUS_IN_ANY_ORDER.contains(&id) {
        return false;
    }
    let (Some(ours), Some(theirs)) = (status_span(rust), status_span(legacy)) else {
        return false;
    };
    let (Ok(a), Ok(b)) = (
        serde_json::from_slice::<Vec<Value>>(&rust[ours.clone()]),
        serde_json::from_slice::<Vec<Value>>(&legacy[theirs.clone()]),
    ) else {
        return false;
    };
    if a.len() != b.len() {
        return false;
    }
    let mut left = a;
    for row in &b {
        let Some(i) = left.iter().position(|r| r == row) else {
            return false;
        };
        left.swap_remove(i);
    }
    let mut body = rust.to_vec();
    body.splice(ours, legacy[theirs].iter().copied());
    body == legacy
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

    #[test]
    fn status_rows_compare_as_a_set_and_the_rest_as_sent() {
        let node = br#"{"version":1,"requestId":"r","value":{"applyStatus":null,"offboxStatus":[{"platform":"GitHub Pages","account":"b","state":"ok","detail":null},{"platform":"GitHub Pages","account":"a]{\"","state":"ok","detail":null},{"platform":"Vercel","account":"v","state":"ok","detail":null}],"external":[]}}"#;
        let rust = br#"{"version":1,"requestId":"r","value":{"applyStatus":null,"offboxStatus":[{"platform":"GitHub Pages","account":"a]{\"","state":"ok","detail":null},{"platform":"GitHub Pages","account":"b","state":"ok","detail":null},{"platform":"Vercel","account":"v","state":"ok","detail":null}],"external":[]}}"#;
        assert!(status_rows_in_any_order("apps.list", rust, node));
        assert!(!status_rows_in_any_order("apps.get", rust, node));
        // A row only one side has is still a mismatch.
        let other = String::from_utf8_lossy(rust).replace("\"v\"", "\"w\"");
        assert!(!status_rows_in_any_order(
            "apps.list",
            other.as_bytes(),
            node
        ));
        // So is any difference outside the rows.
        let outside = String::from_utf8_lossy(rust).replace("\"external\":[]", "\"external\":[1]");
        assert!(!status_rows_in_any_order(
            "apps.list",
            outside.as_bytes(),
            node
        ));
        // A duplicated row does not stand in for a missing one.
        let dup = br#"{"value":{"offboxStatus":[{"a":1},{"a":1}]}}"#;
        let pair = br#"{"value":{"offboxStatus":[{"a":1},{"a":2}]}}"#;
        assert!(!status_rows_in_any_order("apps.list", dup, pair));
    }
}
