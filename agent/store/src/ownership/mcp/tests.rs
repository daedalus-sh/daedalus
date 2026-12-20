use super::*;

const LEGACY: Fence = Fence {
    family: FAMILY,
    epoch: "outside",
    executor: Executor::Legacy,
    generation: 1,
};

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

fn rows() -> Vec<Token> {
    let mut rows = vec![row(1), row(2), row(3)];
    rows[0].last_used_at = Some(rows[0].created_at + 5);
    rows[1].revoked_at = Some(rows[1].created_at + 7);
    rows[2].revoked_at = Some(rows[2].created_at + 11);
    rows
}

fn memory() -> Result<Store> {
    let mut store = Store(Connection::open_in_memory()?);
    store.0.execute_batch(
        "CREATE TABLE migrations(area TEXT,version INTEGER,PRIMARY KEY(area,version))",
    )?;
    store.enroll_family(LEGACY)?;
    store.pause(LEGACY)?;
    Ok(store)
}

#[test]
fn order_independent_trial_covers_every_column() -> Result<()> {
    let mut reversed = rows();
    reversed.reverse();
    trial(&rows(), &reversed)?;
    trial(&[], &[])?;
    for field in 0..7 {
        let mut changed = rows();
        let t = &mut changed[0];
        match field {
            0 => t.id = row(4).id,
            1 => t.label.push('!'),
            2 => t.scope = "read".into(),
            3 => t.token_hash = row(4).token_hash,
            4 => t.created_at += 1,
            5 => t.last_used_at = None,
            _ => t.revoked_at = Some(0),
        }
        assert!(trial(&rows(), &changed).is_err());
    }
    Ok(())
}

#[test]
fn rejects_invalid_or_ambiguous_legacy_records() {
    for field in 0..8 {
        let mut invalid = rows();
        let t = &mut invalid[0];
        match field {
            0 => t.id = "gateway".into(),
            1 => t.id = row(2).id,
            2 => t.token_hash = row(2).token_hash,
            3 => t.scope = "admin".into(),
            4 => t.token_hash.clear(),
            5 => t.token_hash = "X".repeat(64),
            6 => t.label.clear(),
            _ => t.label = "🐟".repeat(33),
        }
        assert!(checkpoint(&invalid).is_err());
    }
}

#[test]
fn repeated_import_is_atomic_and_cannot_restore_revoked_grants() -> Result<()> {
    let mut store = memory()?;
    let f = LEGACY;
    let mut current = rows();
    store.import_mcp_tokens(f, &current)?;
    store.import_mcp_tokens(f, &current)?;
    current.push(row(4));
    current[0].revoked_at = Some(current[0].created_at + 20);
    current[1].revoked_at = Some(current[1].created_at + 22);
    current[3].last_used_at = Some(current[3].created_at + 23);
    store.import_mcp_tokens(f, &current)?;
    let mut old = rows();
    old.insert(0, row(5));
    assert!(store.import_mcp_tokens(f, &old).is_err());
    store.verify_mcp_tokens(f, &current)?;
    assert!(store.import_mcp_tokens(f, &current[1..]).is_err());
    current[3].scope = "write".into();
    assert!(store.import_mcp_tokens(f, &current).is_err());
    current[3].scope = "read".into();
    current[3].token_hash = row(5).token_hash;
    assert!(store.import_mcp_tokens(f, &current).is_err());
    current[3].token_hash = row(4).token_hash;
    store.verify_mcp_tokens(f, &current)?;
    Ok(())
}

#[test]
fn refuses_incompatible_store_or_unverified_checkpoint() -> Result<()> {
    let mut store = memory()?;
    let f = LEGACY;
    assert!(store.verify_mcp_tokens(f, &[]).is_err());
    let digest = store.import_mcp_tokens(f, &rows())?;
    let other = checkpoint(&[])?;
    assert!(store
        .transfer(f, Executor::Legacy, &other, &digest)
        .is_err());
    let next = store.transfer(f, Executor::Legacy, &other, &other)?;
    assert!(store.verify_mcp_tokens(next, &rows()).is_err());
    store.0.execute(
        "INSERT INTO migrations(area,version) VALUES('mcp_tokens',2)",
        [],
    )?;
    assert!(store.verify_mcp_tokens(next, &rows()).is_err());
    Ok(())
}

