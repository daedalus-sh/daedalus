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
/// A page of lines is there at once, or the store is in trouble.
const PAGE: std::time::Duration = std::time::Duration::from_secs(10);
pub(super) async fn read(
    host: &str,
    header: [u8; 16],
    payload: &[u8; INPUT],
    now: u64,
) -> Option<Vec<u8>> {
    let (end, nonce, req) = Request::decode(header, payload, now)?;
    let allowed = registry()?;
    if req.count {
        // Counting reads far more of the store than a page does: one at a time.
        static ONE: Semaphore = Semaphore::const_new(1);
        let _one = ONE.acquire().await.ok()?;
        let q = req.plan(&allowed, end)?;
        let (time, by) = tokio::join!(
            fetch(host, Endpoint::Count(q.over_time())),
            fetch(host, Endpoint::Count(q.by_source()))
        );
        let reply = serde_json::to_vec(&(end, nonce, q.count(&time?, &by?)?)).ok()?;
        return (reply.len() <= OUTPUT).then_some(reply);
    }
    static SLOTS: Semaphore = Semaphore::const_new(2);
    let permit = SLOTS.try_acquire().ok()?;
    let q = req.plan(&allowed, end)?;
    let page = fetch(host, Endpoint::Viewer(&q));
    let bytes = tokio::time::timeout(PAGE, page).await.ok()??;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let page = req.plan(&allowed, end)?.project(&bytes)?;
        let reply = serde_json::to_vec(&(end, nonce, page)).ok()?;
        (reply.len() <= OUTPUT).then_some(reply)
    })
    .await
    .ok()?
}
