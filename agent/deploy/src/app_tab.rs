//! One tab of an app's page (`registry.app_tab`): lib/apps/tabs.ts
//! `loadAppTab`.
//!
//! The deploy platform's own parts are here: the latest build with its
//! detection, the recent builds, the deploy history (ingested first, as
//! Node does) and the secrets tab's masking. The rest are other areas'
//! reads, asked of the host only for the tab that shows them and placed as
//! read: metrics and log volume (Prometheus, Loki), the access log, the
//! VPN, the database, the tasks, the stored secret names and the env
//! snapshot. `controller_metric` is `ctx.prom.controllerMetric`: when the
//! controller answers a section, the page is told to wait for it.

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
/// The activity lines it asks for.
pub const ACTIVITY_LINES: usize = 60;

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

/// The reads other areas own, each asked only by the tab that shows it.
/// Each answers its own empty value (`NO_RESOURCES`, `noAccess`, …) when it
/// fails, as Node's `.catch` does.
pub trait AppTabHost: DeploymentsHost {
    fn site(&mut self) -> Site;
    fn controller_metric(&mut self) -> Option<String>;
    fn app(&mut self, name: &str) -> Option<App>;
    fn resources(&mut self, name: &str) -> OJson;
    fn no_resources(&mut self) -> OJson;
    fn database_size(&mut self, name: &str) -> OJson;
    fn log_volume(&mut self, name: &str) -> OJson;
    /// The app's last lines: when, in ms, and the line.
    fn activity(&mut self, name: &str, lines: usize) -> Vec<(i64, String)>;
    /// `lastDeploy(name)?.digest`.
    fn last_deploy_digest(&mut self, name: &str) -> Option<String>;
    fn access(&mut self, hostname: &str, window: &Value) -> OJson;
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
    fn app_database(&mut self, name: &str) -> OJson;
    fn no_database(&mut self) -> OJson;
    fn tasks(&mut self, name: &str) -> OJson;
    fn vpn(&mut self, container: &str) -> OJson;
    fn no_vpn(&mut self) -> OJson;
    /// The clock, in ms (`logTime` asks whether a line is from today).
    fn now_ms(&mut self) -> i64;
}

fn kind(k: &str) -> (&'static str, OJson) {
    ("kind", OJson::str(k))
}

