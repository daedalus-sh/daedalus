//! An app page's tabs (`registry.app_tab`) and the one variable a page
//! reveals (`apps.variable_reveal`), beside Node (wave 6.8.2).
//!
//! The tab sections whose figures the controller fills (overview, the
//! deploy activity, access, database, VPN) are left pending exactly as
//! Node leaves them since 6.0.5: Node no longer reads them itself, so
//! neither does this. The rest is read from the copy and from the host
//! files Node's container mounts: the env snapshot (`/run/daedalus-env`),
//! the host facts' timers, the operator-secrets file's key names and the
//! repo facts' history of them.
//!
//! Values in the env snapshot are secret material. A secret's value never
//! leaves this module: the tab masks it before answering, as Node does, and
//! the reveal answers one declared, non-credential variable to the owner
//! alone (the gate's role). None is ever logged.

use daedalus_deploy::app_tab::{self, AppTabHost, EnvSnapshot, EnvVar};
use daedalus_deploy::apps::{App, Site};
use daedalus_deploy::deployments::{DeploymentsHost, ImageInfo};
use daedalus_deploy::offbox::locale_compare;
use daedalus_deploy::ojson::OJson;
use daedalus_deploy::projection::Copy;
use daedalus_deploy::registry::PLATFORM_KEYS;
use daedalus_deploy::verbs::{self, is_secret_name};
use serde_json::Value;

use super::super::operations::{Context, OpError, Reply};
use super::files::{self, F};
use super::{field, mark_stale, raw, site, Boxed, CATCH_UP};

/// `ACCESS_WINDOWS`.
const ACCESS_WINDOWS: [&str; 3] = ["24h", "7d", "30d"];

/// The env snapshot's age past which Node calls it unavailable.
const ENV_MAX_AGE_MS: i64 = 6 * 60_000;
/// The host facts' (`hostFacts`).
const FACTS_MAX_AGE_MS: i64 = 25 * 60_000;

/// `answer` over an owned copy (the deploy tab ingests the journal into its
/// in-memory ledger, which the real store never sees), after one bounded
/// catch-up.
async fn from_owned_copy<F>(answer: F) -> Reply
where
    F: FnOnce(Copy) -> Result<OJson, OpError> + Send + 'static,
{
    let door = crate::service::deploy::door().ok_or(OpError::Failed)?;
    let (fresh, value) = tokio::task::spawn_blocking(move || {
        let fresh = door.catch_up(CATCH_UP);
        let copy = door
            .copy()
            .map_err(|error| {
                tracing::warn!(error = format!("{error:#}"), "deploy copy read");
                OpError::Failed
            })?
            .ok_or(OpError::Failed)?;
        Ok::<_, OpError>((fresh, answer(copy)?))
    })
    .await
    .map_err(|_| OpError::Failed)??;
    if !fresh {
        mark_stale();
    }
    raw(&value)
}

// ── the env snapshot (host/env-snapshot.ts) ────────────────────────────────

/// `isSecret`, `IMAGE_KEYS`, `PLATFORM_KEYS`: where a variable came from.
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

/// The snapshot's entries, `KEY=value` strings, or why there are none.
fn env_entries(app: &str) -> (Option<Vec<String>>, Option<String>) {
    let snap = files::read_snapshot(
        files::path("DAEDALUS_DEPLOY_ENV").map(|d| d.join(format!("{app}.json"))),
        &[],
        Some(ENV_MAX_AGE_MS),
        |v| match v {
            OJson::Array(a) if a.iter().all(|e| matches!(e, OJson::String(_))) => Some(v.clone()),
            _ => None,
        },
    );
    let entries = match (&snap.data, snap.stale) {
        (Some(OJson::Array(a)), false) => Some(
            a.iter()
                .filter_map(|e| files::str_of(Some(e)).map(str::to_owned))
                .collect(),
        ),
        _ => None,
    };
    (entries, snap.generated_at)
}

