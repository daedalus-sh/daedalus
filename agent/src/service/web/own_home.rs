//! The first page of a home without a domain (card 10.5), for its owner: what
//! `controller/home/apps.rs` knows on a computer that keeps its home by itself,
//! and `server.rs` on one that NixOS makes. A server with a domain has no such
//! page, and answers "missing".
pub(in crate::service) mod server;

use super::operations::{ignored, input, output, Context, OpError, Reply};
use crate::controller::home::{apps, models};
use crate::core::shared::Shared;
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, OnceLock};

static HOME: OnceLock<Arc<Shared>> = OnceLock::new();

pub(in crate::service) fn provide(shared: &Arc<Shared>) {
    let _ = HOME.set(Arc::clone(shared));
}

/// Whether a computer keeps this home by itself: this page is all of it.
pub(super) fn here() -> bool {
    HOME.get().is_some()
}

/// Of a server that has this page, whether it is the one to begin with:
/// nothing runs yet.
pub(super) async fn begins(ctx: &Context) -> Option<bool> {
    match server::here() {
        true => Some(server::begins(ctx).await),
        false => None,
    }
}

#[derive(Deserialize)]
struct Pick {
    id: String,
}
#[derive(Deserialize)]
struct Switch {
    on: bool,
}

/// Whether this computer runs models for its home: its own switch, as in its
/// window.
async fn set_models(ctx: &Context, on: bool) -> Reply {
    if !here() {
        return Err(OpError::Missing);
    }
    let ran = tokio::task::spawn_blocking(move || models::allow(on));
    ran.await.map_err(|_| OpError::Failed)?;
    answer(ctx, None).await
}

/// The home as it stands, after `pick` when there is one. It reads the disk and
/// the computer, so not on the web's own thread.
async fn answer(ctx: &Context, pick: Option<String>) -> Reply {
    if server::here() {
        if let Some(id) = pick {
            server::add(ctx, &id).await?;
        }
        return output(&server::own(ctx).await?);
    }
    let shared = HOME.get().ok_or(OpError::Missing)?;
    // An app is on one computer: one that another has cannot be picked here.
    let mut elsewhere = BTreeMap::new();
    for id in apps::ids() {
        if let Some(why) = super::placing::elsewhere(id).await {
            elsewhere.insert(id, why);
        }
    }
    let pick = pick.filter(|id| !elsewhere.contains_key(id.as_str()));
    let ran = tokio::task::spawn_blocking(move || {
        if let Some(id) = pick {
            apps::add(&id)?;
        }
        let mut home = apps::own(shared)?;
        for app in &mut home.apps {
            if let Some(why) = elsewhere.remove(app.id.as_str()) {
                app.problem = Some(why);
            }
        }
        anyhow::Ok(home)
    });
    let home = ran.await.map_err(|_| OpError::Failed)?;
    output(&home.map_err(|why| {
        tracing::warn!(error = format!("{why:#}"), "home's page");
        OpError::Failed
    })?)
}

type Answer<'a> = Pin<Box<dyn Future<Output = Reply> + Send + 'a>>;

pub(super) fn own_entry(ctx: &Context, value: Value) -> Answer<'_> {
    ignored(value);
    Box::pin(answer(ctx, None))
}
pub(super) fn set_models_entry(ctx: &Context, value: Value) -> Answer<'_> {
    Box::pin(async move { set_models(ctx, input::<Switch>(value)?.on).await })
}
pub(super) fn add_app_entry(ctx: &Context, value: Value) -> Answer<'_> {
    Box::pin(async move { answer(ctx, Some(input::<Pick>(value)?.id)).await })
}
