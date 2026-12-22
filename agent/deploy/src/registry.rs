//! The app registry's one writer (app/src/lib/apps/validate.ts,
//! lib/apps/env-vars.ts, lib/tasks.ts, lib/build-settings.ts and
//! lib/repo/apps.ts `updateApp`). The browser's `registry.save_app` and MCP's
//! `app.update` are two doors onto `save_app`.
//!
//! Patches arrive as ordered key lists: the first refusal is the first bad
//! key in the order the caller wrote them, as Node's `Object.entries` reads.
use crate::builds::{
    build_env_name_refusal, is_app_name, is_railpack_name, railpack_value_refusal, Publish,
    Strategy, BUILD_ENV_ENTRIES_MAX, BUILD_ENV_VALUE_MAX,
};
use crate::decode::js_len;
use serde::de::{MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{json, Map, Value};

/// A JSON object with its keys in written order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ordered(pub Vec<(String, Value)>);

impl<'de> Deserialize<'de> for Ordered {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Ordered;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("an object")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut m: A) -> Result<Ordered, A::Error> {
                let mut out: Vec<(String, Value)> = Vec::new();
                while let Some((k, v)) = m.next_entry::<String, Value>()? {
                    // A repeated key keeps its first place and its last value,
                    // as JSON.parse does.
                    match out.iter_mut().find(|(e, _)| *e == k) {
                        Some(e) => e.1 = v,
                        None => out.push((k, v)),
                    }
                }
                Ok(Ordered(out))
            }
        }
        d.deserialize_map(V)
    }
}

impl Ordered {
    pub fn get(&self, k: &str) -> Option<&Value> {
        self.0.iter().find(|(e, _)| e == k).map(|(_, v)| v)
    }
}

pub const APP_STAGES: [&str; 3] = ["off", "lab", "live"];
pub const NEW_APP_STAGES: [&str; 2] = ["lab", "live"];
pub const AUTH_MODES: [&str; 3] = ["none", "proxy", "native"];
pub const EDITABLE_FIELDS: [&str; 15] = [
    "stage",
    "image",
    "hostname",
    "description",
    "postgres",
    "objectStorage",
    "litellm",
    "prometheus",
    "mail",
    "deployEnable",
    "authMode",
    "authHealthPath",
    "limitCpus",
    "limitMemoryMb",
    "limitPids",
];

/// `lib/env-groups.ts` `PLATFORM_KEYS`: the names the platform injects, by group.
pub const PLATFORM_KEYS: [(&str, &str); 33] = [
    ("APP_NAME", "identity"),
    ("APP_HOSTNAME", "identity"),
    ("APP_PUBLIC_URL", "identity"),
    ("PORT", "identity"),
    ("TZ", "identity"),
    ("DATABASE_URL", "database"),
    ("DB_CONNECTION_STRING", "database"),
    ("DB_PASS", "database"),
    ("DB_PASSWORD", "database"),
    ("DB_POSTGRESDB_PASSWORD", "database"),
    ("GF_DATABASE_PASSWORD", "database"),
    ("POSTGRES_DB", "database"),
    ("POSTGRES_USER", "database"),
    ("POSTGRES_PASSWORD", "database"),
    ("AUTH_SECRET", "auth"),
    ("AUTH_TRUST_HOST", "auth"),
    ("AUTH_URL", "auth"),
    ("OIDC_CLIENT_ID", "sso"),
    ("OIDC_CLIENT_SECRET", "sso"),
    ("OIDC_ISSUER_URL", "sso"),
    ("OIDC_PROVIDER_ID", "sso"),
    ("OIDC_PROVIDER_NAME", "sso"),
    ("OIDC_REDIRECT_URI", "sso"),
    ("OIDC_SCOPES", "sso"),
    ("LITELLM_BASE_URL", "litellm"),
    ("LITELLM_API_KEY", "litellm"),
    ("SMTP_HOST", "mail"),
    ("SMTP_PORT", "mail"),
    ("SMTP_USER", "mail"),
    ("SMTP_PASSWORD", "mail"),
    ("MAIL_TO", "mail"),
    ("PROMETHEUS_URL", "observability"),
    ("LOKI_URL", "observability"),
];
const IMAGE_KEYS: [&str; 13] = [
    "PATH",
    "HOME",
    "HOSTNAME",
    "HOST",
    "TERM",
    "container",
    "NODE_VERSION",
    "NODE_ENV",
    "YARN_VERSION",
    "COREPACK_HOME",
    "LANG",
    "SHLVL",
    "PWD",
];

