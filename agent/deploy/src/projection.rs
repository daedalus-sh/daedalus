//! The passive copy (mirror.rs) read as this crate's own records, wave 6.8.2.
//! Node's rows arrive as `to_jsonb` wrote them; this turns them into `App`
//! the way lib/repo/apps.ts reads the registry (children by position, the
//! list by name) and into `BuildRow` the way lib/repo/builds.ts `toBuildRow`
//! does, then loads the builds and deploys into a ledger. Everything the
//! deploy reads answer from beside Node starts here, at one checkpoint.
//!
//! Errors name the table and the column, never a value.

use std::collections::HashMap;

use serde_json::{Map, Number, Value};

use crate::apps::{App, EnvRow, TaskRow};
use crate::builds::{iso, parse_time};
use crate::deployments::Deployment;
use crate::ledger::Ledger;
use crate::mirror::{Checkpoint, Error, Mirror, Result, Table};
use crate::ojson::OJson;
use crate::queue::BuildRow;

mod records;
pub use records::Records;

/// The registry and the build history, as they stood at `at`.
pub struct Copy {
    pub at: Checkpoint,
    pub records: Records,
    /// By name, as `listApps` orders them.
    pub apps: Vec<App>,
    /// Every build whose app is still registered, with deploys, in a ledger
    /// of its own (in memory: the copy stays the one record).
    pub ledger: Ledger,
    /// The deploy platform's `settings` values by key (mirror.rs
    /// `SETTINGS_KEYS`), as `ctx.store.read` returns them.
    pub settings: HashMap<String, Value>,
}

impl Copy {
    pub fn app(&self, name: &str) -> Option<&App> {
        self.apps.iter().find(|a| a.name == name)
    }
}

/// The copy at its current checkpoint; None before the first snapshot.
pub fn read(mirror: &mut Mirror) -> Result<Option<Copy>> {
    let tables = [
        Table::Apps,
        Table::AppEnvVars,
        Table::AppTasks,
        Table::Builds,
        Table::Deployments,
        Table::Settings,
    ];
    let Some((at, all)) = mirror.tables(&tables)? else {
        return Ok(None);
    };
    let [apps, env, tasks, builds, deploys, settings]: [Vec<String>; 6] = all
        .try_into()
        .map_err(|_| Error::source("projection: a table is missing"))?;
    from_rows(
        at,
        [apps, env, tasks, deploys, builds, Vec::new(), settings],
    )
    .map(Some)
}

pub(crate) fn from_rows(at: Checkpoint, rows: [Vec<String>; 7]) -> Result<Copy> {
    let [apps, env, tasks, deploys, builds, _, settings] = rows;
    let apps = registry(&apps, &env, &tasks)?;
    let mut ledger = Ledger::in_memory().map_err(Error::from)?;
    for row in history(&builds, &apps)? {
        ledger.import_row(&row).map_err(Error::from)?;
    }
    let parsed_deploys = deploys
        .iter()
        .map(|text| deployment(&image(Table::Deployments, text)?))
        .collect::<Result<Vec<_>>>()?;
    ledger
        .insert_deployments(&parsed_deploys)
        .map_err(Error::from)?;
    let settings = settings
        .iter()
        .map(|text| {
            let m = image(Table::Settings, text)?;
            let r = Row(Table::Settings, &m);
            Ok((r.text("key")?, r.get("value").clone()))
        })
        .collect::<Result<HashMap<_, _>>>()?;
    Ok(Copy {
        records: Records {
            builds,
            deployments: deploys,
        },
        at,
        apps,
        ledger,
        settings,
    })
}

