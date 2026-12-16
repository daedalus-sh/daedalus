//! Requests use one of the monitoring reader's slots. No new listener,
// grant source, retry loop or cache for log text.
use super::outbound::{fetch, Endpoint};
use daedalus_queries::loki::diagnostics::{Plan, Reply, Request, Search, INPUT, OUTPUT};
use tokio::sync::Semaphore;

async fn lines(
    host: &str,
    q: Search,
    permit: &std::sync::Arc<tokio::sync::SemaphorePermit<'static>>,
) -> Option<Vec<(u64, String)>> {
    let bytes = fetch(host, Endpoint::Search(&q)).await?;
    // Keep expensive parsing and redaction off the current-thread runtime.
    // Cancellation must not allow another page until this work finishes.
    let permit = permit.clone();
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        q.project(&bytes)
    })
    .await
    .ok()?
}
pub(super) async fn read(
    host: &str,
    header: [u8; 16],
    payload: &[u8; INPUT],
    now: u64,
) -> Option<Vec<u8>> {
    static SLOT: Semaphore = Semaphore::const_new(1);
    let permit = std::sync::Arc::new(SLOT.try_acquire().ok()?);
    let (time, nonce, req) = Request::decode(header, payload, now)?;
    let reply = match req.plan(time)? {
        Plan::Search(q) => Reply::Search(lines(host, q, &permit).await?),
        Plan::Summary(errors, with_samples) => {
            let mut responses = vec![];
            for i in 0..errors.reads() {
                responses.push(fetch(host, Endpoint::ErrorCounts(&errors, i)).await?);
            }
            let counts =
                errors.project(&responses.iter().map(|b| b.as_ref()).collect::<Vec<_>>())?;
            let mut samples = vec![];
            if with_samples {
                for q in counts.samples() {
                    samples.push(lines(host, q, &permit).await?);
                }
            }
            counts.reply(samples)
        }
    };
    let bytes = serde_json::to_vec(&(time.as_of(), nonce, reply)).ok()?;
    (bytes.len() <= OUTPUT).then_some(bytes)
}