/// lib/apps/secret-keys.ts `secretKeyError`: the POSIX name rule the sops
/// agent enforces. A security control: the name reaches `sops --set`.
pub fn secret_key_error(key: Option<&Value>) -> Option<String> {
    let Some(Value::String(k)) = key.filter(|k| k.as_str() != Some("")) else {
        return Some("no variable name was given".into());
    };
    if js_len(k) > 64 {
        return Some("a variable name may be at most 64 characters".into());
    }
    let b = k.as_bytes();
    let head = b[0].is_ascii_alphabetic() || b[0] == b'_';
    if !head || !b.iter().all(|c| c.is_ascii_alphanumeric() || *c == b'_') {
        return Some(
            "a variable name is a letter or underscore followed by letters, digits and underscores"
                .into(),
        );
    }
    if k.starts_with("sops_") {
        return Some("names beginning with sops_ belong to sops itself".into());
    }
    None
}

/// lib/apps/env-vars.ts `envKeyError`.
pub fn env_key_error(
    key: Option<&Value>,
    taken: &[String],
    secret_keys: &[String],
) -> Option<String> {
    if let Some(e) = secret_key_error(key) {
        return Some(e);
    }
    let k = key.and_then(Value::as_str).expect("checked");
    let b = k.as_bytes();
    if !b[0].is_ascii_uppercase()
        || !b
            .iter()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || *c == b'_')
    {
        return Some(
            "a variable name is upper case: a letter, then letters, digits and underscores".into(),
        );
    }
    if taken.iter().any(|t| t == k) {
        return Some(format!("{k} is already a variable of this app"));
    }
    if secret_keys.iter().any(|t| t == k) {
        return Some(format!("{k} is a secret of this app — remove it there first, or it would sit in the clear beside its encrypted value"));
    }
    if let Some((_, group)) = PLATFORM_KEYS.iter().find(|(n, _)| *n == k) {
        return Some(format!(
            "{k} is set by the platform ({group}) — it cannot be overridden here"
        ));
    }
    if IMAGE_KEYS.contains(&k) {
        return Some(format!(
            "{k} comes from the image or podman, not from configuration"
        ));
    }
    None
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnvVar {
    pub key: String,
    pub value: String,
    pub note: Option<String>,
}

fn throw<T>(m: impl Into<String>) -> Result<T, String> {
    Err(m.into())
}