/// `listApps`: every app with its env and task rows by position, by name.
pub fn registry(apps: &[String], env: &[String], tasks: &[String]) -> Result<Vec<App>> {
    let mut env_of: HashMap<String, Vec<(i64, String, EnvRow)>> = HashMap::new();
    for text in env {
        let m = image(Table::AppEnvVars, text)?;
        let r = Row(Table::AppEnvVars, &m);
        env_of.entry(r.text("app_id")?).or_default().push((
            r.int("position")?,
            r.text("id")?,
            EnvRow {
                key: r.text("key")?,
                value: r.text("value")?,
                note: r.opt_text("note")?,
            },
        ));
    }
    let mut tasks_of: HashMap<String, Vec<(i64, String, TaskRow)>> = HashMap::new();
    for text in tasks {
        let m = image(Table::AppTasks, text)?;
        let r = Row(Table::AppTasks, &m);
        tasks_of.entry(r.text("app_id")?).or_default().push((
            r.int("position")?,
            r.text("id")?,
            TaskRow {
                task_id: r.text("task_id")?,
                schedule: r.text("schedule")?,
                command: r.strings("command")?,
                timeout_sec: r.int("timeout_sec")?,
            },
        ));
    }
    let mut out = Vec::with_capacity(apps.len());
    for text in apps {
        let m = image(Table::Apps, text)?;
        let r = Row(Table::Apps, &m);
        let id = r.text("id")?;
        // Ties in position have no order in PostgreSQL; the id makes this
        // one stable.
        let mut env = env_of.remove(&id).unwrap_or_default();
        env.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
        let mut tasks = tasks_of.remove(&id).unwrap_or_default();
        tasks.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
        out.push(App {
            name: r.text("name")?,
            stage: r.text("stage")?,
            awaiting_image: r.bool("awaiting_image")?,
            managed_in_nix: r.bool("managed_in_nix")?,
            source_mode: r.text("source_mode")?,
            deploy_enable: r.bool("deploy_enable")?,
            image: r.opt_text("image")?,
            hostname: r.opt_text("hostname")?,
            postgres: r.bool("postgres")?,
            object_storage: r.bool("object_storage")?,
            litellm: r.bool("litellm")?,
            prometheus: r.bool("prometheus")?,
            mail: r.bool("mail")?,
            auth_mode: r.text("auth_mode")?,
            auth_health_path: r.opt_text("auth_health_path")?,
            auth_isolated: r.bool("auth_isolated")?,
            auth_allowed_groups: match r.get("auth_allowed_groups") {
                Value::Null => None,
                _ => Some(r.strings("auth_allowed_groups")?),
            },
            auth_bypass_rule: r.opt_text("auth_bypass_rule")?,
            egress_container: r.opt_text("egress_container")?,
            egress_host_port: r.opt_int("egress_host_port")?,
            limit_cpus: r.opt_number("limit_cpus")?,
            limit_memory_mb: r.opt_int("limit_memory_mb")?,
            limit_pids: r.opt_int("limit_pids")?,
            description: r.text("description")?,
            notes: OJson::jsonb(r.get("notes")),
            github_repo_id: r.opt_int("github_repo_id")?,
            build_strategy: r.text("build_strategy")?,
            build_publish: r.text("build_publish")?,
            railpack_env: OJson::jsonb(r.get("railpack_env")),
            build_on_box: r.bool("build_on_box")?,
            updated_at: iso(r.time("updated_at")?),
            env_vars: env.into_iter().map(|(_, _, e)| e).collect(),
            tasks: tasks.into_iter().map(|(_, _, t)| t).collect(),
            id,
        });
    }
    // PostgreSQL sorts by the database's collation (glibc en_US.utf8). App
    // names are lowercase letters, digits and hyphens, which it orders
    // `-` < digits < letters, as bytes do (measured on the cluster).
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

/// `toBuildRow` over every build of a registered app (the inner join).
pub fn history(builds: &[String], apps: &[App]) -> Result<Vec<BuildRow>> {
    let names: HashMap<&str, &str> = apps
        .iter()
        .map(|a| (a.id.as_str(), a.name.as_str()))
        .collect();
    let mut out = Vec::with_capacity(builds.len());
    for text in builds {
        let m = image(Table::Builds, text)?;
        let r = Row(Table::Builds, &m);
        let app_id = r.text("app_id")?;
        let Some(app) = names.get(app_id.as_str()) else {
            continue;
        };
        let or = |key: &str, none: Value| match r.get(key) {
            Value::Null => none,
            v => v.clone(),
        };
        let time =
            |key: &str| -> Result<Value> { Ok(r.opt_time(key)?.map_or(Value::Null, Value::from)) };
        let mut row = Map::new();
        for (to, value) in [
            ("id", r.get("id").clone()),
            ("appId", Value::from(app_id.clone())),
            ("app", Value::from(*app)),
            ("lane", r.get("lane").clone()),
            ("prNumber", r.get("pr_number").clone()),
            ("sha", r.get("sha").clone()),
            ("strategy", r.get("strategy").clone()),
            ("resolvedStrategy", r.get("resolved_strategy").clone()),
            ("publish", r.get("publish").clone()),
            ("requestedBy", r.get("requested_by").clone()),
            ("actor", r.get("actor").clone()),
            ("deliveryId", r.get("delivery_id").clone()),
            ("state", r.get("state").clone()),
            ("phase", or("phase", Value::from(""))),
            ("error", r.get("error").clone()),
            ("detected", r.get("detected").clone()),
            ("warnings", r.get("warnings").clone()),
            ("facts", r.get("facts").clone()),
            ("checks", r.get("checks").clone()),
            ("digest", r.get("digest").clone()),
            ("imageRef", r.get("image_ref").clone()),
            ("sizeBytes", r.get("size_bytes").clone()),
            ("timings", or("timings", Value::Object(Map::new()))),
            ("checkRunId", r.get("check_run_id").clone()),
            ("deploymentId", r.get("deployment_id").clone()),
            ("reported", r.get("reported").clone()),
            ("createdAt", Value::from(r.time("created_at")?)),
            ("startedAt", time("started_at")?),
            ("updatedAt", Value::from(r.time("updated_at")?)),
        ] {
            row.insert(to.into(), value);
        }
        out.push(
            serde_json::from_value(Value::Object(row))
                .map_err(|_| Error::source("projection: builds row does not read as a build"))?,
        );
    }
    Ok(out)
}

pub(crate) fn deployment(m: &Map<String, Value>) -> Result<Deployment> {
    let r = Row(Table::Deployments, m);
    Ok(Deployment {
        id: r.text("id")?,
        app_id: r.text("app_id")?,
        digest: r.text("digest")?,
        previous_digest: r.opt_text("previous_digest")?,
        result: r.text("result")?,
        http_code: r.opt_text("http_code")?,
        started_at: r.time("started_at")?,
        finished_at: r.time("finished_at")?,
        duration_ms: r.int("duration_ms")?,
        revision: r.opt_text("revision")?,
        source_url: r.opt_text("source_url")?,
        image_created_at: r.opt_time("image_created_at")?,
    })
}

fn image(table: Table, text: &str) -> Result<Map<String, Value>> {
    match serde_json::from_str(text) {
        Ok(Value::Object(m)) => Ok(m),
        _ => Err(Error::source(format!(
            "projection: a {} image is not an object",
            table.name()
        ))),
    }
}

/// One image's columns, read with the table's name in every error.
struct Row<'a>(Table, &'a Map<String, Value>);

