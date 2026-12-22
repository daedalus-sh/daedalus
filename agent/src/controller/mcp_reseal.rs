//! `daedalus-agent access mcp reseal`, run on the host as
//! `daedalus-mcp-reseal`, never from a web or RPC method: adds every revoked
//! id the store holds to the MCP tokens' witness, after that file was lost.
//! The store's own revocations are the floor: a token revoked after an older
//! store was written is not on record, so revoke it again. The family itself
//! is made at the site's first start (first_start.rs).
use anyhow::{ensure, Context, Result};
use daedalus_store::{ownership::mcp::witness, Store};
use std::{env, os::unix::fs::MetadataExt, path::PathBuf};

pub fn run() -> Result<()> {
    let path = |name: &str| {
        env::var_os(name)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .with_context(|| format!("{name} names no path"))
    };
    let file = path("DAEDALUS_CONTROLLER_STORE")?;
    let meta = file.symlink_metadata()?;
    ensure!(
        meta.is_file() && meta.uid() == std::fs::metadata("/proc/self")?.uid(),
        "invalid store"
    );
    let epoch = env::var("DAEDALUS_MCP_TOKEN_EPOCH").context("missing epoch")?;
    let store = Store::open(&file)?;
    // Another epoch's store is not this host's.
    store.mcp_authority(&epoch)?;
    let n = witness::seal(&path("DAEDALUS_MCP_TOKEN_WITNESS")?, store.mcp_revoked()?)?;
    println!("The witness lists {n} revoked tokens.");
    Ok(())
}