/// `validateEnvVars`: the whole list, first refusal naming the variable.
pub fn validate_env_vars(v: &Value) -> Result<Vec<EnvVar>, String> {
    let Value::Array(items) = v else {
        return throw("env must be an array of variables");
    };
    let mut seen: Vec<String> = Vec::new();
    let mut out = Vec::new();
    for (i, raw) in items.iter().enumerate() {
        let Value::Object(e) = raw else {
            return throw(format!(
                "env[{i}] must be an object with key, value and note"
            ));
        };
        if let Some(err) = env_key_error(e.get("key"), &seen, &[]) {
            return throw(format!("env[{i}]: {err}"));
        }
        let key = e["key"].as_str().expect("checked").to_owned();
        seen.push(key.clone());
        let value = match e.get("value") {
            Some(Value::String(s)) => s,
            _ => return throw(format!("{key}: a value must be text")),
        };
        if js_len(value) > 4096 {
            return throw(format!("{key}: a value may be at most 4096 characters"));
        }
        if value.contains(['\r', '\n']) {
            return throw(format!("{key}: a value is one line"));
        }
        let note = match e.get("note") {
            None | Some(Value::Null) => None,
            Some(Value::String(s)) if s.is_empty() => None,
            Some(Value::String(s)) if js_len(s) > 500 => {
                return throw(format!("{key}: a note may be at most 500 characters"))
            }
            Some(Value::String(s)) => Some(s.trim().to_owned()),
            Some(_) => return throw(format!("{key}: a note must be text")),
        };
        out.push(EnvVar {
            key,
            value: value.clone(),
            note,
        });
    }
    Ok(out)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Task {
    pub id: String,
    pub schedule: String,
    pub command: Vec<String>,
    pub timeout_sec: i64,
}

const SHORTHANDS: [&str; 9] = [
    "minutely",
    "hourly",
    "daily",
    "weekly",
    "monthly",
    "quarterly",
    "semiannually",
    "yearly",
    "annually",
];

/// `^[a-z0-9][a-z0-9-]{0,39}$`: part of a unit name root starts.
pub fn is_task_id(t: &str) -> bool {
    let b = t.as_bytes();
    (1..=40).contains(&b.len())
        && (b[0].is_ascii_lowercase() || b[0].is_ascii_digit())
        && b.iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-')
}

/// JavaScript's `trim` and `toLowerCase` for the ASCII-and-common cases.
fn js_trim(s: &str) -> &str {
    s.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}')
}

pub fn task_id_error(id: &str, taken: &[String]) -> Option<String> {
    let t = js_trim(id).to_lowercase();
    if t.is_empty() {
        return Some("pick an id first.".into());
    }
    if taken.contains(&t) {
        return Some(format!("{t} is already a task on this app."));
    }
    if !is_task_id(&t) {
        return Some("may use lowercase letters, digits and inner hyphens only, up to 40 characters. It becomes part of a systemd unit name that root starts on a timer, which is why the charset is this narrow.".into());
    }
    None
}

pub fn task_schedule_error(schedule: &str) -> Option<String> {
    let s = js_trim(schedule);
    if s.is_empty() {
        return Some(
            "pick a schedule first: a concrete systemd OnCalendar, e.g. “*-*-* 04:23:00”.".into(),
        );
    }
    if SHORTHANDS.contains(&s.to_lowercase().as_str()) {
        return Some(format!("“{s}” is a systemd shorthand, which fires exactly on the hour — the minute myspeed’s speedtest takes house-wide DNS down for a couple of minutes, where a starved run can still report success. Write a concrete OnCalendar whose minute is not :00, or use a preset."));
    }
    None
}

fn validate_tasks(v: &Value) -> Result<Vec<Task>, String> {
    let Value::Array(items) = v else {
        return throw("tasks must be an array of scheduled tasks");
    };
    let mut seen: Vec<String> = Vec::new();
    let mut out = Vec::new();
    for (i, raw) in items.iter().enumerate() {
        let Value::Object(t) = raw else {
            return throw(format!(
                "tasks[{i}] must be an object with id, schedule, command and timeoutSec"
            ));
        };
        let Some(Value::String(raw_id)) = t.get("id") else {
            return throw(format!("tasks[{i}].id must be a string"));
        };
        let id = js_trim(raw_id).to_lowercase();
        if let Some(e) = task_id_error(&id, &seen) {
            return throw(format!("task id “{raw_id}” {e}"));
        }
        seen.push(id.clone());
        let Some(Value::String(schedule)) = t.get("schedule") else {
            return throw(format!("task “{id}”: schedule must be a string"));
        };
        let schedule = js_trim(schedule).to_owned();
        if let Some(e) = task_schedule_error(&schedule) {
            return throw(format!("task “{id}”: schedule {e}"));
        }
        let command: Vec<String> = match t.get("command") {
            Some(Value::Array(a)) if a.iter().all(Value::is_string) => a
                .iter()
                .map(|x| x.as_str().expect("checked").to_owned())
                .collect(),
            _ => {
                return throw(format!(
                    "task “{id}”: command must be an array of strings — argv, not a shell line"
                ))
            }
        };
        if command.is_empty() {
            return throw(format!("task “{id}”: command give it something to run: the argv, one argument per box, e.g. node · scripts/digest.mjs."));
        }
        if let Some(blank) = command.iter().position(|a| js_trim(a).is_empty()) {
            return throw(format!("task “{id}”: command argument {} is empty — every argument is passed through verbatim, so an empty one is an empty string the program receives, not a space.", blank + 1));
        }
        let Some(secs) = t.get("timeoutSec").and_then(Value::as_f64) else {
            return throw(format!(
                "task “{id}”: timeoutSec must be a number of seconds"
            ));
        };
        if secs.fract() != 0.0 || secs <= 0.0 || !secs.is_finite() {
            return throw(format!("task “{id}”: timeoutSec must be a whole number of seconds above zero. It becomes TimeoutStartSec on the generated unit, where 0 means no timeout at all and a hung run would hold the unit active forever."));
        }
        out.push(Task {
            id,
            schedule,
            command,
            timeout_sec: secs as i64,
        });
    }
    Ok(out)
}

