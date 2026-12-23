//! The app registry as the pages read it, and the steps a new app takes to
//! its first running container: lib/apps/manifest-map.ts (`asDeclared`,
//! `driftOf`, `toRegistryExport`), lib/apps/list.ts, lib/apps/detail.ts and
//! lib/apps/setup.ts.
//!
//! Every fact the box holds (the store's rows, apps.json, metrics, probes,
//! the snapshots) is a host read; what this module decides is the shape and
//! the meaning. Answers are built as [`OJson`] so their bytes come out in
//! Node's key order.

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};
use serde_json::{Number, Value};

use crate::desired::PublicClientSettings;
use crate::ojson::OJson;

// ── records ─────────────────────────────────────────────────────────────────

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EnvRow {
    pub key: String,
    pub value: String,
    pub note: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskRow {
    pub task_id: String,
    pub schedule: String,
    pub command: Vec<String>,
    pub timeout_sec: i64,
}

/// One `apps` row with its env and task rows, by position: `AppRecord`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct App {
    pub id: String,
    pub name: String,
    pub stage: String,
    pub awaiting_image: bool,
    pub managed_in_nix: bool,
    pub source_mode: String,
    pub deploy_enable: bool,
    pub image: Option<String>,
    pub hostname: Option<String>,
    pub postgres: bool,
    pub object_storage: bool,
    pub litellm: bool,
    pub prometheus: bool,
    pub mail: bool,
    pub auth_mode: String,
    pub auth_health_path: Option<String>,
    pub auth_isolated: bool,
    pub auth_allowed_groups: Option<Vec<String>>,
    pub auth_bypass_rule: Option<String>,
    pub egress_container: Option<String>,
    pub egress_host_port: Option<i64>,
    pub limit_cpus: Option<Number>,
    pub limit_memory_mb: Option<i64>,
    pub limit_pids: Option<i64>,
    pub description: String,
    /// In the store's order: it reaches apps.json as it is.
    pub notes: OJson,
    pub github_repo_id: Option<i64>,
    pub build_strategy: String,
    pub build_publish: String,
    pub railpack_env: OJson,
    pub build_on_box: bool,
    /// ISO 8601, as `Date.toISOString` writes it.
    pub updated_at: String,
    pub env_vars: Vec<EnvRow>,
    pub tasks: Vec<TaskRow>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManifestTask {
    pub id: String,
    pub schedule: String,
    pub command: Vec<String>,
    pub timeout_sec: i64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Deploy {
    pub enable: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Egress {
    pub container: String,
    pub host_port: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Auth {
    pub mode: String,
    #[serde(default)]
    pub health_path: Option<String>,
    #[serde(default)]
    pub isolated: bool,
    #[serde(default)]
    pub allowed_groups: Option<Vec<String>>,
    #[serde(default)]
    pub bypass_rule: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Resources {
    #[serde(default)]
    pub cpus: Option<Number>,
    #[serde(default)]
    pub memory_mb: Option<i64>,
    #[serde(default)]
    pub pids: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Presentation {
    pub description: String,
}

fn registry() -> String {
    "registry".into()
}

/// One decoded entry of the manifest nix renders (`ManifestEntry`), with the
/// decoder's defaults.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManifestEntry {
    pub name: String,
    pub managed_in_nix: bool,
    #[serde(default)]
    pub operator_secrets: bool,
    pub stage: String,
    #[serde(default)]
    pub awaiting_image: bool,
    #[serde(default = "registry")]
    pub source_mode: String,
    pub postgres: bool,
    #[serde(default)]
    pub object_storage: bool,
    pub litellm: bool,
    pub prometheus: bool,
    #[serde(default)]
    pub mail: bool,
    #[serde(default)]
    pub hostname: Option<String>,
    #[serde(default)]
    pub deploy: Option<Deploy>,
    #[serde(default)]
    pub image: Option<String>,
    #[serde(default)]
    pub egress: Option<Egress>,
    #[serde(default)]
    pub env: Vec<EnvRow>,
    pub auth: Auth,
    pub presentation: Presentation,
    #[serde(default)]
    pub resources: Resources,
    #[serde(default)]
    pub tasks: Vec<ManifestTask>,
    #[serde(default)]
    pub notes: BTreeMap<String, String>,
}

/// `deployDefault`: nix's `!source.dev`.
fn deploy_default(source_mode: &str) -> bool {
    source_mode == "registry"
}

/// `asDeclared`: a nix-declared app's row mirrors its manifest entry, which
/// wins; every other record is its own truth.
pub fn as_declared(record: &App, manifest: Option<&ManifestEntry>) -> App {
    let Some(m) = manifest.filter(|_| record.managed_in_nix) else {
        return record.clone();
    };
    App {
        name: m.name.clone(),
        stage: m.stage.clone(),
        awaiting_image: m.awaiting_image,
        managed_in_nix: m.managed_in_nix,
        source_mode: m.source_mode.clone(),
        deploy_enable: m
            .deploy
            .as_ref()
            .map_or(deploy_default(&m.source_mode), |d| d.enable),
        image: m.image.clone(),
        hostname: m.hostname.clone(),
        postgres: m.postgres,
        object_storage: m.object_storage,
        litellm: m.litellm,
        prometheus: m.prometheus,
        mail: m.mail,
        auth_mode: m.auth.mode.clone(),
        auth_health_path: m.auth.health_path.clone(),
        auth_isolated: m.auth.isolated,
        auth_allowed_groups: m.auth.allowed_groups.clone(),
        auth_bypass_rule: m.auth.bypass_rule.clone(),
        egress_container: m.egress.as_ref().map(|e| e.container.clone()),
        egress_host_port: m.egress.as_ref().and_then(|e| e.host_port),
        limit_cpus: m.resources.cpus.clone(),
        limit_memory_mb: m.resources.memory_mb,
        limit_pids: m.resources.pids,
        description: m.presentation.description.clone(),
        notes: OJson::Object(
            m.notes
                .iter()
                .map(|(k, v)| (k.clone(), OJson::str(v)))
                .collect(),
        ),
        ..record.clone()
    }
}

/// The one drift field of an app the box has not set up yet.
pub const SET_UP: &str = "set up";

fn notes_map(notes: &OJson) -> BTreeMap<String, Value> {
    match notes {
        OJson::Object(p) => p.iter().map(|(k, v)| (k.clone(), v.value())).collect(),
        _ => BTreeMap::new(),
    }
}

/// A number compared as JSON.stringify compares it.
fn num(n: &Option<Number>) -> Option<f64> {
    n.as_ref().and_then(Number::as_f64)
}

/// `driftOf`: the fields where the record no longer describes what nix built,
/// in Node's order. A nix-declared app, and one awaiting its first image,
/// never drift; an app nix has not set up drifts by `set up` alone.
pub fn drift_of(r: &App, manifest: Option<&ManifestEntry>) -> Vec<&'static str> {
    if r.managed_in_nix || r.awaiting_image {
        return Vec::new();
    }
    let Some(m) = manifest.filter(|m| !m.awaiting_image) else {
        return vec![SET_UP];
    };
    let egress = m.egress.as_ref();
    let env_db: Vec<_> = r
        .env_vars
        .iter()
        .map(|e| (&e.key, &e.value, &e.note))
        .collect();
    let env_nix: Vec<_> = m.env.iter().map(|e| (&e.key, &e.value, &e.note)).collect();
    let tasks_db: Vec<_> = r
        .tasks
        .iter()
        .map(|t| (&t.task_id, &t.schedule, &t.command, t.timeout_sec))
        .collect();
    let tasks_nix: Vec<_> = m
        .tasks
        .iter()
        .map(|t| (&t.id, &t.schedule, &t.command, t.timeout_sec))
        .collect();
    let nix_notes: BTreeMap<String, Value> = m
        .notes
        .iter()
        .map(|(k, v)| (k.clone(), Value::String(v.clone())))
        .collect();
    let fields: [(&'static str, bool); 24] = [
        ("stage", r.stage == m.stage),
        ("sourceMode", r.source_mode == m.source_mode),
        (
            "deployEnable",
            r.deploy_enable
                == m.deploy
                    .as_ref()
                    .map_or(deploy_default(&m.source_mode), |d| d.enable),
        ),
        ("image", r.image == m.image),
        ("hostname", r.hostname == m.hostname),
        ("postgres", r.postgres == m.postgres),
        ("objectStorage", r.object_storage == m.object_storage),
        ("litellm", r.litellm == m.litellm),
        ("prometheus", r.prometheus == m.prometheus),
        ("mail", r.mail == m.mail),
        ("authMode", r.auth_mode == m.auth.mode),
        ("authHealthPath", r.auth_health_path == m.auth.health_path),
        ("authIsolated", r.auth_isolated == m.auth.isolated),
        (
            "authAllowedGroups",
            r.auth_allowed_groups == m.auth.allowed_groups,
        ),
        ("authBypassRule", r.auth_bypass_rule == m.auth.bypass_rule),
        (
            "egressContainer",
            r.egress_container.as_ref() == egress.map(|e| &e.container),
        ),
        (
            "egressHostPort",
            r.egress_host_port == egress.and_then(|e| e.host_port),
        ),
        ("limitCpus", num(&r.limit_cpus) == num(&m.resources.cpus)),
        ("limitMemoryMb", r.limit_memory_mb == m.resources.memory_mb),
        ("limitPids", r.limit_pids == m.resources.pids),
        ("description", r.description == m.presentation.description),
        ("notes", notes_map(&r.notes) == nix_notes),
        ("env", env_db == env_nix),
        ("tasks", tasks_db == tasks_nix),
    ];
    fields
        .into_iter()
        .filter(|(_, same)| !same)
        .map(|(k, _)| k)
        .collect()
}

fn opt_num(n: &Option<Number>) -> OJson {
    n.clone().map_or(OJson::Null, OJson::Number)
}

fn opt_int(n: Option<i64>) -> OJson {
    n.map_or(OJson::Null, OJson::int)
}

fn strs(v: &[String]) -> OJson {
    OJson::Array(v.iter().map(OJson::str).collect())
}

/// One app's entry in site/apps.json (`toRegistryExport`'s map body).
pub fn export_entry(r: &App) -> OJson {
    let mut entry = vec![("stage", OJson::str(&r.stage))];
    if r.awaiting_image {
        entry.push(("awaitingImage", OJson::Bool(true)));
    }
    let mut auth = vec![("mode", OJson::str(&r.auth_mode))];
    if let Some(p) = r.auth_health_path.as_deref().filter(|p| !p.is_empty()) {
        auth.push(("healthPath", OJson::str(p)));
    }
    if r.auth_isolated {
        auth.push(("isolated", OJson::Bool(true)));
    }
    if let Some(g) = &r.auth_allowed_groups {
        auth.push(("allowedGroups", strs(g)));
    }
    if let Some(b) = r.auth_bypass_rule.as_deref().filter(|b| !b.is_empty()) {
        auth.push(("bypassRule", OJson::str(b)));
    }
    entry.extend([
        ("postgres", OJson::Bool(r.postgres)),
        ("objectStorage", OJson::Bool(r.object_storage)),
        ("litellm", OJson::Bool(r.litellm)),
        ("prometheus", OJson::Bool(r.prometheus)),
        ("mail", OJson::Bool(r.mail)),
        (
            "deploy",
            OJson::obj(vec![("enable", OJson::Bool(r.deploy_enable))]),
        ),
        ("image", OJson::opt_str(r.image.as_deref())),
        ("hostname", OJson::opt_str(r.hostname.as_deref())),
        (
            "egress",
            match r.egress_container.as_deref().filter(|c| !c.is_empty()) {
                Some(c) => OJson::obj(vec![
                    ("container", OJson::str(c)),
                    ("hostPort", opt_int(r.egress_host_port)),
                ]),
                None => OJson::Null,
            },
        ),
        (
            "env",
            OJson::Array(
                r.env_vars
                    .iter()
                    .map(|e| {
                        OJson::obj(vec![
                            ("key", OJson::str(&e.key)),
                            ("value", OJson::str(&e.value)),
                            ("note", OJson::opt_str(e.note.as_deref())),
                        ])
                    })
                    .collect(),
            ),
        ),
        ("tasks", OJson::Array(r.tasks.iter().map(task).collect())),
        ("auth", OJson::obj(auth)),
        (
            "presentation",
            OJson::obj(vec![("description", OJson::str(&r.description))]),
        ),
        (
            "resources",
            OJson::obj(vec![
                ("cpus", opt_num(&r.limit_cpus)),
                ("memoryMb", opt_int(r.limit_memory_mb)),
                ("pids", opt_int(r.limit_pids)),
            ]),
        ),
        ("notes", r.notes.clone()),
    ]);
    OJson::obj(entry)
}

fn task(t: &TaskRow) -> OJson {
    OJson::obj(vec![
        ("id", OJson::str(&t.task_id)),
        ("schedule", OJson::str(&t.schedule)),
        ("command", strs(&t.command)),
        ("timeoutSec", OJson::int(t.timeout_sec)),
    ])
}

/// `toRegistryExport`'s apps: the editable records, by name.
pub fn export_apps(records: &[App]) -> Vec<(String, OJson)> {
    let mut out: Vec<_> = records
        .iter()
        .filter(|r| !r.managed_in_nix)
        .map(|r| (r.name.clone(), export_entry(r)))
        .collect();
    // App names are [a-z0-9-]: localeCompare and byte order agree on them.
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

const GENERATED: &str = "GENERATED FILE — do not edit by hand. This is the Nix-facing contract of the daedalus app registry (stacks/daedalus). The authoritative copy lives in daedalus’s `apps` table; this file is exported from it by the Apply flow, committed, and read by declarations.nix. Editing it here will be overwritten on the next Apply, and daedalus will show the app as drifted until then.";
const WHY: &str = "Nix eval is pure and a flake only sees git-tracked files, so nixos-rebuild cannot query Postgres. Exporting to a committed file is what keeps `the repo IS the system` true: a fresh checkout rebuilds this exact box with no database in the loop.";

/// `renderRegistryFile`.
pub fn render_registry_file(schema_version: OJson, apps: Vec<(String, OJson)>) -> String {
    let doc = OJson::obj(vec![
        ("_generated", OJson::str(GENERATED)),
        ("_why", OJson::str(WHY)),
        ("schemaVersion", schema_version),
        ("apps", OJson::Object(apps)),
    ]);
    format!("{}\n", doc.pretty())
}

/// The committed site/apps.json, as `readCommittedRegistry` reads it.
#[derive(Clone)]
pub struct Committed {
    policy: PublicClientSettings,
    managed: bool,
    pub text: String,
    pub schema_version: OJson,
    pub apps: Vec<(String, OJson)>,
}

/// Null for a file that is not a JSON object with an `apps` object.
pub fn parse_committed(text: &str) -> Option<Committed> {
    parse_committed_with_policy(text, PublicClientSettings::default())
}

pub fn parse_committed_with_policy(text: &str, policy: PublicClientSettings) -> Option<Committed> {
    let doc: OJson = serde_json::from_str(text).ok()?;
    let OJson::Object(_) = doc else { return None };
    let Some(OJson::Object(apps)) = doc.get("apps") else {
        return None;
    };
    let managed = doc.get("managedBy").is_some() || doc.get("version").is_some();
    if managed {
        crate::desired::import_with_policy(text.as_bytes(), &policy).ok()?;
    } else if apps
        .iter()
        .any(|(_, e)| e.get("variables").is_some() || e.get("build").is_some())
    {
        return None;
    }
    Some(Committed {
        policy,
        managed,
        text: text.to_owned(),
        // `committed.schemaVersion as number`: an absent one is dropped by
        // JSON.stringify, which only a hand-broken file would show.
        schema_version: doc.get("schemaVersion").cloned().unwrap_or(OJson::Null),
        apps: apps.clone(),
    })
}

fn is_awaiting(entry: Option<&OJson>) -> bool {
    matches!(
        entry,
        Some(e @ OJson::Object(_)) if e.get("awaitingImage") == Some(&OJson::Bool(true))
    )
}

/// What a register would write.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct RegisterFile {
    pub text: String,
    pub changed: bool,
    pub added: Vec<String>,
    pub removed: Vec<String>,
}

/// `registerFile`: the committed entries kept as they are, but for the ones
/// awaiting their image, which become exactly the awaiting rows, plus an
/// awaiting entry whose row has since been cleared (left for the Apply that
/// sets it up).
pub fn register_file(records: &[App], committed: &Committed) -> Option<RegisterFile> {
    let by_name: HashMap<&str, &App> = records.iter().map(|r| (r.name.as_str(), r)).collect();
    let kept = committed.apps.iter().filter(|(name, entry)| {
        !is_awaiting(Some(entry))
            || by_name
                .get(name.as_str())
                .is_some_and(|r| !r.awaiting_image)
    });
    let awaiting: Vec<App> = records
        .iter()
        .filter(|r| r.awaiting_image && !r.managed_in_nix)
        .cloned()
        .collect();
    let additions = if committed.managed {
        let mut entries = Vec::new();
        for row in &awaiting {
            entries.push((
                row.name.clone(),
                OJson::from(&crate::desired::entry(row, &committed.policy).ok()?),
            ));
        }
        entries
    } else {
        export_apps(&awaiting)
    };
    let mut apps: Vec<(String, OJson)> = Vec::new();
    // Object.fromEntries: a later pair keeps the earlier one's place.
    for (k, v) in kept.cloned().chain(additions) {
        match apps.iter_mut().find(|(x, _)| *x == k) {
            Some(slot) => slot.1 = v,
            None => apps.push((k, v)),
        }
    }
    apps.sort_by(|a, b| a.0.cmp(&b.0));
    let before: Vec<&String> = committed
        .apps
        .iter()
        .filter(|(_, e)| is_awaiting(Some(e)))
        .map(|(n, _)| n)
        .collect();
    let after: Vec<String> = apps
        .iter()
        .filter(|(_, e)| is_awaiting(Some(e)))
        .map(|(n, _)| n.clone())
        .collect();
    let text = if committed.managed {
        let entries = apps.into_iter().map(|(k, v)| (k, v.value())).collect();
        let bytes = daedalus_controller_core::render::registry::managed_document(entries)?;
        crate::desired::import_with_policy(&bytes, &committed.policy).ok()?;
        String::from_utf8(bytes).ok()?
    } else {
        render_registry_file(committed.schema_version.clone(), apps)
    };
    Some(RegisterFile {
        changed: text != committed.text,
        added: after
            .iter()
            .filter(|n| !before.contains(n))
            .cloned()
            .collect(),
        removed: before
            .into_iter()
            .filter(|n| !after.contains(n))
            .cloned()
            .collect(),
        text,
    })
}

/// The register verb's request (host/register.ts `startRegister`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RegisterRequest {
    pub apps_json: String,
    pub summary: String,
    pub actor: String,
    pub commit: Value,
}

pub trait RegisterHost {
    fn public_client_settings(&self) -> PublicClientSettings {
        PublicClientSettings::default()
    }
    fn list_apps(&mut self) -> Vec<App>;
    /// site/apps.json as committed; None when missing or unreadable.
    fn committed_registry(&mut self) -> Option<String>;
    /// `commitSwitch()`: how the Apply flow would commit.
    fn commit_switch(&mut self) -> Value;
    /// Remember the file a register was last asked to write.
    fn remember_register(&mut self, text: &str);
    /// The register verb: its run id, or why it did not start.
    fn start_register(&mut self, request: &RegisterRequest) -> Result<String, String>;
}

/// `registerAwaiting`: commit the awaiting entries the rows say there should
/// be. Ok(None) when nothing moved.
pub fn register_awaiting(
    host: &mut dyn RegisterHost,
    actor: &str,
) -> Result<Option<String>, String> {
    let records = host.list_apps();
    let Some(committed) = host
        .committed_registry()
        .as_deref()
        .and_then(|text| parse_committed_with_policy(text, host.public_client_settings()))
    else {
        return Err("site/apps.json is missing or unreadable.".into());
    };
    let file = register_file(&records, &committed).ok_or("Invalid site/apps.json registration.")?;
    if !file.changed {
        return Ok(None);
    }
    let words: Vec<String> = file
        .added
        .iter()
        .map(|n| format!("{n}: new"))
        .chain(
            file.removed
                .iter()
                .map(|n| format!("{n}: removed before its first image")),
        )
        .collect();
    let commit = host.commit_switch();
    host.remember_register(&file.text);
    let request = RegisterRequest {
        apps_json: file.text,
        summary: if words.is_empty() {
            "awaiting entries".into()
        } else {
            words.join(", ")
        },
        actor: actor.into(),
        commit,
    };
    host.start_register(&request).map(Some)
}

// ── setup progress ──────────────────────────────────────────────────────────

/// A run's state as the status files say it.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct RunStatus {
    pub state: String,
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}

/// The newest main-lane live build of an app, as much as setup reads.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct BuildBrief {
    pub id: String,
    pub state: String,
    pub error: Option<String>,
}

/// The setup Apply this process started last.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SetupApply {
    pub id: String,
    pub apps: Vec<String>,
}

pub trait SetupHost {
    /// Is the app's entry in the committed apps.json awaiting its image?
    fn committed_awaiting(&mut self, name: &str) -> bool;
    fn register_status(&mut self) -> RunStatus;
    fn last_live_build(&mut self, app_id: &str) -> Option<BuildBrief>;
    fn apply_status(&mut self) -> RunStatus;
    fn last_setup_apply(&mut self) -> Option<SetupApply>;
}

/// Where a new app is on its way to running (`setupProgress`).
pub fn setup_progress(
    host: &mut dyn SetupHost,
    r: &App,
    manifest: Option<&ManifestEntry>,
    container_up: bool,
    deployed_once: bool,
) -> Option<OJson> {
    let progress = |step: &str,
                    failed: Option<(&str, Option<OJson>)>,
                    note: Option<&str>,
                    build: Option<&str>| {
        Some(OJson::obj(vec![
            ("step", OJson::str(step)),
            (
                "failed",
                failed.map_or(OJson::Null, |(what, detail)| {
                    let mut f = vec![("what", OJson::str(what))];
                    if let Some(d) = detail {
                        f.push(("detail", d));
                    }
                    OJson::obj(f)
                }),
            ),
            ("note", OJson::opt_str(note)),
            ("buildId", OJson::opt_str(build)),
        ]))
    };
    // A missing `error` stays missing: JSON drops `detail: undefined`.
    let detail = |e: &Option<String>| e.as_deref().map(OJson::str);
    if r.managed_in_nix {
        return None;
    }
    if r.awaiting_image {
        if !host.committed_awaiting(&r.name) {
            let reg = host.register_status();
            return if reg.state == "failed" {
                progress(
                    "setting up",
                    Some(("register", detail(&reg.error))),
                    None,
                    None,
                )
            } else {
                progress("setting up", None, None, None)
            };
        }
        let Some(build) = host.last_live_build(&r.id) else {
            return progress(
                "building",
                r.build_on_box
                    .then(|| ("build", Some(OJson::str("No build has been queued yet.")))),
                (!r.build_on_box).then_some("Box builds are off: its image comes from elsewhere."),
                None,
            );
        };
        return match build.state.as_str() {
            "succeeded" => progress("starting", None, None, Some(&build.id)),
            "failed" | "cancelled" => progress(
                "building",
                Some((
                    "build",
                    Some(OJson::str(
                        build
                            .error
                            .clone()
                            .unwrap_or_else(|| format!("The build {}.", build.state)),
                    )),
                )),
                None,
                Some(&build.id),
            ),
            _ => progress("building", None, None, Some(&build.id)),
        };
    }
    if manifest.is_none_or(|m| m.awaiting_image) {
        let apply = host.apply_status();
        let last = host.last_setup_apply();
        if apply.state == "failed"
            && last
                .as_ref()
                .is_some_and(|l| Some(&l.id) == apply.id.as_ref() && l.apps.contains(&r.name))
        {
            return progress(
                "starting",
                Some(("apply", detail(&apply.error))),
                None,
                None,
            );
        }
        return progress(
            "starting",
            None,
            (apply.state != "running").then_some("Waiting for an Apply to create it."),
            None,
        );
    }
    if !container_up && !deployed_once {
        return progress("starting", None, None, None);
    }
    None
}

/// What the page's Retry would start again (`retrySetup`'s switch).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Retry {
    Register,
    Build,
    Apply,
}

