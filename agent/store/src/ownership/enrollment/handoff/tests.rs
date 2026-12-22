use super::*;
use bindings::LegacyPeer;
use serde_json::json;
use std::{fs, os::unix::fs::DirBuilderExt};

const ID: &str = "0123456789abcdef";
fn fixture() -> Snapshot {
    let data = json!({
        "node_tokens":[{"node_id":ID,"token_hash":"1".repeat(64),"created_at":1234567,"last_used_at":null}],
        "node_tunnels":[{"node_id":ID,"client_id":1,"address":"192.0.2.1","created_at":1}],
        "node_pair_tickets":[{"ticket_hash":"2".repeat(64),"client_id":2,"address":"192.0.2.2","created_by":"owner","expires_at":20,"spent_at":null,"created_at":1}],
        "enroll_codes":[{"code_hash":"3".repeat(64),"node_id":ID,"client_id":1,"challenge":"a".repeat(43),"controller_pin":"fixture","controller_address":"example.invalid","expires_at":30,"created_at":2}]
    });
    Snapshot::parse(&serde_json::to_vec(&data).unwrap()).unwrap()
}
fn peer() -> LegacyPeer {
    LegacyPeer {
        node_id: ID.into(),
        identity: [17; 32],
        client_id: 1,
        address: "192.0.2.1".parse().unwrap(),
        peer: [8; 32],
    }
}

#[test]
fn retry_every_paused_import_boundary() -> Result<()> {
    let legacy = Fence {
        family: FAMILY,
        executor: Executor::Legacy,
        generation: 1,
        epoch: "epoch",
    };
    for through in 0..5 {
        let db = Connection::open_in_memory()?;
        db.execute_batch(
            "CREATE TABLE migrations(area TEXT,version INTEGER,PRIMARY KEY(area,version))",
        )?;
        let mut store = Store(db);
        let hash = fixture().checkpoint()?;
        if through >= 1 {
            store.enroll_family(legacy)?;
        }
        if through >= 2 {
            store.pause(legacy)?;
        }
        if through >= 3 {
            store.import_enrollment(legacy, &fixture(), &hash)?;
        }
        if through >= 4 {
            store.transfer(legacy, Executor::Rust, &hash, &hash)?;
        }
        let mut bad = fixture();
        bad.node_tokens[0].last_used_at = Some(4);
        assert!(store.stage_enrollment("epoch", &bad, &fixture()).is_err());
        let f = store.stage_enrollment("epoch", &fixture(), &fixture())?;
        assert!(store
            .stage_enrollment("stale", &fixture(), &fixture())
            .is_err());
        assert!(store.stage_enrollment("epoch", &bad, &bad).is_err());
        assert_eq!(store.stage_enrollment("epoch", &fixture(), &fixture())?, f);
        store.resume(f, &hash)?;
        assert!(store
            .stage_enrollment("epoch", &fixture(), &fixture())
            .is_err());
    }
    Ok(())
}

