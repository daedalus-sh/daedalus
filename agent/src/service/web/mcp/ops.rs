//! The monitoring tools (wave 6.1.3): `health` (`server.ts`,
//! `lib/dashboard/health.ts`), and `alerts.recent`, `jobs.status` and
//! `health.storage` (`ops-tools.ts`, `host/mcp/ops.ts`). Each is the app's
//! tool body over the controller's own readers: the metrics reader
//! (`DAEDALUS_METRICS_SOCKET`) for Prometheus and Loki, the services reader
//! (`DAEDALUS_SERVICES_SOCKET`) for Grafana and healthchecks, and the files
//! the host publishes (the host snapshot, the export). A read that fails
//! answers what the app answers when its own read fails.
use super::super::daily::{inputs::services, read_fixed, relay};
use super::super::feeds::{decode_site, snapshot};
use super::super::machines::with_reader;
use super::super::nodes::head::facts_of;
use super::super::operations::{Context, OpError};
use super::super::reports::{self, decode, Fallback, J, S};
use super::tools::Run;
use super::{get, Outcome};
use daedalus_deploy::offbox::locale_compare;
use daedalus_queries::{
    loki::notifier,
    services::Read,
    summary::{Summary, LIMIT},
    Daily,
};
use serde_json::Value;
use std::{
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

fn s(text: &str) -> J {
    J::Str(text.encode_utf16().collect())
}
fn obj(fields: Vec<(&str, J)>) -> J {
    J::Obj(
        fields
            .into_iter()
            .map(|(k, v)| (k.encode_utf16().collect(), v))
            .collect(),
    )
}
fn num_or_null(v: Option<f64>) -> J {
    v.filter(|n| n.is_finite()).map_or(J::Null, J::Num)
}
/// A member, `null` when missing.
fn field(v: &J, key: &str) -> J {
    get(v, key).cloned().unwrap_or(J::Null)
}
/// A serde value as `JSON.parse` reads it.
fn js(v: &Value) -> J {
    reports::parse(&v.to_string()).unwrap_or(J::Null)
}
fn text(v: Option<&J>) -> Option<String> {
    super::text(v)
}
fn now_ms() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64() * 1000.0)
        .unwrap_or(0.0)
}
fn socket(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}
fn time() -> Option<Daily> {
    Daily::now((now_ms() / 1000.0) as u64)
}
/// One fixed summary from the metrics reader; `None` is a failed read.
async fn summary(q: Summary) -> Option<daedalus_queries::summary::Projection> {
    let body = read_fixed(socket("DAEDALUS_METRICS_SOCKET")?, q.encode(), LIMIT)
        .await
        .ok()?;
    q.reply(&body)
}

// ── dns.records ─────────────────────────────────────────────────────────────

/// `dns.records`: `loadDns`, the whole DNS tab, from the controller's
/// composer for it (`web/compose.rs`).
pub(super) fn dns<'a>(ctx: &'a Context, _: J, _: bool) -> Run<'a> {
    Box::pin(async move {
        let tab = super::super::compose::dns(ctx.export.as_deref()).await;
        Ok(Outcome::value(&tab))
    })
}

// ── health ──────────────────────────────────────────────────────────────────

/// `health`: `loadHealth`, every gatus probe outside `machines`, failing
/// first, then by name. A failed read is the app's empty vector:
/// `unavailable`.
pub(super) fn health<'a>(_: &'a Context, _: J, _: bool) -> Run<'a> {
    Box::pin(async move { health_value().await.map(|doc| Outcome::value(&doc)) })
}

pub(super) async fn health_value() -> Result<J, OpError> {
    let probes = match time() {
        Some(t) => summary(Summary::health(t)).await,
        None => None,
    };
    let rows: Vec<(String, bool)> = probes
        .iter()
        .flat_map(|p| p.labelled("gatus"))
        // The reader names a series without `name` `?`; the app drops it.
        .filter(|(name, _)| !name.is_empty() && *name != "?")
        .map(|(name, v)| (name.to_owned(), v == Some(1.0)))
        .collect();
    Ok(health_of(rows))
}
fn health_of(mut probes: Vec<(String, bool)>) -> J {
    probes.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| locale_compare(&a.0, &b.0)));
    let failing: Vec<J> = probes.iter().filter(|p| !p.1).map(|p| s(&p.0)).collect();
    obj(vec![
        (
            "probes",
            J::Arr(
                probes
                    .iter()
                    .map(|(name, healthy)| {
                        obj(vec![("name", s(name)), ("healthy", J::Bool(*healthy))])
                    })
                    .collect(),
            ),
        ),
        ("failing", J::Arr(failing)),
        ("unavailable", J::Bool(probes.is_empty())),
    ])
}

