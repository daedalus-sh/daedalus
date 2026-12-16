//! No configured host registry means no reads. Only a small fraction of
//! the eight shared reader slots can run viewer work concurrently.
use super::outbound::{fetch, Endpoint};
use daedalus_queries::loki::viewer::{
    wire::{Request, INPUT, OUTPUT},
    Source,
};
use std::collections::BTreeSet;
use tokio::sync::Semaphore;

#[cfg(not(test))]
fn registry() -> Option<BTreeSet<Source>> {
    let data = std::env::var("DAEDALUS_VIEWER_SOURCES").ok()?;
    if data.len() > 65536 {
        return None;
    }
    serde_json::from_str(&data).ok()
}
#[cfg(test)]
fn registry() -> Option<BTreeSet<Source>> {
    Some(BTreeSet::from([Source::Container("demo".into())]))
}
pub(super) async fn read(
    host: &str,
    header: [u8; 16],
    payload: &[u8; INPUT],
    now: u64,
) -> Option<Vec<u8>> {
    static SLOTS: Semaphore = Semaphore::const_new(2);
    let permit = SLOTS.try_acquire().ok()?;
    let (end, nonce, req) = Request::decode(header, payload, now)?;
    let allowed = registry()?;
    let q = req.plan(&allowed, end)?;
    let bytes = fetch(host, Endpoint::Viewer(&q)).await?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let page = req.plan(&allowed, end)?.project(&bytes)?;
        let reply = serde_json::to_vec(&(end, nonce, page)).ok()?;
        (reply.len() <= OUTPUT).then_some(reply)
    })
    .await
    .ok()?
}