/// `retrySetup` up to its effect: the step that failed, or why there is none.
pub fn retry_step(
    host: &mut dyn SetupHost,
    record: Option<&App>,
    name: &str,
    manifest: Option<&ManifestEntry>,
) -> Result<Retry, String> {
    let Some(r) = record else {
        return Err(format!("No app named {name}."));
    };
    let at = setup_progress(host, r, manifest, false, true);
    let what = at
        .as_ref()
        .and_then(|p| p.get("failed"))
        .and_then(|f| f.get("what"))
        .and_then(|w| match w {
            OJson::String(s) => Some(s.as_str()),
            _ => None,
        });
    match what {
        Some("register") => Ok(Retry::Register),
        Some("build") => Ok(Retry::Build),
        Some("apply") => Ok(Retry::Apply),
        _ => Err(format!("{name} has nothing to retry.")),
    }
}

/// A pending change as the Apply bar lists it.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Change {
    pub name: String,
    pub fields: Vec<String>,
}

/// `startSetupApply`'s refusal: an Apply that would carry anything but
/// setting these apps up is the Apply bar's, not setup's.
pub fn setup_apply_refusal(changed: &[Change], names: &[String]) -> Option<String> {
    let other: Vec<&str> = changed
        .iter()
        .filter(|c| !names.contains(&c.name) || c.fields.len() != 1 || c.fields[0] != SET_UP)
        .map(|c| c.name.as_str())
        .collect();
    (!other.is_empty()).then(|| {
        format!(
            "Other changes are pending ({}): the Apply bar sets this app up with them.",
            other.join(", ")
        )
    })
}

