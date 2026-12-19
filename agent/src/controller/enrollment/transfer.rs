//! One-shot host handoff. The controller and all browser writers are
//! quiesced before this command. Never invoke from a web or RPC method.
use crate::controller::{authority::Authority, vpn::Provider};
use anyhow::{ensure, Context, Result};
use daedalus_store::{
    ownership::{
        enrollment::{
            handoff::{bindings::LegacyPeer, ReturnPlan},
            Snapshot,
        },
        Executor, Fence,
    },
    Store,
};
use sha2::{Digest, Sha256};
use std::{
    env,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};
mod postgres;
use postgres::Postgres;

struct Transfer<'a> {
    db: Postgres,
    store: &'a mut Store,
    witness: &'a Path,
    fence: Fence<'a>,
}

fn fingerprint(attempt: &str, peers: &[LegacyPeer]) -> String {
    // Only public identity and peer keys contribute. No rows or keys are printed.
    let mut h = Sha256::new();
    h.update(b"legacy-peer-inventory-v1\0");
    h.update(attempt);
    for p in peers {
        h.update(&p.node_id);
        h.update(p.identity);
        h.update(p.client_id.to_be_bytes());
        h.update(p.address.octets());
        h.update(p.peer);
    }
    hex::encode(h.finalize())
}

impl Transfer<'_> {
    fn trial(&mut self, state: &str) -> Result<Store> {
        self.store.trial_enrollment(
            self.fence,
            &self.db.snapshot(state)?,
            &self.db.snapshot(state)?,
        )
    }
    fn stage(&mut self) -> Result<Store> {
        self.db.pause()?;
        self.trial("paused")
    }

    fn abort(&mut self) -> Result<()> {
        ensure!(
            self.db.state()? == "paused"
                && self.store.can_abort_trial()?
                && self.witness.read_dir()?.next().is_none(),
            "activation has begun"
        );
        let id = self.db.attempt()?;
        self.db.activate(&format!("abort:{id}"))
    }

    fn activate(
        &mut self,
        reviewed: &str,
        inventory: impl Fn(&Store, Fence) -> Result<Vec<LegacyPeer>>,
    ) -> Result<()> {
        let state = self.db.state()?;
        ensure!(
            state == "paused" || state == "rust",
            "unexpected source state"
        );
        let attempt = self.db.attempt()?;
        let trial = self.trial(&state)?;
        let observed = inventory(&trial, self.fence)?;
        ensure!(
            fingerprint(&attempt, &observed) == reviewed,
            "unreviewed inventory"
        );
        if !self.store.enrollment_transferred(self.fence)? {
            ensure!(state == "paused", "missing active enrollment");
            self.store.stage_enrollment(
                self.fence.epoch,
                &self.db.snapshot("paused")?,
                &self.db.snapshot("paused")?,
            )?;
        }
        self.store.prepare_enrollment_transfer(
            self.witness,
            self.fence,
            &self.db.snapshot(&state)?,
        )?;
        self.store
            .witnessed_enrollment(self.witness, self.fence, |s| {
                let peers = inventory(s, self.fence)?;
                ensure!(
                    fingerprint(&attempt, &peers) == reviewed,
                    "peer inventory drift"
                );
                if !s.verified_legacy_peers(self.fence, &peers)? {
                    ensure!(state == "paused", "missing peer bindings");
                    let actual = inventory(s, self.fence)?;
                    s.bind_legacy_peers(self.fence, &peers, &actual)?;
                }
                Ok(())
            })?;
        if state == "paused" {
            self.db.activate(&format!("rust:{attempt}"))?;
        }
        Ok(())
    }

    fn hand_back(&mut self) -> Result<()> {
        let f = self.fence;
        match self.db.state()?.as_str() {
            "rust" => {
                if self.store.enrollment_transferred(f)? {
                    self.store.pause_enrollment_for_return(self.witness, f)?;
                }
                let plan = self.store.enrollment_return_plan(
                    self.witness,
                    f,
                    self.db.snapshot("rust")?,
                )?;
                self.db.reconcile(&plan)?;
                let applied = self.db.snapshot("returning")?;
                ensure!(
                    self.store.enrollment_checkpoint(f)? == applied.checkpoint()?,
                    "reverse mismatch"
                );
                self.db.commit()?;
            }
            "returning" => (),
            _ => anyhow::bail!("unexpected return state"),
        }
        let current = self.db.snapshot("returning")?;
        if !self.store.verified_return(self.witness, f, &current)? {
            self.store
                .finish_enrollment_return(self.witness, f, &current)?;
        }
        ensure!(
            self.store
                .verified_return(self.witness, f, &self.db.snapshot("returning")?)?,
            "reverse comparison failed"
        );
        self.db.activate("legacy")
    }
}

fn path(name: &str) -> Result<PathBuf> {
    env::var_os(name)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .context("missing transfer path")
}

fn inventory(s: &Store, f: Fence) -> Result<Vec<LegacyPeer>> {
    match Provider::configured()? {
        Some(p) => p.legacy_inventory(s, f),
        None => {
            ensure!(s.legacy_inventory(f)?.is_empty(), "VPN required");
            Ok(vec![])
        }
    }
}

pub fn run(action: &str) -> Result<()> {
    run_inner(action).map_err(|_| anyhow::anyhow!("enrollment transfer refused or interrupted"))
}
fn run_inner(action: &str) -> Result<()> {
    ensure!(
        matches!(action, "stage" | "activate" | "return" | "abort"),
        "invalid transfer"
    );
    let file = path("DAEDALUS_CONTROLLER_STORE")?;
    let meta = file.symlink_metadata()?;
    ensure!(
        meta.is_file() && meta.uid() == std::fs::metadata("/proc/self")?.uid(),
        "invalid store"
    );
    let _lock = std::fs::File::open(&file)?;
    _lock.try_lock()?;
    let identity = crate::identity::load_at(
        &path(crate::core::paths::DATA_DIR_ENV)?.join(crate::identity::FILE),
    )?;
    let authority = Authority::load(&path("DAEDALUS_ENROLLMENT_AUTHORITY")?, &identity)?;
    let witness = path("DAEDALUS_ENROLLMENT_WITNESS")?;
    let fence = authority.fence(Executor::Rust, 2);
    let mut store = Store::open(&file)?;
    let db = Postgres::open(
        &path("DAEDALUS_ENROLLMENT_PSQL")?,
        &env::var("DAEDALUS_ENROLLMENT_DSN")?,
        &path("DAEDALUS_ENROLLMENT_PASSFILE")?,
        fence.epoch,
    )?;
    let mut t = Transfer {
        store: &mut store,
        db,
        witness: &witness,
        fence,
    };
    match action {
        "stage" => {
            let trial = t.stage()?;
            let attempt = t.db.attempt()?;
            let peers = inventory(&trial, fence)?;
            println!(
                "Compared {} public peer bindings. Inventory SHA-256 {}",
                peers.len(),
                fingerprint(&attempt, &peers)
            );
            Ok(())
        }
        "activate" => t.activate(
            &env::var("DAEDALUS_ENROLLMENT_INVENTORY_SHA256")?,
            inventory,
        ),
        "abort" => t.abort(),
        "return" => t.hand_back(),
        _ => unreachable!(),
    }
}

#[cfg(test)]
mod tests;
