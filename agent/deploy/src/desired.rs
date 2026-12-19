//! The managed v1 app registry. The application name is the durable site ID.
//! Database IDs, timestamps and GitHub's observed repository ID stay with
//! history. The encrypted bundle is optional, addressed only by its slot.
//! Nothing here writes the checkout. Only the current registry owner can
//! publish through the site's serialized writer.
use std::collections::{BTreeMap, BTreeSet};

use daedalus_controller_core::render::registry::{managed_document, managed_entry};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::apps::{export_entry, App, ManifestEntry, TaskRow};
use crate::builds::is_app_name;
use crate::mirror::Checkpoint;
use crate::ojson::OJson;
use crate::registry::{self, Ordered};
use crate::verbs::is_secret_name;

type Result<T> = std::result::Result<T, &'static str>;

/// Independent host approval of a public browser setting whose name the
/// reveal path masks. The key, the app and the exact UTF-8 bytes are bound.
/// The registry and the request cannot add their own exceptions.
#[derive(Clone, Default, PartialEq, Eq, Deserialize, serde::Serialize)]
#[serde(transparent)]
pub struct PublicClientSettings(BTreeMap<String, BTreeMap<String, String>>);

impl PublicClientSettings {
    pub fn from_export(data: &Value) -> Self {
        data.get("publicClientSettings")
            .and_then(|v| Self::deserialize(v).ok())
            .unwrap_or_default()
    }

    fn permits(&self, app: &str, key: &str, value: &str) -> bool {
        match self.0.get(app).and_then(|settings| settings.get(key)) {
            Some(expected) => {
                !value.is_empty() && *expected == format!("{:x}", Sha256::digest(value.as_bytes()))
            }
            None => !is_secret_name(key),
        }
    }
}

fn build(row: &App) -> Value {
    json!({
        "buildOnBox": row.build_on_box,
        "buildStrategy": row.build_strategy,
        "buildPublish": row.build_publish,
        "railpackEnv": row.railpack_env.value(),
    })
}

pub(crate) fn entry(row: &App, policy: &PublicClientSettings) -> Result<Value> {
    if row.managed_in_nix || !is_app_name(&row.name) || row.source_mode != "registry" {
        return Err("apps.sourceMode or app ID");
    }
    if !registry::APP_STAGES.contains(&row.stage.as_str()) {
        return Err("apps.stage");
    }
    if !registry::AUTH_MODES.contains(&row.auth_mode.as_str())
        || row
            .auth_health_path
            .as_deref()
            .is_some_and(|s| !s.starts_with('/'))
        || row.auth_bypass_rule.as_deref() == Some("")
        || (row.auth_mode == "proxy" && (row.auth_health_path.is_none() || row.stage == "off"))
    {
        return Err("apps.auth");
    }
    if !matches!((&row.egress_container, row.egress_host_port), (None, None))
        && !matches!((&row.egress_container, row.egress_host_port), (Some(c), Some(1..=65535)) if !c.is_empty())
    {
        return Err("apps.egress");
    }
    if row
        .limit_cpus
        .as_ref()
        .is_some_and(|v| !v.as_f64().is_some_and(|n| n > 0.))
        || row.limit_memory_mb.is_some_and(|n| n <= 0)
        || row.limit_pids.is_some_and(|n| n <= 0)
    {
        return Err("apps.resources");
    }
    if row
        .env_vars
        .iter()
        .any(|v| !policy.permits(&row.name, &v.key, &v.value))
    {
        return Err("apps.env requires a vault slot");
    }
    for (path, map) in [
        ("apps.notes", &row.notes),
        ("apps.build.railpackEnv", &row.railpack_env),
    ] {
        let OJson::Object(pairs) = map else {
            return Err(path);
        };
        if pairs.iter().any(|(_, v)| !matches!(v, OJson::String(_)))
            || pairs.iter().map(|(k, _)| k).collect::<BTreeSet<_>>().len() != pairs.len()
        {
            return Err(path);
        }
    }
    let mut settings = build(row);
    settings["app"] = row.name.clone().into();
    registry::validate_build_settings(&settings).map_err(|_| "apps.build")?;
    let projected = export_entry(row).value();
    registry::validate_env_vars(&projected["env"]).map_err(|_| "apps.env")?;
    registry::validate_app_patch(&Ordered(vec![("tasks".into(), projected["tasks"].clone())]))
        .map_err(|_| "apps.tasks")?;
    if row.tasks.iter().any(|t| !registry::is_task_id(&t.task_id)) {
        return Err("apps.tasks.id");
    }
    managed_entry(&row.name, projected, &build(row)).ok_or("apps.build")
}

/// Deterministic bytes for the single Apply and registration writer.
pub fn export(rows: &[App]) -> Result<Vec<u8>> {
    export_with_policy(rows, &PublicClientSettings::default())
}

