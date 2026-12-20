//! `init` over a real store file: an empty family, the controller's, that
//! a second run leaves alone and that mints and revokes like any other.
use super::*;
use daedalus_store::ownership::mcp::{Authority, Token};
use sha2::{Digest, Sha256};

#[test]
fn init_gives_a_fresh_host_an_empty_family_once() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("mcp-init-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let witness_file = dir.join("revoked");
    let mut store = Store::open(&dir.join("store.sqlite"))?;
    init(&mut store, &witness_file, "e1")?;
    let Authority::Rust(generation) = store.mcp_authority("e1")? else {
        bail!("not the controller's");
    };
    assert!(witness::read(&witness_file)?.is_empty());
    let f = Fence {
        family: FAMILY,
        epoch: "e1",
        executor: Executor::Rust,
        generation,
    };
    let row = Token {
        id: "00000000-0000-4000-8000-000000000001".into(),
        label: "fresh".into(),
        scope: "read".into(),
        token_hash: hex::encode(Sha256::digest("dmcp_fresh")),
        created_at: 1,
        last_used_at: None,
        revoked_at: None,
    };
    store.mcp_mint(f, &row)?;
    // A second run changes nothing: the minted row stays.
    init(&mut store, &witness_file, "e1")?;
    assert!(matches!(store.mcp_authority("e1")?, Authority::Rust(g) if g == generation));
    assert_eq!(store.mcp_list(f)?.len(), 1);
    assert!(store.mcp_revoke(f, &row.id, 2)?);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}