// ── health.storage ──────────────────────────────────────────────────────────

/// The host snapshot (`hostFacts`), `None` where the app falls back on
/// `NO_FACTS`.
async fn facts() -> Option<J> {
    snapshot(&socket("DAEDALUS_CONTROLLER_HOST_FACTS")?, None, facts_of).await
}
fn list<'a>(v: Option<&'a J>, key: &str) -> &'a [J] {
    match v.and_then(|v| get(v, key)) {
        Some(J::Arr(items)) => items,
        _ => &[],
    }
}
fn number(v: &J, key: &str) -> f64 {
    match get(v, key) {
        Some(J::Num(n)) => *n,
        _ => 0.0,
    }
}

/// The game history's rows and bytes by table (decision 13's size read);
/// null where the store cannot be read.
async fn game_history() -> J {
    use daedalus_store::history::Table;
    let read = with_reader(|reader| {
        reader
            .read(|view| {
                [
                    Table::LeagueGames,
                    Table::LeagueFrames,
                    Table::AoeGames,
                    Table::AoeOps,
                ]
                .into_iter()
                .map(|table| view.size(table).map(|size| (table, size)))
                .collect::<anyhow::Result<Vec<_>>>()
            })
            .map_err(|_| OpError::Failed)
    });
    match read.await {
        Ok(Some(sizes)) => J::Arr(
            sizes
                .into_iter()
                .map(|(table, (rows, bytes))| {
                    obj(vec![
                        ("table", s(table.name())),
                        ("rows", J::Num(rows as f64)),
                        ("bytes", J::Num(bytes as f64)),
                    ])
                })
                .collect(),
        ),
        _ => J::Null,
    }
}

/// `health.storage`: `storageHealth` over `loadPools` and `loadDisks`, and
/// the game history's size.
pub(super) fn storage<'a>(_: &'a Context, _: J, _: bool) -> Run<'a> {
    Box::pin(async move { storage_value().await.map(|doc| Outcome::value(&doc)) })
}

pub(super) async fn storage_value() -> Result<J, OpError> {
    let facts = facts().await;
    let smartd = match time() {
        Some(t) => summary(Summary::disks(t))
            .await
            .and_then(|p| p.scalar("smartd")),
        None => None,
    };
    let J::Obj(mut doc) = storage_of(facts.as_ref(), smartd) else {
        return Err(OpError::Failed);
    };
    doc.push(("gameHistory".encode_utf16().collect(), game_history().await));
    Ok(J::Obj(doc))
}
fn storage_of(facts: Option<&J>, smartd: Option<f64>) -> J {
    let pools = list(facts, "pools")
        .iter()
        .map(|p| {
            obj(vec![
                ("name", field(p, "name")),
                ("health", field(p, "health")),
                ("capacityPct", field(p, "capacityPct")),
                ("freeBytes", field(p, "freeBytes")),
                ("scrub", field(p, "scrub")),
            ])
        })
        .collect();
    // A pool root counts its children's usage too.
    let datasets: Vec<&J> = list(facts, "datasets")
        .iter()
        .filter(|d| text(get(d, "name")).is_some_and(|n| n.contains('/')))
        .collect();
    let sum = |key: &str| datasets.iter().map(|d| number(d, key)).sum::<f64>();
    let disks = list(facts, "disks")
        .iter()
        .map(|d| {
            obj(vec![
                ("device", field(d, "device")),
                ("model", field(d, "model")),
                ("passed", field(d, "passed")),
                ("temperature", field(d, "temperature")),
            ])
        })
        .collect();
    obj(vec![
        ("pools", J::Arr(pools)),
        (
            "snapshots",
            obj(vec![
                ("count", J::Num(sum("snapshots"))),
                ("bytes", J::Num(sum("snapshotBytes"))),
            ]),
        ),
        ("disks", J::Arr(disks)),
        (
            "smartdActive",
            smartd.map_or(J::Null, |v| J::Bool(v == 1.0)),
        ),
    ])
}

// ── alerts.recent ───────────────────────────────────────────────────────────

