//! Only run from registry-writer.sh. The isolated database starts empty.
use anyhow::{ensure, Result};
use daedalus_deploy::ledger::owned::transfer;
use daedalus_store::{
    ownership::{Executor, Fence},
    Store,
};
use std::path::PathBuf;

#[test]
#[ignore = "isolated controller created by registry-writer.sh"]
fn create_fixture() -> Result<()> {
    let dir = PathBuf::from(std::env::var("DAEDALUS_TEST_REGISTRY")?);
    ensure!(
        dir.parent() == Some(std::path::Path::new("/tmp"))
            && dir.canonicalize()? == dir
            && dir
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("registry-writer."),
        "expected private test directory"
    );
    let path = dir.join("test.sqlite");
    ensure!(!path.try_exists()?, "expected a fresh test database");
    let mut store = Store::open(&path)?;
    let legacy = Fence {
        family: "deploy",
        epoch: "fixture",
        generation: 1,
        executor: Executor::Legacy,
    };
    store.enroll_family(legacy)?;
    store.pause(legacy)?;
    transfer::prepare(&path, legacy)?;
    rusqlite::Connection::open(&path)?
        .execute_batch("INSERT INTO deploy_origin VALUES(1,zeroblob(16),1,zeroblob(32))")?;
    let owner = store.transfer(legacy, Executor::Rust, &[1; 32], &[1; 32])?;
    store.resume(owner, &[1; 32])?;
    Ok(())
}
