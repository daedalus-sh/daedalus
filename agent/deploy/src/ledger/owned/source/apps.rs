//! Registry changes use the same path as registry.save_app / app.update.
//! Publishing facts and sealed key *names* are read before opening the
//! transaction. The caller holds the site lock across that read and save.
use super::*;
use crate::{
    apps::{EnvRow, ManifestEntry, TaskRow},
    builds::is_app_name,
    desired::{export_with_policy, PublicClientSettings},
    registry::{self, AppPatch, AppRecord, NewApp, Ordered, Saved},
};
use rusqlite::Transaction;
use std::collections::BTreeMap;

pub struct Publishing<'a> {
    pub base_domain: &'a str,
    pub taken_hostnames: &'a [String],
    pub manifest_names: &'a [String],
    pub reserved_labels: &'a BTreeMap<String, String>,
    pub secret_keys: &'a [String],
    pub policy: &'a PublicClientSettings,
}

fn trim(s: &str) -> &str {
    s.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}')
}
fn normalized(s: Option<&str>) -> Option<&str> {
    s.map(trim).filter(|v| !v.is_empty())
}
impl Publishing<'_> {
    fn hostname_error(&self, own: Option<&str>, s: &str) -> Option<String> {
        let h = trim(s).to_lowercase();
        if h.is_empty() {
            return None;
        }
        if Some(h.as_str()) != own && self.taken_hostnames.contains(&h) {
            return Some(format!("{h} is already published by something else on this box. Two traefik routers on one host is a build failure, not a race."));
        }
        let domain = self.base_domain;
        let Some(label) = h.strip_suffix(&format!(".{domain}")) else {
            return Some(format!("must end in .{domain}, the only domain with a wildcard cert, a tunnel and DNS on this box."));
        };
        if label.is_empty() {
            return Some(format!("needs a name in front of .{domain}."));
        }
        if label.contains('.') {
            return Some(format!("only one level under {domain}. The wildcard cert matches a single label, so \"{h}\" would serve the wrong certificate."));
        }
        if label.starts_with('-')
            || label.ends_with('-')
            || !label
                .bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
        {
            return Some("may use lowercase letters, digits and inner hyphens only.".into());
        }
        self.reserved_labels
            .get(label)
            .filter(|s| !s.is_empty())
            .map(|why| format!("{label} {why} Pick another name."))
    }
}

fn uuid(tx: &Transaction<'_>) -> Result<String> {
    let mut b = tx.query_row("SELECT randomblob(16)", [], |r| r.get::<_, [u8; 16]>(0))?;
    b[6] = (b[6] & 15) | 64;
    b[8] = (b[8] & 63) | 128;
    let s = format!("{:032x}", u128::from_be_bytes(b));
    Ok(format!(
        "{}-{}-{}-{}-{}",
        &s[..8],
        &s[8..12],
        &s[12..16],
        &s[16..20],
        &s[20..]
    ))
}

fn insert(tx: &Transaction<'_>, table: Table, v: Value) -> Result<()> {
    let id = table.key(&v)?;
    let image = v.to_string();
    ensure!(
        image.len() <= 8 * 1024 * 1024 && representable(&v),
        "invalid app image"
    );
    tx.execute(
        "INSERT INTO deploy_source(name,id,image) VALUES(?,?,?)",
        params![table.name(), id, image],
    )?;
    Ok(())
}

fn begin(db: &mut Connection) -> Result<Transaction<'_>> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    active(&tx)?;
    if tx.table_exists(None, "apply_operations")? {
        ensure!(
            !tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM apply_operations WHERE state IN ('intent','started'))",
                [],
                |r| r.get::<_, bool>(0)
            )?,
            "Apply in progress"
        );
    }
    ensure!(!tx.query_row("SELECT EXISTS(SELECT 1 FROM runs WHERE state IN ('pending','uncertain') AND (family='site.apply' OR target='site/apps.json'))",[],|r|r.get::<_,bool>(0))?,"registry publication in progress");
    Ok(tx)
}

fn finish(tx: Transaction<'_>, policy: &PublicClientSettings) -> Result<()> {
    export_with_policy(&Ledger::owned_apps_in(&tx)?, policy).map_err(anyhow::Error::msg)?;
    tx.commit()?;
    Ok(())
}

fn app(tx: &Transaction<'_>, name: &str) -> Result<App> {
    let a = Ledger::owned_apps_in(tx)?
        .into_iter()
        .find(|a| a.name == name)
        .context("unknown app")?;
    ensure!(!a.managed_in_nix, "Nix-declared app is read-only");
    Ok(a)
}