/// `{ smartd, zed }` absent: `NO_NOTIFIERS`.
const NB: S = S::Optional(&S::Nullable(&S::Bool), Fallback::Null);
const MAIL: S = S::Obj(&[
    ("sender", S::Optional(&S::Str, Fallback::Empty)),
    ("alertTo", S::Optional(&S::Str, Fallback::Empty)),
    ("smtpHost", S::Optional(&S::Str, Fallback::Empty)),
    (
        "smtpPort",
        S::Optional(&S::Nullable(&S::Num), Fallback::Null),
    ),
    ("tls", NB),
    ("starttls", NB),
    (
        "trustFile",
        S::Optional(&S::Nullable(&S::Str), Fallback::Null),
    ),
    ("auth", NB),
    ("user", S::Optional(&S::Nullable(&S::Str), Fallback::Null)),
    ("notifiers", S::Obj(&[("smartd", NB), ("zed", NB)])),
]);
/// `siteMail()`: the export's mail identity, `null` while the export is
/// missing, does not decode, or names no sender.
fn mail_of(v: Option<&Value>) -> Option<J> {
    decode_site(v)?;
    let raw = v?.get("mail")?;
    let mut mail = js(raw);
    // `optional(obj(…), NO_NOTIFIERS)`: an absent `notifiers` decodes as `{}`.
    if let (J::Obj(fields), None) = (&mut mail, raw.get("notifiers")) {
        fields.push(("notifiers".encode_utf16().collect(), J::Obj(vec![])));
    }
    let mail = decode(&MAIL, Some(&mail), "").ok()?;
    (text(get(&mail, "sender")).is_some_and(|s| !s.is_empty())).then_some(mail)
}
async fn identity(ctx: &Context) -> J {
    match &ctx.export {
        Some(dir) => snapshot(&dir.join("site.json"), Some(&[1.0]), mail_of)
            .await
            .unwrap_or(J::Null),
        None => J::Null,
    }
}

/// The relay's month (`loadMailRelay`), shared with the Alerts tab's scan.
async fn relay_summary(t: Daily) -> Value {
    let mut data = serde_json::json!({
        "logState": "pending",
        "mail": {"sent30d": null, "failed30d": null, "failures": [], "lastSend": null, "failing": false},
    });
    if let Some(path) = socket("DAEDALUS_METRICS_SOCKET") {
        // One scope for every MCP caller: the scan is the box's, not theirs.
        let scope = *b"mcp.alerts.recent:relay-summary!";
        let _ = relay::populate(relay::Page::Alerts, &mut data, path, t, scope).await;
    }
    data["mail"].take()
}
fn relay_of(identity: J, d: &Value) -> J {
    let entry = |v: &Value, last: &str| {
        obj(vec![
            ("agoSeconds", num_or_null(v["agoSeconds"].as_f64())),
            ("unit", js(&v["unit"])),
            (
                last,
                match (last, &v[last]) {
                    // `f.error ?? ''`.
                    ("error", Value::Null) => s(""),
                    (_, value) => js(value),
                },
            ),
        ])
    };
    obj(vec![
        ("identity", identity),
        ("failing", J::Bool(d["failing"] == true)),
        (
            "lastSend",
            if d["lastSend"].is_object() {
                entry(&d["lastSend"], "recipients")
            } else {
                J::Null
            },
        ),
        ("sent30d", js(&d["sent30d"])),
        ("failed30d", js(&d["failed30d"])),
        (
            "failures",
            J::Arr(
                d["failures"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|f| entry(f, "error"))
                    .collect(),
            ),
        ),
    ])
}

/// `alerts.recent`: `recentAlerts`, Grafana's ruler now, each rule's
/// notifications in the window, and the relay's month.
pub(super) fn alerts<'a>(ctx: &'a Context, args: J, _: bool) -> Run<'a> {
    Box::pin(async move {
        alerts_value(ctx, args)
            .await
            .map(|doc| Outcome::value(&doc))
    })
}

