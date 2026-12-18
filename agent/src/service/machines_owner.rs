//! 6.3.4: who owns the machines family, converged every few seconds to what
//! the switch says (`fleet.daedalus.machinesOwner`, decisions/exec/mirror.rs
//! `converge`). `rust`: the first tick hands the family over from a snapshot
//! of Postgres's `nodes`, and every tick after sends the registry's journal
//! on to that table, now the passive copy. `node`: the way back, at the
//! latest checkpoint, once; after it nothing is done. Unset: nothing at all,
//! not even a read (the default, before the first handoff).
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
    tracing::info!(want = ?config.want, "machines owner converging");
    let mut last: Option<String> = None;
    let mut store: Option<Store> = None;
    let mut doubt: Option<String> = None;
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
            mirror::converge(s, config.want, &mut config.psql)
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
