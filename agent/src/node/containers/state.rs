//! What this machine was asked to run and what the runner made for it, on
//! disk before any of it is done: a power cut finds here what was meant.

use daedalus_plan::document::{Plan, VERSION};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct State {
    /// The plan that runs. None: nothing was ever asked, or it is switched off.
    pub current: Option<Plan>,
    /// The one before it, which `undo` brings back.
    pub previous: Option<Plan>,
    /// The one being applied. Still here at a start: it was interrupted.
    pub next: Option<Plan>,
    /// Every folder made here, by path. Kept when the app goes.
    pub folders: BTreeMap<String, Made>,
    /// The port each `app/run/port` has on a small Linux's own 127.0.0.1, on a
    /// Mac.
    pub ports: BTreeMap<String, u16>,
    /// Images pulled here.
    pub images: BTreeSet<String>,
    /// The images of an app its owner moved to a newer version here, by run,
    /// for as long as what it kept is here: no order takes it back to the one
    /// before, which may not read that any more.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub moved: BTreeMap<String, BTreeMap<String, String>>,
    /// An app being taken away: a cut leaves it here, and it is finished.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub removing: Option<Removing>,
    /// What became of the last thing asked.
    pub last: Option<ContainersLast>,
}

/// An app that leaves, and whether what it kept goes too.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Removing {
    pub app: String,
    pub data: bool,
}

/// A folder the runner made.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Made {
    pub app: String,
    /// The IDs inside the container it belongs to; None until they are set.
    pub owner: Option<(u32, u32)>,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ContainersLast {
    /// Counts what was asked, so a caller finds its own answer.
    pub id: u32,
    pub ok: bool,
    pub said: String,
    /// The app it was about, when it was one's update.
    #[serde(default)]
    pub app: Option<String>,
}

/// The plan of a machine that runs nothing.
pub fn nothing(machine: &str) -> Plan {
    Plan {
        timezone: None,
        version: VERSION,
        machine: machine.into(),
        homes: BTreeMap::new(),
        apps: BTreeMap::new(),
    }
}
