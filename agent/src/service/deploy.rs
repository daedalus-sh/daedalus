//! The door to the deploy ledger the controller owns (waves 6.8.4–6.8.6).
//! The Rust writer is the deploy platform's only owner; its ledger lives in
//! the controller's store (daedalus-deploy `ledger`), and every deploy read
//! the web front answers comes from it, under the writer's fence.
//!
//!   DAEDALUS_DEPLOY_GENERATION        `rust`, the only owner there is
//!   DAEDALUS_DEPLOY_EPOCH             the writer's epoch
//!   DAEDALUS_DEPLOY_WRITER_GENERATION the writer's generation
//!   DAEDALUS_CONTROLLER_STORE         the store the ledger lives in
//!
//! A store that has never held the deploy family (a new host, one that never
//! ran the 6.8.4 transfer) starts under the Rust writer's first generation,
//! with an empty ledger (`Ledger::begin_owned`), the same owner the
//! PostgreSQL gate seeds (nix/stacks/daedalus/assets/deploy-gate.sql). The
//! passive follower of 6.8.2 and the transfer of 6.8.4 went in 6.8.6.
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use anyhow::{bail, Result};
use daedalus_deploy::projection;
use daedalus_store::ownership::{Executor, Fence};

/// Nothing runs beside the door; kept so the controller's lifetime reads
/// the same as its other owners'. Held by the controller, never read.
#[allow(dead_code)]
pub(super) struct Held;

/// Open the door when nix configured the Rust writer. The store must have
/// been opened (validated, or created) by `daedalus_store::Store::open`
/// first. A store with no deploy owner yet starts under the writer's first
/// generation; any later generation must already be the store's owner.
pub(super) fn start(store_ready: bool) -> Held {
    let Some(store) = std::env::var_os("DAEDALUS_CONTROLLER_STORE")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
    else {
        return Held;
    };
    let owner = ReadOwner::configured();
    let ReadOwner::Rust(epoch, generation) = &owner else {
        tracing::error!("deploy reads need the Rust writer: none configured");
        return Held;
    };
    if !store_ready {
        tracing::warn!("deploy reads configured, but the controller store is unavailable");
        return Held;
    }
    if *generation == 1 {
        let fence = fence(epoch, *generation);
        match daedalus_deploy::ledger::Ledger::begin_owned(&store, fence) {
            Ok(true) => tracing::info!("deploy ledger started under the Rust writer"),
            Ok(false) => {}
            Err(error) => {
                tracing::error!(error = format!("{error:#}"), "deploy ledger start");
                return Held;
            }
        }
    }
    let _ = DOOR.set(Arc::new(Door { owner, store }));
    Held
}

fn fence(epoch: &str, generation: i64) -> Fence<'_> {
    Fence {
        family: daedalus_deploy::exporter::FAMILY,
        epoch,
        generation,
        executor: Executor::Rust,
    }
}

/// Who nix says owns the deploy platform: the Rust writer at its epoch and
/// generation, or nothing usable.
#[derive(Debug, PartialEq)]
enum ReadOwner {
    Unavailable,
    Rust(String, i64),
}

impl ReadOwner {
    fn configured() -> Self {
        let read = |key| std::env::var_os(key).map(|v| v.into_string().unwrap_or_default());
        Self::parse(
            read("DAEDALUS_DEPLOY_GENERATION").as_deref(),
            read("DAEDALUS_DEPLOY_EPOCH"),
            read("DAEDALUS_DEPLOY_WRITER_GENERATION").as_deref(),
        )
    }

    fn parse(mode: Option<&str>, epoch: Option<String>, writer: Option<&str>) -> Self {
        let positive = |s: &str| {
            s.parse::<i64>()
                .ok()
                .filter(|v| *v > 0 && v.to_string() == s)
        };
        match (mode, epoch, writer) {
            (Some("rust"), Some(e), Some(g))
                if !e.is_empty() && e.len() <= 256 && !e.chars().any(char::is_control) =>
            {
                positive(g).map_or(Self::Unavailable, |generation| Self::Rust(e, generation))
            }
            _ => Self::Unavailable,
        }
    }
}

/// The web front's door to the ledger (web/deploy.rs).
pub(super) struct Door {
    owner: ReadOwner,
    store: PathBuf,
}

static DOOR: OnceLock<Arc<Door>> = OnceLock::new();

#[cfg(test)]
pub(super) fn fixture_door(store: PathBuf) {
    let door = Arc::new(Door {
        owner: ReadOwner::configured(),
        store,
    });
    assert!(DOOR.set(door).is_ok());
}

/// The door, when nix configured the Rust writer and its store opened.
pub(super) fn door() -> Option<Arc<Door>> {
    DOOR.get().cloned()
}

impl Door {
    /// The ledger is the source: there is nothing to catch up with, so this
    /// answers at once. Kept for the reads that once waited on the follower.
    pub(super) fn catch_up(&self, _within: Duration) -> bool {
        matches!(self.owner, ReadOwner::Rust(..))
    }

    /// The ledger as the crate's records, under the writer's fence.
    pub(super) fn copy(&self) -> Result<Option<projection::Copy>> {
        let ReadOwner::Rust(epoch, generation) = &self.owner else {
            bail!("deploy reads paused");
        };
        daedalus_deploy::ledger::Ledger::owned_snapshot(&self.store, fence(epoch, *generation))
            .map(Some)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_complete_rust_owner_serves() {
        use ReadOwner::*;
        assert_eq!(ReadOwner::parse(None, None, None), Unavailable);
        assert_eq!(ReadOwner::parse(Some("3"), None, None), Unavailable);
        assert_eq!(ReadOwner::parse(Some("paused"), None, None), Unavailable);
        assert_eq!(
            ReadOwner::parse(None, Some("test".into()), Some("2")),
            Unavailable
        );
        for g in [None, Some("0"), Some("+2"), Some("02"), Some("x")] {
            assert_eq!(
                ReadOwner::parse(Some("rust"), Some("test".into()), g),
                Unavailable
            );
        }
        assert_eq!(
            ReadOwner::parse(Some("rust"), Some("test".into()), Some("2")),
            Rust("test".into(), 2)
        );
    }

    #[test]
    fn the_door_serves_only_the_rust_ledger() {
        let door = Door {
            owner: ReadOwner::Rust("e".into(), 2),
            store: PathBuf::from("/none"),
        };
        assert!(door.catch_up(Duration::ZERO));
        // The ledger's fence is checked on open; a missing store fails.
        assert!(door.copy().is_err());
        let paused = Door {
            owner: ReadOwner::Unavailable,
            store: PathBuf::from("/none"),
        };
        assert!(!paused.catch_up(Duration::ZERO));
        assert!(paused.copy().is_err());
    }

    #[test]
    fn a_new_store_starts_under_the_first_generation_once() {
        let dir = std::env::temp_dir().join(format!("deploy-begin-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("core.sqlite");
        let _ = std::fs::remove_file(&path);
        daedalus_store::Store::open(&path).unwrap();
        let first = fence("fresh", 1);
        assert!(daedalus_deploy::ledger::Ledger::begin_owned(&path, first).unwrap());
        assert!(!daedalus_deploy::ledger::Ledger::begin_owned(&path, first).unwrap());
        let copy = daedalus_deploy::ledger::Ledger::owned_snapshot(&path, first).unwrap();
        assert!(copy.apps.is_empty());
        // A later generation never starts a store: it must be handed one.
        assert!(daedalus_deploy::ledger::Ledger::begin_owned(&path, fence("fresh", 2)).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
