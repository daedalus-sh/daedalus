//! Who serves each migrating operation, for the private UI to show
//! (`GET /api/dispatch`, administrators only): the owner this controller
//! applied (`DAEDALUS_DISPATCH`, the generation's `site/dispatch.json`), the
//! owner the checkout's `site/dispatch.json` asks for now, whether that
//! change still waits for an Apply, and why. Ids and owners only: never an
//! input, a value or a comparison's payload.
use super::*;
use daedalus_controller_core::operations::{parse_dispatch, Dispatch, DispatchTable};
use hyper::http::request::Parts;
use serde::Serialize;
use serde_json::value::RawValue;
use std::collections::BTreeSet;

#[derive(Debug, PartialEq, Serialize)]
pub(super) struct Row {
    id: String,
    effective: Dispatch,
    /// None when the checkout's file cannot be read.
    requested: Option<Dispatch>,
    pending: bool,
    reason: String,
}
#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct View {
    version: u32,
    /// Why the checkout's file could not be read, if it could not.
    requested_error: Option<&'static str>,
    operations: Vec<Row>,
}

pub(super) async fn handle(web: &Web, parts: Parts) -> Result<Response<Body>> {
    let h = &parts.headers;
    if parts.uri.query().is_some()
        || h.contains_key("x-reader-token")
        || h.contains_key(header::AUTHORIZATION)
        || !h.contains_key("x-proxy-proof")
        || !h.contains_key(header::COOKIE)
    {
        return Ok(refuse(StatusCode::FORBIDDEN));
    }
    if viewer::administrator(web.legacy.clone(), viewer::identity(web, h)?)
        .await
        .is_none()
    {
        return Ok(refuse(StatusCode::FORBIDDEN));
    }
    let requested = match &web.site {
        Some(site) => requested(&site.join("dispatch.json")).await,
        None => Err("no site directory"),
    };
    let body = serde_json::to_vec(&view(web, requested))?;
    Ok(Response::builder()
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::CONTENT_LENGTH, body.len())
        .header(header::CACHE_CONTROL, "no-store")
        .header("x-content-type-options", "nosniff")
        .body(full(body))?)
}

/// The checkout's `site/dispatch.json`: what the next Apply will hand the
/// controller. No file is the empty table.
pub(super) async fn requested(path: &Path) -> Result<DispatchTable, &'static str> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields, rename_all = "camelCase")]
    struct File {
        managed_by: String,
        version: u32,
        operations: Box<RawValue>,
    }
    if !tokio::fs::try_exists(path).await.unwrap_or(true) {
        return Ok(DispatchTable::new());
    }
    let bytes = operations::read_bounded(path, 256 * 1024)
        .await
        .ok_or("site/dispatch.json is unreadable")?;
    let file: File = serde_json::from_slice(&bytes).map_err(|_| "site/dispatch.json is invalid")?;
    if file.managed_by != "daedalus" || file.version != 1 {
        return Err("site/dispatch.json has an unknown version");
    }
    parse_dispatch(file.operations.get()).map_err(|_| "site/dispatch.json is invalid")
}

pub(super) fn view(web: &Web, requested: Result<DispatchTable, &'static str>) -> View {
    let (table, requested_error) = match requested {
        Ok(table) => (Some(table), None),
        Err(e) => (None, Some(e)),
    };
    let mut ids: BTreeSet<&String> = web.dispatch.keys().collect();
    ids.extend(table.iter().flat_map(|t| t.keys()));
    let operations = ids
        .into_iter()
        .map(|id| {
            let applied = web.dispatch.get(id).copied();
            let effective = applied.unwrap_or(Dispatch::Node);
            let requested = table
                .as_ref()
                .map(|t| t.get(id).copied().unwrap_or(Dispatch::Node));
            let pending = requested.is_some_and(|r| r != effective);
            let operation = web.catalog.lookup(&Endpoint::Browser, id).is_some();
            let mut reason = match (effective, operation) {
                _ if applied.is_none() => {
                    "Not in the applied site/dispatch.json: the app serves it.".to_owned()
                }
                (Dispatch::Node, true) => "The app serves it.".into(),
                (Dispatch::Node, false) => "The app computes this input.".into(),
                (Dispatch::Rust, true) => {
                    "The controller's Rust handler serves it; the app authorizes each request."
                        .into()
                }
                (Dispatch::Rust, false) => {
                    "The controller fills this input inside the app's reply.".into()
                }
                (Dispatch::Both, _) => "The app serves it; the controller runs its Rust handler \
                     on the same input and logs whether the two replies match."
                    .into(),
            };
            if let Some(r) = requested.filter(|_| pending) {
                reason.push_str(&format!(
                    " site/dispatch.json asks for {}: pending until the next Apply.",
                    name(r)
                ));
            }
            Row {
                id: id.clone(),
                effective,
                requested,
                pending,
                reason,
            }
        })
        .collect();
    View {
        version: 1,
        requested_error,
        operations,
    }
}
fn name(d: Dispatch) -> &'static str {
    match d {
        Dispatch::Node => "node",
        Dispatch::Both => "both",
        Dispatch::Rust => "rust",
    }
}