// ── the pages ───────────────────────────────────────────────────────────────

/// The site constants the pages derive names from.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Site {
    pub base_domain: String,
    pub owner: String,
    pub registry_host: String,
}

/// `effectiveHostname`.
pub fn effective_hostname(site: &Site, name: &str, hostname: Option<&str>) -> String {
    hostname.map_or_else(|| format!("{name}.{}", site.base_domain), str::to_owned)
}

/// `appReachable`: not awaiting its image, and on an exposed rung.
pub fn reachable(r: &App) -> bool {
    !r.awaiting_image && (r.stage == "lab" || r.stage == "live")
}

/// `workspaceFor`: the workspace holding a clone of `repo`.
pub fn workspace_for(repo: &str, workspaces: &[OJson]) -> OJson {
    let want = repo.to_lowercase();
    workspaces
        .iter()
        .find(|w| matches!(w.get("remote"), Some(OJson::String(r)) if r.to_lowercase() == want))
        .cloned()
        .unwrap_or(OJson::Null)
}

/// A status for an app the metrics did not answer for.
fn unknown_status() -> OJson {
    OJson::obj(vec![
        ("state", OJson::str("unknown")),
        ("containerUp", OJson::Null),
        ("healthy", OJson::Null),
        ("rpm", OJson::Null),
        ("spark", OJson::Array(Vec::new())),
    ])
}

