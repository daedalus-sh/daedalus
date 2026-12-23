//! One tab of an app's page (`registry.app_tab`): lib/apps/tabs.ts
//! `loadAppTab`.
//!
//! The deploy platform's own parts are here: the latest build with its
//! detection, the recent builds, the deploy history (ingested first, as
//! Node does) and the secrets tab's masking. The tasks, the stored secret
//! names and the env snapshot are other areas' reads, asked of the host
//! only for the tab that shows them. Since 6.0.5 every figure and log
//! section (resources, database, VPN, access, activity) is the
//! controller's to fill: the tab answers its pending marker, its scope and
//! the empty value.

use serde_json::Value;

use crate::apps::{effective_hostname, App, Site};
use crate::deployments::{deploy_row, ingest, DeploymentsHost};
use crate::detect::detection_from_status;
use crate::ledger::Ledger;
use crate::ojson::OJson;
use crate::queue::BuildRow;
use crate::views::summarize;

/// The deploys the Deployments tab lists.
pub const DEPLOYMENTS_SHOWN: i64 = 25;
/// The builds it lists.
pub const BUILDS_SHOWN: i64 = 10;

/// One env snapshot variable (host/env-snapshot.ts).
#[derive(Clone, Debug)]
pub struct EnvVar {
    pub key: String,
    pub origin: OJson,
    pub group: OJson,
    pub secret: bool,
    pub note: Option<String>,
    pub value: String,
}

/// `readEnvSnapshot`'s answer.
#[derive(Clone, Debug)]
pub struct EnvSnapshot {
    pub available: bool,
    pub taken_at: Option<String>,
    pub vars: Vec<EnvVar>,
}

/// The reads other areas own, each asked only by the tab that shows it,
/// and the empty values the controller fills in.
pub trait AppTabHost: DeploymentsHost {
    fn site(&mut self) -> Site;
    fn app(&mut self, name: &str) -> Option<App>;
    fn no_resources(&mut self) -> OJson;
    /// `lastDeploy(name)?.digest`.
    fn last_deploy_digest(&mut self, name: &str) -> Option<String>;
    fn no_access(&mut self, window: &Value) -> OJson;
    fn app_secrets(&mut self, name: &str) -> OJson;
    fn operator_secret_apps(&mut self) -> Vec<String>;
    /// `declared` is the registry's env rows: key and note.
    fn env_snapshot(
        &mut self,
        name: &str,
        declared: &[(String, Option<String>)],
        operator_secrets: bool,
    ) -> EnvSnapshot;
    fn no_database(&mut self) -> OJson;
    fn tasks(&mut self, name: &str) -> OJson;
    fn no_vpn(&mut self) -> OJson;
}

fn kind(k: &str) -> (&'static str, OJson) {
    ("kind", OJson::str(k))
}
fn scope_name_postgres(r: &App) -> OJson {
    OJson::obj(vec![
        ("name", OJson::str(&r.name)),
        ("postgres", OJson::Bool(r.postgres)),
    ])
}

/// `overviewBuild`: the latest succeeded main build, from its full row.
pub fn overview_build(latest: Option<&BuildRow>) -> OJson {
    let Some(row) = latest else {
        return OJson::Null;
    };
    let warnings = match &row.warnings {
        Some(Value::Array(a)) => a.len() as i64,
        _ => 0,
    };
    OJson::obj(vec![
        ("summary", OJson::obj(summarize(row))),
        ("detection", detection_from_status(&row.detected)),
        ("warningCount", OJson::int(warnings)),
    ])
}