fn split(entry: &str) -> (String, String) {
    match entry.split_once('=') {
        Some((k, v)) => (k.to_owned(), v.to_owned()),
        None => (entry.to_owned(), String::new()),
    }
}

/// `readEnvSnapshot`.
fn env_snapshot(
    app: &str,
    declared: &[(String, Option<String>)],
    has_secrets_file: bool,
) -> EnvSnapshot {
    let (entries, taken_at) = env_entries(app);
    let Some(entries) = entries else {
        return EnvSnapshot {
            available: false,
            taken_at,
            vars: Vec::new(),
        };
    };
    let mut vars: Vec<EnvVar> = entries
        .iter()
        .map(|entry| {
            let (key, value) = split(entry);
            let note = declared.iter().find(|(k, _)| *k == key);
            let platform = PLATFORM_KEYS.iter().find(|(k, _)| *k == key);
            let image = IMAGE_KEYS.contains(&key.as_str());
            let origin = if note.is_some() {
                "registry"
            } else if platform.is_some() {
                "platform"
            } else if image || !has_secrets_file {
                "image"
            } else {
                "secrets"
            };
            let group = match origin {
                "platform" => platform.map_or("other", |(_, g)| g),
                "image" => "runtime",
                _ => "other",
            };
            EnvVar {
                secret: is_secret_name(&key),
                origin: OJson::str(origin),
                group: OJson::str(group),
                note: note.and_then(|(_, n)| n.clone()),
                key,
                value,
            }
        })
        .collect();
    vars.sort_by(|a, b| locale_compare(&a.key, &b.key));
    EnvSnapshot {
        available: true,
        taken_at,
        vars,
    }
}

// ── the operator secrets' names (host/app-secrets.ts) ───────────────────────

/// `isSecretKey`.
fn is_secret_key(key: &str) -> bool {
    let mut chars = key.chars();
    !key.is_empty()
        && key.len() <= 64
        && chars
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !key.starts_with("sops_")
}

