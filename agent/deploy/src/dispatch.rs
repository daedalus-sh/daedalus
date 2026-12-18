//! Which queued builds are cancelled, held, and which runs next
//! (app/src/lib/build-dispatch.ts), and the request the chosen one becomes.
use crate::queue::{next_to_run, BuildRow, Held};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

pub const BOX_BUILDS_OFF: &str = "box builds off";
/// The minter says the App is not installed (removed or suspended).
pub const NO_INSTALLATION: &str = "no installation";

/// What the scheduler reads of an app.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppBuildFacts {
    pub id: String,
    pub name: String,
    pub build_on_box: bool,
    pub github_repo_id: Option<i64>,
    pub build_strategy: String,
    pub build_publish: String,
    pub railpack_env: Map<String, Value>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cancel {
    pub row: BuildRow,
    pub error: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DispatchPlan {
    pub cancel: Vec<Cancel>,
    pub held: Vec<Held>,
    pub next: Option<BuildRow>,
}

pub fn unpinned(app: &str) -> String {
    format!("{app} has no GitHub repository pinned yet; it builds once Build now or the hourly sweep links it to a repository named {app}.")
}

/// `in_manifest` None means a build is in flight: cancellations still apply
/// and nothing is chosen.
pub fn plan_dispatch(
    queued: &[BuildRow],
    apps: &BTreeMap<String, AppBuildFacts>,
    in_manifest: Option<&[String]>,
    installed: bool,
) -> DispatchPlan {
    let mut cancel = Vec::new();
    let mut held = Vec::new();
    let mut candidates = Vec::new();
    for row in queued
        .iter()
        .filter(|r| r.state == crate::builds::BuildState::Queued)
    {
        let app = apps.get(&row.app);
        let cancelled = |error: &str| Cancel {
            row: row.clone(),
            error: error.into(),
        };
        if !installed {
            cancel.push(cancelled(NO_INSTALLATION));
        } else if !app.is_some_and(|a| a.build_on_box) {
            cancel.push(cancelled(BOX_BUILDS_OFF));
        } else if app.is_some_and(|a| a.github_repo_id.is_none()) {
            held.push(Held {
                row: row.clone(),
                reason: unpinned(&row.app),
            });
        } else {
            candidates.push(row.clone());
        }
    }
    let Some(in_manifest) = in_manifest else {
        return DispatchPlan {
            cancel,
            held,
            next: None,
        };
    };
    let pick = next_to_run(&candidates, in_manifest, false);
    held.extend(pick.held);
    DispatchPlan {
        cancel,
        held,
        next: pick.row,
    }
}

/// The apps the host builder will accept (core/builds/dispatch.ts
/// `buildableNames`): the entries of the committed apps.json that do not
/// build from a local source, less those awaiting their first image while a
/// register is writing the file (the work tree can hold one a moment before
/// the index does).
pub fn buildable_names(committed: &Map<String, Value>, writing: bool) -> Vec<String> {
    committed
        .iter()
        .filter(|(_, e)| e.get("sourceMode").and_then(Value::as_str) != Some("local"))
        .filter(|(_, e)| !(writing && e.get("awaitingImage") == Some(&Value::Bool(true))))
        .map(|(name, _)| name.clone())
        .collect()
}
