//! The one-time handoff of the MCP tokens to the store (wave 6.9.4), as
//! 6.8.4's enrollment transfer: fence, import, verify, way back. Run by the
//! operator on the host as `daedalus-agent access mcp <step>`, never from a
//! web or RPC method. Every step can be repeated after a crash.
//!
//! - `enroll`: the family under the epoch, Node's (generation 1). Nothing
//!   changes for a caller: the app's gate still authenticates.
//! - `stage`: Postgres' gate pauses (Node can neither mint, revoke, stamp
//!   nor authenticate a table token), the store pauses, every row is
//!   imported from one snapshot and compared with a second. Prints the
//!   counts and a review fingerprint (ids, scopes, revocations: never a
//!   digest).
//! - `activate`: with `DAEDALUS_MCP_HANDOFF_REVIEW` equal to that
//!   fingerprint, seals the witness with every revoked id, transfers the
//!   family to Rust (generation + 1), resumes it, and marks Postgres `rust`.
//!   From here the controller alone authenticates, issues and revokes.
//! - `abort`: before `activate`, Postgres back to `legacy` and the store's
//!   pause lifted through a Legacy-to-Legacy transfer.
//! - `return`: the way back. The store pauses and exports, the family goes
//!   back to Legacy, Postgres takes every row (new ones inserted, stamps and
//!   revocations carried, nothing deleted or un-revoked), a fresh snapshot
//!   must match the store's, and Postgres is `legacy` again.
//! - `reseal`: adds every revoked id the store holds to the witness (after a
//!   witness was lost: the store's own revocations are the floor).
use anyhow::{bail, ensure, Context, Result};
use daedalus_store::{
    ownership::{
        mcp::{checkpoint, witness, Owner, Token, FAMILY},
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

/// What the operator reviews between `stage` and `activate`: the attempt,
/// and each row's id, scope and whether it is revoked.
fn review(attempt: &str, rows: &[Token]) -> String {
    let mut sorted: Vec<&Token> = rows.iter().collect();
    sorted.sort_by(|a, b| a.id.cmp(&b.id));
    let mut h = Sha256::new();
    h.update(b"mcp-token-review-v1\0");
    h.update(attempt);
    for r in sorted {
        h.update(b"\0");
        h.update(&r.id);
        h.update(b"\0");
        h.update(&r.scope);
        h.update(if r.revoked_at.is_some() {
            b"\0r"
        } else {
            b"\0l"
        });
    }
    hex::encode(h.finalize())
}
fn revoked(rows: &[Token]) -> Vec<String> {
    rows.iter()
        .filter(|r| r.revoked_at.is_some())
        .map(|r| r.id.clone())
        .collect()
}

struct Handoff<'a> {
    db: Postgres,
    store: &'a mut Store,
    witness: &'a Path,
    epoch: &'a str,
}

impl<'a> Handoff<'a> {
    fn owner(&self) -> Result<Owner> {
        self.store
            .mcp_owner(self.epoch)?
            .context("the MCP tokens are not enrolled under this epoch")
    }
    fn fence(&self, o: &Owner) -> Fence<'a> {
        Fence {
            family: FAMILY,
            epoch: self.epoch,
            executor: o.executor,
            generation: o.generation,
        }
    }

    fn enroll(&mut self) -> Result<()> {
        if self.store.mcp_owner(self.epoch)?.is_some() {
            return Ok(());
        }
        ensure!(self.db.state()? == "legacy", "Postgres is not Node's");
        self.store.enroll_family(Fence {
            family: FAMILY,
            epoch: self.epoch,
            executor: Executor::Legacy,
            generation: 1,
        })
    }

    fn stage(&mut self) -> Result<(String, Vec<Token>)> {
        let o = self.owner()?;
        // A pause clears the checkpoint; a paused, handed owner is a transfer
        // under way (activate or abort finishes it).
        ensure!(
            o.executor == Executor::Legacy && !(o.paused && o.handed),
            "already handed"
        );
        self.db.pause()?;
        let f = self.fence(&o);
        if !o.paused {
            self.store.pause(f)?;
        }
        let first = self.db.snapshot("paused")?;
        self.store.import_mcp_tokens(f, &first)?;
        let second = self.db.snapshot("paused")?;
        self.store.verify_mcp_tokens(f, &second)?;
        Ok((self.db.attempt()?, second))
    }

    fn activate(&mut self, reviewed: &str) -> Result<()> {
        let state = self.db.state()?;
        ensure!(
            state == "paused" || state == "rust",
            "unexpected source state"
        );
        let o = self.owner()?;
        match (o.executor, o.paused, o.handed) {
            // Staged: compare once more, then move.
            (Executor::Legacy, true, false) => {
                ensure!(state == "paused", "Postgres moved without the store");
                let attempt = self.db.attempt()?;
                let rows = self.db.snapshot("paused")?;
                ensure!(review(&attempt, &rows) == reviewed, "unreviewed tokens");
                let f = self.fence(&o);
                let replica = self.store.verify_mcp_tokens(f, &rows)?;
                witness::seal(self.witness, revoked(&rows))?;
                let next = self
                    .store
                    .transfer(f, Executor::Rust, &checkpoint(&rows)?, &replica)?;
                let own = self.store.mcp_checkpoint()?;
                self.store.resume(next, &own)?;
            }
            // Transferred, not resumed (a crash between the two).
            (Executor::Rust, true, true) => {
                ensure!(state == "paused", "Postgres moved before the store resumed");
                let rows = self.db.snapshot("paused")?;
                ensure!(
                    self.store.mcp_checkpoint()? == checkpoint(&rows)?,
                    "the store and Postgres disagree"
                );
                witness::seal(self.witness, revoked(&rows))?;
                let own = self.store.mcp_checkpoint()?;
                self.store.resume(self.fence(&o), &own)?;
            }
            // Resumed: only Postgres' mark is left.
            (Executor::Rust, false, _) => {}
            _ => bail!("stage first"),
        }
        if state == "paused" {
            let attempt = self.db.attempt()?;
            self.db.activate(&format!("rust:{attempt}"))?;
        }
        Ok(())
    }

    fn abort(&mut self) -> Result<()> {
        ensure!(self.db.state()? == "paused", "activation has begun");
        let o = self.owner()?;
        ensure!(o.executor == Executor::Legacy, "activation has begun");
        if o.paused {
            let f = self.fence(&o);
            let rows = self.db.snapshot("paused")?;
            // A Legacy-to-Legacy transfer is the store's only way out of a
            // pause: the rows it imported stay, compared.
            let sum = self
                .store
                .import_mcp_tokens(f, &rows)
                .or_else(|_| self.store.verify_mcp_tokens(f, &rows))?;
            let next = self
                .store
                .transfer(f, Executor::Legacy, &checkpoint(&rows)?, &sum)?;
            self.store.resume(next, &sum)?;
        }
        let attempt = self.db.attempt()?;
        self.db.activate(&format!("abort:{attempt}"))
    }

    fn hand_back(&mut self) -> Result<()> {
        let o = self.owner()?;
        let state = self.db.state()?;
        match (o.executor, state.as_str()) {
            // Postgres first, while the store still holds the rows and is the
            // only writer (paused): a crash before the commit leaves both as
            // they were; after it, Postgres is `returning` and holds them.
            (Executor::Rust, "rust" | "returning") => {
                let f = self.fence(&o);
                if !o.paused {
                    self.store.pause(f)?;
                }
                let (rows, sum) = self.store.mcp_export(f)?;
                witness::seal(self.witness, revoked(&rows))?;
                if state == "rust" {
                    self.db.reconcile(&rows)?;
                    let applied = self.db.snapshot("returning")?;
                    ensure!(checkpoint(&applied)? == sum, "reverse mismatch");
                    self.db.commit()?;
                }
                let applied = self.db.snapshot("returning")?;
                ensure!(checkpoint(&applied)? == sum, "reverse mismatch");
                let back = self.store.transfer(f, Executor::Legacy, &sum, &sum)?;
                self.store.verify_mcp_tokens(back, &applied)?;
                self.store.resume(back, &sum)?;
            }
            (Executor::Legacy, "returning") => {
                // Reconciled and committed; the store resumes on the rows
                // Postgres now holds.
                let applied = self.db.snapshot("returning")?;
                let f = self.fence(&o);
                if o.paused {
                    let sum = self.store.verify_mcp_tokens(f, &applied)?;
                    self.store.resume(f, &sum)?;
                }
            }
            (Executor::Legacy, "legacy") => return Ok(()),
            _ => bail!("unexpected return state"),
        }
        self.db.activate("legacy")
    }
}

