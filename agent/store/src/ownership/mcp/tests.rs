use super::*;

fn row(i: u32) -> Token {
    Token {
        id: format!("00000000-0000-4000-8000-{i:012x}"),
        label: "fixture".into(),
        scope: if i == 1 { "write" } else { "read" }.into(),
        token_hash: format!("{i:064x}"),
        created_at: 1_600_000_000_000_001,
        last_used_at: None,
        revoked_at: None,
    }
}

fn empty() -> Result<Store> {
    let store = Store(Connection::open_in_memory()?);
    store.0.execute_batch(
        "CREATE TABLE migrations(area TEXT,version INTEGER,PRIMARY KEY(area,version))",
    )?;
    Ok(store)
}

/// A new site's family, with one live token and two revoked ones.
fn site() -> Result<Store> {
    let mut store = empty()?;
    begin(&store.0)?;
    for i in 1..=3 {
        store.mcp_mint(&row(i))?;
    }
    for i in 2..=3 {
        assert!(store.mcp_revoke(&row(i).id, 7)?);
    }
    Ok(store)
}

#[test]
fn rejects_invalid_or_ambiguous_records() -> Result<()> {
    let mut store = site()?;
    for field in 0..8 {
        let mut bad = row(9);
        match field {
            0 => bad.id = "gateway".into(),
            1 => bad.id = row(2).id,
            2 => bad.token_hash = row(2).token_hash,
            3 => bad.scope = "admin".into(),
            4 => bad.token_hash.clear(),
            5 => bad.token_hash = "X".repeat(64),
            6 => bad.label.clear(),
            _ => bad.label = "🐟".repeat(33),
        }
        assert!(store.mcp_mint(&bad).is_err());
    }
    assert_eq!(store.mcp_list()?.len(), 3);
    Ok(())
}

#[test]
fn a_store_without_the_family_authenticates_nobody() -> Result<()> {
    let store = empty()?;
    assert!(store.mcp_identify(&row(1).token_hash).is_err());

    // The rows without the record that the family started, and a newer schema.
    for broken in [
        "DELETE FROM migrations WHERE area='mcp_tokens'",
        "INSERT INTO migrations(area,version) VALUES('mcp_tokens',2)",
    ] {
        let mut store = site()?;
        store.0.execute(broken, [])?;
        assert!(store.mcp_identify(&row(1).token_hash).is_err());
        assert!(store.mcp_list().is_err());
        assert!(store.mcp_mint(&row(9)).is_err());
        assert!(store.mcp_revoke(&row(1).id, 1).is_err());
        assert!(store.mcp_stamp(&row(1).id, 1).is_err());
        assert!(store.mcp_revoked().is_err());
    }
    Ok(())
}

#[test]
fn the_store_identifies_mints_revokes_and_stamps() -> Result<()> {
    let mut store = site()?;
    let who = store
        .mcp_identify(&row(1).token_hash)?
        .expect("live write row");
    assert_eq!(
        (who.id.as_str(), who.scope.as_str()),
        (row(1).id.as_str(), "write")
    );
    // Revoked rows are refused.
    assert!(store.mcp_identify(&row(2).token_hash)?.is_none());
    assert!(store.mcp_identify(&"f".repeat(64))?.is_none());
    assert!(store.mcp_identify("not hex")?.is_none());

    let mut minted = row(9);
    minted.created_at += 100;
    store.mcp_mint(&minted)?;
    assert!(
        store.mcp_mint(&minted).is_err(),
        "an id or digest is minted once"
    );
    let mut used = row(10);
    used.last_used_at = Some(1);
    assert!(store.mcp_mint(&used).is_err());
    let listed: Vec<String> = store.mcp_list()?.into_iter().map(|t| t.id).collect();
    assert_eq!(listed[0], minted.id, "newest first");
    assert_eq!(listed.len(), 4);

    store.mcp_stamp(&minted.id, 7)?;
    assert!(store.mcp_revoke(&minted.id, 8)?);
    assert!(!store.mcp_revoke(&row(11).id, 8)?);
    assert!(store.mcp_identify(&minted.token_hash)?.is_none());
    store.mcp_stamp(&minted.id, 9)?;
    let back = store
        .mcp_list()?
        .into_iter()
        .find(|t| t.id == minted.id)
        .unwrap();
    assert_eq!((back.last_used_at, back.revoked_at), (Some(7), Some(8)));
    let mut revoked = store.mcp_revoked()?;
    revoked.sort();
    assert_eq!(revoked, vec![row(2).id, row(3).id, minted.id.clone()]);

    Ok(())
}

#[cfg(unix)]
#[test]
fn a_restored_store_cannot_bring_a_revoked_token_back() -> Result<()> {
    let mut bytes = [0u8; 8];
    std::io::Read::read_exact(&mut std::fs::File::open("/dev/urandom")?, &mut bytes)?;
    let dir = std::env::temp_dir().join(format!("mcp-restore-{:016x}", u64::from_le_bytes(bytes)));
    std::fs::create_dir(&dir)?;
    let dir = dir.canonicalize()?;
    let witness_file = dir.join("revoked");
    let mut store = site()?;
    witness::seal(&witness_file, store.mcp_revoked()?)?;
    // A snapshot taken now still holds row 1 live.
    let snapshot = dir.join("snapshot.sqlite");
    store
        .0
        .execute("VACUUM INTO ?", [snapshot.to_str().unwrap()])?;
    witness::add(&witness_file, &row(1).id)?;
    assert!(store.mcp_revoke(&row(1).id, 50)?);
    // Restore the snapshot: the store says live, the witness says revoked.
    let restored = Store(Connection::open(&snapshot)?);
    let who = restored
        .mcp_identify(&row(1).token_hash)?
        .expect("live in the snapshot");
    assert!(
        witness::read(&witness_file)?.contains(&who.id),
        "the door refuses it"
    );
    // Resealing from the restored store keeps the revocation.
    witness::seal(&witness_file, restored.mcp_revoked()?)?;
    assert!(witness::read(&witness_file)?.contains(&row(1).id));
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}
