//! Only run from registry-writer.sh. The isolated database starts empty.
use anyhow::{ensure, Result};
use daedalus_deploy::ledger::Ledger;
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
    ensure!(Ledger::begin_owned(&path)?, "expected a new ledger");
    Ok(())
}