#[test]
fn return_requires_witnessed_withdrawal_provider_observation_and_fresh_comparison() -> Result<()> {
    let dir = std::env::temp_dir()
        .canonicalize()?
        .join(format!("legacy-{}", std::process::id()));
    fs::DirBuilder::new().mode(0o700).create(&dir)?;
    let witness = dir.join("witness");
    fs::DirBuilder::new().mode(0o700).create(&witness)?;
    let mut s = Store::open(&dir.join("test.db"))?;
    s.people_enable()?;
    let m = Fence {
        family: machines::FAMILY,
        executor: Executor::Legacy,
        generation: 1,
        epoch: "machines",
    };
    s.enroll_family(m)?;
    s.pause(m)?;
    let image = json!({"id":ID,"public_key":"11".repeat(32),"state":"approved","hostname":"phone","os":"ios"});
    let hash = s.import_machines(m, &[image.as_object().unwrap().clone()])?;
    let m = s.transfer(m, Executor::Rust, &hash, &hash)?;
    s.resume(m, &hash)?;
    let f = s.stage_enrollment("epoch", &fixture(), &fixture())?;
    s.resume(f, &fixture().checkpoint()?)?;
    s.enable_invitations(f)?;
    s.initialize_enrollment_witness(&witness, f)?;
    s.witnessed_enrollment(&witness, f, |s| {
        let mut replaced = peer();
        replaced.peer = [9; 32];
        assert!(s.bind_legacy_peers(f, &[peer()], &[replaced]).is_err());
        let mut other = peer();
        other.identity = [9; 32];
        assert!(s.bind_legacy_peers(f, &[other], &[peer()]).is_err());
        s.bind_legacy_peers(f, &[peer()], &[peer()])?;
        assert!(s.bind_legacy_peers(f, &[peer()], &[peer()]).is_err());
        assert!(s.preserved_phone(f, ID, &"1".repeat(64))?);
        assert!(!s.preserved_phone(f, ID, &"4".repeat(64))?);
        let machine = s
            .preserved_machine(f, &"1".repeat(64))?
            .context("no machine")?;
        assert_eq!(machine["hostname"], "phone");
        assert!(s.preserved_machine(f, &"4".repeat(64))?.is_none());
        assert!(s.withdrawn_tunnels(f)?.is_empty());
        s.take_enrollment_code(f, &"3".repeat(64))?
            .context("code missing")?;
        s.take_pair_ticket(f, &"2".repeat(64), 7)?
            .context("ticket missing")?;
        s.0.execute(
            "UPDATE machines SET image=json_set(image,'$.state','revoked')",
            [],
        )?;
        s.0.execute(
            "UPDATE machines SET image=json_set(image,'$.state','approved')",
            [],
        )?;
        assert!(!s.preserved_phone(f, ID, &"1".repeat(64))?);
        assert!(s.preserved_machine(f, &"1".repeat(64))?.is_none());
        Ok(())
    })?;
    assert!(s.pause_enrollment_for_return(&witness, f).is_err());
    s.witnessed_enrollment(&witness, f, |s| {
        let mut t = s
            .withdrawn_tunnels(f)?
            .pop()
            .context("missing withdrawal")?;
        t.binding.peer = [9; 32];
        assert!(s.acknowledge_tunnel_removal(f, &t).is_err());
        t.binding.peer = peer().peer;
        s.acknowledge_tunnel_removal(f, &t)
    })?;
    let before = fs::read(witness.join("current"))?;
    s.pause_enrollment_for_return(&witness, f)?;
    assert!(s.with_current_sessions(&witness, f, |_| Ok(())).is_err());
    let after = fs::read(witness.join("current"))?;
    fs::write(witness.join("current"), before)?;
    assert!(s.enrollment_return_plan(&witness, f, fixture()).is_err());
    fs::write(witness.join("current"), after)?;
    let plan = s.enrollment_return_plan(&witness, f, fixture())?;
    assert_eq!(plan.remove_codes, [1]);
    assert_eq!(plan.spent, [(2, "7".into())]);
    assert_eq!(plan.remove_tokens, [ID]);
    assert_eq!(plan.remove_tunnels, [ID]);
    assert!(s.finish_enrollment_return(&witness, f, &fixture()).is_err());
    let mut current = fixture();
    current.node_tokens.clear();
    current.node_tunnels.clear();
    current.enroll_codes.clear();
    current.node_pair_tickets[0].spent_at = Some(7);
    let target = s.finish_enrollment_return(&witness, f, &current)?;
    assert_eq!(target.executor, Executor::Legacy);
    assert_eq!(target.generation, 3);
    assert!(!s.has_enrollment_witness()?);
    assert!(s.stage_enrollment("epoch", &fixture(), &fixture()).is_err());
    drop(s);
    fs::remove_dir_all(dir)?;
    Ok(())
}