#[test]
fn legacy_checkpoint_survives_reopen_and_fences_stale_workers() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("mcp-store-{}", std::process::id()));
    std::fs::create_dir(&dir)?;
    // macOS keeps the temporary directory behind a symlink.
    let dir = dir.canonicalize()?;
    let file = dir.join("store.sqlite");
    let open = || Store::open(&file);
    let mut store = open()?;
    let f = LEGACY;
    assert!(store.mcp_owner(f.epoch)?.is_none());
    store.enroll_family(f)?;
    assert!(store.mcp_owner("earlier").is_err());
    assert!(store.import_mcp_tokens(f, &rows()).is_err());
    store.pause(f)?;
    drop(store);
    let mut store = open()?;
    let owner = store.mcp_owner(f.epoch)?.unwrap();
    assert!(owner.paused && !owner.handed && owner.generation == 1);
    for bad in [
        Fence {
            epoch: "stale",
            ..f
        },
        Fence {
            executor: Executor::Rust,
            ..f
        },
        Fence {
            family: "machines",
            ..f
        },
    ] {
        assert!(store.import_mcp_tokens(bad, &rows()).is_err());
    }
    let replica = store.import_mcp_tokens(f, &rows())?;
    drop(store);
    let mut store = open()?;
    let source = checkpoint(&rows())?;
    store.verify_mcp_tokens(f, &rows())?;
    let next = store.transfer(f, Executor::Legacy, &source, &replica)?;
    drop(store);
    let mut store = open()?;
    let owner = store.mcp_owner(f.epoch)?.unwrap();
    assert!(owner.paused && owner.handed && owner.generation == 2);
    assert!(store.import_mcp_tokens(f, &rows()).is_err());
    assert!(store.import_mcp_tokens(next, &rows()).is_err());
    assert!(store.verify_mcp_tokens(f, &rows()).is_err());
    let sum = store.verify_mcp_tokens(next, &rows())?;
    store.resume(next, &sum)?;
    assert!(!store.mcp_owner(f.epoch)?.unwrap().paused);
    assert!(store.verify_mcp_tokens(next, &rows()).is_err());
    store.pause(next)?;
    store.import_mcp_tokens(next, &rows())?;
    drop(store);
    std::fs::remove_file(file)?;
    std::fs::remove_dir(dir)?;
    Ok(())
}

/// Legacy → Rust exactly as the handoff verb drives it: pause, import the
/// Postgres snapshot, verify a second one, transfer, resume on the store's
/// own checkpoint.
fn handed_to_rust(store: &mut Store, source: &[Token]) -> Result<Fence<'static>> {
    let replica = store.import_mcp_tokens(LEGACY, source)?;
    store.verify_mcp_tokens(LEGACY, source)?;
    let next = store.transfer(LEGACY, Executor::Rust, &checkpoint(source)?, &replica)?;
    assert_eq!(store.mcp_authority(LEGACY.epoch)?, Authority::Paused);
    let own = store.mcp_checkpoint()?;
    store.resume(next, &own)?;
    Ok(next)
}

#[test]
fn rust_authority_identifies_mints_revokes_and_stamps() -> Result<()> {
    let mut store = memory()?;
    assert_eq!(store.mcp_authority(LEGACY.epoch)?, Authority::Paused);
    let f = handed_to_rust(&mut store, &rows())?;
    assert_eq!(store.mcp_authority(LEGACY.epoch)?, Authority::Rust(2));
    assert!(
        store.mcp_authority("other").is_err(),
        "a foreign epoch fails closed"
    );
    // The legacy fence is stale now, for every active call.
    assert!(store.mcp_identify(LEGACY, &row(1).token_hash).is_err());
    assert!(store.mcp_list(LEGACY).is_err());

    let who = store
        .mcp_identify(f, &row(1).token_hash)?
        .expect("live write row");
    assert_eq!(
        (who.id.as_str(), who.scope.as_str()),
        (row(1).id.as_str(), "write")
    );
    // Revoked in Postgres, refused here.
    assert!(store.mcp_identify(f, &row(2).token_hash)?.is_none());
    assert!(store.mcp_identify(f, &"f".repeat(64))?.is_none());
    assert!(store.mcp_identify(f, "not hex")?.is_none());

    let mut minted = row(9);
    minted.created_at += 100;
    store.mcp_mint(f, &minted)?;
    assert!(
        store.mcp_mint(f, &minted).is_err(),
        "an id or digest is minted once"
    );
    let mut used = row(10);
    used.last_used_at = Some(1);
    assert!(store.mcp_mint(f, &used).is_err());
    let listed: Vec<String> = store.mcp_list(f)?.into_iter().map(|t| t.id).collect();
    assert_eq!(listed[0], minted.id, "newest first");
    assert_eq!(listed.len(), 4);

    store.mcp_stamp(f, &minted.id, 7)?;
    assert!(store.mcp_revoke(f, &minted.id, 8)?);
    assert!(!store.mcp_revoke(f, &row(11).id, 8)?);
    assert!(store.mcp_identify(f, &minted.token_hash)?.is_none());
    store.mcp_stamp(f, &minted.id, 9)?;
    let back = store
        .mcp_list(f)?
        .into_iter()
        .find(|t| t.id == minted.id)
        .unwrap();
    assert_eq!((back.last_used_at, back.revoked_at), (Some(7), Some(8)));
    let mut revoked = store.mcp_revoked()?;
    revoked.sort();
    assert_eq!(revoked, vec![row(2).id, row(3).id, minted.id.clone()]);

    // A paused owner answers nothing but the handoff.
    store.pause(f)?;
    assert_eq!(store.mcp_authority(LEGACY.epoch)?, Authority::Paused);
    assert!(store.mcp_identify(f, &row(1).token_hash).is_err());
    assert!(store.mcp_mint(f, &row(12)).is_err());
    assert!(store.mcp_revoke(f, &row(1).id, 1).is_err());
    Ok(())
}

