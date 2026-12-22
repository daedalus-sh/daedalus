//! The door to the deploy ledger (daedalus-deploy `ledger`), in the
//! controller's store (`DAEDALUS_CONTROLLER_STORE`). Every deploy read the
//! web front answers comes from it. A new store starts with an empty ledger.
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use anyhow::Result;
use daedalus_deploy::projection;

/// Nothing runs beside the door; kept so the controller's lifetime reads
/// the same as its other owners'. Held by the controller, never read.
#[allow(dead_code)]
pub(super) struct Held;

/// Open the door on the controller's store, which `daedalus_store::Store::open`
/// must have opened (validated, or created) first. A store with no ledger
/// starts an empty one.
pub(super) fn start(store_ready: bool) -> Held {
    let Some(store) = std::env::var_os("DAEDALUS_CONTROLLER_STORE")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
    else {
        return Held;
    };
    if !store_ready {
        tracing::warn!("deploy reads configured, but the controller store is unavailable");
        return Held;
    }
    match daedalus_deploy::ledger::Ledger::begin_owned(&store) {
        Ok(true) => tracing::info!("deploy ledger started"),
        Ok(false) => {}
        Err(error) => {
            tracing::error!(error = format!("{error:#}"), "deploy ledger start");
            return Held;
        }
    }
    let _ = DOOR.set(Arc::new(Door { store }));
    Held
}

/// The web front's door to the ledger (web/deploy.rs).
pub(super) struct Door {
    store: PathBuf,
}

static DOOR: OnceLock<Arc<Door>> = OnceLock::new();

#[cfg(all(test, unix))]
pub(super) fn fixture_door(store: PathBuf) {
    assert!(DOOR.set(Arc::new(Door { store })).is_ok());
}

/// The door, when the store opened.
pub(super) fn door() -> Option<Arc<Door>> {
    DOOR.get().cloned()
}

impl Door {
    /// The ledger is the source: there is nothing to catch up with, so this
    /// answers at once. Kept for the reads that once waited on the follower.
    pub(super) fn catch_up(&self, _within: Duration) -> bool {
        true
    }

    /// The ledger as the crate's records.
    pub(super) fn copy(&self) -> Result<Option<projection::Copy>> {
        daedalus_deploy::ledger::Ledger::owned_snapshot(&self.store).map(Some)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_store_starts_an_empty_ledger_once() {
        let dir = std::env::temp_dir().join(format!("deploy-begin-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = dir.join("core.sqlite");
        let _ = std::fs::remove_file(&store);
        let door = Door {
            store: store.clone(),
        };
        assert!(door.copy().is_err());
        daedalus_store::Store::open(&store).unwrap();
        assert!(door.copy().is_err());
        assert!(daedalus_deploy::ledger::Ledger::begin_owned(&store).unwrap());
        assert!(!daedalus_deploy::ledger::Ledger::begin_owned(&store).unwrap());
        assert!(door.copy().unwrap().unwrap().apps.is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