/// A validated edit: the column half (its keys are EDITABLE_FIELDS, in the
/// order written) and the two child lists, each absent when not given.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AppPatch {
    pub columns: Map<String, Value>,
    pub tasks: Option<Vec<Task>>,
    pub env: Option<Vec<EnvVar>>,
    /// Every key the patch carried, in order: MCP answers with them.
    pub fields: Vec<String>,
}

/// `validateAppPatch`.
pub fn validate_app_patch(patch: &Ordered) -> Result<AppPatch, String> {
    let mut clean = AppPatch::default();
    let bad = |k: &str, want: &str| -> Result<(), String> { throw(format!("{k} must be {want}")) };
    for (k, v) in &patch.0 {
        match k.as_str() {
            "tasks" => clean.tasks = Some(validate_tasks(v)?),
            "env" => clean.env = Some(validate_env_vars(v)?),
            "stage" if !v.as_str().is_some_and(|s| APP_STAGES.contains(&s)) => {
                bad(k, &APP_STAGES.join(" | "))?
            }
            "authMode" if !v.as_str().is_some_and(|s| AUTH_MODES.contains(&s)) => {
                bad(k, &AUTH_MODES.join(" | "))?
            }
            "image" | "hostname" | "description" | "authHealthPath"
                if !(v.is_null() || v.is_string()) =>
            {
                bad(k, "a string or null")?
            }
            "postgres" | "objectStorage" | "litellm" | "prometheus" | "mail" | "deployEnable"
                if !v.is_boolean() =>
            {
                bad(k, "a boolean")?
            }
            "limitCpus"
                if !(v.is_null() || v.as_f64().is_some_and(|n| n.is_finite() && n > 0.0)) =>
            {
                bad(k, "a positive number or null")?
            }
            "limitMemoryMb" | "limitPids"
                if !(v.is_null() || v.as_f64().is_some_and(|n| n.fract() == 0.0 && n > 0.0)) =>
            {
                bad(k, "a positive integer or null")?
            }
            f if EDITABLE_FIELDS.contains(&f) => {
                clean.columns.insert(k.clone(), v.clone());
            }
            _ => return throw(format!("{k} is not an editable field")),
        }
        if !clean.fields.contains(k) {
            clean.fields.push(k.clone());
        }
    }
    Ok(clean)
}

/// A new app as the create form sends it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewApp {
    pub name: String,
    pub stage: String,
    pub description: String,
    pub postgres: bool,
    pub object_storage: bool,
    pub litellm: bool,
    pub prometheus: bool,
    pub image: Option<String>,
    pub hostname: Option<String>,
}

