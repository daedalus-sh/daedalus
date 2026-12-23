//! The services reader's inputs: healthchecks' roster and Grafana's ruler,
//! read with each service's own key by `daedalus-services`
//! (`agent/edge/src/services.rs`). Each fill is the app's own shaping of
//! its reads (`monitoring/data/jobs.ts`, `monitoring/data/alerts.ts`), over
//! the closed projections the reader answers with
//! (`daedalus_queries::services`).
use super::{put, without_partial, Path, Result, Value};
use crate::os::neighbours::UnixStream;
use anyhow::ensure;
use daedalus_queries::services::{Read, REPLY};
use serde_json::json;
use std::{
    cmp::Ordering,
    time::{SystemTime, UNIX_EPOCH},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    sync::Semaphore,
};

/// The reader serves four connections and closes a fifth unread, a broken
/// pipe here; Home › Sign-in alone asks five things at once. Reads take
/// three, waiting within their caller's own time, and leave one for the
/// account door and for a socket still closing.
static SLOTS: Semaphore = Semaphore::const_new(3);

/// One read, from the reader serving `socket`, which runs as the services
/// adapter's uid (`DAEDALUS_SERVICES_UID`).
pub(in crate::service::web) async fn read(socket: &Path, read: Read) -> Result<Value> {
    ensure!(socket.is_absolute(), "missing services socket");
    let _slot = SLOTS.acquire().await?;
    let mut reader = UnixStream::connect(socket).await?;
    let peer = crate::service::edge::adapter_uid("SERVICES");
    ensure!(
        peer.is_some() && Some(reader.peer_cred()?.uid()) == peer,
        "unexpected services peer"
    );
    reader.write_all(&read.frame()).await?;
    let mut body = Vec::new();
    reader.take(REPLY as u64 + 1).read_to_end(&mut body).await?;
    ensure!(body.len() <= REPLY, "oversized services reply");
    Ok(serde_json::from_slice(&body)?)
}

/// Communications › Relay's Grafana sender (`senders.ts`: `grafanaMail`):
/// how many of its contact points send mail. Grafana off (`own.grafana`
/// null) is left as the app wrote it.
pub(super) async fn mailers(data: &mut Value, socket: &Path) -> Result<()> {
    if !data["own"]["grafana"].is_object() {
        return Ok(());
    }
    let points = read(socket, Read::Mailers).await?;
    data["own"]["grafana"]["contactPoints"] = mail_points(&points);
    Ok(())
}

fn mail_points(points: &Value) -> Value {
    points.as_array().map_or(Value::Null, |p| {
        json!(p.iter().filter(|p| p["type"] == "email").count())
    })
}

/// A JavaScript number as `JSON.stringify` writes it.
pub(super) fn num(n: f64) -> Value {
    if !n.is_finite() {
        Value::Null
    } else if n.fract() == 0.0 && n.abs() < 9e15 {
        json!(n as i64)
    } else {
        json!(n)
    }
}

fn now_ms() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64() * 1000.0)
        .unwrap_or(0.0)
}

/// `Date.parse(iso)` for the timestamps healthchecks writes (RFC 3339), in
/// milliseconds; NaN where it does not parse.
fn parse(iso: &str) -> f64 {
    chrono::DateTime::parse_from_rfc3339(iso)
        .map(|t| t.timestamp_millis() as f64)
        .unwrap_or(f64::NAN)
}

/// `ageOf`: seconds since a timestamp, `null` when there is none.
fn age_of(iso: &Value, now: f64) -> f64 {
    match iso.as_str() {
        Some(s) => (now - parse(s)) / 1000.0,
        None => f64::NAN,
    }
}

fn str_or<'a>(v: &'a Value, fallback: &'a str) -> &'a str {
    v.as_str().unwrap_or(fallback)
}

/// The Jobs tab's healthchecks half (`loadJobs`): `summary`, `checks`
/// (`rankChecks`), and each registry job's `status` and `lastPingAgo`
/// (`joinJobs`), with `orphaned` from them. The jobs, their order and their
/// timer columns are the app's.
pub(in crate::service::web) async fn jobs(data: &mut Value, socket: &Path) -> Result<()> {
    let reply = read(socket, Read::Checks).await?;
    fill_jobs(data, &reply, now_ms());
    Ok(())
}

