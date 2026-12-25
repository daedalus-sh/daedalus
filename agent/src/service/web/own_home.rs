//! The page of a home that this computer keeps without NixOS (card 10.5):
//! what `controller/home/apps.rs` knows, for its owner. A server's home has no
//! such page, and answers "missing".
use super::operations::{ignored, input, output, Context, OpError, Reply};
use crate::controller::home::apps;
use crate::core::shared::Shared;
use serde::Deserialize;
use serde_json::Value;
use std::sync::{Arc, OnceLock};

static HOME: OnceLock<Arc<Shared>> = OnceLock::new();

pub(in crate::service) fn provide(shared: &Arc<Shared>) {
    let _ = HOME.set(Arc::clone(shared));
}

/// Whether this is such a home.
pub(super) fn here() -> bool {
    HOME.get().is_some()
}

pub(super) async fn own(value: Value) -> Reply {
    ignored(value);
    answer(None).await
}

#[derive(Deserialize)]
struct Pick {
    id: String,
}

pub(super) async fn add_app(value: Value) -> Reply {
    answer(Some(input::<Pick>(value)?.id)).await
}

/// The home as it stands, after `pick` when there is one. It reads the disk and
/// the computer, so not on the web's own thread.
async fn answer(pick: Option<String>) -> Reply {
    let shared = HOME.get().ok_or(OpError::Missing)?;
    let ran = tokio::task::spawn_blocking(move || {
        if let Some(id) = pick {
            apps::add(&id)?;
        }
        apps::own(shared)
    });
    let home = ran.await.map_err(|_| OpError::Failed)?;
    output(&home.map_err(|why| {
        tracing::warn!(error = format!("{why:#}"), "home's page");
        OpError::Failed
    })?)
}

pub(super) fn own_entry(
    _: &Context,
    value: Value,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Reply> + Send>> {
    Box::pin(own(value))
}
pub(super) fn add_app_entry(
    _: &Context,
    value: Value,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Reply> + Send>> {
    Box::pin(add_app(value))
}
