//! The meeting server: rooms where two computers pass each other a few sealed
//! messages, and iroh's own relay for two that no direct path joins. One
//! program, no disk, no database. The format is agent/core/src/meeting/SPEC.md;
//! how to run it, nix/modules/meeting/README.md.
//!
//! Usage: meet <config.json>

fn main() -> anyhow::Result<()> {
    let path = std::env::args().nth(1);
    let path = path.ok_or_else(|| anyhow::anyhow!("usage: meet <config.json>"))?;
    let mut config: meet::Config = serde_json::from_slice(&std::fs::read(path)?)?;
    config.proof = std::env::var("PROXY_PROOF").ok().filter(|p| !p.is_empty());
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async {
        let running = meet::start(config).await?;
        println!("listening on {}", running.address);
        let mut stop = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
        tokio::select! {
            _ = stop.recv() => {}
            _ = tokio::signal::ctrl_c() => {}
        }
        Ok(())
    })
}