pub struct ListAssets {
    pub sites: Vec<OJson>,
    pub status: OJson,
    pub icons: Vec<bool>,
    pub site_icons: Vec<bool>,
}

pub trait ListHost {
    /// Live readers can overlap independent probes. Replay hosts consume
    /// their recorded answers in declaration order.
    fn assets(&mut self, records: &[App], site: &Site) -> ListAssets {
        let (sites, status) = self.offbox();
        let icons = records
            .iter()
            .map(|r| {
                let h = effective_hostname(site, &r.name, r.hostname.as_deref());
                self.app_icon(&r.name, &h, reachable(r))
            })
            .collect();
        let site_icons = sites
            .iter()
            .map(|e| self.site_icon(text(e.get("id")), text(e.get("host"))))
            .collect();
        ListAssets {
            sites,
            status,
            icons,
            site_icons,
        }
    }
    fn site(&mut self) -> Site;
    fn list_apps(&mut self) -> Vec<App>;
    fn manifest(&mut self) -> Vec<ManifestEntry>;
    /// The off-box sites and the platforms' status.
    fn offbox(&mut self) -> (Vec<OJson>, OJson);
    /// Is this the read the controller's metric serves (`metricsState`)?
    fn metrics_selected(&mut self) -> bool;
    /// `appStatuses`: by name, for the names asked.
    fn statuses(&mut self, names: &[String]) -> HashMap<String, OJson>;
    fn apply_status(&mut self) -> OJson;
    fn app_icon(&mut self, name: &str, hostname: &str, reachable: bool) -> bool;
    fn site_icon(&mut self, id: &str, host: &str) -> bool;
    /// The workspaces snapshot: its root and its entries.
    fn workspaces(&mut self) -> (String, Vec<OJson>);
    /// `latestDeploy`, null when it has none or cannot be read.
    fn latest_deploy(&mut self, name: &str) -> OJson;
    /// `deployShot`, null when there is no picture of it.
    fn deploy_shot(&mut self, name: &str) -> OJson;
}