fn fill_jobs(data: &mut Value, reply: &Value, now: f64) {
    let checks = reply["checks"].as_array();
    let count = |status: &str| {
        checks.map_or(0, |c| {
            c.iter()
                .filter(|c| c["status"].as_str() == Some(status))
                .count()
        })
    };
    put(
        data,
        "/summary",
        match checks {
            None => Value::Null,
            Some(_) => json!({"up": count("up"), "down": count("down"), "late": count("grace")}),
        },
    );

    let rank = |s: &str| match s {
        "down" => 0,
        "grace" => 1,
        _ => 2,
    };
    let mut rows: Vec<(i32, f64, Value)> = checks
        .into_iter()
        .flatten()
        .map(|c| {
            let status = str_or(&c["status"], "unknown");
            let due = match c["next_ping"].as_str() {
                Some(s) => (parse(s) - now) / 1000.0,
                None => f64::NAN,
            };
            let row = json!({
                "name": str_or(&c["name"], "?"),
                "status": status,
                "lastPingAgo": num(age_of(&c["last_ping"], now)),
                "dueIn": num(due),
                "pings": c["n_pings"].as_f64().map_or(json!(0), num),
            });
            // `dueIn ?? Infinity`: a missing one sorts last.
            let key = if c["next_ping"].is_string() {
                due
            } else {
                f64::INFINITY
            };
            (rank(status), key, row)
        })
        .collect();
    // `rank(a) - rank(b) || dueA - dueB`; a NaN difference (Infinity minus
    // Infinity, an unparsed date) is a tie.
    rows.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then_with(|| (a.1 - b.1).partial_cmp(&0.0).unwrap_or(Ordering::Equal))
    });
    put(
        data,
        "/checks",
        Value::Array(rows.into_iter().map(|r| r.2).collect()),
    );

    // Keyed by slug and by name, each check in order, a later one winning.
    let mut by_slug = std::collections::HashMap::new();
    for c in checks.into_iter().flatten() {
        for key in ["slug", "name"] {
            if let Some(k) = c[key].as_str() {
                by_slug.insert(k.to_owned(), c);
            }
        }
    }
    let mut orphaned = Vec::new();
    if let Some(jobs) = data.pointer_mut("/jobs").and_then(Value::as_array_mut) {
        for job in jobs {
            let hit = job["slug"].as_str().and_then(|s| by_slug.get(s));
            let status = hit.map_or(Value::Null, |c| match &c["status"] {
                Value::String(s) => json!(s),
                _ => Value::Null,
            });
            let age = hit.map_or(f64::NAN, |c| age_of(&c["last_ping"], now));
            if !job["slug"].is_null() && status.is_null() {
                orphaned.push(job["unit"].clone());
            }
            if let Some(job) = job.as_object_mut() {
                job.insert("status".into(), status);
                job.insert("lastPingAgo".into(), num(age));
            }
        }
    }
    put(data, "/orphaned", Value::Array(orphaned));
}

/// The Alerts tab's Grafana half (`loadAlerts`): the ruler's counts, the
/// active rules, the rules by folder, Grafana's own counts and version,
/// the contact points, and the version's gap (`monitoringGap('grafana')`).
pub(super) async fn alerts(data: &mut Value, socket: &Path) -> Result<()> {
    let (rules, stats, contacts, health) = tokio::join!(
        read(socket, Read::Rules),
        read(socket, Read::Stats),
        read(socket, Read::Contacts),
        read(socket, Read::Health),
    );
    let (rules, stats, contacts, health) = (rules?, stats?, contacts?, health?);
    let version = health["version"].as_str().map(str::to_owned);
    let gap = super::feed(&daedalus_queries::release::wire::Request::Gap(
        daedalus_queries::release::wire::GapQuery {
            binding: "grafana".into(),
            running: version.clone(),
        },
    ))
    .await?;
    fill_alerts(data, &rules, &stats, &contacts, version);
    put(data, "/gap", without_partial(gap));
    Ok(())
}

