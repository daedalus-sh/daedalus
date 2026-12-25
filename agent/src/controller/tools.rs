//! The home's list of tools (`tools.json` of the site, daedalus-tools
//! `list.rs`): followed here, each computer sent its own lines of it, and the
//! page's answer: the list beside what every computer reports.
//!
//! The list is a file of the configuration, written by the update of the tools
//! (daedalus-updates `tools.rs`). While that runs the file may still be taken
//! back, so what was last sent stands until it has ended. No file, or one that
//! does not read, says nothing, and nothing changes on any computer.
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use daedalus_tools::list::{List, Mode, Wanted, HOME};

use crate::api::wire::{HomeTool, HomeTools, ToolComputer, ToolsReach};
use crate::controller::link::Registry;
use crate::core::allow::Entry;
use crate::core::shared::Shared;
use crate::link::wire::{ToolPrint, WantedTool};
use crate::util::Shutdown;

const EVERY: Duration = Duration::from_secs(3);
const MAX: u64 = 1 << 20;

/// One computer's line, as it is sent.
fn line(w: Wanted) -> WantedTool {
    WantedTool {
        tool: w.tool,
        version: w.release.version,
        builds: (w.release.builds.into_iter())
            .map(|(system, p)| {
                let print = ToolPrint {
                    sha256: p.sha256,
                    size: p.size,
                };
                (system, print)
            })
            .collect(),
        take_over: w.mode == Mode::TakeOver,
    }
}

pub fn lines(list: &List, computer: &str) -> Vec<WantedTool> {
    list.of(computer).into_iter().map(line).collect()
}

/// Where the list is.
pub fn file() -> Option<PathBuf> {
    std::env::var_os("DAEDALUS_CONTROLLER_SITE")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .map(|p| p.join("tools.json"))
}

/// The list as it is written; None where there is none yet.
pub fn read(file: &Path) -> Result<Option<List>, String> {
    match std::fs::metadata(file) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.to_string()),
        Ok(m) if m.len() > MAX => return Err("tools.json is too large".into()),
        Ok(_) => {}
    }
    let text = std::fs::read(file).map_err(|e| e.to_string())?;
    List::read(&text).map(Some)
}

/// Whether the update of the tools is under way.
fn moving(verbs: Option<&Path>) -> bool {
    let Some(dir) = verbs else { return false };
    std::fs::read(dir.join("tools-update-status.json"))
        .ok()
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
        .is_some_and(|s| s["state"] == "running")
}

/// Hands the list to whom it is about, each time it changed.
pub fn follow(file: &Path, verbs: Option<&Path>, shared: &Shared, stop: &Shutdown) {
    let mut wrong = None;
    loop {
        look(file, verbs, shared, &mut wrong);
        if stop.wait(EVERY) {
            return;
        }
    }
}

pub(super) fn look(file: &Path, verbs: Option<&Path>, shared: &Shared, wrong: &mut Option<String>) {
    if moving(verbs) {
        return;
    }
    match read(file) {
        Ok(list) => {
            *wrong = None;
            shared.tools.set_here(list.as_ref().map(|l| lines(l, HOME)));
            if let Some(nodes) = shared.nodes() {
                nodes.set_tools(list);
            }
        }
        Err(e) if wrong.as_ref() != Some(&e) => {
            tracing::error!(error = %e, "tools: the list does not read; every computer keeps what it has");
            *wrong = Some(e);
        }
        Err(_) => {}
    }
}

pub fn home_tools(shared: &Shared, nodes: &Registry, file: Option<&Path>) -> HomeTools {
    let (list, problem) = match file.map_or(Ok(None), read) {
        Ok(l) => (l.unwrap_or_default(), None),
        Err(e) => (List::default(), Some(e)),
    };
    let tools = daedalus_tools::all().iter().map(|t| {
        let on = list.tools.get(&t.id);
        HomeTool {
            id: t.id.clone(),
            name: t.name.clone(),
            command: t.command.clone(),
            notes: t.notes.clone(),
            systems: t.builds.keys().cloned().collect(),
            version: on.map(|e| e.now.version.clone()),
            before: on.and_then(|e| e.before.as_ref().map(|b| b.version.clone())),
            computers: on.map_or_else(BTreeMap::new, |e| {
                let of = |(c, m): (&String, &Mode)| (c.clone(), *m == Mode::TakeOver);
                e.computers.iter().map(of).collect()
            }),
        }
    });
    let report = shared.tools.report();
    let home = ToolComputer {
        id: HOME.into(),
        name: crate::core::facts::hostname(),
        os: Some(std::env::consts::OS.into()),
        state: if report.is_some() {
            ToolsReach::Here
        } else {
            ToolsReach::Nobody
        },
        report,
    };
    let mut computers = vec![home];
    computers.extend(nodes.tools_reports());
    HomeTools {
        problem,
        tools: tools.collect(),
        computers,
    }
}

/// How the tools of a machine stand, from its last word.
pub(super) fn reach(
    connected: bool,
    status: Option<&crate::core::status::StatusDocument>,
) -> ToolsReach {
    let Some(s) = status.filter(|_| connected) else {
        return ToolsReach::Away;
    };
    if !s
        .allow
        .switches
        .iter()
        .any(|w| w.entry == Entry::Tools.name())
    {
        ToolsReach::Old
    } else if !s.allow.permits(Entry::Tools) {
        ToolsReach::Off
    } else if s.tools.is_none() {
        ToolsReach::Nobody
    } else {
        ToolsReach::Here
    }
}

#[cfg(all(test, unix))]
pub(super) mod tests;