/// `validateNewApp`, checked in its order.
pub fn validate_new_app(input: &Map<String, Value>) -> Result<NewApp, String> {
    let stage = match input.get("stage").and_then(Value::as_str) {
        Some(s) if NEW_APP_STAGES.contains(&s) => s.to_owned(),
        _ => return throw(format!("stage must be {}", NEW_APP_STAGES.join(" | "))),
    };
    let string = |k: &str| match input.get(k) {
        Some(Value::String(s)) => Ok(s.clone()),
        _ => throw(format!("{k} must be a string")),
    };
    let boolean = |k: &str| match input.get(k) {
        Some(Value::Bool(b)) => Ok(*b),
        _ => throw(format!("{k} must be a boolean")),
    };
    let string_or_null = |k: &str| match input.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        _ => throw(format!("{k} must be a string or null")),
    };
    Ok(NewApp {
        name: string("name")?,
        stage,
        description: string("description")?,
        postgres: boolean("postgres")?,
        object_storage: boolean("objectStorage")?,
        litellm: boolean("litellm")?,
        prometheus: boolean("prometheus")?,
        image: string_or_null("image")?,
        hostname: string_or_null("hostname")?,
    })
}

/// A health path as stored: trimmed, '' meaning none, rooted at `/`.
pub fn normalize_auth_health_path(path: &str) -> Result<Option<String>, String> {
    let p = js_trim(path);
    if !p.is_empty() && !p.starts_with('/') {
        return throw("health path must start with /");
    }
    Ok((!p.is_empty()).then(|| p.to_owned()))
}

/// What `updateApp` reads of the stored app.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppRecord {
    pub id: String,
    pub name: String,
    pub managed_in_nix: bool,
    pub source_mode: String,
    pub stage: String,
    pub auth_mode: String,
    pub auth_health_path: Option<String>,
    pub auth_isolated: bool,
    pub prometheus: bool,
    /// Its traffic leaves through a VPN exit.
    pub egress: bool,
    pub hostname: Option<String>,
}

/// What apps.nix asserts of one app's own fields, judged on the app after the
/// edit: heard at the save, not from the build an Apply runs.
pub fn assert_rules(columns: &Map<String, Value>, record: &AppRecord) -> Result<(), String> {
    let mode = columns
        .get("authMode")
        .and_then(Value::as_str)
        .unwrap_or(&record.auth_mode);
    let health = match columns.get("authHealthPath") {
        Some(v) => v.as_str().filter(|s| !s.is_empty()).map(str::to_owned),
        None => record.auth_health_path.clone().filter(|s| !s.is_empty()),
    };
    let stage = columns
        .get("stage")
        .and_then(Value::as_str)
        .unwrap_or(&record.stage);
    if mode == "proxy" && health.is_none() {
        return throw("forward-auth (proxy) needs a health path — an unauthenticated path the app itself serves, so the probe and the deploy check test the app rather than the login redirect");
    }
    if mode == "proxy" && !(stage == "lab" || stage == "live") {
        return throw("forward-auth (proxy) needs an ingress to gate; this app is not exposed");
    }
    if record.auth_isolated && mode == "none" {
        return throw("this app is isolated on a bridge of its own, which needs the sign-in to stay proxy or native");
    }
    let prometheus = match columns.get("prometheus") {
        Some(v) => v == true,
        None => record.prometheus,
    };
    if prometheus && stage == "off" {
        return throw(
            "Prometheus cannot reach an app that is off: turn its metrics off, or expose it",
        );
    }
    if prometheus && record.auth_isolated {
        return throw("Prometheus cannot reach an app that is isolated on a bridge of its own: leave its metrics off");
    }
    if prometheus && record.egress {
        return throw("Prometheus cannot reach an app whose traffic goes through a VPN exit: leave its metrics off");
    }
    Ok(())
}

/// Where the registry lives and what only the machine can check. The
/// controller implements it over the store (and, from 6.8.3, apps.json).
pub trait Registry {
    fn app(&mut self, name: &str) -> Option<AppRecord>;
    /// The key names of the app's sealed secrets (read off the ciphertext).
    fn secret_keys(&mut self, name: &str) -> Vec<String>;
    /// `hostnameError` against the site and the published names, or None.
    fn hostname_error(&mut self, record: &AppRecord, hostname: &str) -> Option<String>;
    /// The columns, the env rows and the task rows, in one transaction.
    fn write(&mut self, name: &str, patch: &AppPatch) -> Result<(), String>;
}