/// `loadAppTab`. `window` is the access window as the page sent it.
pub fn app_tab(
    ledger: &mut Ledger,
    host: &mut impl AppTabHost,
    name: &str,
    tab: &str,
    window: &Value,
) -> rusqlite::Result<OJson> {
    let Some(r) = host.app(name) else {
        return Ok(OJson::obj(vec![kind("settings")]));
    };
    // Since 6.0.5 every figure and log section is the controller's to fill:
    // Node answers each with its pending marker and the empty value.
    let out = match tab {
        "overview" => {
            let latest = ledger.latest_succeeded_any(&r.id, crate::builds::Lane::Main)?;
            vec![
                kind("overview"),
                ("metricsState", OJson::str("pending")),
                ("logState", OJson::str("pending")),
                ("metricsScope", scope_name_postgres(&r)),
                ("resources", host.no_resources()),
                ("dbSize", OJson::Null),
                ("logs1h", OJson::Null),
                ("build", overview_build(latest.as_ref())),
            ]
        }
        "deployments" => {
            ingest(ledger, host, &r.id, name)?;
            let deploys = ledger.list_deployments(&r.id, DEPLOYMENTS_SHOWN)?;
            let current = host.last_deploy_digest(name);
            let builds = if r.source_mode == "local" {
                Vec::new()
            } else {
                ledger.recent_builds(&r.id, BUILDS_SHOWN)?
            };
            vec![
                kind("deployments"),
                ("logState", OJson::str("pending")),
                (
                    "metricsScope",
                    OJson::obj(vec![("name", OJson::str(&r.name))]),
                ),
                (
                    "builds",
                    OJson::Array(builds.iter().map(|b| OJson::obj(summarize(b))).collect()),
                ),
                ("activity", OJson::Array(Vec::new())),
                (
                    "deployments",
                    OJson::Array(
                        deploys
                            .iter()
                            .map(|d| deploy_row(d, current.as_deref()))
                            .collect(),
                    ),
                ),
            ]
        }
        "access" => {
            let site = host.site();
            let hostname = effective_hostname(&site, &r.name, r.hostname.as_deref());
            let host_name = if r.stage == "live" {
                OJson::str(hostname)
            } else {
                OJson::Null
            };
            vec![
                kind("access"),
                ("access", host.no_access(window)),
                ("logState", OJson::str("pending")),
                (
                    "metricsScope",
                    OJson::obj(vec![("name", OJson::str(&r.name)), ("host", host_name)]),
                ),
            ]
        }
        "variables" => vec![
            kind("variables"),
            ("vars", super::apps::variables(&r)),
            ("secrets", host.app_secrets(name)),
        ],
        "secrets" => {
            let declared: Vec<(String, Option<String>)> = r
                .env_vars
                .iter()
                .map(|e| (e.key.clone(), e.note.clone()))
                .collect();
            let operator = host.operator_secret_apps().iter().any(|a| a == name);
            let snapshot = host.env_snapshot(name, &declared, operator);
            let vars = snapshot
                .vars
                .into_iter()
                .map(|v| {
                    OJson::obj(vec![
                        ("key", OJson::str(v.key)),
                        ("origin", v.origin),
                        ("group", v.group),
                        ("secret", OJson::Bool(v.secret)),
                        ("note", OJson::opt_str(v.note.as_deref())),
                        (
                            "value",
                            if v.secret {
                                OJson::Null
                            } else {
                                OJson::str(v.value)
                            },
                        ),
                    ])
                })
                .collect();
            vec![
                kind("secrets"),
                ("secrets", host.app_secrets(name)),
                (
                    "env",
                    OJson::obj(vec![
                        ("available", OJson::Bool(snapshot.available)),
                        ("takenAt", OJson::opt_str(snapshot.taken_at.as_deref())),
                        ("vars", OJson::Array(vars)),
                    ]),
                ),
            ]
        }
        "logs" => vec![kind("logs")],
        "database" => vec![
            kind("database"),
            ("metricsState", OJson::str("pending")),
            ("metricsScope", scope_name_postgres(&r)),
            ("database", host.no_database()),
        ],
        "tasks" => vec![kind("tasks"), ("tasks", host.tasks(name))],
        "vpn" => vec![
            kind("vpn"),
            ("metricsState", OJson::str("pending")),
            (
                "metricsScope",
                OJson::obj(vec![
                    ("name", OJson::str(&r.name)),
                    ("configured", OJson::Bool(r.egress_container.is_some())),
                ]),
            ),
            ("vpn", host.no_vpn()),
        ],
        _ => vec![kind("settings")],
    };
    Ok(OJson::obj(out))
}