pub(super) async fn alerts_value(ctx: &Context, args: J) -> Result<J, OpError> {
    let hours = match get(&args, "hours") {
        None => 24,
        Some(J::Num(n)) if n.fract() == 0.0 && (1.0..=168.0).contains(n) => *n as u8,
        Some(_) => return Err(OpError::Invalid),
    };
    let t = time().ok_or(OpError::Failed)?;
    let rules = async {
        services::read(&socket("DAEDALUS_SERVICES_SOCKET")?, Read::Rules)
            .await
            .ok()
    };
    let fired = async {
        let q = notifier::Query::new(t, hours)?;
        let body = read_fixed(
            socket("DAEDALUS_METRICS_SOCKET")?,
            q.encode(),
            notifier::LIMIT,
        )
        .await
        .ok()?;
        notifier::Query::reply(&body)
    };
    let (rules, fired, mail, identity) =
        tokio::join!(rules, fired, relay_summary(t), identity(ctx));
    Ok(alerts_of(
        rules.filter(|r| !r.is_null()),
        fired.unwrap_or_default(),
        relay_of(identity, &mail),
    ))
}
/// `loadAlerts`' counts and active rules alone, as the phone's Overview
/// shows them: the rules' states, without the notifier's log or the relay.
pub(in crate::service::web) async fn alert_counts() -> J {
    let rules = async {
        services::read(&socket("DAEDALUS_SERVICES_SOCKET")?, Read::Rules)
            .await
            .ok()
    }
    .await;
    let all = alerts_of(rules.filter(|r| !r.is_null()), vec![], J::Null);
    let pick = |key: &str| get(&all, key).cloned().unwrap_or(J::Null);
    obj(vec![
        ("firing", pick("firing")),
        ("pending", pick("pending")),
        ("active", pick("active")),
    ])
}
fn alerts_of(rules: Option<Value>, fired: Vec<notifier::Fired>, mail: J) -> J {
    let mut flat: Vec<(&str, &Value)> = Vec::new();
    if let Some(rules) = &rules {
        for group in rules["data"]["groups"].as_array().into_iter().flatten() {
            let folder = group["file"].as_str().unwrap_or("?");
            for rule in group["rules"].as_array().into_iter().flatten() {
                flat.push((folder, rule));
            }
        }
    }
    let count = |state: &str| match rules {
        None => J::Null,
        Some(_) => J::Num(flat.iter().filter(|(_, r)| r["state"] == state).count() as f64),
    };
    let or = |v: &Value, fallback: &str| s(v.as_str().unwrap_or(fallback));
    let active = flat
        .iter()
        .filter(|(_, r)| matches!(r["state"].as_str(), Some("firing" | "pending")))
        .map(|(folder, rule)| {
            let notes = &rule["annotations"];
            obj(vec![
                ("name", or(&rule["name"], "?")),
                ("folder", s(folder)),
                (
                    "severity",
                    or(&rule["alerts"][0]["labels"]["severity"], "unknown"),
                ),
                (
                    "summary",
                    s(notes["summary"]
                        .as_str()
                        .or(notes["description"].as_str())
                        .unwrap_or("")),
                ),
            ])
        })
        .collect();
    obj(vec![
        ("firing", count("firing")),
        ("pending", count("pending")),
        ("active", J::Arr(active)),
        (
            "firedRecently",
            J::Arr(
                fired
                    .iter()
                    .map(|f| {
                        obj(vec![
                            ("rule", s(&f.label)),
                            ("notifications", J::Num(f.value)),
                        ])
                    })
                    .collect(),
            ),
        ),
        ("mail", mail),
    ])
}

// ── jobs.status ─────────────────────────────────────────────────────────────

const JOBS: S = S::Obj(&[(
    "monitoredJobs",
    S::Optional(
        &S::Arr(&S::Obj(&[
            ("unit", S::Str),
            ("email", S::Bool),
            ("slug", S::Optional(&S::Nullable(&S::Str), Fallback::Null)),
        ])),
        Fallback::EmptyList,
    ),
)]);
/// `monitoredJobsList()`: the export's registry, `[]` on any failure.
async fn registry(ctx: &Context) -> Vec<J> {
    let read = |v: Option<&Value>| decode(&JOBS, Some(&js(v?)), "").ok();
    let doc = match &ctx.export {
        Some(dir) => snapshot(&dir.join("jobs.json"), Some(&[1.0]), read).await,
        None => None,
    };
    list(doc.as_ref(), "monitoredJobs").to_vec()
}

/// `jobs.status`: `jobsStatus` over `loadJobs`.
pub(super) fn jobs<'a>(ctx: &'a Context, _: J, _: bool) -> Run<'a> {
    Box::pin(async move { jobs_value(ctx).await.map(|doc| Outcome::value(&doc)) })
}