pub fn export_with_policy(rows: &[App], policy: &PublicClientSettings) -> Result<Vec<u8>> {
    let mut names = BTreeSet::new();
    let mut apps = BTreeMap::new();
    for row in rows {
        if !names.insert(&row.name) {
            return Err("apps duplicate ID");
        }
        if !row.managed_in_nix {
            apps.insert(row.name.clone(), entry(row, policy)?);
        }
    }
    managed_document(apps).ok_or("apps encoding")
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Document {
    managed_by: String,
    version: u8,
    schema_version: u8,
    apps: BTreeMap<String, Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Build {
    build_strategy: String,
    build_publish: String,
    build_on_box: bool,
    railpack_env: Value,
}

/// Decode without a database. Store-only facts must be joined by the
/// controller before scheduling or reporting a build.
pub fn import(bytes: &[u8]) -> Result<Vec<App>> {
    import_with_policy(bytes, &PublicClientSettings::default())
}

pub fn import_with_policy(bytes: &[u8], policy: &PublicClientSettings) -> Result<Vec<App>> {
    let doc: Document = serde_json::from_slice(bytes).map_err(|_| "apps document")?;
    if doc.managed_by != "daedalus" || doc.version != 1 || doc.schema_version != 2 {
        return Err("apps version");
    }
    let mut rows = Vec::with_capacity(doc.apps.len());
    for (name, mut value) in doc.apps {
        let fields = value.as_object_mut().ok_or("apps entry")?;
        fields.insert("name".into(), name.into());
        fields.insert("managedInNix".into(), false.into());
        let build: Build = serde_json::from_value(fields.remove("build").ok_or("apps.build")?)
            .map_err(|_| "apps.build")?;
        let app: ManifestEntry = serde_json::from_value(value).map_err(|_| "apps entry")?;
        rows.push(App {
            id: String::new(),
            name: app.name,
            stage: app.stage,
            awaiting_image: app.awaiting_image,
            managed_in_nix: false,
            source_mode: app.source_mode,
            deploy_enable: app.deploy.ok_or("apps.deploy")?.enable,
            image: app.image,
            hostname: app.hostname,
            postgres: app.postgres,
            object_storage: app.object_storage,
            litellm: app.litellm,
            prometheus: app.prometheus,
            mail: app.mail,
            auth_mode: app.auth.mode,
            auth_health_path: app.auth.health_path,
            auth_isolated: app.auth.isolated,
            auth_allowed_groups: app.auth.allowed_groups,
            auth_bypass_rule: app.auth.bypass_rule,
            egress_container: app.egress.as_ref().map(|e| e.container.clone()),
            egress_host_port: app.egress.and_then(|e| e.host_port),
            limit_cpus: app.resources.cpus,
            limit_memory_mb: app.resources.memory_mb,
            limit_pids: app.resources.pids,
            description: app.presentation.description,
            notes: OJson::jsonb(&json!(app.notes)),
            github_repo_id: None,
            build_strategy: build.build_strategy,
            build_publish: build.build_publish,
            railpack_env: OJson::jsonb(&build.railpack_env),
            build_on_box: build.build_on_box,
            updated_at: String::new(),
            env_vars: app.env,
            tasks: app
                .tasks
                .into_iter()
                .map(|task| TaskRow {
                    task_id: task.id,
                    schedule: task.schedule,
                    command: task.command,
                    timeout_sec: task.timeout_sec,
                })
                .collect(),
        });
    }
    // Re-encoding from typed rows rejects unknown fields, duplicate map keys,
    // changed slot references, noncanonical ordering and missing defaults.
    if export_with_policy(&rows, policy)? != bytes {
        return Err("apps noncanonical or unexpected field");
    }
    Ok(rows)
}

/// A transfer proof binds the exact managed file, checkout and registry
/// generation. Recheck under the writer pause after the mirror catches up.
pub struct Transfer {
    head: String,
    at: Checkpoint,
    file: Vec<u8>,
    policy: PublicClientSettings,
}

impl Transfer {
    pub fn preview(head: &str, at: Checkpoint, file: &[u8], rows: &[App]) -> Result<Self> {
        Self::preview_with_policy(head, at, file, rows, &PublicClientSettings::default())
    }

    pub fn preview_with_policy(
        head: &str,
        at: Checkpoint,
        file: &[u8],
        rows: &[App],
        policy: &PublicClientSettings,
    ) -> Result<Self> {
        if head.is_empty() || at.epoch == [0; 16] || at.position < 0 {
            return Err("apps missing revision");
        }
        import_with_policy(file, policy)?;
        if export_with_policy(rows, policy)? != file {
            return Err("apps database and file differ");
        }
        Ok(Self {
            head: head.into(),
            at,
            file: file.into(),
            policy: policy.clone(),
        })
    }

    pub fn verify(&self, head: &str, at: Checkpoint, file: &[u8], rows: &[App]) -> Result<()> {
        self.verify_with_policy(head, at, file, rows, &PublicClientSettings::default())
    }

    pub fn verify_with_policy(
        &self,
        head: &str,
        at: Checkpoint,
        file: &[u8],
        rows: &[App],
        policy: &PublicClientSettings,
    ) -> Result<()> {
        if head != self.head
            || at != self.at
            || file != self.file
            || policy != &self.policy
            || export_with_policy(rows, policy)? != self.file
        {
            return Err("apps changed since export");
        }
        Ok(())
    }
}
