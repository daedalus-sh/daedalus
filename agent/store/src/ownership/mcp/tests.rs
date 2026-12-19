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
