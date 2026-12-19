//! 6.3.4: who owns the machines family, converged every few seconds to what
//! the switch says (`fleet.daedalus.machinesOwner`, decisions/exec/mirror.rs
//! `converge`). `rust`: the first tick hands the family over from a snapshot
//! of Postgres's `nodes`, and every tick after sends the registry's journal
//! on to that table, now the passive copy, unless replication was stopped
//! (`DAEDALUS_MACHINES_PASSIVE=off`, wave 6.3.5: the journal then waits in
//! the store, and Node reads the registry through `machines.rows`).
//! `node`: the way back, at the latest checkpoint, once; after it nothing
//! is done. Unset: nothing at all, not even a read (the default, before the
//! first handoff).
//!
//! A handoff that fails half way leaves the family paused, neither side
//! writing, and the next tick finishes it; the failure is logged once per
//! distinct error, and again when it clears.
use crate::controller::decisions::exec::mirror::{self, Psql};
use daedalus_store::{ownership::Executor, Store};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

const TICK: Duration = Duration::from_secs(2);

struct Config {
    want: Executor,
    store: PathBuf,
    psql: Psql,
    /// Whether the Rust owner feeds the copy (`mirror::passive`, 6.3.5).
    passive: bool,
}

impl Config {
    fn from_env() -> Option<Self> {
        let var = |name| std::env::var_os(name).filter(|v| !v.is_empty());
        let want = match var("DAEDALUS_MACHINES_OWNER")?.to_str()? {
            "rust" => Executor::Rust,
            "node" => Executor::Legacy,
            other => {
                tracing::error!(
                    owner = other,
                    "DAEDALUS_MACHINES_OWNER is neither rust nor node"
                );
                return None;
            }
        };
        Some(Self {
            want,
            store: var("DAEDALUS_CONTROLLER_STORE")?.into(),
            psql: Psql::from_env()?,
            passive: mirror::passive(),
        })
    }
}

/// The converging thread; dropping it stops the thread and waits for it.
pub(super) struct Held {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

/// Start converging when the environment names an owner; None otherwise.
pub(super) fn start() -> Option<Held> {
    let config = Config::from_env()?;
    let stop = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&stop);
    let thread = std::thread::Builder::new()
        .name("machines-owner".into())
        .spawn(move || run(config, &flag))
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

fn run(mut config: Config, stop: &AtomicBool) {
    tracing::info!(
        want = ?config.want,
        passive = config.passive,
        "machines owner converging"
    );
    let mut last: Option<String> = None;
    let mut store: Option<Store> = None;
    let mut doubt: Option<String> = None;
    #[cfg(target_os = "linux")]
    let mut refreshed = 0;
    while !stop.load(Ordering::Relaxed) {
        // Runs in doubt first: a handoff back waits on them, and only
        // evidence settles one.
        match super::web::machine_writes::reconcile_now(&config.store) {
            Ok(settled) => {
                doubt = None;
                if settled > 0 {
                    tracing::info!(settled, "machines runs in doubt settled");
                }
            }
            Err(error) => {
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
            let sent = mirror::converge(s, config.want, &mut config.psql, config.passive)?;
            #[cfg(target_os = "linux")]
            if config.want == Executor::Rust && s.has_enrollment_witness()? {
                // Stopped (6.3.5), Node reads the registry, not the copy:
                // the journal's head says a join landed.
                let mirrored = if config.passive {
                    s.mirrored_join(refreshed)?
                } else {
                    s.journalled_join(refreshed)?
                };
                refresh(
                    &mut refreshed,
                    mirrored,
                    super::web::machine_writes::refresh_desired,
                )?;
            }
            Ok(sent)
        })();
        match turn {
            Ok(sent) => {
                if last.take().is_some() {
                    tracing::info!("machines owner converged again");
                }
                if sent > 0 {
                    tracing::debug!(sent, "machines journal sent to the copy");
                }
            }
            Err(error) => {
                let text = format!("{error:#}");
                if last.as_deref() != Some(&text) {
                    tracing::error!(error = %text, "machines owner did not converge");
                    last = Some(text);
                }
                // A store that failed is opened afresh next time.
                store = None;
            }
        }
        std::thread::park_timeout(TICK);
    }
}

/// Re-read the passive copy only after the join reached it. A controller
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
