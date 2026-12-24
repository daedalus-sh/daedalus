//! `GET /api/v1/overview`: how the server is, for the Watch. The app asks it
//! by itself, its page closed; all else it asks is a page's own action
//! (`/operations/…`). What the Watch reads is all there is
//! (`ios/…/Core/Overview.swift`).
//!
//! It opens to a paired device's token (`ddevice_…`), which the enrollment
//! records decide for this one action; whatever is wrong with it is the same
//! 401.
use super::reports::{self, J};
use super::*;
use daedalus_controller_core::operations::Action;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

const PATH: &str = "/api/v1/overview";

/// Whether the request is the Watch's question.
pub(super) fn endpoint(method: &hyper::Method, path: &str) -> bool {
    *method == hyper::Method::GET && path == PATH
}

// ── who ─────────────────────────────────────────────────────────────────────

/// The digest of the paired device's token a request carries: one `Bearer`,
/// `ddevice_` and 32 bytes, base64url.
pub(super) fn presented(headers: &hyper::HeaderMap) -> Option<[u8; 32]> {
    let mut all = headers.get_all(header::AUTHORIZATION).iter();
    let value = all.next()?.to_str().ok()?;
    if all.next().is_some() {
        return None;
    }
    let (scheme, rest) = value.split_at_checked(6)?;
    let token = rest.trim_start_matches(super::machines::js_space);
    if !scheme.eq_ignore_ascii_case("bearer") || token.len() == rest.len() {
        return None;
    }
    let key = token.strip_prefix("ddevice_")?;
    let letter = |c: u8| c.is_ascii_alphanumeric() || c == b'-' || c == b'_';
    (key.len() == 43 && key.bytes().all(letter)).then(|| Sha256::digest(token.as_bytes()).into())
}

/// Whether that device may ask this now, read fresh; no on any doubt.
async fn allowed(digest: [u8; 32], action: &'static Action) -> bool {
    tokio::task::spawn_blocking(move || crate::controller::api::phone::device(&digest, action))
        .await
        .is_ok_and(|seen| seen.is_ok())
}

pub(super) async fn serve(web: &Web, headers: &hyper::HeaderMap) -> Response<Body> {
    let action = daedalus_controller_core::operations::all().find(|a| a.id == "overview");
    let known = match (presented(headers), action) {
        (Some(digest), Some(action)) => allowed(digest, action).await,
        _ => false,
    };
    let (status, body) = if known {
        let grant = machine_writes::Grant::own(None, &nonce());
        let ctx = &web.handlers;
        (
            StatusCode::OK,
            machine_writes::GRANT.scope(grant, overview(ctx)).await,
        )
    } else {
        let error = json!({"code": "unauthorized", "message": "bad or missing device token"});
        (StatusCode::UNAUTHORIZED, json!({ "error": error }))
    };
    let body = body.to_string();
    let mut b = Response::builder()
        .status(status)
        .header(header::CACHE_CONTROL, "no-store")
        .header(header::CONTENT_TYPE, "application/json; charset=utf-8")
        .header(header::CONTENT_LENGTH, body.len());
    if status == StatusCode::UNAUTHORIZED {
        b = b.header(header::WWW_AUTHENTICATE, "Bearer realm=\"daedalus\"");
    }
    b.body(full(body))
        .unwrap_or_else(|_| refuse(StatusCode::INTERNAL_SERVER_ERROR))
}

// ── the answer ──────────────────────────────────────────────────────────────

/// Each part by itself: one that could not be read says so in its place.
async fn overview(ctx: &operations::Context) -> Value {
    let (host, health, alerts, storage, jobs, apply) = tokio::join!(
        host(),
        tool(ctx, "health"),
        async { value(&super::mcp::alert_counts().await) },
        tool(ctx, "health.storage"),
        tool(ctx, "jobs.status"),
        async { serde_json::from_str(&super::deploy::reads::apply_status().await.compact()).ok() },
    );
    json!({
        "host": part(host.and_then(|(vitals, named)| host_of(&vitals, &named))),
        "health": part(health.and_then(|v| health_of(&v))),
        "alerts": part(alerts.and_then(|v| only(&v, &["firing"]))),
        "storage": part(storage.and_then(|v| storage_of(&v))),
        "jobs": part(jobs.and_then(|v| Some(json!({"trouble": each(&v, "trouble", &["unit"])?})))),
        "apply": part(apply.map(|v: Value| json!({"rebootPending": v["rebootPending"] == true}))),
    })
}
fn part(read: Option<Value>) -> Value {
    read.unwrap_or_else(|| json!({"unavailable": "it could not be read"}))
}

/// An MCP tool's value, from the reader the tool answers from.
async fn tool(ctx: &operations::Context, name: &str) -> Option<Value> {
    let out = super::mcp::handler(name)?(ctx, J::Obj(vec![]), false)
        .await
        .ok()?;
    let text = out.content.iter().find_map(|c| match c {
        super::mcp::Content::Text(t) => Some(t),
        _ => None,
    })?;
    (!out.error).then(|| serde_json::from_str(text).ok())?
}
fn value(v: &J) -> Option<Value> {
    serde_json::from_str(&reports::stringify(Some(v))).ok()
}

/// The server's vitals, and the names of what failed from its snapshot.
async fn host() -> Option<(Value, Value)> {
    let time = daedalus_queries::Daily::now(chrono::Utc::now().timestamp() as u64)?;
    let vitals = super::daily::host_vitals(time).await.ok()?;
    let named = match std::env::var_os("DAEDALUS_CONTROLLER_HOST_FACTS") {
        Some(path) => {
            let facts = super::nodes::head::facts_of;
            super::feeds::snapshot(std::path::Path::new(&path), None, facts).await
        }
        None => None,
    };
    let named = named.as_ref().and_then(value).unwrap_or_default();
    Some((vitals, named))
}

/// The count of what failed is of now, and the names are up to ten minutes
/// old: with none failed, none is named.
fn host_of(vitals: &Value, named: &Value) -> Option<Value> {
    let failed = if vitals["failedUnits"].as_f64() == Some(0.0) {
        json!([])
    } else {
        each(named, "failedUnits", &["unit"]).unwrap_or(json!([]))
    };
    Some(json!({"containers": only(&vitals["containers"], &["down"])?, "failedUnits": failed}))
}
/// None when no probe was answered: what fails is then not known.
fn health_of(v: &Value) -> Option<Value> {
    (v["unavailable"] != true)
        .then(|| only(v, &["failing"]))
        .flatten()
}
fn storage_of(v: &Value) -> Option<Value> {
    Some(json!({
        "pools": each(v, "pools", &["name", "health"])?,
        "disks": each(v, "disks", &["passed"])?,
    }))
}

/// These members of an object, those it has.
fn only(v: &Value, keys: &[&str]) -> Option<Value> {
    let from = v.as_object()?;
    let kept: Map<String, Value> = keys
        .iter()
        .filter_map(|k| Some(((*k).to_owned(), from.get(*k)?.clone())))
        .collect();
    Some(Value::Object(kept))
}
fn each(v: &Value, list: &str, keys: &[&str]) -> Option<Value> {
    v[list].as_array()?.iter().map(|x| only(x, keys)).collect()
}

#[cfg(test)]
mod tests;
