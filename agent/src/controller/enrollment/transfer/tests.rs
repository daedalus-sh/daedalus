//! The test launcher creates a private cluster without a TCP listener.
use super::*;
use daedalus_store::ownership::{enrollment, machines};
use std::os::unix::fs::DirBuilderExt;

fn peers(s: &Store, f: Fence) -> Result<Vec<LegacyPeer>> {
    Ok(s.legacy_inventory(f)?
        .into_iter()
        .map(|c| LegacyPeer {
            node_id: c.node_id,
            identity: c.identity,
            client_id: c.client_id,
            address: c.address,
            peer: [8; 32],
        })
        .collect())
}

#[test]
#[ignore = "requires the disposable cluster in agent/test-enrollment-transfer.sh"]
fn disposable_postgres_transfer() -> Result<()> {
    let dir = path("DAEDALUS_FIXTURE_DIR")?;
    let witness = dir.join("witness");
    std::fs::DirBuilder::new().mode(0o700).create(&witness)?;
    let mut store = Store::open(&dir.join("store.db"))?;
    store.people_enable()?;
    let m = Fence {
        family: machines::FAMILY,
        epoch: "machines",
        generation: 1,
        executor: Executor::Legacy,
    };
    store.enroll_family(m)?;
    store.pause(m)?;
    let image = serde_json::json!({"id":"0123456789abcdef","public_key":"11".repeat(32),"state":"approved","os":"ios","hostname":"fixture"});
    let hash = store.import_machines(m, &[image.as_object().unwrap().clone()])?;
    let m = store.transfer(m, Executor::Rust, &hash, &hash)?;
    store.resume(m, &hash)?;
    let connect = || {
        Postgres::open(
            &path("DAEDALUS_FIXTURE_PSQL")?,
            &format!("host={} user=transfer dbname=postgres", dir.display()),
            Path::new("/dev/null"),
            "fixture",
        )
    };
    let f = Fence {
        family: enrollment::FAMILY,
        epoch: "fixture",
        generation: 2,
        executor: Executor::Rust,
    };
    let mut t = Transfer {
        store: &mut store,
        witness: &witness,
        db: connect()?,
        fence: f,
    };
    // Crash after a successful database pause, before the trial read.
    t.db.pause()?;
    t.db = connect()?;
    t.abort()?;
    assert_eq!(t.db.state()?, "legacy");
    let trial = t.stage()?;
    let old = fingerprint(&t.db.attempt()?, &peers(&trial, f)?);
    assert!(t.activate("wrong", peers).is_err());
    assert_eq!(t.db.state()?, "paused");
    t.abort()?;
    assert!(!t.store.has_enrollment_witness()?);
    assert_eq!(t.db.state()?, "legacy");
    let trial = t.stage()?;
    assert!(t.activate(&old, peers).is_err());
    let expected = fingerprint(&t.db.attempt()?, &peers(&trial, f)?);
    t.activate(&expected, peers)?;
    t.activate(&expected, peers)?;
    assert_eq!(t.db.state()?, "rust");
    assert!(t.abort().is_err());
    t.store.witnessed_enrollment(&witness, f, |s| {
        ensure!(s.take_enrollment_code(f, &"3".repeat(64))?.is_some());
        ensure!(s
            .take_pair_ticket(f, &"2".repeat(64), 1797636672258123)?
            .is_some());
        Ok(())
    })?;
    t.store.pause_enrollment_for_return(&witness, f)?;
    let plan = t
        .store
        .enrollment_return_plan(&witness, f, t.db.snapshot("rust")?)?;
    t.db.reconcile(&plan)?;
    assert!(t.db.snapshot("returning")?.counts() == [1, 1, 1, 0]);
    t.db = connect()?;
    assert!(t.db.snapshot("rust")?.counts() == [1, 1, 1, 1]);
    t.hand_back()?;
    assert_eq!(t.db.state()?, "returned");
    assert!(t.stage().is_err());
    Ok(())
}
