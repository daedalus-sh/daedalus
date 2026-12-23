//! Project resolved app rows onto the v2 Nix contract and managed v1 file.
//! The adapter passes notes as Object.entries so JSON ordering survives a
//! Value round trip. Never log these inputs or echo parse errors.
use super::{encode, ordered};
use serde::{Deserialize, Serialize, Serializer};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Row {
    name: String,
    managed_in_nix: bool,
    awaiting_image: bool,
    stage: String,
    source_mode: String,
    deploy_enable: bool,
    image: Option<String>,
    hostname: Option<String>,
    postgres: bool,
    object_storage: bool,
    litellm: bool,
    prometheus: bool,
    mail: bool,
    auth_mode: String,
    auth_health_path: Option<String>,
    auth_isolated: bool,
    auth_allowed_groups: Option<Vec<String>>,
    auth_bypass_rule: Option<String>,
    egress_container: Option<String>,
    egress_host_port: Option<u16>,
    limit_cpus: Option<f64>,
    limit_memory_mb: Option<i32>,
    limit_pids: Option<i32>,
    description: String,
    env_vars: Vec<Variable>,
    tasks: Vec<Task>,
    notes: Vec<(String, String)>,
}

#[derive(Deserialize, Serialize, PartialEq)]
struct Variable {
    key: String,
    value: String,
    note: Option<String>,
}
#[derive(Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
struct Task {
    #[serde(rename(deserialize = "taskId"))]
    id: String,
    schedule: String,
    command: Vec<String>,
    timeout_sec: i32,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Document {
    #[serde(rename = "_generated")]
    _generated: &'static str,
    #[serde(rename = "_why")]
    _why: &'static str,
    schema_version: u8,
    #[serde(serialize_with = "ordered")]
    apps: BTreeMap<String, App>,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct App {
    stage: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    awaiting_image: bool,
    postgres: bool,
    object_storage: bool,
    litellm: bool,
    prometheus: bool,
    mail: bool,
    deploy: Deploy,
    image: Option<String>,
    hostname: Option<String>,
    egress: Option<Egress>,
    env: Vec<Variable>,
    tasks: Vec<Task>,
    auth: Auth,
    presentation: Presentation,
    resources: Resources,
    #[serde(serialize_with = "notes")]
    notes: Vec<(String, String)>,
}
#[derive(Deserialize, Serialize)]
struct Deploy {
    enable: bool,
}
#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Egress {
    container: String,
    host_port: Option<u16>,
}
#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Auth {
    mode: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    health_path: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    #[serde(default)]
    isolated: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    allowed_groups: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    bypass_rule: Option<String>,
}
#[derive(Deserialize, Serialize)]
struct Presentation {
    description: String,
}
#[derive(Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Resources {
    cpus: Option<serde_json::Number>,
    memory_mb: Option<i32>,
    pids: Option<i32>,
}

fn notes<S: Serializer>(pairs: &[(String, String)], s: S) -> Result<S::Ok, S::Error> {
    s.collect_map(pairs.iter().map(|(k, v)| (k, v)))
}

impl Row {
    fn project(self) -> Option<App> {
        // Only registry rows can be represented without losing sourceMode.
        if self.source_mode != "registry"
            || self
                .notes
                .iter()
                .map(|p| &p.0)
                .collect::<BTreeSet<_>>()
                .len()
                != self.notes.len()
        {
            return None;
        }
        let cpus = match self.limit_cpus {
            None => None,
            Some(n) if n.fract() == 0. && n.abs() <= i32::MAX as f64 => Some((n as i32).into()),
            Some(n) if (0.000001..1e9).contains(&n) => Some(serde_json::Number::from_f64(n)?),
            _ => return None,
        };
        Some(App {
            stage: self.stage,
            awaiting_image: self.awaiting_image,
            postgres: self.postgres,
            object_storage: self.object_storage,
            litellm: self.litellm,
            prometheus: self.prometheus,
            mail: self.mail,
            deploy: Deploy {
                enable: self.deploy_enable,
            },
            image: self.image,
            hostname: self.hostname,
            egress: self
                .egress_container
                .filter(|s| !s.is_empty())
                .map(|container| Egress {
                    container,
                    host_port: self.egress_host_port,
                }),
            env: self.env_vars,
            tasks: self.tasks,
            auth: Auth {
                mode: self.auth_mode,
                health_path: self.auth_health_path.filter(|s| !s.is_empty()),
                isolated: self.auth_isolated,
                allowed_groups: self.auth_allowed_groups,
                bypass_rule: self.auth_bypass_rule.filter(|s| !s.is_empty()),
            },
            presentation: Presentation {
                description: self.description,
            },
            resources: Resources {
                cpus,
                memory_mb: self.limit_memory_mb,
                pids: self.limit_pids,
            },
            notes: self.notes,
        })
    }
}