fn text(v: Option<&OJson>) -> &str {
    match v {
        Some(OJson::String(s)) => s,
        _ => "",
    }
}

fn spread(base: &OJson, extra: Vec<(&str, OJson)>) -> OJson {
    let mut pairs = match base {
        OJson::Object(p) => p.clone(),
        _ => Vec::new(),
    };
    for (k, v) in extra {
        match pairs.iter_mut().find(|(x, _)| x == k) {
            Some(slot) => slot.1 = v,
            None => pairs.push((k.to_owned(), v)),
        }
    }
    OJson::Object(pairs)
}

/// `loadAppList`: everything the Apps list page shows.
pub fn list(host: &mut dyn ListHost) -> OJson {
    let site = host.site();
    let rows = host.list_apps();
    let entries = host.manifest();
    let manifest: HashMap<&str, &ManifestEntry> =
        entries.iter().map(|m| (m.name.as_str(), m)).collect();
    let records: Vec<App> = rows
        .iter()
        .map(|r| as_declared(r, manifest.get(r.name.as_str()).copied()))
        .collect();
    let selected = host.metrics_selected();
    let names: Vec<String> = if selected {
        Vec::new()
    } else {
        records.iter().map(|r| r.name.clone()).collect()
    };
    let statuses = host.statuses(&names);
    let apply_status = host.apply_status();
    let ListAssets {
        sites,
        status: offbox_status,
        icons,
        site_icons,
    } = host.assets(&records, &site);
    let (_, workspaces) = host.workspaces();
    let deploys: Vec<(OJson, OJson)> = records
        .iter()
        .map(|r| {
            let shot = host.deploy_shot(&r.name);
            let version = shot.get("v").cloned().unwrap_or(OJson::Null);
            (host.latest_deploy(&r.name), version)
        })
        .collect();

    let external = sites
        .iter()
        .zip(site_icons)
        .map(|(e, icon)| {
            let workspace = match e.get("repo") {
                Some(OJson::String(repo)) => workspace_for(repo, &workspaces),
                _ => OJson::Null,
            };
            spread(
                e,
                vec![("hasIcon", OJson::Bool(icon)), ("workspace", workspace)],
            )
        })
        .collect();
    let apps = records
        .iter()
        .zip(icons)
        .zip(deploys)
        .map(|((r, icon), (deployed, shot))| {
            let m = manifest.get(r.name.as_str());
            OJson::obj(vec![
                ("name", OJson::str(&r.name)),
                ("stage", OJson::str(&r.stage)),
                (
                    "isNew",
                    OJson::Bool(
                        !r.managed_in_nix
                            && (r.awaiting_image || m.is_none_or(|m| m.awaiting_image)),
                    ),
                ),
                ("managedInNix", OJson::Bool(r.managed_in_nix)),
                ("sourceMode", OJson::str(&r.source_mode)),
                ("description", OJson::str(&r.description)),
                ("hasIcon", OJson::Bool(icon)),
                ("shot", shot),
                (
                    "hostname",
                    OJson::str(effective_hostname(&site, &r.name, r.hostname.as_deref())),
                ),
                ("authMode", OJson::str(&r.auth_mode)),
                ("postgres", OJson::Bool(r.postgres)),
                (
                    "drift",
                    OJson::Array(
                        drift_of(r, m.copied())
                            .into_iter()
                            .map(OJson::str)
                            .collect(),
                    ),
                ),
                ("deployed", deployed),
                (
                    "status",
                    statuses
                        .get(&r.name)
                        .cloned()
                        .unwrap_or_else(unknown_status),
                ),
            ])
        })
        .collect();
    let mut out = Vec::new();
    if selected {
        out.push(("metricsState", OJson::str("pending")));
    }
    out.extend([
        ("applyStatus", apply_status),
        ("offboxStatus", offbox_status),
        ("external", OJson::Array(external)),
        ("apps", OJson::Array(apps)),
    ]);
    OJson::obj(out)
}