/// Set `k` in place, or add it at the end: what `{...a, ...b}` does.
fn put(o: &mut Vec<(&'static str, OJson)>, k: &'static str, v: OJson) {
    match o.iter_mut().find(|(x, _)| *x == k) {
        Some(slot) => slot.1 = v,
        None => o.push((k, v)),
    }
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
    let mode = host.controller_metric();
    let mode = mode.as_deref();
    let out = match tab {
        "overview" => {
            let selected = matches!(mode, Some("app-overview" | "app-complete"));
            let volume = matches!(mode, Some("app-volume" | "app-complete"));
            let resources = if selected {
                host.no_resources()
            } else {
                host.resources(name)
            };
            let db_size = if !selected && r.postgres {
                host.database_size(name)
            } else {
                OJson::Null
            };
            let logs = if volume {
                OJson::Null
            } else {
                host.log_volume(name)
            };
            let latest = ledger.latest_succeeded_any(&r.id, crate::builds::Lane::Main)?;
            // Node's order: `metricsState`, `logState`, then the scope.
            let mut o = vec![kind("overview")];
            if selected {
                put(&mut o, "metricsState", OJson::str("pending"));
            }
            if volume {
                put(&mut o, "logState", OJson::str("pending"));
            }
            if selected || volume {
                put(&mut o, "metricsScope", scope_name_postgres(&r));
            }
            o.extend([
                ("resources", resources),
                ("dbSize", db_size),
                ("logs1h", logs),
                ("build", overview_build(latest.as_ref())),
            ]);
            o
        }
        "deployments" => {
            ingest(ledger, host, &r.id, name)?;
            let delegated = mode == Some("app-activity");
            let deploys = ledger.list_deployments(&r.id, DEPLOYMENTS_SHOWN)?;
            let activity = if delegated {
                Vec::new()
            } else {
                host.activity(name, ACTIVITY_LINES)
            };
            let current = host.last_deploy_digest(name);
            let builds = if r.source_mode == "local" {
                Vec::new()
            } else {
                ledger.recent_builds(&r.id, BUILDS_SHOWN)?
            };
            let mut o = vec![kind("deployments")];
            if delegated {
                o.push(("logState", OJson::str("pending")));
                o.push((
                    "metricsScope",
                    OJson::obj(vec![("name", OJson::str(&r.name))]),
                ));
            }
            let now = host.now_ms();
            let activity = activity
                .into_iter()
                .map(|(ts, line)| {
                    OJson::obj(vec![
                        ("ts", OJson::str(crate::builds::iso(ts))),
                        ("at", OJson::str(log_time(ts, now))),
                        ("line", OJson::str(line)),
                    ])
                })
                .collect();
            o.extend([
                (
                    "builds",
                    OJson::Array(builds.iter().map(|b| OJson::obj(summarize(b))).collect()),
                ),
                ("activity", OJson::Array(activity)),
                (
                    "deployments",
                    OJson::Array(
                        deploys
                            .iter()
                            .map(|d| deploy_row(d, current.as_deref()))
                            .collect(),
                    ),
                ),
            ]);
            o
        }
        "access" => {
            let live = r.stage == "live";
            let site = host.site();
            let hostname = effective_hostname(&site, &r.name, r.hostname.as_deref());
            if mode == Some("app-access") {
                vec![
                    kind("access"),
                    ("access", host.no_access(window)),
                    ("logState", OJson::str("pending")),
                    (
                        "metricsScope",
                        OJson::obj(vec![
                            ("name", OJson::str(&r.name)),
                            (
                                "host",
                                if live {
                                    OJson::str(hostname)
                                } else {
                                    OJson::Null
                                },
                            ),
                        ]),
                    ),
                ]
            } else {
                let access = if live {
                    host.access(&hostname, window)
                } else {
                    host.no_access(window)
                };
                vec![kind("access"), ("access", access)]
            }
        }
        "variables" => vec![kind("variables"), ("secrets", host.app_secrets(name))],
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
        "database" => {
            let selected = mode == Some("app-database");
            let mut o = vec![kind("database")];
            if selected {
                o.push(("metricsState", OJson::str("pending")));
                o.push(("metricsScope", scope_name_postgres(&r)));
            }
            let db = if !selected && r.postgres {
                host.app_database(name)
            } else {
                host.no_database()
            };
            o.push(("database", db));
            o
        }
        "tasks" => vec![kind("tasks"), ("tasks", host.tasks(name))],
        "vpn" => {
            let selected = mode == Some("app-vpn");
            let mut o = vec![kind("vpn")];
            if selected {
                o.push(("metricsState", OJson::str("pending")));
                o.push((
                    "metricsScope",
                    OJson::obj(vec![
                        ("name", OJson::str(&r.name)),
                        ("configured", OJson::Bool(r.egress_container.is_some())),
                    ]),
                ));
            }
            let vpn = match (&r.egress_container, selected) {
                (Some(c), false) => host.vpn(c),
                _ => host.no_vpn(),
            };
            o.push(("vpn", vpn));
            o
        }
        _ => vec![kind("settings")],
    };
    Ok(OJson::obj(out))
}

/// `logTime` in UTC, the zone the control plane runs in: `HH:MM:SS.mmm`
/// for a line from today, else `Mon DD HH:MM:SS`.
pub fn log_time(at_ms: i64, now_ms: i64) -> String {
    use chrono::{TimeZone, Utc};
    let (Some(at), Some(now)) = (
        Utc.timestamp_millis_opt(at_ms).single(),
        Utc.timestamp_millis_opt(now_ms).single(),
    ) else {
        return "—".to_owned();
    };
    if at.date_naive() == now.date_naive() {
        at.format("%H:%M:%S%.3f").to_string()
    } else {
        at.format("%b %d %H:%M:%S").to_string()
    }
}