/// A managed registry keeps the existing Nix contract under a v1 envelope.
/// The optional vault bundle is resolved by convention, never read here.
pub const MANAGED: &str = "{\"managedBy\":\"daedalus\",\"version\":1,\n";

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Build {
    build_on_box: bool,
    build_strategy: String,
    build_publish: String,
    railpack_env: BTreeMap<String, String>,
}

/// Both the Apply verifier and the deploy platform use this encoder. The
/// legacy renderer remains byte-for-byte unchanged until explicit conversion.
pub fn managed_document(apps: BTreeMap<String, serde_json::Value>) -> Option<Vec<u8>> {
    let object = serde_json::json!({"apps": apps, "schemaVersion": 2});
    let mut bytes = MANAGED.as_bytes().to_vec();
    bytes.extend_from_slice(encode(&object)?.strip_prefix(b"{\n")?);
    Some(bytes)
}

pub fn managed_entry(
    name: &str,
    mut entry: serde_json::Value,
    build: &serde_json::Value,
) -> Option<serde_json::Value> {
    // JavaScript renders whole numbers without a decimal point. PostgreSQL
    // real and JSON can otherwise give the same CPU limit two spellings.
    if let Some(cpus) = entry.pointer_mut("/resources/cpus") {
        if let Some(n) = cpus
            .as_f64()
            .filter(|n| n.fract() == 0. && n.abs() <= i32::MAX as f64)
        {
            *cpus = serde_json::Value::from(n as i32);
        }
    }
    let fields = entry.as_object_mut()?;
    fields.insert("sourceMode".into(), "registry".into());
    fields.insert(
        "build".into(),
        serde_json::to_value(Build::deserialize(build).ok()?).ok()?,
    );
    fields.insert(
        "variables".into(),
        serde_json::json!({"optionalBundle": format!("vault/apps/{name}-env.sops")}),
    );
    Some(entry)
}

pub fn render(rows: &serde_json::Value) -> Option<Vec<u8>> {
    let mut apps = BTreeMap::new();
    let mut desired = BTreeMap::new();
    let managed = rows.as_array()?.iter().any(|r| r.get("build").is_some());
    let mut seen = BTreeSet::new();
    for value in rows.as_array()? {
        let r = Row::deserialize(value).ok()?;
        if !seen.insert(r.name.clone()) {
            return None;
        }
        if r.managed_in_nix {
            continue;
        }
        // The ASCII app alphabet sorts identically in the legacy locale.
        if r.name.is_empty()
            || !r
                .name
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        {
            return None;
        }
        let name = r.name.clone();
        let projected = r.project()?;
        if managed {
            let entry = managed_entry(
                &name,
                serde_json::to_value(projected).ok()?,
                value.get("build")?,
            )?;
            desired.insert(name, entry);
        } else {
            apps.insert(name, projected);
        }
    }
    if managed {
        return managed_document(desired);
    }
    encode(&Document {
        _generated: GENERATED,
        _why: WHY,
        schema_version: 2,
        apps,
    })
}
const GENERATED: &str = "GENERATED FILE — do not edit by hand. This is the Nix-facing contract of the daedalus app registry (stacks/daedalus). The authoritative copy lives in daedalus’s `apps` table; this file is exported from it by the Apply flow, committed, and read by declarations.nix. Editing it here will be overwritten on the next Apply, and daedalus will show the app as drifted until then.";
const WHY: &str = "Nix eval is pure and a flake only sees git-tracked files, so nixos-rebuild cannot query Postgres. Exporting to a committed file is what keeps `the repo IS the system` true: a fresh checkout rebuilds this exact box with no database in the loop.";