pub trait DetailHost: SetupHost {
    fn site(&mut self) -> Site;
    fn get_app(&mut self, name: &str) -> Option<App>;
    fn manifest(&mut self) -> Vec<ManifestEntry>;
    fn metrics_selected(&mut self) -> bool;
    fn statuses(&mut self, names: &[String]) -> HashMap<String, OJson>;
    fn apply_status_answer(&mut self) -> OJson;
    /// The app's deploy unit's last record (`lastDeploy`).
    fn last_deploy(&mut self, name: &str) -> OJson;
    fn pull_failing(&mut self, name: &str) -> OJson;
    /// The published hostnames and the reserved labels.
    fn publishing(&mut self) -> (Vec<String>, OJson);
    fn app_icon(&mut self, name: &str, hostname: &str, reachable: bool) -> bool;
    fn workspaces(&mut self) -> (String, Vec<OJson>);
    fn deploy_shot(&mut self, name: &str) -> OJson;
    /// The control plane's own WORKSPACE_ROOT binding.
    fn workspace_root_env(&mut self) -> Option<String>;
}

/// The variables an app was given, in its order. Asked for by themselves: the
/// app's own answer is kept on devices, and these are not.
pub fn variables(r: &App) -> OJson {
    let one = |e: &EnvRow| {
        OJson::obj(vec![
            ("key", OJson::str(&e.key)),
            ("value", OJson::str(&e.value)),
            ("note", OJson::opt_str(e.note.as_deref())),
        ])
    };
    OJson::Array(r.env_vars.iter().map(one).collect())
}