/// `readAppSecrets`: the keys of `site/vault/apps/<app>-env.sops`, read off
/// its ciphertext (dotenv sops keeps names in the clear), with what the repo
/// facts say of each.
fn app_secrets(app: &str) -> OJson {
    let keys: Vec<String> = files::path("DAEDALUS_CONTROLLER_SITE")
        .and_then(|site| files::text(&site.join(format!("vault/apps/{app}-env.sops"))))
        .map(|text| {
            text.split('\n')
                .filter_map(|line| match line.find('=') {
                    Some(eq) if eq > 0 => Some(&line[..eq]),
                    _ => None,
                })
                .filter(|k| is_secret_key(k))
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    if keys.is_empty() {
        return OJson::Array(Vec::new());
    }
    let history = secret_history(app);
    OJson::Array(
        keys.into_iter()
            .map(|key| {
                let h = history.get(&key).cloned().unwrap_or(OJson::Null);
                OJson::obj(vec![("key", OJson::str(key)), ("history", h)])
            })
            .collect(),
    )
}

/// `repoFacts().data.site.appSecrets[app]`: by key, `{setAt, actor, rev}`.
/// Only this part of the repo facts is decoded; a facts file Node refuses
/// elsewhere reads as no history there and a history here.
fn secret_history(app: &str) -> OJson {
    const ONE: &[(&str, F)] = &[("setAt", F::S), ("actor", F::OS("")), ("rev", F::OS(""))];
    let data = files::snapshot(files::path("DAEDALUS_DEPLOY_REPO_FACTS"), &[7.0, 8.0]);
    let Some(OJson::Object(keys)) = data
        .as_ref()
        .and_then(|d| d.get("site"))
        .and_then(|s| s.get("appSecrets"))
        .and_then(|a| a.get(app))
    else {
        return OJson::Object(Vec::new());
    };
    let mut out = Vec::new();
    for (k, v) in keys {
        match files::obj(v, ONE) {
            Some(h) => out.push((k.clone(), h)),
            None => return OJson::Object(Vec::new()),
        }
    }
    OJson::Object(out)
}

// ── the tasks tab (lib/apps/tasks.ts) ───────────────────────────────────────

/// `describeSchedule`.
fn describe_schedule(on_calendar: &str) -> String {
    let digits = |s: &str, first: std::ops::RangeInclusive<char>| {
        let b: Vec<char> = s.chars().collect();
        b.len() == 2 && first.contains(&b[0]) && b[1].is_ascii_digit()
    };
    if let Some(m) = on_calendar
        .strip_prefix("*:")
        .and_then(|r| r.strip_suffix(":00"))
        .filter(|m| digits(m, '0'..='5'))
    {
        return format!("Every hour, at :{m}");
    }
    if let Some((h, m)) = on_calendar
        .strip_prefix("*-*-* ")
        .and_then(|r| r.strip_suffix(":00"))
        .and_then(|r| r.split_once(':'))
        .filter(|(h, m)| digits(h, '0'..='2') && digits(m, '0'..='5'))
    {
        return format!("Every day, at {h}:{m}");
    }
    "On a custom systemd calendar".into()
}

/// One timer's run, as the host facts carry it.
struct JobRun {
    next_at: Option<f64>,
    last_at: Option<f64>,
    result: OJson,
    exit_status: OJson,
}

/// `hostFacts().jobs`, by unit (the timer's and the service's stem).
/// Only `jobs` is decoded here.
fn job_runs() -> Vec<(String, std::rc::Rc<JobRun>)> {
    const JOB: &[(&str, F)] = &[
        ("timer", F::S),
        ("service", F::NS),
        ("nextAt", F::NN),
        ("lastAt", F::NN),
        ("result", F::NS),
        ("exitStatus", F::NN),
    ];
    let snap = files::read_snapshot(
        files::path("DAEDALUS_CONTROLLER_HOST_FACTS"),
        &[],
        Some(FACTS_MAX_AGE_MS),
        |v| match v.get("jobs") {
            None => Some(OJson::Array(Vec::new())),
            Some(OJson::Array(a)) => a
                .iter()
                .map(|j| files::obj(j, JOB))
                .collect::<Option<Vec<_>>>()
                .map(OJson::Array),
            Some(_) => None,
        },
    );
    let Some(OJson::Array(jobs)) = snap.data else {
        return Vec::new();
    };
    let num = |v: Option<&OJson>| match v {
        Some(OJson::Number(n)) => n.as_f64(),
        _ => None,
    };
    let mut by_unit = Vec::new();
    for j in &jobs {
        let run = std::rc::Rc::new(JobRun {
            next_at: num(j.get("nextAt")),
            last_at: num(j.get("lastAt")),
            result: j.get("result").cloned().unwrap_or(OJson::Null),
            exit_status: j.get("exitStatus").cloned().unwrap_or(OJson::Null),
        });
        let timer = files::str_of(j.get("timer")).unwrap_or_default();
        by_unit.push((timer.trim_end_matches(".timer").to_owned(), run.clone()));
        if let Some(service) = files::str_of(j.get("service")) {
            by_unit.push((service.trim_end_matches(".service").to_owned(), run));
        }
    }
    by_unit
}

/// `iso(seconds)`: null for none or not positive.
fn iso_seconds(s: Option<f64>) -> OJson {
    match s {
        Some(s) if s > 0.0 => OJson::str(daedalus_deploy::builds::iso((s * 1000.0) as i64)),
        _ => OJson::Null,
    }
}

/// `loadTasksTab`.
fn tasks_tab(r: &App) -> OJson {
    let runs = job_runs();
    // `Map.set` keeps the last value given for a unit.
    let run_of = |unit: &str| runs.iter().rev().find(|(u, _)| u == unit).map(|(_, r)| r);
    let tasks = r
        .tasks
        .iter()
        .map(|t| {
            let unit = format!("app-{}-task-{}", r.name, t.task_id);
            let run = run_of(&unit);
            let ran = run.is_some_and(|r| r.last_at.is_some());
            OJson::obj(vec![
                ("id", OJson::str(&t.task_id)),
                ("schedule", OJson::str(&t.schedule)),
                ("scheduleText", OJson::str(describe_schedule(&t.schedule))),
                (
                    "command",
                    OJson::Array(t.command.iter().map(OJson::str).collect()),
                ),
                ("timeoutSec", OJson::int(t.timeout_sec)),
                ("unit", OJson::str(&unit)),
                (
                    "lastRunAt",
                    iso_seconds(run.filter(|_| ran).and_then(|r| r.last_at)),
                ),
                ("nextRunAt", iso_seconds(run.and_then(|r| r.next_at))),
                (
                    "result",
                    run.filter(|_| ran)
                        .map_or(OJson::Null, |r| r.result.clone()),
                ),
                (
                    "exitStatus",
                    run.filter(|_| ran)
                        .map_or(OJson::Null, |r| r.exit_status.clone()),
                ),
            ])
        })
        .collect();
    OJson::obj(vec![
        ("running", OJson::Bool(!r.awaiting_image)),
        ("tasks", OJson::Array(tasks)),
    ])
}

// ── the host ────────────────────────────────────────────────────────────────

/// `noAccess(window)`.
fn no_access(window: &Value) -> OJson {
    let empty = || OJson::Array(Vec::new());
    OJson::obj(vec![
        ("available", OJson::Bool(false)),
        ("window", OJson::from(window)),
        ("total", OJson::int(0)),
        ("rejected", OJson::int(0)),
        ("clients", OJson::int(0)),
        ("countries", OJson::int(0)),
        ("truncated", OJson::Bool(false)),
        ("sampled", OJson::int(0)),
        ("series", empty()),
        ("byCountry", empty()),
        ("geo", empty()),
        ("byClient", empty()),
        ("byPath", empty()),
        ("byAgent", empty()),
        ("recentRejects", empty()),
    ])
}

fn gauge() -> OJson {
    // `NO_GAUGE`.
    OJson::obj(vec![
        ("value", OJson::Null),
        ("limit", OJson::Null),
        ("trend", OJson::Array(Vec::new())),
    ])
}

struct TabHost {
    site: Site,
    apps: Vec<App>,
    tab: String,
    operator_secret_apps: Vec<String>,
}

impl DeploymentsHost for TabHost {
    fn journal(&mut self, app: &str) -> Option<String> {
        files::journal(app)
    }
    /// The image's labels are the registry's: no reader carries it yet.
    fn image_info(&mut self, _: &str, _: &str) -> ImageInfo {
        super::reads::Unsourced::note("registry-image");
        ImageInfo {
            revision: None,
            source_url: None,
            created_at: None,
        }
    }
    fn mint_id(&mut self) -> String {
        let mut b = [0u8; 16];
        rand_core::RngCore::fill_bytes(&mut rand_core::OsRng, &mut b);
        b[6] = (b[6] & 0x0f) | 0x40;
        b[8] = (b[8] & 0x3f) | 0x80;
        let h = hex::encode(b);
        format!(
            "{}-{}-{}-{}-{}",
            &h[..8],
            &h[8..12],
            &h[12..16],
            &h[16..20],
            &h[20..]
        )
    }
}

impl AppTabHost for TabHost {
    fn site(&mut self) -> Site {
        self.site.clone()
    }
    /// Since 6.0.5 Node leaves every figure section pending, whatever the
    /// controller's selection: each tab answers under its own metric.
    fn controller_metric(&mut self) -> Option<String> {
        match self.tab.as_str() {
            "overview" => Some("app-complete"),
            "deployments" => Some("app-activity"),
            "access" => Some("app-access"),
            "database" => Some("app-database"),
            "vpn" => Some("app-vpn"),
            _ => None,
        }
        .map(str::to_owned)
    }
    fn app(&mut self, name: &str) -> Option<App> {
        self.apps.iter().find(|a| a.name == name).cloned()
    }
    fn resources(&mut self, _: &str) -> OJson {
        self.no_resources()
    }
    fn no_resources(&mut self) -> OJson {
        OJson::obj(vec![
            ("cpu", gauge()),
            ("memory", gauge()),
            ("pids", gauge()),
            ("oomKills", OJson::Null),
        ])
    }
    fn database_size(&mut self, _: &str) -> OJson {
        OJson::Null
    }
    fn log_volume(&mut self, _: &str) -> OJson {
        OJson::Null
    }
    fn activity(&mut self, _: &str, _: usize) -> Vec<(i64, String)> {
        Vec::new()
    }
    fn last_deploy_digest(&mut self, name: &str) -> Option<String> {
        files::str_of(files::last_deploy(name).get("digest")).map(str::to_owned)
    }
    fn access(&mut self, _: &str, window: &Value) -> OJson {
        no_access(window)
    }
    fn no_access(&mut self, window: &Value) -> OJson {
        no_access(window)
    }
    fn app_secrets(&mut self, name: &str) -> OJson {
        app_secrets(name)
    }
    fn operator_secret_apps(&mut self) -> Vec<String> {
        self.operator_secret_apps.clone()
    }
    fn env_snapshot(
        &mut self,
        name: &str,
        declared: &[(String, Option<String>)],
        operator_secrets: bool,
    ) -> EnvSnapshot {
        env_snapshot(name, declared, operator_secrets)
    }
    fn app_database(&mut self, _: &str) -> OJson {
        self.no_database()
    }
    fn no_database(&mut self) -> OJson {
        let null = || OJson::Null;
        OJson::obj(vec![
            ("sizeBytes", null()),
            ("sizeTrend", OJson::Array(Vec::new())),
            ("connections", null()),
            ("maxConnections", null()),
            ("connectionLimit", null()),
            ("commitsPerSec", null()),
            ("rollbacksPerSec", null()),
            ("rollbackPct", null()),
            ("cacheHitPct", null()),
            (
                "tuples",
                OJson::obj(vec![
                    ("fetched", null()),
                    ("inserted", null()),
                    ("updated", null()),
                    ("deleted", null()),
                ]),
            ),
            ("deadlocks", null()),
            ("tempBytes", null()),
            ("cluster", OJson::Array(Vec::new())),
        ])
    }
    fn tasks(&mut self, name: &str) -> OJson {
        match self.app(name) {
            Some(r) => tasks_tab(&r),
            None => OJson::obj(vec![
                ("tasks", OJson::Array(Vec::new())),
                ("running", OJson::Bool(false)),
            ]),
        }
    }
    fn vpn(&mut self, _: &str) -> OJson {
        self.no_vpn()
    }
    fn no_vpn(&mut self) -> OJson {
        OJson::obj(vec![
            ("up", OJson::Null),
            ("ip", OJson::Null),
            ("city", OJson::Null),
            ("country", OJson::Null),
            ("forwardedPort", OJson::Null),
            ("uptime24h", OJson::Null),
            ("history", OJson::Array(Vec::new())),
        ])
    }
    fn now_ms(&mut self) -> i64 {
        chrono::Utc::now().timestamp_millis()
    }
}

// ── the handlers ────────────────────────────────────────────────────────────

/// `registry.app_tab`: `{ tab: str, accessWindow, name }`, refused in that
/// order.
pub(in super::super) fn app_tab_entry(_: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        if !input.is_object() {
            return Err(OpError::Invalid);
        }
        let Value::String(tab) = field(&input, "tab").clone() else {
            return Err(OpError::Invalid);
        };
        let window = field(&input, "accessWindow").clone();
        if !window.as_str().is_some_and(|w| ACCESS_WINDOWS.contains(&w)) {
            return Err(OpError::Invalid);
        }
        let name = match field(&input, "name") {
            Value::String(s) if daedalus_deploy::builds::is_app_name(s) => s.clone(),
            _ => return Err(OpError::Invalid),
        };
        let operator_secret_apps = tokio::task::spawn_blocking(super::reads::operator_secret_apps)
            .await
            .map_err(|_| OpError::Failed)?;
        from_owned_copy(move |mut copy| {
            let mut host = TabHost {
                site: site(),
                apps: std::mem::take(&mut copy.apps),
                tab: tab.clone(),
                operator_secret_apps,
            };
            app_tab::app_tab(&mut copy.ledger, &mut host, &name, &tab, &window).map_err(|e| {
                tracing::warn!(error = %e, "deploy app tab: the copy's ledger");
                OpError::Failed
            })
        })
        .await
    })
}