#[test]
fn round_trip_returns_every_row_and_keeps_revocations() -> Result<()> {
    let mut store = memory()?;
    let f = handed_to_rust(&mut store, &rows())?;
    store.mcp_mint(f, &row(9))?;
    store.mcp_revoke(f, &row(1).id, 42)?;
    // Export refuses until paused.
    assert!(store.mcp_export(f).is_err());
    store.pause(f)?;
    let (exported, sum) = store.mcp_export(f)?;
    assert_eq!(exported.len(), 4);
    assert_eq!(checkpoint(&exported)?, sum);
    let back = store.transfer(f, Executor::Legacy, &sum, &sum)?;
    assert_eq!(store.mcp_authority(LEGACY.epoch)?, Authority::Paused);
    // Postgres after reconcile holds the same rows: verify, then resume.
    let mut reconciled = exported;
    reconciled.reverse();
    let verified = store.verify_mcp_tokens(back, &reconciled)?;
    // A Postgres that lost the revocation does not verify.
    assert!(
        store.mcp_export(f).is_err(),
        "the Rust fence is stale after return"
    );
    let mut unrevoked = reconciled;
    for t in unrevoked.iter_mut().filter(|t| t.id == row(1).id) {
        t.revoked_at = None;
    }
    assert!(store.verify_mcp_tokens(back, &unrevoked).is_err());
    store.resume(back, &verified)?;
    assert_eq!(store.mcp_authority(LEGACY.epoch)?, Authority::Legacy);
    assert!(store.mcp_identify(back, &row(9).token_hash).is_err());
    Ok(())
}

#[test]
fn a_restored_store_cannot_bring_a_revoked_token_back() -> Result<()> {
    let mut bytes = [0u8; 8];
    std::io::Read::read_exact(&mut std::fs::File::open("/dev/urandom")?, &mut bytes)?;
    let dir = std::env::temp_dir().join(format!("mcp-restore-{:016x}", u64::from_le_bytes(bytes)));
    std::fs::create_dir(&dir)?;
    let dir = dir.canonicalize()?;
    let witness_file = dir.join("revoked");
    let mut store = memory()?;
    let f = handed_to_rust(&mut store, &rows())?;
    witness::seal(&witness_file, store.mcp_revoked()?)?;
    // A snapshot taken now still holds row 1 live.
    let snapshot = dir.join("snapshot.sqlite");
    store
        .0
        .execute("VACUUM INTO ?", [snapshot.to_str().unwrap()])?;
    witness::add(&witness_file, &row(1).id)?;
    assert!(store.mcp_revoke(f, &row(1).id, 50)?);
    // Restore the snapshot: the store says live, the witness says revoked.
    let restored = Store(Connection::open(&snapshot)?);
    let who = restored
        .mcp_identify(f, &row(1).token_hash)?
        .expect("live in the snapshot");
    assert!(
        witness::read(&witness_file)?.contains(&who.id),
        "the door refuses it"
    );
    // Resealing from the restored store keeps the revocation.
    witness::seal(&witness_file, restored.mcp_revoked()?)?;
    assert!(witness::read(&witness_file)?.contains(&row(1).id));
    std::fs::remove_dir_all(dir)?;
    Ok(())
}