/// `loadAppDetail`: the app page's frame; None for a name the registry does
/// not know.
pub fn detail(host: &mut dyn DetailHost, name: &str) -> Option<OJson> {
    let row = host.get_app(name);
    let entries = host.manifest();
    let row = row?;
    let manifest = entries.iter().find(|m| m.name == name);
    let r = as_declared(&row, manifest);
    let site = host.site();
    let hostname = effective_hostname(&site, &r.name, r.hostname.as_deref());
    let repo = format!("{}/{}", site.owner, r.name);
    let selected = host.metrics_selected();
    let statuses = host.statuses(&if selected {
        Vec::new()
    } else {
        vec![name.to_owned()]
    });
    let apply_status = host.apply_status_answer();
    let deploy = host.last_deploy(name);
    let pull_broken = host.pull_failing(name);
    let (taken, reserved) = host.publishing();
    let has_icon = host.app_icon(&r.name, &hostname, reachable(&r));
    let (root, workspaces) = host.workspaces();
    let deploy_shot = host.deploy_shot(name);
    let status = statuses.get(name).cloned().unwrap_or(OJson::Null);
    let container_up = status.get("containerUp") != Some(&OJson::Bool(false));
    let setup = setup_progress(host, &r, manifest, container_up, deploy != OJson::Null)
        .unwrap_or(OJson::Null);
    let workspace_root = if root.is_empty() {
        host.workspace_root_env().unwrap_or_default()
    } else {
        root
    };
    let effective_image = r
        .image
        .clone()
        .unwrap_or_else(|| format!("{}/{}:latest", site.registry_host, r.name));
    let app = OJson::obj(vec![
        ("name", OJson::str(&r.name)),
        ("stage", OJson::str(&r.stage)),
        ("managedInNix", OJson::Bool(r.managed_in_nix)),
        ("sourceMode", OJson::str(&r.source_mode)),
        ("deployEnable", OJson::Bool(r.deploy_enable)),
        ("image", OJson::opt_str(r.image.as_deref())),
        ("effectiveImage", OJson::str(effective_image)),
        ("awaitingImage", OJson::Bool(r.awaiting_image)),
        ("hostname", OJson::opt_str(r.hostname.as_deref())),
        ("effectiveHostname", OJson::str(&hostname)),
        ("description", OJson::str(&r.description)),
        ("hasIcon", OJson::Bool(has_icon)),
        ("postgres", OJson::Bool(r.postgres)),
        ("objectStorage", OJson::Bool(r.object_storage)),
        ("litellm", OJson::Bool(r.litellm)),
        ("prometheus", OJson::Bool(r.prometheus)),
        ("mail", OJson::Bool(r.mail)),
        (
            "operatorSecrets",
            OJson::Bool(manifest.is_some_and(|m| m.operator_secrets)),
        ),
        ("limitCpus", opt_num(&r.limit_cpus)),
        ("limitMemoryMb", opt_int(r.limit_memory_mb)),
        ("limitPids", opt_int(r.limit_pids)),
        ("authMode", OJson::str(&r.auth_mode)),
        (
            "authHealthPath",
            OJson::opt_str(r.auth_health_path.as_deref()),
        ),
        ("authIsolated", OJson::Bool(r.auth_isolated)),
        (
            "authAllowedGroups",
            r.auth_allowed_groups.as_deref().map_or(OJson::Null, strs),
        ),
        (
            "authBypassRule",
            OJson::opt_str(r.auth_bypass_rule.as_deref()),
        ),
        (
            "egressContainer",
            OJson::opt_str(r.egress_container.as_deref()),
        ),
        ("egressHostPort", opt_int(r.egress_host_port)),
        ("notes", r.notes.clone()),
        ("buildOnBox", OJson::Bool(r.build_on_box)),
        ("buildStrategy", OJson::str(&r.build_strategy)),
        ("buildPublish", OJson::str(&r.build_publish)),
        ("railpackEnv", r.railpack_env.clone()),
        ("githubRepoId", opt_int(r.github_repo_id)),
        ("updatedAt", OJson::str(&r.updated_at)),
        ("tasks", OJson::Array(r.tasks.iter().map(task).collect())),
    ]);
    let mut out = Vec::new();
    if selected {
        out.push(("metricsState", OJson::str("pending")));
    }
    out.extend([
        ("applyStatus", apply_status),
        ("repo", OJson::str(&repo)),
        ("workspace", workspace_for(&repo, &workspaces)),
        ("workspaceRoot", OJson::str(workspace_root)),
        (
            "takenHostnames",
            OJson::Array(
                taken
                    .into_iter()
                    .filter(|h| *h != hostname)
                    .map(OJson::str)
                    .collect(),
            ),
        ),
        ("reservedLabels", reserved),
        ("lastDeploy", deploy),
        ("pullBroken", pull_broken),
        ("deployShot", deploy_shot),
        (
            "drift",
            OJson::Array(drift_of(&r, manifest).into_iter().map(OJson::str).collect()),
        ),
        ("status", status),
        ("setup", setup),
        ("app", app),
    ]);
    Some(OJson::obj(out))
}

/// What Retry needs beyond the setup reads.
pub trait RetryHost: SetupHost + RegisterHost {
    fn get_app(&mut self, name: &str) -> Option<App>;
    fn manifest(&mut self) -> Vec<ManifestEntry>;
    /// `buildNow({app, actor})`: the build queue's own write.
    fn build_now(&mut self, app: &str, actor: &str) -> Result<(), String>;
    /// The Apply bar's pending changes.
    fn current_changes(&mut self) -> Vec<Change>;
    /// `runApply`: its run id, or why it did not start.
    fn run_apply(&mut self, actor: &str) -> Result<String, String>;
    fn set_setup_apply(&mut self, last: Option<SetupApply>);
    fn log(&mut self, line: &str);
}

/// Who starts what setup starts by itself.
const SETUP_ACTOR: &str = "daedalus";

/// `startSetupApply`: the Apply that sets these apps up, when it would carry
/// nothing else.
pub fn start_setup_apply(host: &mut dyn RetryHost, names: &[String]) -> Result<String, String> {
    let changed = host.current_changes();
    if let Some(refusal) = setup_apply_refusal(&changed, names) {
        return Err(refusal);
    }
    let id = host.run_apply(SETUP_ACTOR)?;
    host.set_setup_apply(Some(SetupApply {
        id: id.clone(),
        apps: names.to_vec(),
    }));
    host.log(&format!("[setup] {}: Apply {id} started", names.join(", ")));
    Ok(id)
}

/// `retrySetup`: the page's Retry, the step that failed, again.
pub fn retry_setup(host: &mut dyn RetryHost, name: &str, actor: &str) -> Result<(), String> {
    let record = host.get_app(name);
    let manifest = match record {
        Some(_) => host.manifest().into_iter().find(|m| m.name == name),
        None => None,
    };
    match retry_step(host, record.as_ref(), name, manifest.as_ref())? {
        Retry::Register => register_awaiting(host, actor).map(drop),
        Retry::Build => host.build_now(name, actor),
        Retry::Apply => {
            host.set_setup_apply(None);
            start_setup_apply(host, &[name.to_owned()]).map(drop)
        }
    }
}

// ── the image gate and the tick ────────────────────────────────────────────

/// `FirstImage` (lib/apps/image-gate.ts): whether an app's first image exists.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FirstImage {
    Present,
    Missing,
    Unknown,
    /// An image on another registry: the operator's to vouch for.
    Unchecked,
}

/// `imagePresence`'s guard (host/registry.ts): a repository path and a tag
/// or digest, nothing that could climb out of `manifests/`. Anything else is
/// `unknown` without asking.
pub fn manifest_ref_ok(repo: &str, reference: &str) -> bool {
    // ^[a-z0-9]+(?:[._-][a-z0-9]+)*(?:\/[a-z0-9]+(?:[._-][a-z0-9]+)*)*$
    let component = |c: &str| {
        let b = c.as_bytes();
        let alnum = |x: u8| x.is_ascii_lowercase() || x.is_ascii_digit();
        let sep = |x: u8| matches!(x, b'.' | b'_' | b'-');
        !b.is_empty()
            && alnum(b[0])
            && alnum(b[b.len() - 1])
            && b.iter().all(|&x| alnum(x) || sep(x))
            && !b.windows(2).any(|w| sep(w[0]) && sep(w[1]))
    };
    // ^\w[\w.:-]{0,127}$
    let word = |x: u8| x.is_ascii_alphanumeric() || x == b'_';
    let r = reference.as_bytes();
    repo.split('/').all(component)
        && !r.is_empty()
        && r.len() <= 128
        && word(r[0])
        && r[1..]
            .iter()
            .all(|&x| word(x) || matches!(x, b'.' | b':' | b'-'))
}