fn remove_children(tx: &Transaction<'_>, name: Table, id: &str) -> Result<()> {
    tx.execute(
        "DELETE FROM deploy_source WHERE name=? AND json_extract(image,'$.app_id')=?",
        params![name.name(), id],
    )?;
    Ok(())
}
fn children(
    tx: &Transaction<'_>,
    id: &str,
    env: Option<&[EnvRow]>,
    tasks: Option<&[TaskRow]>,
) -> Result<()> {
    if let Some(rows) = env {
        remove_children(tx, Table::AppEnvVars, id)?;
        for (i, r) in rows.iter().enumerate() {
            insert(
                tx,
                Table::AppEnvVars,
                json!({"id":uuid(tx)?,"app_id":id,"key":r.key,"value":r.value,"note":r.note,"position":i}),
            )?;
        }
    }
    if let Some(rows) = tasks {
        remove_children(tx, Table::AppTasks, id)?;
        for (i, r) in rows.iter().enumerate() {
            insert(
                tx,
                Table::AppTasks,
                json!({"id":uuid(tx)?,"app_id":id,"task_id":r.task_id,"schedule":r.schedule,"command":r.command,"timeout_sec":r.timeout_sec,"position":i}),
            )?;
        }
    }
    Ok(())
}

/// Replace individual columns so a change never rewrites PostgreSQL-only
/// metadata or changes the precision of an unrelated JSON number.
fn columns(tx: &Transaction<'_>, id: &str, changes: Value) -> Result<()> {
    for (field, v) in changes.as_object().context("invalid app changes")? {
        let mut value = v.clone();
        match field.as_str() {
            "limit_cpus" if !v.is_null() => {
                let cpu = v.as_f64().context("invalid CPU limit")? as f32;
                ensure!(cpu.is_finite() && cpu > 0.0, "CPU limit out of range");
                value = serde_json::from_str(&cpu.to_string())?;
            }
            "limit_memory_mb" | "limit_pids" | "egress_host_port" if !v.is_null() => {
                let n = v.as_f64().context("invalid integer")?;
                ensure!(
                    n.fract() == 0.0 && n >= 1.0 && n <= i32::MAX as f64,
                    "app integer out of range"
                );
                value = Value::from(n as i32);
            }
            _ => {}
        }
        let encoded = value.to_string();
        ensure!(representable(&value), "invalid text");
        ensure!(tx.execute("UPDATE deploy_source SET image=json_set(image,?,json(?)) WHERE name='apps' AND id=? AND json_type(image,?) IS NOT NULL",params![format!("$.{field}"),encoded,id,format!("$.{field}")])?==1,"missing source column");
    }
    Ok(())
}

struct Edit<'a> {
    app: &'a App,
    facts: &'a Publishing<'a>,
    patch: Option<AppPatch>,
}
impl registry::Registry for Edit<'_> {
    fn app(&mut self, name: &str) -> Option<AppRecord> {
        let a = self.app;
        (a.name == name).then(|| AppRecord {
            id: a.id.clone(),
            name: a.name.clone(),
            managed_in_nix: a.managed_in_nix,
            source_mode: a.source_mode.clone(),
            stage: a.stage.clone(),
            auth_mode: a.auth_mode.clone(),
            auth_health_path: a.auth_health_path.clone(),
            hostname: a.hostname.clone(),
        })
    }
    fn secret_keys(&mut self, _: &str) -> Vec<String> {
        self.facts.secret_keys.to_vec()
    }
    fn hostname_error(&mut self, record: &AppRecord, hostname: &str) -> Option<String> {
        let own = record
            .hostname
            .clone()
            .unwrap_or_else(|| format!("{}.{}", record.name, self.facts.base_domain));
        self.facts.hostname_error(Some(&own), hostname)
    }
    fn write(&mut self, _: &str, patch: &AppPatch) -> std::result::Result<(), String> {
        self.patch = Some(patch.clone());
        Ok(())
    }
}

fn sql_column(k: &str) -> Result<&str> {
    Ok(match k {
        "stage" | "image" | "hostname" | "description" | "postgres" | "litellm" | "prometheus"
        | "mail" => k,
        "objectStorage" => "object_storage",
        "deployEnable" => "deploy_enable",
        "authMode" => "auth_mode",
        "authHealthPath" => "auth_health_path",
        "limitCpus" => "limit_cpus",
        "limitMemoryMb" => "limit_memory_mb",
        "limitPids" => "limit_pids",
        "buildOnBox" => "build_on_box",
        "buildStrategy" => "build_strategy",
        "buildPublish" => "build_publish",
        "railpackEnv" => "railpack_env",
        _ => anyhow::bail!("invalid registry column"),
    })
}

/// The only registry errors fit for the MCP caller. Never forward a
/// database, file, export or other infrastructure error to a tool.
#[derive(Debug)]
pub struct SaveRefusal(pub String);
impl std::fmt::Display for SaveRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("registry edit refused")
    }
}
impl std::error::Error for SaveRefusal {}