impl Row<'_> {
    fn get(&self, key: &str) -> &Value {
        self.1.get(key).unwrap_or(&Value::Null)
    }
    fn bad(&self, key: &str) -> Error {
        Error::source(format!(
            "projection: {}.{key} is not as declared",
            self.0.name()
        ))
    }
    fn text(&self, key: &str) -> Result<String> {
        self.opt_text(key)?.ok_or_else(|| self.bad(key))
    }
    fn opt_text(&self, key: &str) -> Result<Option<String>> {
        match self.get(key) {
            Value::Null => Ok(None),
            Value::String(s) => Ok(Some(s.clone())),
            _ => Err(self.bad(key)),
        }
    }
    fn bool(&self, key: &str) -> Result<bool> {
        self.get(key).as_bool().ok_or_else(|| self.bad(key))
    }
    fn int(&self, key: &str) -> Result<i64> {
        self.opt_int(key)?.ok_or_else(|| self.bad(key))
    }
    fn opt_int(&self, key: &str) -> Result<Option<i64>> {
        match self.get(key) {
            Value::Null => Ok(None),
            v => v.as_i64().map(Some).ok_or_else(|| self.bad(key)),
        }
    }
    fn opt_number(&self, key: &str) -> Result<Option<Number>> {
        match self.get(key) {
            Value::Null => Ok(None),
            Value::Number(n) => Ok(Some(n.clone())),
            _ => Err(self.bad(key)),
        }
    }
    fn strings(&self, key: &str) -> Result<Vec<String>> {
        match self.get(key) {
            Value::Array(items) => items
                .iter()
                .map(|v| v.as_str().map(str::to_owned).ok_or_else(|| self.bad(key)))
                .collect(),
            _ => Err(self.bad(key)),
        }
    }
    /// A `timestamptz` as node-postgres reads it: milliseconds, the
    /// microseconds dropped.
    fn time(&self, key: &str) -> Result<i64> {
        self.opt_time(key)?.ok_or_else(|| self.bad(key))
    }
    fn opt_time(&self, key: &str) -> Result<Option<i64>> {
        match self.get(key) {
            Value::Null => Ok(None),
            Value::String(s) => parse_time(s).map(Some).ok_or_else(|| self.bad(key)),
            _ => Err(self.bad(key)),
        }
    }
}