pub(super) async fn jobs_value(ctx: &Context) -> Result<J, OpError> {
    let (registry, facts) = tokio::join!(registry(ctx), facts());
    let now = now_ms();
    let mut data = serde_json::json!({ "jobs": joined(&registry, facts.as_ref(), now) });
    // healthchecks' half: each job's status and last ping, and the
    // roster's summary (`services.rs`, the Jobs tab's own fill).
    let read = match socket("DAEDALUS_SERVICES_SOCKET") {
        Some(path) => services::jobs(&mut data, &path).await.is_ok(),
        None => false,
    };
    Ok(jobs_of(&data, read, &registry, facts.as_ref()))
}
/// `joinJobs`' timer columns, before healthchecks' two; sorted as the app
/// sorts them.
fn joined(registry: &[J], facts: Option<&J>, now: f64) -> Value {
    let runs = list(facts, "jobs");
    let run_of = |unit: &str| {
        // The later run wins under either stem, as the app's map does.
        let mut hit = None;
        for r in runs {
            let timer = text(get(r, "timer")).unwrap_or_default();
            if timer.strip_suffix(".timer").unwrap_or(&timer) == unit {
                hit = Some(r);
            }
            if let Some(service) = text(get(r, "service")) {
                if service.strip_suffix(".service").unwrap_or(&service) == unit {
                    hit = Some(r);
                }
            }
        }
        hit
    };
    let mut rows: Vec<(bool, String, Value)> = registry
        .iter()
        .map(|j| {
            let unit = text(get(j, "unit")).unwrap_or_default();
            let slug = text(get(j, "slug"));
            let run = run_of(&unit);
            let last = run.and_then(|r| match get(r, "lastAt") {
                Some(J::Num(n)) => Some(*n),
                _ => None,
            });
            let ran = |key: &str| match (last, run.and_then(|r| get(r, key))) {
                (Some(_), Some(J::Str(v))) => Value::from(String::from_utf16_lossy(v)),
                (Some(_), Some(J::Num(n))) => Value::from(*n),
                _ => Value::Null,
            };
            let next = run.and_then(|r| match get(r, "nextAt") {
                Some(J::Num(n)) => Some(*n - now / 1000.0),
                _ => None,
            });
            let row = serde_json::json!({
                "unit": unit,
                "email": get(j, "email") == Some(&J::Bool(true)),
                "slug": slug,
                "status": null,
                "lastPingAgo": null,
                "lastRunAgo": last.map(|l| now / 1000.0 - l),
                "result": ran("result"),
                "exitStatus": ran("exitStatus"),
                "nextIn": next,
            });
            (slug.is_some(), unit, row)
        })
        .collect();
    // Slugged first, then by unit.
    rows.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| locale_compare(&a.1, &b.1)));
    Value::Array(rows.into_iter().map(|r| r.2).collect())
}
fn jobs_of(data: &Value, read: bool, registry: &[J], facts: Option<&J>) -> J {
    let jobs = data["jobs"].as_array().cloned().unwrap_or_default();
    let trouble = jobs
        .iter()
        .filter(|j| {
            let not = |key: &str, ok: &[&str]| j[key].as_str().is_some_and(|v| !ok.contains(&v));
            not("result", &["success"])
                || j["exitStatus"].as_f64().is_some_and(|n| n != 0.0)
                || not("status", &["up", "grace"])
        })
        .map(|j| {
            obj([
                "unit",
                "email",
                "slug",
                "status",
                "lastPingAgo",
                "lastRunAgo",
                "result",
                "exitStatus",
                "nextIn",
            ]
            .into_iter()
            .map(|k| (k, js(&j[k])))
            .collect())
        })
        .collect();
    let units: Vec<String> = registry
        .iter()
        .filter_map(|j| text(get(j, "unit")))
        .collect();
    let unwatched = list(facts, "jobs")
        .iter()
        .filter(|r| {
            let timer = text(get(r, "timer")).unwrap_or_default();
            !units
                .iter()
                .any(|u| *u == timer.strip_suffix(".timer").unwrap_or(&timer))
        })
        .count();
    let summary = match (read, &data["summary"]) {
        (true, Value::Object(o)) => obj(["up", "down", "late"]
            .into_iter()
            .map(|k| (k, js(o.get(k).unwrap_or(&Value::Null))))
            .collect()),
        _ => J::Null,
    };
    // A slug healthchecks does not know; with no roster, every slug.
    let orphaned = jobs
        .iter()
        .filter(|j| !j["slug"].is_null() && j["status"].is_null())
        .map(|j| js(&j["unit"]))
        .collect();
    obj(vec![
        ("trouble", J::Arr(trouble)),
        ("summary", summary),
        ("watched", J::Num(jobs.len() as f64)),
        ("orphaned", J::Arr(orphaned)),
        ("unwatchedTimers", J::Num(unwatched as f64)),
    ])
}