/// `apps.variable_reveal`: `{ key: non-empty string, name }`. The card's
/// rule (spec 4, card 6.8's hazard), not Node's: the owner (the gate's
/// role for this id) reads one variable the registry declares and whose
/// name is not a credential's. Node reveals masked variables instead; the
/// two differ by design. A refusal carries no value, and nothing here logs
/// one.
pub(in super::super) fn variable_reveal_entry(_: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        if !input.is_object() {
            return Err(OpError::Invalid);
        }
        let key = match field(&input, "key") {
            Value::String(k) if !k.trim().is_empty() => k.clone(),
            _ => return Err(OpError::Invalid),
        };
        let name = match field(&input, "name") {
            Value::String(s) if daedalus_deploy::builds::is_app_name(s) => s.clone(),
            _ => return Err(OpError::Invalid),
        };
        super::from_copy(move |copy| {
            let (entries, _) = env_entries(&name);
            let vars: Option<Vec<(String, String)>> =
                entries.map(|e| e.iter().map(|x| split(x)).collect());
            match verbs::reveal(true, copy.app(&name), &name, &key, vars.as_deref()) {
                Ok(value) => Ok(OJson::obj(vec![("value", OJson::str(value))])),
                Err(why) => {
                    // The refusal's words name the app and the key, never a value.
                    tracing::info!(app = %name, refusal = %why, "variable reveal refused");
                    Err(OpError::Failed)
                }
            }
        })
        .await
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schedules_read_as_node_describes_them() {
        assert_eq!(describe_schedule("*:05:00"), "Every hour, at :05");
        assert_eq!(describe_schedule("*-*-* 04:30:00"), "Every day, at 04:30");
        assert_eq!(
            describe_schedule("*-*-* 34:30:00"),
            "On a custom systemd calendar"
        );
        assert_eq!(describe_schedule("*:65:00"), "On a custom systemd calendar");
        assert_eq!(describe_schedule("weekly"), "On a custom systemd calendar");
    }

    #[test]
    fn secret_keys_are_read_as_node_reads_them() {
        for good in ["A", "_x1", "API_KEY"] {
            assert!(is_secret_key(good), "{good}");
        }
        for bad in ["", "1A", "A-B", "sops_mac", &"A".repeat(65)] {
            assert!(!is_secret_key(bad), "{bad}");
        }
    }

    #[test]
    fn an_entry_without_equals_is_a_key_with_no_value() {
        assert_eq!(split("A=b=c"), ("A".into(), "b=c".into()));
        assert_eq!(split("A"), ("A".into(), String::new()));
    }

    #[tokio::test]
    async fn the_inputs_are_refused_in_node_s_order() {
        let ctx = Context::configured();
        for input in [
            serde_json::json!(null),
            serde_json::json!({"accessWindow": "24h", "name": "iris"}),
            serde_json::json!({"tab": "overview", "accessWindow": "1y", "name": "iris"}),
            serde_json::json!({"tab": "overview", "accessWindow": "24h", "name": "Bad"}),
        ] {
            assert!(matches!(
                app_tab_entry(&ctx, input).await,
                Err(OpError::Invalid)
            ));
        }
        for input in [
            serde_json::json!({"name": "iris"}),
            serde_json::json!({"key": " ", "name": "iris"}),
            serde_json::json!({"key": "A", "name": "Bad"}),
        ] {
            assert!(matches!(
                variable_reveal_entry(&ctx, input).await,
                Err(OpError::Invalid)
            ));
        }
    }
}
