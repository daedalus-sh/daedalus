//! The host's own reading of its disks, pools, datasets, mirrors and timers
//! (`system.json`, nix/stacks/daedalus/host/system-snapshot.sh), typed: what
//! the copies and the verdict are made from. A field the host leaves out is
//! unknown, never zero.
use serde::Deserialize;

const LIMIT: u64 = 4 * 1024 * 1024;

#[derive(Deserialize, Default, Clone, Debug)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct HostFacts {
    pub(super) datasets: Vec<Dataset>,
    pub(super) replication: Vec<Pair>,
    pub(super) disks: Vec<Disk>,
    pub(super) pools: Vec<Pool>,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub(super) struct Dataset {
    pub(super) name: String,
    /// When its newest snapshot was taken.
    pub(super) latest_at: Option<i64>,
}

/// A dataset and the one it is mirrored to.
#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub(super) struct Pair {
    pub(super) source: String,
    pub(super) target: String,
    pub(super) target_at: Option<i64>,
}

/// A drive, as it judges itself.
#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub(super) struct Disk {
    pub(super) device: String,
    pub(super) passed: Option<bool>,
    pub(super) pending: Option<u64>,
    pub(super) uncorrectable: Option<u64>,
    pub(super) critical_warning: Option<u64>,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub(super) struct Pool {
    pub(super) name: String,
    pub(super) health: String,
    pub(super) capacity_pct: Option<f64>,
    pub(super) scrub: Option<Scrub>,
}
#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub(super) struct Scrub {
    pub(super) errors: Option<u64>,
    pub(super) ended_at: Option<i64>,
}

pub(super) async fn facts() -> Option<HostFacts> {
    let path = std::env::var_os("DAEDALUS_CONTROLLER_HOST_FACTS")?;
    let bytes = super::operations::read_bounded(path.as_ref(), LIMIT).await?;
    serde_json::from_slice(&bytes)
        .inspect_err(|e| tracing::warn!(error = %e, "the host's facts were not understood"))
        .ok()
}
