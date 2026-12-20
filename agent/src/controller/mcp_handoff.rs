//! The MCP token family's operator verbs, run on the host as
//! `daedalus-agent access mcp <step>`, never from a web or RPC method.
//! Wave 6.9.4 moved the tokens from the app's `mcp_tokens` table into the
//! store; 6.9.5 dropped the table, and with it the handoff's Postgres steps
//! (`enroll`, `stage`, `activate`, `abort`, `return`). Two remain, each
//! safe to repeat after a crash:
//!
//! - `init`: a host whose store holds no family under the epoch (one set up
//!   after 6.9.5) gets an empty one, the controller's: enrolled, paused, an
//!   empty set imported and verified, an empty witness sealed, transferred
//!   to Rust and resumed. Settings › MCP tokens then mint into it. A family
//!   already the controller's is left as it is.
//! - `reseal`: adds every revoked id the store holds to the witness (after a
//!   witness was lost: the store's own revocations are the floor).
use anyhow::{bail, ensure, Context, Result};
use daedalus_store::{
    ownership::{
        mcp::{checkpoint, witness, FAMILY},
        Executor, Fence,
    },
    Store,
};
use std::{
    env,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

/// The family under `epoch`, empty and the controller's.
fn init(store: &mut Store, witness_file: &Path, epoch: &str) -> Result<()> {
    let fence = |executor, generation| Fence {
        family: FAMILY,
        epoch,
        executor,
        generation,
    };
    if store.mcp_owner(epoch)?.is_none() {
        store.enroll_family(fence(Executor::Legacy, 1))?;
    }
    let o = store
        .mcp_owner(epoch)?
        .context("the MCP tokens are not enrolled under this epoch")?;
    let f = fence(o.executor, o.generation);
    match (o.executor, o.paused, o.handed) {
        // Enrolled here (or a crash before the transfer): only Rust writes a
        // row, so the family moves empty, and refuses if it is not.
        (Executor::Legacy, paused, false) => {
            if !paused {
                store.pause(f)?;
            }
            let sum = store.import_mcp_tokens(f, &[])?;
            ensure!(sum == checkpoint(&[])?, "the store holds MCP tokens");
            witness::seal(witness_file, Vec::new())?;
            let next = store.transfer(f, Executor::Rust, &sum, &sum)?;
            let own = store.mcp_checkpoint()?;
            store.resume(next, &own)?;
        }
        // Transferred, not resumed (a crash between the two).
        (Executor::Rust, true, true) => {
            witness::seal(witness_file, store.mcp_revoked()?)?;
            let own = store.mcp_checkpoint()?;
            store.resume(f, &own)?;
        }
        // The controller's already.
        (Executor::Rust, false, _) => {}
        _ => bail!("the MCP tokens are mid-handoff under this epoch"),
    }
    Ok(())
}

fn path(name: &str) -> Result<PathBuf> {
    env::var_os(name)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .context("missing path")
}

pub fn run(action: &str) -> Result<()> {
    run_inner(action).map_err(|e| {
        // The step's own words carry no row, digest or token.
        anyhow::anyhow!("MCP token step refused or interrupted: {e}")
    })
}
fn run_inner(action: &str) -> Result<()> {
    ensure!(
        matches!(action, "init" | "reseal"),
        "usage: daedalus-agent access mcp init|reseal"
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
    init(&mut store, &witness_file, &epoch)?;
    println!("The controller holds the MCP tokens under {epoch}.");
    Ok(())
}

#[cfg(test)]
mod tests;