/// `firstImage`: asked of the box's own registry at the exact reference the
/// container pulls; an image anywhere else is `unchecked`.
pub fn first_image(host: &mut dyn SettleHost, site: &Site, app: &App) -> FirstImage {
    let Some(r) = crate::create::gated_reference(
        site,
        &app.name,
        app.image.as_deref(),
        &app.source_mode,
        app.managed_in_nix,
    ) else {
        return FirstImage::Unchecked;
    };
    if !manifest_ref_ok(&r.repo, &r.reference) {
        return FirstImage::Unknown;
    }
    host.image_presence(&r.repo, &r.reference)
}

/// What the tick needs beyond Retry's.
pub trait SettleHost: RetryHost {
    fn site(&mut self) -> Site;
    /// A HEAD of the box registry's manifest at repo:reference: present (2xx),
    /// missing (404), or unknown (anything else, or no answer). Called only
    /// with a reference [`manifest_ref_ok`] passed.
    fn image_presence(&mut self, repo: &str, reference: &str) -> FirstImage;
    /// Compare and clear the observed row under the writer lock. A
    /// replacement app or a changed image cannot inherit an earlier HEAD.
    fn mark_first_image(&mut self, observed: &App) -> bool;
    /// The file a register was last asked to write (`remember_register`'s).
    fn remembered_register(&mut self) -> Option<String>;
}

/// `settled`: nix has rendered the app, and not as awaiting its image.
fn settled(m: Option<&ManifestEntry>) -> bool {
    m.is_some_and(|m| !m.awaiting_image)
}

/// `settleNewApps`: one step for every new app, on every scheduler tick,
/// inside `scheduler::run_tick` (Node's step (e), after the fold, so a build
/// that just published is seen). Registered, then the marker cleared once
/// the image exists, then the Apply that sets it up, when that is all the
/// Apply would carry and not again after one it started failed.
pub fn settle_new_apps(
    host: &mut dyn SettleHost,
    ledger: &crate::ledger::Ledger,
) -> rusqlite::Result<()> {
    let records: Vec<App> = host
        .list_apps()
        .into_iter()
        .filter(|r| !r.managed_in_nix)
        .collect();
    let manifest = host.manifest();

    // Registered: unless a register is running, or the last one failed with
    // this same file, which the page shows with a Retry rather than a loop.
    let register = host.register_status();
    if register.state != "running" {
        let file = host
            .committed_registry()
            .as_deref()
            .and_then(|text| parse_committed_with_policy(text, host.public_client_settings()))
            .and_then(|c| register_file(&records, &c));
        if let Some(file) = file {
            let failed_same = register.state == "failed"
                && host.remembered_register().as_deref() == Some(file.text.as_str());
            if file.changed && !failed_same {
                let _ = register_awaiting(host, SETUP_ACTOR);
            }
        }
    }

    // The marker, once the image exists: asked of the registry only for an
    // app with a published build, or one whose image the box does not build.
    let site = SettleHost::site(host);
    for r in records.iter().filter(|r| r.awaiting_image) {
        let gated = crate::create::gated_reference(
            &site,
            &r.name,
            r.image.as_deref(),
            &r.source_mode,
            r.managed_in_nix,
        )
        .is_some();
        if gated {
            // Node takes ten newest rows, THEN chooses the first live
            // main build. An old success cannot hide a later failure.
            let newest = ledger.recent_builds(&r.id, 10)?.into_iter().find(|row| {
                row.lane == crate::builds::Lane::Main && row.publish == crate::builds::Publish::Live
            });
            if newest.is_none_or(|r| r.state != crate::builds::BuildState::Succeeded) {
                continue;
            }
        }
        if matches!(
            first_image(host, &site, r),
            FirstImage::Present | FirstImage::Unchecked
        ) && host.mark_first_image(r)
        {
            RetryHost::log(host, &format!("[setup] {}: first image published", r.name));
        }
    }

    // The Apply: only when setting new apps up is all it would carry.
    let names: Vec<String> = host
        .list_apps()
        .into_iter()
        .filter(|r| {
            !r.managed_in_nix
                && !r.awaiting_image
                && !settled(manifest.iter().rev().find(|m| m.name == r.name))
        })
        .map(|r| r.name)
        .collect();
    if names.is_empty() {
        return Ok(());
    }
    let apply = host.apply_status();
    if apply.state == "running" {
        return Ok(());
    }
    if let Some(last) = host.last_setup_apply() {
        let tried = apply.id.as_deref() == Some(last.id.as_str()) && apply.state == "failed";
        if tried && names.iter().all(|n| last.apps.contains(n)) {
            return Ok(());
        }
    }
    let _ = start_setup_apply(host, &names);
    Ok(())
}

/// What `registry.delete_app` needs beyond the register.
pub trait DeleteHost: RegisterHost {
    fn get_app(&mut self, name: &str) -> Option<App>;
    /// The row; its env, tasks, builds and deployments go with it.
    fn delete(&mut self, id: &str);
}

/// `deleteAppFn`: refuse what is not the registry's, delete, then commit the
/// awaiting entries again, so an app deleted before its first image leaves
/// apps.json at once. The register's answer is not the delete's: Node drops
/// it, and so does this. Err is what Node throws.
pub fn delete_app(host: &mut dyn DeleteHost, name: &str, actor: &str) -> Result<(), String> {
    let Some(record) = host.get_app(name) else {
        return Err(format!("no app named {name}"));
    };
    if record.managed_in_nix {
        return Err(format!(
            "{name} is declared by hand in Nix — remove it there, not here"
        ));
    }
    host.delete(&record.id);
    let _ = register_awaiting(host, actor);
    Ok(())
}