fn path(name: &str) -> Result<PathBuf> {
    env::var_os(name)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .context("missing handoff path")
}

pub fn run(action: &str) -> Result<()> {
    run_inner(action).map_err(|e| {
        // The step's own words carry no row, digest or token.
        anyhow::anyhow!("MCP token handoff refused or interrupted: {e}")
    })
}
fn run_inner(action: &str) -> Result<()> {
    ensure!(
        matches!(
            action,
            "enroll" | "stage" | "activate" | "abort" | "return" | "reseal"
        ),
        "usage: daedalus-agent access mcp enroll|stage|activate|abort|return|reseal"
    );
    let file = path("DAEDALUS_CONTROLLER_STORE")?;
    let meta = file.symlink_metadata()?;
    ensure!(
        meta.is_file() && meta.uid() == std::fs::metadata("/proc/self")?.uid(),
        "invalid store"
    );
    let epoch = env::var("DAEDALUS_MCP_TOKEN_EPOCH").context("missing epoch")?;
    let witness_file = path("DAEDALUS_MCP_TOKEN_WITNESS")?;
    let mut store = Store::open(&file)?;
    if action == "reseal" {
        let n = witness::seal(&witness_file, store.mcp_revoked()?)?;
        println!("The witness lists {n} revoked tokens.");
        return Ok(());
    }
    let db = Postgres::open(
        &path("DAEDALUS_MCP_HANDOFF_PSQL")?,
        &env::var("DAEDALUS_MCP_HANDOFF_DSN")?,
        &path("DAEDALUS_MCP_HANDOFF_PASSFILE")?,
        &epoch,
    )?;
    let mut h = Handoff {
        db,
        store: &mut store,
        witness: &witness_file,
        epoch: &epoch,
    };
    match action {
        "enroll" => h.enroll(),
        "stage" => {
            let (attempt, rows) = h.stage()?;
            println!(
                "Compared {} MCP tokens ({} revoked, {} write). Review SHA-256 {}",
                rows.len(),
                revoked(&rows).len(),
                rows.iter().filter(|r| r.scope == "write").count(),
                review(&attempt, &rows)
            );
            Ok(())
        }
        "activate" => h.activate(&env::var("DAEDALUS_MCP_HANDOFF_REVIEW")?),
        "abort" => h.abort(),
        "return" => h.hand_back(),
        _ => unreachable!(),
    }
}

#[cfg(test)]
mod tests;