/// What a save changed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Saved {
    pub updated: String,
    pub fields: Vec<String>,
}

/// THE app writer (`updateApp` behind `validateAppPatch`). Both doors call
/// this and nothing else writes an app's editable fields.
pub fn save_app(registry: &mut dyn Registry, name: &str, raw: &Ordered) -> Result<Saved, String> {
    let mut patch = validate_app_patch(raw)?;
    let fields = patch.fields.clone();
    let Some(record) = registry.app(name) else {
        return throw(format!("no app named {name}"));
    };
    if record.managed_in_nix {
        return throw(format!("{name} is declared by hand in Nix and is read-only here — edit stacks/daedalus/daedalus.nix"));
    }
    if patch.columns.is_empty() && patch.tasks.is_none() && patch.env.is_none() {
        return Ok(Saved {
            updated: name.into(),
            fields,
        });
    }
    if let Some(env) = &patch.env {
        let secrets = registry.secret_keys(name);
        if let Some(clash) = env.iter().find(|e| secrets.contains(&e.key)) {
            return throw(format!("{} is a secret of this app — remove it there first, or it would sit in the clear beside its encrypted value", clash.key));
        }
    }
    if let Some(Value::String(h)) = patch.columns.get("hostname").cloned() {
        if let Some(e) = registry.hostname_error(&record, &h) {
            return throw(format!("hostname {e}"));
        }
        let h = js_trim(&h).to_lowercase();
        patch.columns.insert(
            "hostname".into(),
            if h.is_empty() { Value::Null } else { json!(h) },
        );
    }
    if let Some(Value::String(p)) = patch.columns.get("authHealthPath").cloned() {
        let p = normalize_auth_health_path(&p)?;
        patch.columns.insert("authHealthPath".into(), json!(p));
    }
    assert_rules(&patch.columns, &record)?;
    registry.write(name, &patch)?;
    Ok(Saved {
        updated: name.into(),
        fields,
    })
}

/// Build settings: engine-only columns, never an Apply.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildSettingsPatch {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub build_on_box: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub build_strategy: Option<Strategy>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub build_publish: Option<Publish>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub railpack_env: Option<Map<String, Value>>,
}

pub fn box_build_refusal(app: &str) -> Option<String> {
    app.contains('-').then(|| format!("{app} cannot build on this box: the builder names each app's caches <app>-…, so an app name containing '-' could share another app's. Rename the app to build it here."))
}

/// lib/build-settings.ts `envEntryError`.
pub fn env_entry_error(key: &str, value: &str) -> Option<String> {
    if key.is_empty() {
        return Some("Every entry needs a name.".into());
    }
    if !is_railpack_name(key) {
        return Some(format!("{key} is not a valid name: RAILPACK_ followed by capital letters, digits and underscores, 64 at most."));
    }
    if let Some(r) = build_env_name_refusal(key) {
        return Some(format!("{key} is {r}."));
    }
    if js_len(value) > BUILD_ENV_VALUE_MAX {
        return Some(format!(
            "{key} is longer than {BUILD_ENV_VALUE_MAX} characters."
        ));
    }
    if value.chars().any(|c| (c as u32) < 0x20 || c as u32 == 0x7f) {
        return Some(format!("{key} holds a line break or control character."));
    }
    railpack_value_refusal(key, value).map(|s| format!("{key} must be {s}."))
}