/// Resolved manifest input. The DB task's id is a UUID, while its taskId
/// corresponds to the manifest task's id. Never compare the database UUID.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Manifest {
    stage: String,
    #[serde(default)]
    awaiting_image: bool,
    source_mode: Option<String>,
    deploy: Option<Deploy>,
    image: Option<String>,
    hostname: Option<String>,
    postgres: bool,
    #[serde(default)]
    object_storage: bool,
    litellm: bool,
    prometheus: bool,
    #[serde(default)]
    mail: bool,
    auth: Auth,
    egress: Option<Egress>,
    #[serde(default)]
    resources: Resources,
    presentation: Presentation,
    #[serde(default)]
    notes: BTreeMap<String, String>,
    #[serde(default)]
    env: Vec<Variable>,
    #[serde(default)]
    tasks: Vec<ManifestTask>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ManifestTask {
    id: String,
    schedule: String,
    command: Vec<String>,
    timeout_sec: i32,
}

/// Compare before rendering. None means a malformed comparison, never an
/// empty preview. An absent entry means a new app, not an unreadable file.
pub fn changes(
    record: &serde_json::Value,
    manifest: Option<&serde_json::Value>,
    secrets_moved: bool,
) -> Option<Vec<&'static str>> {
    let moved = moves(record, manifest, secrets_moved)?;
    Some(moved.into_iter().map(|(name, _)| name).collect())
}

