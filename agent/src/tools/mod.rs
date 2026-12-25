//! The tools of the home's list on this computer, and the copies of them that
//! are here already (the crate daedalus-tools has the files, the finding and
//! the putting in place; no word about any one tool is in this module).
//!
//! **Who does it.** The person's own session (session.rs), never the service:
//! a tool is a program that runs with their rights, in their folders. The
//! `Keeper` thread (keep.rs) says every few seconds how it stands and hears
//! what is wanted, through the local socket's `tools.report`.
//!
//! **What the home can make it do.** Name a tool this agent has a file for and
//! a version its maker publishes, or ask that a copy found here be updated by
//! the installer that brought it. No address and no command comes from the
//! home, and a fingerprint of its own is refused: the maker is asked first,
//! at the address in the tool's file.
//!
//! **A computer with NixOS** has its tools from its own configuration
//! (nix/platform/tools/): there this only looks.

mod hands;
mod keep;

pub use hands::{ask, installed_by, Web};
pub use keep::{Door, Keeper, Net, Setup};

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::link::wire::{Policy, ToolUpdateParams, WantedTool};
use crate::util::{write_atomic, Access, LockExt};

/// How the tools stand here, as the keeper last said.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ToolsReport {
    /// This computer's name in a tool's file (`mac-arm64`); None for one no
    /// tool is built for.
    pub system: Option<String>,
    /// Its own configuration puts the tools there (NixOS), not the agent.
    pub nix: bool,
    pub tools: Vec<ToolState>,
    /// What became of the last updates asked for, the newest last.
    pub updates: Vec<ToolUpdated>,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ToolState {
    pub id: String,
    pub name: String,
    /// What Daedalus put here.
    pub ours: Option<ToolOurs>,
    /// Every other copy, the first one found first.
    pub copies: Vec<ToolCopy>,
    /// The file a person picked, when it is not there any more.
    pub picked_gone: Option<String>,
    /// What is being done now ("Downloading 2.1.358").
    pub doing: Option<String>,
    /// Why the version the list wants is not here; it is tried again.
    pub problem: Option<String>,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolOurs {
    pub version: String,
    /// The one before, still here to go back to.
    #[serde(default)]
    pub before: Option<String>,
}

/// A copy Daedalus did not put here.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ToolCopy {
    pub path: String,
    /// None: it did not answer.
    pub version: Option<String>,
    /// Which installer brought it: `nix`, `homebrew`, `npm`, `winget`,
    /// `maker`, `app` (updates itself) or `unknown`.
    pub how: String,
    /// Whether that installer can be asked to update it.
    pub update: bool,
    /// A person picked this file.
    pub picked: bool,
}

/// One update by an installer, done.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ToolUpdated {
    pub request: String,
    pub tool: String,
    pub path: String,
    pub ok: bool,
    /// The version before and after; the same when nothing was newer.
    pub from: Option<String>,
    pub to: Option<String>,
    /// The last thing the installer said.
    pub said: String,
    pub at: String,
}

/// What the service answers the keeper.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ToolsAnswer {
    /// `Policy::tools`, as this machine takes it.
    pub wanted: Option<Vec<WantedTool>>,
    /// Updates asked for, each handed out once.
    pub updates: Vec<ToolUpdateParams>,
}

/// A report older than this means that no session runs: the page says so.
const FRESH: Duration = Duration::from_secs(180);
/// Updates waiting for the session, at most.
const MAX_WAITING: usize = 8;

/// The service's half: the last report, and what waits for the keeper.
#[derive(Default)]
pub struct ToolsHub(Mutex<Live>);

#[derive(Default)]
struct Live {
    report: Option<(ToolsReport, Instant)>,
    updates: Vec<ToolUpdateParams>,
    /// The home's own lines, on the home.
    here: Option<Vec<WantedTool>>,
}

impl ToolsHub {
    pub fn take_report(&self, r: ToolsReport, policy: &Policy) -> ToolsAnswer {
        let mut l = self.0.lock_ok();
        l.report = Some((r, Instant::now()));
        ToolsAnswer {
            wanted: policy.tools.clone().or_else(|| l.here.clone()),
            updates: std::mem::take(&mut l.updates),
        }
    }

    pub fn report(&self) -> Option<ToolsReport> {
        let l = self.0.lock_ok();
        let fresh = l.report.as_ref().filter(|(_, at)| at.elapsed() < FRESH);
        fresh.map(|(r, _)| r.clone())
    }

    /// The home's own lines of its list.
    pub fn set_here(&self, wanted: Option<Vec<WantedTool>>) {
        self.0.lock_ok().here = wanted;
    }

    /// Ask that a copy be updated by its installer. Only one this computer
    /// reported with a button.
    pub fn update(&self, ask: ToolUpdateParams) -> Result<(), String> {
        let Some(report) = self.report() else {
            return Err("nobody is signed in on this computer, so nothing can be updated".into());
        };
        let copy = (report.tools.iter())
            .find(|t| t.id == ask.tool)
            .and_then(|t| t.copies.iter().find(|c| c.path == ask.path))
            .ok_or("this copy is not on this computer any more")?;
        if !copy.update {
            return Err("it was installed outside Daedalus, which cannot update it".into());
        }
        let mut l = self.0.lock_ok();
        if l.updates.len() >= MAX_WAITING {
            return Err("this computer has updates waiting that it has not taken".into());
        }
        l.updates.push(ask);
        Ok(())
    }
}

/// Where a person's tools and their picks are kept.
pub fn root() -> PathBuf {
    crate::core::paths::user_state_dir().join("tools")
}

const PICKED: &str = "picked.json";

/// The files a person picked, by tool.
pub fn picked(root: &Path) -> BTreeMap<String, PathBuf> {
    std::fs::read(root.join(PICKED))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// A person says which file a tool is on this computer, or None to forget it.
/// Only said at the computer: the file is run to ask its version.
pub fn pick(root: &Path, tool: &str, file: Option<&Path>) -> Result<(), String> {
    if daedalus_tools::find(tool).is_none() {
        return Err(format!("Daedalus has no file for {tool:?}"));
    }
    let mut all = picked(root);
    match file {
        None => {
            all.remove(tool);
        }
        Some(f) if !f.is_absolute() || !f.is_file() => {
            return Err(format!("{} is not a file", f.display()));
        }
        Some(f) => {
            all.insert(tool.into(), f.into());
        }
    }
    let text = serde_json::to_vec_pretty(&all).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(root)
        .and_then(|()| write_atomic(&root.join(PICKED), &text, Access::Private))
        .map_err(|e| format!("not written down: {e}"))
}

#[cfg(test)]
mod tests;