impl Ledger {
    pub fn save_owned_app(
        &mut self,
        name: &str,
        raw: &Ordered,
        facts: &Publishing<'_>,
        now: i64,
    ) -> Result<Saved> {
        let tx = begin(&mut self.db)?;
        let current = Ledger::owned_apps_in(&tx)?
            .into_iter()
            .find(|a| a.name == name)
            .ok_or_else(|| SaveRefusal(format!("no app named {name}")))?;
        let mut edit = Edit {
            app: &current,
            facts,
            patch: None,
        };
        let saved = registry::save_app(&mut edit, name, raw).map_err(SaveRefusal)?;
        if let Some(p) = edit.patch {
            let env = p.env.map(|v| {
                v.into_iter()
                    .map(|e| EnvRow {
                        key: e.key,
                        value: e.value,
                        note: e.note,
                    })
                    .collect::<Vec<_>>()
            });
            let tasks = p.tasks.map(|v| {
                v.into_iter()
                    .map(|t| TaskRow {
                        task_id: t.id,
                        schedule: t.schedule,
                        command: t.command,
                        timeout_sec: t.timeout_sec,
                    })
                    .collect::<Vec<_>>()
            });
            let mut changed = json!({"updated_at":timestamp(now)?});
            for (k, v) in p.columns {
                changed[sql_column(&k)?] = v;
            }
            columns(&tx, &current.id, changed)?;
            children(&tx, &current.id, env.as_deref(), tasks.as_deref())?;
            finish(tx, facts.policy)?;
        }
        Ok(saved)
    }

    pub fn set_owned_build_settings(
        &mut self,
        input: &Value,
        policy: &PublicClientSettings,
    ) -> Result<()> {
        let (name, patch) = registry::validate_build_settings(input).map_err(anyhow::Error::msg)?;
        let tx = begin(&mut self.db)?;
        let current = app(&tx, &name)?;
        ensure!(
            current.source_mode != "local",
            "local working tree has no builds"
        );
        let mut changed = json!({});
        for (k, v) in serde_json::to_value(patch)?
            .as_object()
            .context("invalid build patch")?
        {
            changed[sql_column(k)?] = v.clone();
        }
        columns(&tx, &current.id, changed)?;
        finish(tx, policy)
    }

    pub fn mark_first_image(&mut self, observed: &App) -> Result<bool> {
        let tx = begin(&mut self.db)?;
        let current = Self::owned_apps_in(&tx)?
            .into_iter()
            .find(|a| a.id == observed.id);
        if !observed.awaiting_image || observed.managed_in_nix || current.as_ref() != Some(observed)
        {
            return Ok(false);
        }
        columns(&tx, &observed.id, json!({"awaiting_image":false}))?;
        tx.commit()?;
        Ok(true)
    }

    pub fn delete_owned_app(&mut self, name: &str) -> Result<()> {
        let tx = begin(&mut self.db)?;
        let record = app(&tx, name)?;
        for t in [Table::AppEnvVars, Table::AppTasks] {
            remove_children(&tx, t, &record.id)?;
        }
        tx.execute("DELETE FROM deploy_builds WHERE app_id=?", [&record.id])?;
        tx.execute(
            "DELETE FROM deploy_deployments WHERE app_id=?",
            [&record.id],
        )?;
        tx.execute(
            "DELETE FROM deploy_source WHERE name='apps' AND id=?",
            [&record.id],
        )?;
        tx.commit()?;
        Ok(())
    }
}