/// The same with the old and the new value of each plain field.
pub(super) fn moves(
    record: &serde_json::Value,
    manifest: Option<&serde_json::Value>,
    secrets_moved: bool,
) -> Option<Vec<super::preview::Moved>> {
    let r = Row::deserialize(record).ok()?;
    let mut fields = Vec::new();
    if r.managed_in_nix {
        return Some(fields);
    }
    if !r.awaiting_image {
        let m = match manifest {
            Some(value) => Some(Manifest::deserialize(value).ok()?),
            None => None,
        };
        if let Some(m) = m.filter(|m| !m.awaiting_image) {
            let source = m.source_mode.as_deref().unwrap_or("registry");
            let mut notes = BTreeMap::new();
            for (key, value) in r.notes {
                if notes.insert(key, value).is_some() {
                    return None;
                }
            }
            macro_rules! field {
                ($label:literal,$db:expr,$built:expr) => {
                    let (db, built) = (&$db, &$built);
                    if db != built {
                        fields.push(($label, super::preview::said(built, db)));
                    }
                };
            }
            field!("stage", r.stage, m.stage);
            field!("sourceMode", r.source_mode, source);
            field!(
                "deployEnable",
                r.deploy_enable,
                m.deploy.map_or(source == "registry", |d| d.enable)
            );
            field!("image", r.image, m.image);
            field!("hostname", r.hostname, m.hostname);
            field!("postgres", r.postgres, m.postgres);
            field!("objectStorage", r.object_storage, m.object_storage);
            field!("litellm", r.litellm, m.litellm);
            field!("prometheus", r.prometheus, m.prometheus);
            field!("mail", r.mail, m.mail);
            field!("authMode", r.auth_mode, m.auth.mode);
            field!("authHealthPath", r.auth_health_path, m.auth.health_path);
            field!("authIsolated", r.auth_isolated, m.auth.isolated);
            field!(
                "authAllowedGroups",
                r.auth_allowed_groups,
                m.auth.allowed_groups
            );
            field!("authBypassRule", r.auth_bypass_rule, m.auth.bypass_rule);
            field!(
                "egressContainer",
                r.egress_container.as_deref(),
                m.egress.as_ref().map(|e| e.container.as_str())
            );
            field!(
                "egressHostPort",
                r.egress_host_port,
                m.egress.and_then(|e| e.host_port)
            );
            field!(
                "limitCpus",
                r.limit_cpus,
                m.resources.cpus.and_then(|n| n.as_f64())
            );
            field!("limitMemoryMb", r.limit_memory_mb, m.resources.memory_mb);
            field!("limitPids", r.limit_pids, m.resources.pids);
            field!("description", r.description, m.presentation.description);
            field!("notes", notes, m.notes);
            // Named, never shown: a variable may hold what its owner would not put on a bar.
            if r.env_vars != m.env {
                fields.push(("env", None));
            }
            if r.tasks
                .iter()
                .map(|t| (&t.id, &t.schedule, &t.command, t.timeout_sec))
                .ne(m
                    .tasks
                    .iter()
                    .map(|t| (&t.id, &t.schedule, &t.command, t.timeout_sec)))
            {
                fields.push(("tasks", None));
            }
        } else {
            fields.push(("set up", None));
        }
    }
    if secrets_moved {
        fields.push(("secrets", None));
    }
    Some(fields)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn ordered_rows_and_task_identity() {
        let mut row = json!({
            "name":"demo","managedInNix":false,"awaitingImage":false,"stage":"lab",
            "sourceMode":"registry","deployEnable":true,"postgres":true,"objectStorage":false,
            "litellm":false,"prometheus":false,"mail":false,"authMode":"none","authIsolated":false,
            "description":"demo","notes":[["z","first"],["a","last"]],"limitCpus":2.0,
            "envVars":[{"key":"K","value":"a=b"}],
            "tasks":[{"id":"db-only","taskId":"job","schedule":"weekly","command":["a","b c"],"timeoutSec":5}]
        });
        let bytes = render(&json!([row])).unwrap();
        let text = std::str::from_utf8(&bytes).unwrap();
        assert!(text.find("first").unwrap() < text.find("last").unwrap());
        assert!(text.contains("\"cpus\": 2,"));
        assert!(!text.contains("db-only"));
        let doc: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        let app = Some(&doc["apps"]["demo"]);
        assert!(changes(&row, app, false).unwrap().is_empty());
        row["tasks"][0]["command"] = json!(["a b", "c"]);
        row["notes"] = json!([["a", "last"], ["z", "first"]]);
        assert_eq!(changes(&row, app, true).unwrap(), ["tasks", "secrets"]);
        assert!(render(&json!([row, row])).is_none());
        row["notes"] = json!([["a", "last"], ["a", "first"]]);
        assert!(render(&json!([row])).is_none());
        assert!(changes(&row, app, false).is_none());
    }

    #[test]
    fn plain_values_say_what_they_were_and_what_they_become() {
        let mut row = json!({
            "name":"demo","managedInNix":false,"awaitingImage":false,"stage":"lab",
            "sourceMode":"registry","deployEnable":true,"postgres":true,"objectStorage":false,
            "litellm":false,"prometheus":false,"mail":false,"authMode":"none","authIsolated":false,
            "description":"demo","notes":[],"limitCpus":2.0,
            "envVars":[{"key":"K","value":"private"}],"tasks":[]
        });
        let bytes = render(&json!([row])).unwrap();
        let doc: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        row["stage"] = json!("live");
        row["mail"] = json!(true);
        row["limitCpus"] = json!(null);
        row["envVars"][0]["value"] = json!("other");
        let moved = moves(&row, Some(&doc["apps"]["demo"]), false).unwrap();
        let said = |a: &str, b: &str| Some((a.to_string(), b.to_string()));
        assert_eq!(
            moved,
            [
                ("stage", said("lab", "live")),
                ("mail", said("off", "on")),
                ("limitCpus", said("2", "none")),
                ("env", None),
            ]
        );
    }
}
