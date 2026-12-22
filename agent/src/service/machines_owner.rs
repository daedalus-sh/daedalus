//! 6.3.4: the machines family's owner, converged every few seconds
//! (decisions/exec/mirror.rs `converge`). The owner is Rust on every host:
//! the first tick of a fresh host enrolls the family and hands it to Rust
//! from an empty registry, a crash half way through a handoff is finished,
//! and every tick after settles the journal. The first one that can also
//! takes `providers.box` over from the app (tail.rs `own_settings`).
//!
//! At the start and once a day it deletes the games' old detail (`expire`).
//!
//! Each tick also sends the desired set when the registry moved it and, once
//! a minute, keeps what the link saw of each machine (machines_owner/tail.rs).
//!
//! A failure is logged once per distinct error, and again when it clears.
pub(in crate::service) mod tail;

use crate::controller::decisions::exec::mirror;
use daedalus_store::Store;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const TICK: Duration = Duration::from_secs(2);
const DAY: Duration = Duration::from_secs(24 * 60 * 60);

struct Config {
    store: PathBuf,
}

impl Config {
    fn from_env() -> Option<Self> {
        let var = |name| std::env::var_os(name).filter(|v| !v.is_empty());
        Some(Self {
            store: var("DAEDALUS_CONTROLLER_STORE")?.into(),
        })
    }
}

/// The converging thread; dropping it stops the thread and waits for it.
pub(super) struct Held {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

/// Start converging when the environment names a store; None otherwise.
pub(super) fn start() -> Option<Held> {
    let config = Config::from_env()?;
    let stop = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&stop);
    let thread = std::thread::Builder::new()
        .name("machines-owner".into())
        .spawn(move || run(&config, &flag))
        .map_err(|error| tracing::error!(%error, "machines owner thread"))
        .ok();
    Some(Held { stop, thread })
}

impl Drop for Held {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            thread.thread().unpark();
            let _ = thread.join();
        }
    }
}

fn run(config: &Config, stop: &AtomicBool) {
    tracing::info!("machines owner converging");
    let mut last: Option<String> = None;
    let mut store: Option<Store> = None;
    let mut doubt: Option<String> = None;
    #[cfg(target_os = "linux")]
    let mut refreshed = 0;
    let mut ticks = tail::Ticks::default();
    let mut expired: Option<Instant> = None;
    while !stop.load(Ordering::Relaxed) {
        // Runs in doubt first: only evidence settles one.
        match super::web::machine_writes::reconcile_now(&config.store) {
            Ok(settled) => {
                doubt = None;
                if settled > 0 {
                    tracing::info!(settled, "machines runs in doubt settled");
                }
            }
            Err(error) => {
                super::faults::store_error("doubts");
                let text = format!("{error:#}");
                if doubt.as_deref() != Some(&text) {
                    tracing::warn!(error = %text, "machines runs in doubt not reconciled");
                    doubt = Some(text);
                }
            }
        }
        let turn = (|| -> anyhow::Result<usize> {
            if store.is_none() {
                store = Some(Store::open(&config.store)?);
            }
            let s = store.as_mut().expect("opened above");
            #[cfg(target_os = "linux")]
            let joined = if s.has_enrollment_witness()? {
                // The journal's head, read before it is settled: whether a
                // join landed since the last refresh.
                Some(s.journalled_join(refreshed)?)
            } else {
                None
            };
            let settled = mirror::converge(s)?;
            if expired.is_none_or(|at| at.elapsed() >= DAY) {
                let rows = mirror::expire(s, chrono::Utc::now())?;
                expired = Some(Instant::now());
                if rows > 0 {
                    tracing::info!(rows, "game detail past its 90 days deleted");
                }
            }
            #[cfg(target_os = "linux")]
            if let Some(joined) = joined {
                refresh(&mut refreshed, joined, || {
                    let api = super::web::machines::api()
                        .ok_or_else(|| anyhow::anyhow!("no controller API yet"))?;
                    tail::sync_desired(&api, true).map(drop)
                })?;
            }
            tail::own_settings(s)?;
            Ok(settled)
        })();
        match turn {
            Ok(settled) => {
                if last.take().is_some() {
                    tracing::info!("machines owner converged again");
                }
                if settled > 0 {
                    tracing::debug!(settled, "machines journal settled");
                }
            }
            Err(error) => {
                super::faults::store_error("owner");
                let text = format!("{error:#}");
                if last.as_deref() != Some(&text) {
                    tracing::error!(error = %text, "machines owner did not converge");
                    last = Some(text);
                }
                // A store that failed is opened afresh next time.
                store = None;
            }
        }
        // The desired set when it moved, and the minute's observation (tail.rs).
        if let Some(api) = super::web::machines::api() {
            tail::tick(&api, &mut ticks);
        }
        std::thread::park_timeout(TICK);
    }
}

/// Re-read the desired set only after a join landed in the journal. A controller
/// restart repeats this idempotent sync; it never repeats a machine write.
#[cfg(target_os = "linux")]
fn refresh(
    last: &mut i64,
    (acknowledged, joined): (i64, bool),
    sync: impl FnOnce() -> anyhow::Result<()>,
) -> anyhow::Result<()> {
    if joined && acknowledged > *last {
        sync()?;
    }
    *last = acknowledged;
    Ok(())
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn desired_refresh_waits_for_mirror_and_retries_only_the_read() -> anyhow::Result<()> {
    let mut last = 0;
    refresh(&mut last, (0, false), || panic!("unmirrored join"))?;
    assert!(refresh(&mut last, (3, true), || anyhow::bail!("offline")).is_err());
    assert_eq!(last, 0);
    refresh(&mut last, (3, true), || Ok(()))?;
    assert_eq!(last, 3);
    refresh(&mut last, (3, true), || panic!("duplicate sync"))?;
    refresh(&mut last, (7, true), || Ok(()))?;
    assert_eq!(last, 7);
    refresh(&mut last, (10, false), || panic!("ordinary row"))?;
    assert_eq!(last, 10);
    Ok(())
}
