use super::*;
use bindings::LegacyPeer;
use serde_json::json;
use std::{fs, os::unix::fs::DirBuilderExt};

const ID: &str = "0123456789abcdef";
fn fixture() -> Snapshot {
    let data = json!({
        "node_tokens":[{"node_id":ID,"token_hash":"1".repeat(64),"created_at":1234567,"last_used_at":null}],
        "node_tunnels":[{"node_id":ID,"client_id":1,"address":"192.0.2.1","created_at":1}]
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
fn withdrawal_needs_the_witness_and_the_exact_peer() -> Result<()> {
    let dir = std::env::temp_dir()
        .canonicalize()?
        .join(format!("legacy-{}", std::process::id()));
    fs::DirBuilder::new().mode(0o700).create(&dir)?;
    let witness = dir.join("witness");
    fs::DirBuilder::new().mode(0o700).create(&witness)?;
    let mut s = Store::open(&dir.join("test.db"))?;
    let f = "epoch";
    let image = json!({"id":ID,"public_key":"11".repeat(32),"state":"approved","hostname":"phone","os":"ios"});
    s.stage_machines(&[image.as_object().unwrap().clone()])?;
    s.stage_enrollment(f, &fixture())?;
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
    assert!(s.withdrawn_tunnels(f)?.is_empty());
    drop(s);
    let _ = fs::remove_dir_all(dir);
    Ok(())
}