fn fill_alerts(
    data: &mut Value,
    rules: &Value,
    stats: &Value,
    contacts: &Value,
    version: Option<String>,
) {
    let read = !rules.is_null();
    let mut flat = Vec::new();
    for group in rules["data"]["groups"].as_array().into_iter().flatten() {
        let folder = str_or(&group["file"], "?");
        for rule in group["rules"].as_array().into_iter().flatten() {
            flat.push((folder, rule));
        }
    }
    let state = |s: &str| {
        flat.iter()
            .filter(|(_, r)| r["state"].as_str() == Some(s))
            .count()
    };
    let counted = |n: usize| if read { json!(n) } else { Value::Null };
    put(data, "/rules", counted(flat.len()));
    put(data, "/firing", counted(state("firing")));
    put(data, "/pending", counted(state("pending")));
    let active: Vec<Value> = flat
        .iter()
        .filter(|(_, r)| matches!(r["state"].as_str(), Some("firing" | "pending")))
        .map(|(folder, rule)| {
            let notes = &rule["annotations"];
            json!({
                "name": str_or(&rule["name"], "?"),
                "folder": folder,
                "severity": str_or(&rule["alerts"][0]["labels"]["severity"], "unknown"),
                "summary": notes["summary"].as_str().or(notes["description"].as_str()).unwrap_or(""),
            })
        })
        .collect();
    put(data, "/active", Value::Array(active));
    let watches: Vec<Value> = flat
        .iter()
        .map(|(_, rule)| {
            json!({
                "name": str_or(&rule["name"], "?"),
                "state": str_or(&rule["state"], "unknown"),
                "paused": rule["isPaused"] == json!(true),
            })
        })
        .collect();
    put(data, "/watches", Value::Array(watches));
    // Folders in the order first met, then by count (a stable sort).
    let mut folders: Vec<(&str, u64)> = Vec::new();
    for (folder, _) in &flat {
        match folders.iter_mut().find(|(f, _)| f == folder) {
            Some((_, n)) => *n += 1,
            None => folders.push((folder, 1)),
        }
    }
    folders.sort_by_key(|f| std::cmp::Reverse(f.1));
    put(
        data,
        "/byFolder",
        Value::Array(
            folders
                .into_iter()
                .map(|(label, value)| json!({"label": label, "value": value}))
                .collect(),
        ),
    );
    let field = |v: &Value| {
        if v.is_number() {
            v.clone()
        } else {
            Value::Null
        }
    };
    put(
        data,
        "/grafana",
        json!({
            "dashboards": field(&stats["dashboards"]),
            "datasources": field(&stats["datasources"]),
            "version": version,
        }),
    );
    put(data, "/delivery/contactPoints", field(contacts));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A reader of four slots, as `edge/src/listener.rs` keeps them, asked
    /// more at once than it holds: every read is answered.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_page_never_asks_more_at_once_than_the_reader_serves() -> Result<()> {
        let socket = std::env::temp_dir().join(format!("services-{}.sock", std::process::id()));
        let _ = std::fs::remove_file(&socket);
        let listener = tokio::net::UnixListener::bind(&socket)?;
        let server = tokio::spawn(async move {
            let slots = std::sync::Arc::new(Semaphore::new(4));
            loop {
                let (mut client, _) = listener.accept().await.unwrap();
                let Ok(slot) = slots.clone().try_acquire_owned() else {
                    continue;
                };
                tokio::spawn(async move {
                    let mut frame = vec![0; Read::Stats.frame().len()];
                    client.read_exact(&mut frame).await.unwrap();
                    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                    client.write_all(b"1").await.unwrap();
                    drop(client);
                    drop(slot);
                });
            }
        });
        let ask = || read(&socket, Read::Stats);
        let answers = tokio::join!(ask(), ask(), ask(), ask(), ask(), ask(), ask(), ask());
        server.abort();
        std::fs::remove_file(&socket)?;
        for answer in [
            answers.0, answers.1, answers.2, answers.3, answers.4, answers.5, answers.6, answers.7,
        ] {
            assert_eq!(answer?, json!(1));
        }
        Ok(())
    }

    #[test]
    fn only_mail_contact_points_count() {
        assert_eq!(
            mail_points(&json!([{"type": "email"}, {"type": "slack"}, {"type": "email"}, {}])),
            json!(2)
        );
        assert_eq!(mail_points(&Value::Null), Value::Null);
    }

    #[test]
    fn jobs_join_rank_and_orphan_as_the_app_does() {
        let now = parse("2026-12-17T12:00:00+00:00");
        let reply = json!({"checks": [
            {"name": "Backup", "slug": "backup", "status": "up", "last_ping": "2026-12-17T11:59:00+00:00",
             "next_ping": "2026-12-17T13:00:00+00:00", "n_pings": 9},
            {"name": "sync", "slug": "sync", "status": "down", "next_ping": null},
            {"name": "late", "status": "grace", "next_ping": "2026-12-17T11:58:00+00:00"},
            {"name": "soon", "status": "new", "next_ping": "2026-12-17T12:10:00+00:00"}
        ]});
        let mut data = json!({"jobs": [
            {"unit": "backup", "slug": "backup", "email": true, "status": null, "lastPingAgo": null, "nextIn": 5},
            {"unit": "gone", "slug": "missing", "email": false, "status": null, "lastPingAgo": null},
            {"unit": "mail", "slug": null, "email": true, "status": null, "lastPingAgo": null}
        ]});
        fill_jobs(&mut data, &reply, now);
        assert_eq!(data["summary"], json!({"up": 1, "down": 1, "late": 1}));
        let names: Vec<_> = data["checks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, ["sync", "late", "soon", "Backup"]);
        assert_eq!(data["checks"][1]["dueIn"], json!(-120));
        assert_eq!(data["checks"][0]["dueIn"], Value::Null);
        assert_eq!(data["checks"][0]["pings"], json!(0));
        assert_eq!(data["jobs"][0]["status"], json!("up"));
        assert_eq!(data["jobs"][0]["lastPingAgo"], json!(60));
        assert_eq!(data["jobs"][0]["nextIn"], json!(5));
        assert_eq!(data["orphaned"], json!(["gone"]));

        // No answer: no summary, no checks, every slugged job orphaned.
        let mut data = json!({"jobs": [{"unit": "backup", "slug": "backup"}]});
        fill_jobs(&mut data, &Value::Null, now);
        assert_eq!(data["summary"], Value::Null);
        assert_eq!(data["checks"], json!([]));
        assert_eq!(data["orphaned"], json!(["backup"]));
    }

    #[test]
    fn alerts_count_name_and_group_as_the_app_does() {
        let rules = json!({"data": {"groups": [
            {"file": "Box", "rules": [
                {"name": "Down", "state": "firing", "annotations": {"summary": "s"},
                 "alerts": [{"labels": {"severity": "critical"}}]},
                {"name": "Disk", "state": "inactive"}
            ]},
            {"file": "Apps", "rules": [
                {"name": "Slow", "state": "pending", "annotations": {"description": "d"}},
                {"name": "A", "state": "normal"}, {"name": "B", "state": "normal"}
            ]}
        ]}});
        let mut data = json!({"mcp": null});
        fill_alerts(
            &mut data,
            &rules,
            &json!({"dashboards": 12, "datasources": 3}),
            &json!(2),
            Some("12.3.1".into()),
        );
        assert_eq!(data["rules"], json!(5));
        assert_eq!(data["firing"], json!(1));
        assert_eq!(data["pending"], json!(1));
        assert_eq!(data["watches"].as_array().map(Vec::len), Some(5));
        assert_eq!(
            data["watches"][1],
            json!({"name": "Disk", "state": "inactive", "paused": false})
        );
        assert_eq!(
            data["active"],
            json!([
                {"name": "Down", "folder": "Box", "severity": "critical", "summary": "s"},
                {"name": "Slow", "folder": "Apps", "severity": "unknown", "summary": "d"}
            ])
        );
        assert_eq!(
            data["byFolder"],
            json!([{"label": "Apps", "value": 3}, {"label": "Box", "value": 2}])
        );
        assert_eq!(
            data["grafana"],
            json!({"dashboards": 12, "datasources": 3, "version": "12.3.1"})
        );
        assert_eq!(data["delivery"]["contactPoints"], json!(2));

        let mut data = json!({});
        fill_alerts(&mut data, &Value::Null, &Value::Null, &Value::Null, None);
        assert_eq!(data["rules"], Value::Null);
        assert_eq!(data["active"], json!([]));
        assert_eq!(data["watches"], json!([]));
        assert_eq!(data["byFolder"], json!([]));
        assert_eq!(
            data["grafana"],
            json!({"dashboards": null, "datasources": null, "version": null})
        );
        assert_eq!(data["delivery"]["contactPoints"], Value::Null);
    }
}