/// `validateBuildSettings`: unknown keys refused, nothing-to-change refused.
pub fn validate_build_settings(input: &Value) -> Result<(String, BuildSettingsPatch), String> {
    let Ok(Ordered(entries)) = serde_json::from_value::<Ordered>(input.clone()) else {
        return throw("expected build settings");
    };
    let app = entries
        .iter()
        .find(|(k, _)| k == "app")
        .and_then(|(_, v)| v.as_str())
        .filter(|a| is_app_name(a));
    let Some(app) = app.map(str::to_owned) else {
        return throw("expected an app name");
    };
    let mut patch = BuildSettingsPatch::default();
    for (k, v) in entries.iter().filter(|(k, _)| k != "app") {
        match k.as_str() {
            "buildOnBox" => match v {
                Value::Bool(b) => patch.build_on_box = Some(*b),
                _ => return throw("buildOnBox must be true or false"),
            },
            "buildStrategy" => match v.as_str().and_then(Strategy::parse) {
                Some(s) => patch.build_strategy = Some(s),
                None => {
                    return throw(format!(
                        "buildStrategy must be {}",
                        Strategy::WORDS.join(" | ")
                    ))
                }
            },
            "buildPublish" => match v.as_str().and_then(Publish::parse) {
                Some(p) => patch.build_publish = Some(p),
                None => {
                    return throw(format!(
                        "buildPublish must be {}",
                        Publish::WORDS.join(" | ")
                    ))
                }
            },
            "railpackEnv" => {
                let Ok(Ordered(m)) = serde_json::from_value::<Ordered>(v.clone()) else {
                    return throw(format!("{k} must be an object of names to values"));
                };
                let mut strings: Vec<(String, String)> = Vec::new();
                for (name, value) in &m {
                    match value {
                        Value::String(s) => strings.push((name.clone(), s.clone())),
                        _ => return throw(format!("{k}.{name} must be a string")),
                    }
                }
                if strings.len() > BUILD_ENV_ENTRIES_MAX {
                    return throw(format!("{k}: At most {BUILD_ENV_ENTRIES_MAX} entries."));
                }
                for (name, value) in &strings {
                    if let Some(e) = env_entry_error(name, value) {
                        return throw(format!("{k}: {e}"));
                    }
                }
                patch.railpack_env = Some(
                    strings
                        .into_iter()
                        .map(|(n, v)| (n, Value::String(v)))
                        .collect(),
                );
            }
            _ => return throw(format!("{k} is not a build setting")),
        }
    }
    if patch == BuildSettingsPatch::default() {
        return throw("nothing to change");
    }
    if patch.build_on_box == Some(true) {
        if let Some(r) = box_build_refusal(&app) {
            return throw(r);
        }
    }
    Ok((app, patch))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_apps_nix_refuses_of_an_apps_own_fields_is_refused_at_the_save() {
        let plain = AppRecord {
            id: "1".into(),
            name: "demo".into(),
            managed_in_nix: false,
            source_mode: "registry".into(),
            stage: "lab".into(),
            auth_mode: "native".into(),
            auth_health_path: None,
            auth_isolated: false,
            prometheus: false,
            egress: false,
            hostname: None,
        };
        let isolated = AppRecord {
            auth_isolated: true,
            ..plain.clone()
        };
        let egress = AppRecord {
            egress: true,
            ..plain.clone()
        };
        let measured = AppRecord {
            prometheus: true,
            ..plain.clone()
        };
        let proxied = AppRecord {
            auth_mode: "proxy".into(),
            auth_health_path: Some("/healthz".into()),
            ..plain.clone()
        };
        let says = |r: &AppRecord, edit: Value| assert_rules(edit.as_object().unwrap(), r).err();
        for (record, edit, word) in [
            (
                &plain,
                json!({"stage": "off", "prometheus": true}),
                "is off",
            ),
            (&measured, json!({"stage": "off"}), "is off"),
            (&isolated, json!({"prometheus": true}), "isolated"),
            (&isolated, json!({"authMode": "none"}), "isolated"),
            (&egress, json!({"prometheus": true}), "VPN exit"),
            (&proxied, json!({"stage": "off"}), "not exposed"),
            (&proxied, json!({"authHealthPath": null}), "health path"),
        ] {
            let said = says(record, edit.clone()).unwrap_or_default();
            assert!(said.contains(word), "{edit}: {said:?}");
        }
        for (record, edit) in [
            (&plain, json!({"stage": "off"})),
            (&plain, json!({"prometheus": true})),
            (&measured, json!({"stage": "off", "prometheus": false})),
            (&isolated, json!({"stage": "live"})),
            (&proxied, json!({"stage": "off", "authMode": "none"})),
        ] {
            assert_eq!(says(record, edit), None);
        }
    }
}