#[cfg(test)]
mod tests {
    use super::super::pretty;
    use super::*;
    use serde_json::json;

    #[test]
    fn health_sorts_failing_first_then_by_name() {
        let out = health_of(vec![
            ("radarr".into(), true),
            ("Bazarr".into(), true),
            ("zot".into(), false),
            ("anansi".into(), true),
        ]);
        assert_eq!(
            reports::stringify(Some(&out)),
            r#"{"probes":[{"name":"zot","healthy":false},{"name":"anansi","healthy":true},{"name":"Bazarr","healthy":true},{"name":"radarr","healthy":true}],"failing":["zot"],"unavailable":false}"#
        );
        assert_eq!(
            reports::stringify(Some(&health_of(vec![]))),
            r#"{"probes":[],"failing":[],"unavailable":true}"#
        );
    }

    #[test]
    fn storage_projects_pools_disks_and_child_snapshots() {
        let facts = js(&json!({
            "pools": [{"name": "tank", "health": "ONLINE", "capacityPct": 11, "freeBytes": 5,
                       "scrub": null, "sizeBytes": 9}],
            "datasets": [{"name": "tank", "snapshots": 100, "snapshotBytes": 100},
                         {"name": "tank/a", "snapshots": 2, "snapshotBytes": 10},
                         {"name": "tank/b", "snapshots": 3, "snapshotBytes": 20}],
            "disks": [{"device": "sda", "model": "M", "passed": true, "temperature": 30, "serial": "x"}],
        }));
        assert_eq!(
            reports::stringify(Some(&storage_of(Some(&facts), None))),
            r#"{"pools":[{"name":"tank","health":"ONLINE","capacityPct":11,"freeBytes":5,"scrub":null}],"snapshots":{"count":5,"bytes":30},"disks":[{"device":"sda","model":"M","passed":true,"temperature":30}],"smartdActive":null}"#
        );
        assert_eq!(
            reports::stringify(Some(&storage_of(None, Some(1.0)))),
            r#"{"pools":[],"snapshots":{"count":0,"bytes":0},"disks":[],"smartdActive":true}"#
        );
    }

