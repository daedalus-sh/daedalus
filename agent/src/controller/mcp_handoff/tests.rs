//! The review fingerprint, the wire to Postgres, and (with a disposable
//! cluster, `agent/test-mcp-token-handoff.sh`) the whole round trip.
use super::postgres::{parse, plan, valid_epoch};
use super::*;

fn token(i: u32, scope: &str, revoked: Option<i64>) -> Token {
    Token {
        id: format!("00000000-0000-4000-8000-{i:012}"),
        label: format!("label {i}"),
        scope: scope.into(),
        token_hash: hex::encode(Sha256::digest(format!("dmcp_{i}"))),
        created_at: 1_797_636_672_258_123 + i64::from(i),
        last_used_at: None,
        revoked_at: revoked,
    }
}

#[test]
fn the_review_names_rows_not_secrets_and_ignores_order() {
    let a = [token(1, "write", None), token(2, "read", Some(9))];
    let b = [token(2, "read", Some(9)), token(1, "write", None)];
    assert_eq!(review("attempt", &a), review("attempt", &b));
    assert_ne!(review("attempt", &a), review("other", &a));
    let mut c = [token(1, "write", None), token(2, "read", None)];
    assert_ne!(
        review("attempt", &a),
        review("attempt", &c),
        "a revocation shows"
    );
    c[1].revoked_at = Some(9);
    c[1].token_hash = "f".repeat(64);
    c[1].label = "renamed".into();
    assert_eq!(
        review("attempt", &a),
        review("attempt", &c),
        "digests and labels do not"
    );
    assert_eq!(revoked(&a), vec![a[1].id.clone()]);
}

#[test]
fn the_wire_carries_rows_whole_and_nothing_sql_can_read() {
    let mut rows = vec![token(1, "write", None), token(2, "read", Some(5))];
    rows[0].label = "it's $$ a \\ label\n".into();
    rows[0].last_used_at = Some(7);
    let wire = plan(&rows).unwrap();
    assert!(wire
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"+/=".contains(&b)));
    use base64::{engine::general_purpose::STANDARD, Engine};
    let back = parse(&STANDARD.decode(wire).unwrap()).unwrap();
    assert_eq!(checkpoint(&back).unwrap(), checkpoint(&rows).unwrap());
    assert!(parse(br#"[{"id":"x","label":"","scope":"read","token_hash":"","created_at":1,"last_used_at":null,"revoked_at":null,"extra":1}]"#).is_err());
    assert!(valid_epoch("mcp-6.9.4".replace('.', "-").as_str()));
    assert!(!valid_epoch("a'b") && !valid_epoch(""));
}

/// The round trip against `0037_mcp_token_handoff.sql` on a private
/// cluster: enroll, stage, activate, the store mints and revokes, return.
#[test]
#[ignore = "requires the disposable cluster in agent/test-mcp-token-handoff.sh"]
fn disposable_postgres_handoff() -> Result<()> {
    let dir = path("DAEDALUS_FIXTURE_DIR")?;
    let psql = path("DAEDALUS_FIXTURE_PSQL")?;
    let pass = dir.join("pgpass");
    std::fs::write(&pass, "")?;
    let dsn = format!("host={} dbname=postgres", dir.display());
    let epoch = "mcp-fixture";
    let witness_file = dir.join("witness");
    let mut store = Store::open(&dir.join("store.db"))?;
    let connect = || Postgres::open(&psql, &dsn, &pass, epoch);
    let mut h = Handoff {
        db: connect()?,
        store: &mut store,
        witness: &witness_file,
        epoch,
    };
    h.enroll()?;
    h.enroll()?;
    // A stage aborted, then staged again: nothing is lost.
    h.stage()?;
    h.abort()?;
    let (attempt, rows) = h.stage()?;
    assert_eq!(rows.len(), 2);
    let (_, again) = h.stage()?;
    assert_eq!(
        checkpoint(&again)?,
        checkpoint(&rows)?,
        "a second stage is the same"
    );
    assert!(h.activate("not the review").is_err());
    h.activate(&review(&attempt, &rows))?;
    h.activate(&review(&attempt, &rows))?;
    assert_eq!(h.db.state()?, "rust");
    // The revoked row is in the witness.
    assert!(witness::read(&witness_file)?
        .contains(&rows.iter().find(|r| r.revoked_at.is_some()).unwrap().id));

    // Rust holds them: mint one, revoke the live one.
    let o = h.owner()?;
    let f = h.fence(&o);
    let who = h
        .store
        .mcp_identify(f, &hex::encode(Sha256::digest("dmcp_fixture_live")))?
        .expect("the live row");
    let minted = token(7, "write", None);
    h.store.mcp_mint(f, &minted)?;
    h.store.mcp_stamp(f, &minted.id, 1_797_636_672_999_999)?;
    assert!(h.store.mcp_revoke(f, &who.id, 1_797_636_673_000_001)?);

    h.hand_back()?;
    h.hand_back()?;
    assert_eq!(h.db.state()?, "legacy");
    let o = h.owner()?;
    assert_eq!((o.executor, o.paused), (Executor::Legacy, false));
    Ok(())
}
