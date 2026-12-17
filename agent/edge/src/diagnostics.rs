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
    // One diagnostic at Loki at a time. A second waits for the slot inside
    // its own frame budget instead of failing at once beside a long summary.
    let permit = std::sync::Arc::new(SLOT.acquire().await.ok()?);
    let (time, nonce, req) = Request::decode(header, payload, now)?;
    let reply = match req.plan(time)? {
        Plan::Search(q) => Reply::Search(lines(host, q, &permit).await?),
        Plan::Summary(errors, with_samples) => {
            // The window's count is the long read (seconds per day of
            // window); each reset window is six minutes. Read those beside
            // it, one after another, so the summary costs the long read and
            // not the sum.
            let resets = async {
                let mut pages = vec![];
                for i in 1..errors.reads() {
                    pages.push(fetch(host, Endpoint::ErrorCounts(&errors, i)).await?);
                }
                Some(pages)
            };
            let (total, resets) =
                tokio::join!(fetch(host, Endpoint::ErrorCounts(&errors, 0)), resets);
            let mut responses = vec![total?];
            responses.extend(resets?);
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