    #[tokio::test]
    async fn the_game_history_is_sized_and_unread_is_null() {
        use super::super::super::machines::{Fake, FAKE};
        use daedalus_store::{
            history::{Change, Table},
            ownership::{machines::FAMILY, Executor, Fence},
        };
        let dir = std::env::temp_dir().join(format!("game-size-{}", crate::util::mint_id()));
        let store = dir.join("core.sqlite");
        std::fs::create_dir(&dir).unwrap();
        let read = |store: std::path::PathBuf| {
            let fake = Fake {
                store,
                vendor: Box::new(|_| panic!()),
                answer: Box::new(|_| panic!()),
            };
            FAKE.scope(fake, game_history())
        };
        assert_eq!(reports::stringify(Some(&read(store.clone()).await)), "null");
        let mut db = daedalus_store::Store::open(&store).unwrap();
        let legacy = Fence {
            family: FAMILY,
            epoch: "test",
            executor: Executor::Legacy,
            generation: 1,
        };
        db.enroll_family(legacy).unwrap();
        db.pause(legacy).unwrap();
        let rust = db
            .transfer(legacy, Executor::Rust, &[1; 32], &[1; 32])
            .unwrap();
        db.resume(rust, &[1; 32]).unwrap();
        db.write_games(
            rust,
            &[Change {
                table: Table::LeagueFrames,
                json: r#"{"game_id":1,"n":0}"#,
                delete: false,
            }],
        )
        .unwrap();
        assert_eq!(
            reports::stringify(Some(&read(store).await)),
            r#"[{"table":"league_games","rows":0,"bytes":0},{"table":"league_frames","rows":1,"bytes":19},{"table":"aoe_games","rows":0,"bytes":0},{"table":"aoe_ops","rows":0,"bytes":0}]"#
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn alerts_count_the_ruler_and_keep_the_apps_order() {
        let rules = json!({"data": {"groups": [{"file": "Host", "rules": [
            {"name": "load", "state": "firing", "annotations": {"description": "d"},
             "alerts": [{"labels": {"severity": "warning"}}]},
            {"name": "temp", "state": "inactive"},
            {"state": "pending", "annotations": {"summary": "s"}}
        ]}]}});
        let fired = vec![notifier::Fired {
            label: "a".into(),
            value: 3.0,
        }];
        let mail = relay_of(
            J::Null,
            &json!({"failing": false, "lastSend": {"agoSeconds": 1.5, "unit": "u", "recipients": null},
                    "sent30d": 1, "failed30d": 1,
                    "failures": [{"agoSeconds": 2, "unit": "v", "error": null}]}),
        );
        assert_eq!(
            reports::stringify(Some(&alerts_of(Some(rules), fired, mail))),
            concat!(
                r#"{"firing":1,"pending":1,"active":[{"name":"load","folder":"Host","severity":"warning","summary":"d"},"#,
                r#"{"name":"?","folder":"Host","severity":"unknown","summary":"s"}],"firedRecently":[{"rule":"a","notifications":3}],"#,
                r#""mail":{"identity":null,"failing":false,"lastSend":{"agoSeconds":1.5,"unit":"u","recipients":null},"sent30d":1,"failed30d":1,"#,
                r#""failures":[{"agoSeconds":2,"unit":"v","error":""}]}}"#
            )
        );
        // Grafana unread: the counts are null, nothing is active.
        let out = alerts_of(None, vec![], J::Null);
        assert!(pretty(&out)
            .starts_with("{\n  \"firing\": null,\n  \"pending\": null,\n  \"active\": [],"));
    }

    #[test]
    fn the_mail_identity_decodes_as_site_mail() {
        let site = |mail: Value| {
            json!({"hostname": "h", "nixos": {"version": "", "release": "", "codeName": "",
                   "kernel": "", "stateVersion": "", "revision": null}, "mail": mail,
                   "controlPlane": {"label": null, "previousLabel": null, "hostname": null, "aliases": []},
                   "git": {"box": {"name": "", "email": ""}, "operator": {"name": "", "email": ""}}})
        };
        let got = mail_of(Some(&site(
            json!({"sender": "a@example.org", "smtpPort": 587}),
        )));
        assert_eq!(
            reports::stringify(got.as_ref()),
            r#"{"sender":"a@example.org","alertTo":"","smtpHost":"","smtpPort":587,"tls":null,"starttls":null,"trustFile":null,"auth":null,"user":null,"notifiers":{"smartd":null,"zed":null}}"#
        );
        assert!(mail_of(Some(&site(json!({"sender": ""})))).is_none());
        assert!(mail_of(Some(&json!({"mail": {"sender": "a"}}))).is_none());
    }

    #[test]
    fn jobs_join_rank_and_report_trouble() {
        let registry = list(
            Some(&js(&json!({"monitoredJobs": [
                {"unit": "zfs-scrub", "email": true, "slug": null},
                {"unit": "backup", "email": false, "slug": "backup"},
                {"unit": "nightly", "email": true, "slug": "nightly"}
            ]}))),
            "monitoredJobs",
        )
        .to_vec();
        let facts = js(&json!({"jobs": [
            {"timer": "backup.timer", "service": "backup.service", "nextAt": 2000, "lastAt": 900,
             "result": "exit-code", "exitStatus": 1},
            {"timer": "nightly.timer", "service": null, "nextAt": null, "lastAt": null,
             "result": "success", "exitStatus": 0},
            {"timer": "stray.timer", "service": null, "nextAt": null, "lastAt": null,
             "result": null, "exitStatus": null}
        ]}));
        let data = json!({ "jobs": joined(&registry, Some(&facts), 1_000_000.0) });
        // No roster: every slugged job is orphaned, the summary is null.
        let out = jobs_of(&data, false, &registry, Some(&facts));
        assert_eq!(
            reports::stringify(Some(&out)),
            concat!(
                r#"{"trouble":[{"unit":"backup","email":false,"slug":"backup","status":null,"lastPingAgo":null,"#,
                r#""lastRunAgo":100,"result":"exit-code","exitStatus":1,"nextIn":1000}],"summary":null,"watched":3,"#,
                r#""orphaned":["backup","nightly"],"unwatchedTimers":1}"#
            )
        );
    }
}