impl Ledger {
    pub fn create_owned_app(
        &mut self,
        input: &NewApp,
        facts: &Publishing<'_>,
        now: i64,
    ) -> Result<String> {
        let name = trim(&input.name).to_lowercase();
        let tx = begin(&mut self.db)?;
        let rows = Self::owned_apps_in(&tx)?;
        ensure!(!name.is_empty() && is_app_name(&name), "invalid app name");
        ensure!(
            !rows.iter().any(|a| a.name == name) && !facts.manifest_names.contains(&name),
            "app already declared"
        );
        ensure!(
            facts
                .reserved_labels
                .get(&name)
                .is_none_or(String::is_empty),
            "reserved app name"
        );
        registry::validate_new_app(
            serde_json::to_value(input)?
                .as_object()
                .context("invalid app")?,
        )
        .map_err(anyhow::Error::msg)?;
        let hostname = normalized(input.hostname.as_deref()).map(str::to_lowercase);
        let host = hostname
            .clone()
            .unwrap_or_else(|| format!("{name}.{}", facts.base_domain));
        if let Some(why) = facts.hostname_error(None, &host) {
            anyhow::bail!("hostname {why}");
        }
        let at = timestamp(now)?;
        let row = json!({
 "id":uuid(&tx)?,"name":name,"stage":input.stage,"managed_in_nix":false,"source_mode":"registry",
 "image":normalized(input.image.as_deref()),"postgres":input.postgres,"object_storage":input.object_storage,
 "litellm":input.litellm,"prometheus":input.prometheus,"mail":false,"auth_mode":"native",
 "auth_health_path":"/api/healthz","auth_isolated":false,"auth_allowed_groups":null,"auth_bypass_rule":null,
 "egress_container":null,"egress_host_port":null,"description":trim(&input.description),"notes":{},
 "created_at":at,"updated_at":at,"limit_cpus":null,"limit_memory_mb":null,"limit_pids":null,
 "hostname":hostname,"deploy_enable":true,"github_repo_id":null,"build_strategy":"auto",
 "build_publish":"live","railpack_env":{},"build_on_box":registry::box_build_refusal(&name).is_none(),"awaiting_image":true});
        insert(&tx, Table::Apps, row)?;
        finish(tx, facts.policy)?;
        Ok(name)
    }

    /// Restore exactly the manifest-owned columns, retaining the build policy
    /// and observed repository link, neither of which is a manifest column.
    pub fn revert_owned_app(
        &mut self,
        m: &ManifestEntry,
        facts: &Publishing<'_>,
        now: i64,
    ) -> Result<()> {
        let tx = begin(&mut self.db)?;
        revert(&tx, m, facts.secret_keys, now)?;
        finish(tx, facts.policy)
    }

    /// Restore only the applied manifest columns. Compare the registry to
    /// the exact preview before touching any row. A failed restore or final
    /// export rolls back both the apps and the draft.
    pub fn discard_owned(
        &mut self,
        registry: &[u8],
        entries: &[(&ManifestEntry, Vec<String>)],
        policy: &PublicClientSettings,
        draft: Option<i64>,
        now: i64,
    ) -> Result<bool> {
        use daedalus_store::{draft::Write, Store};
        let tx = begin(&mut self.db)?;
        let snapshot =
            export_with_policy(&Ledger::owned_apps_in(&tx)?, policy).map_err(anyhow::Error::msg)?;
        ensure!(snapshot == registry, "registry changed during discard");
        for (m, keys) in entries {
            ensure!(
                !m.awaiting_image && is_app_name(&m.name),
                "not an applied registry app"
            );
            revert(&tx, m, keys, now)?;
        }
        let dropped = match draft {
            Some(revision) => match Store::draft_write_in(&tx, revision, None, "discard")? {
                Write::Written { .. } => true,
                Write::Conflict { .. } => false,
                Write::NotOwner { .. } => anyhow::bail!("draft ownership changed"),
            },
            None => false,
        };
        finish(tx, policy)?;
        Ok(dropped)
    }
}

fn revert(tx: &Transaction<'_>, m: &ManifestEntry, secret_keys: &[String], now: i64) -> Result<()> {
    let current = app(tx, &m.name)?;
    ensure!(!m.managed_in_nix, "not a registry manifest");
    ensure!(
        !m.env.iter().any(|e| secret_keys.contains(&e.key)),
        "sealed setting conflict"
    );
    let tasks: Vec<_> = m
        .tasks
        .iter()
        .map(|t| TaskRow {
            task_id: t.id.clone(),
            schedule: t.schedule.clone(),
            command: t.command.clone(),
            timeout_sec: t.timeout_sec,
        })
        .collect();
    columns(
        tx,
        &current.id,
        json!({
        "updated_at":timestamp(now)?,"stage":m.stage,"awaiting_image":m.awaiting_image,
        "source_mode":m.source_mode,"deploy_enable":m.deploy.as_ref().map_or(m.source_mode=="registry",|d|d.enable),
        "image":m.image,"hostname":m.hostname,"postgres":m.postgres,"object_storage":m.object_storage,
        "litellm":m.litellm,"prometheus":m.prometheus,"mail":m.mail,"auth_mode":m.auth.mode,
        "auth_health_path":m.auth.health_path,"auth_isolated":m.auth.isolated,
        "auth_allowed_groups":m.auth.allowed_groups,"auth_bypass_rule":m.auth.bypass_rule,
        "egress_container":m.egress.as_ref().map(|e|&e.container),"egress_host_port":m.egress.as_ref().and_then(|e|e.host_port),
        "limit_cpus":m.resources.cpus,"limit_memory_mb":m.resources.memory_mb,"limit_pids":m.resources.pids,
        "description":m.presentation.description,"notes":m.notes
        }),
    )?;
    children(tx, &current.id, Some(&m.env), Some(&tasks))
}
