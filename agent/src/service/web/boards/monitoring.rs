//! Monitoring (ui/src/modules/monitoring/data/): every tab's readings are
//! the controller's (`monitoring.<tab>.*`); what Node writes is the skeleton
//! under the selection the controller attached. A tab whose own reads are
//! still Node's (no selection for them) fails closed here.
use super::super::operations::OpError;
use super::super::reports::J;
use super::pages::now_ms;
use super::{arr, b, empty_gap, field, items, n, num, o, s, text, Facts, Load, NULL};
use daedalus_deploy::offbox::locale_compare;

/// `UNREAD` (gap.ts).
fn unread() -> J {
    o(vec![
        ("version", NULL),
        ("source", s("unknown")),
        ("revision", NULL),
    ])
}

pub(super) async fn load(f: &Facts, tab: &str) -> Load {
    match tab {
        "alerts" => alerts(f).await,
        // `loadProbes`.
        "probes" => Ok(o(vec![
            ("metricsState", s("pending")),
            ("running", unread()),
            ("gap", empty_gap()),
            ("up", NULL),
            ("down", NULL),
            ("uptime24h", NULL),
            ("failing", arr()),
            ("worst", arr()),
            ("slowest", arr()),
            ("cert", o(vec![("days", NULL), ("host", NULL)])),
        ])),
        "metrics" => metrics(f),
        "logs" => logs(f),
        "jobs" => jobs(f).await,
        _ => Err(OpError::Failed),
    }
}

/// `loadAlerts`: the relay's month is the controller's (`alert-mail`), and
/// so is every Grafana reading.
async fn alerts(f: &Facts) -> Load {
    if !f.selected.is("alert-mail") {
        // Node would scan Loki itself.
        return Err(OpError::Failed);
    }
    let mail = o(vec![
        ("identity", f.site_mail().await),
        ("lastSend", NULL),
        ("sent30d", NULL),
        ("failed30d", NULL),
        ("failures", arr()),
        ("failing", b(false)),
    ]);
    Ok(o(vec![
        ("gap", empty_gap()),
        ("rules", NULL),
        ("firing", NULL),
        ("pending", NULL),
        ("active", arr()),
        ("watches", arr()),
        ("byFolder", arr()),
        (
            "grafana",
            o(vec![
                ("dashboards", NULL),
                ("datasources", NULL),
                ("version", NULL),
            ]),
        ),
        (
            "delivery",
            o(vec![("contactPoints", NULL), ("mail", b(true))]),
        ),
        ("logState", s("pending")),
        ("mail", mail),
        ("mcp", NULL),
    ]))
}

/// `loadMetrics`: the targets (`monitor-targets`) and the build
/// (`monitoring.metrics.version`) are the controller's.
fn metrics(f: &Facts) -> Load {
    let targets = f.selected.is("monitor-targets") || f.selected.is("monitor-metrics-targets");
    if !targets || !f.selected.owns("monitoring.metrics.version") {
        // Node would ask Prometheus itself.
        return Err(OpError::Failed);
    }
    Ok(o(vec![
        ("metricsState", s("pending")),
        ("targetsState", s("pending")),
        ("version", NULL),
        ("gap", empty_gap()),
        ("targetsUp", NULL),
        ("targetsDown", NULL),
        ("down", arr()),
        ("series", NULL),
        ("samplesPerSec", NULL),
        ("storageBytes", NULL),
        ("seriesTrend", arr()),
        ("slowestScrapes", arr()),
        ("retention", o(vec![("days", NULL), ("oldestDays", NULL)])),
    ]))
}

/// `loadLogs`: Loki's build is the controller's (`monitoring.logs.build.loki`).
fn logs(f: &Facts) -> Load {
    if !f.selected.owns("monitoring.logs.build.loki") {
        return Err(OpError::Failed);
    }
    Ok(o(vec![
        ("logState", s("pending")),
        ("metricsState", s("pending")),
        ("loki", o(vec![("version", NULL), ("gap", empty_gap())])),
        (
            "alloy",
            o(vec![("running", unread()), ("gap", empty_gap())]),
        ),
        ("lines1h", NULL),
        ("ingestRate", NULL),
        ("byLevel", arr()),
        ("volumeHistory", arr()),
        ("errorHistory", arr()),
        ("noisiest", arr()),
        ("byStack", arr()),
        ("unregistered", NULL),
        (
            "ship",
            o(vec![
                ("lagSeconds", NULL),
                ("sentPerSec", NULL),
                ("journalPerSec", NULL),
                ("filteredPerSec", NULL),
                ("dropped24h", NULL),
                ("retries24h", NULL),
                ("configOk", NULL),
            ]),
        ),
    ]))
}

/// `loadJobs`: healthchecks' checks are the controller's
/// (`monitoring.jobs.checks`), so every check is unread here; the registry
/// and the host's timers are joined as Node joins them. `lastRunAgo` and
/// `nextIn` are seconds from now, to the millisecond.
async fn jobs(f: &Facts) -> Load {
    let registry = f.monitored_jobs().await;
    let facts = f.host_facts().await;
    let runs = items(field(&facts, "jobs")).to_vec();
    let now = now_ms() as f64;
    let strip = |v: &str, suffix: &str| v.strip_suffix(suffix).unwrap_or(v).to_owned();
    // `runByUnit`: later rows win, a service name after its timer's.
    let mut by_unit: Vec<(String, usize)> = Vec::new();
    let mut put = |k: String, i: usize| match by_unit.iter_mut().find(|(u, _)| *u == k) {
        Some(slot) => slot.1 = i,
        None => by_unit.push((k, i)),
    };
    for (i, r) in runs.iter().enumerate() {
        if let Some(timer) = text(field(r, "timer")) {
            put(strip(&timer, ".timer"), i);
        }
        if let Some(service) = text(field(r, "service")) {
            put(strip(&service, ".service"), i);
        }
    }
    let mut jobs: Vec<(bool, String, J)> = registry
        .iter()
        .map(|(unit, email, slug)| {
            let run = by_unit
                .iter()
                .find(|(u, _)| u == unit)
                .map(|(_, i)| &runs[*i]);
            let last = run.and_then(|r| num(field(r, "lastAt")));
            let ran = |key: &str| match (run, last) {
                (Some(r), Some(_)) => field(r, key).cloned().unwrap_or(NULL),
                _ => NULL,
            };
            let next = run.and_then(|r| num(field(r, "nextAt")));
            (
                slug.is_some(),
                unit.clone(),
                o(vec![
                    ("unit", s(unit)),
                    ("email", b(*email)),
                    ("slug", slug.as_deref().map_or(NULL, s)),
                    ("status", NULL),
                    ("lastPingAgo", NULL),
                    ("lastRunAgo", last.map_or(NULL, |l| n(now / 1000.0 - l))),
                    ("result", ran("result")),
                    ("exitStatus", ran("exitStatus")),
                    ("nextIn", next.map_or(NULL, |x| n(x - now / 1000.0))),
                ]),
            )
        })
        .collect();
    jobs.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| locale_compare(&a.1, &b.1)));
    let orphaned: Vec<J> = jobs
        .iter()
        .filter(|(slugged, _, _)| *slugged)
        .map(|(_, unit, _)| s(unit))
        .collect();
    let email_only = jobs.iter().filter(|(slugged, _, _)| !slugged).count();
    let unwatched = runs
        .iter()
        .filter(|r| {
            let timer = text(field(r, "timer")).unwrap_or_default();
            let base = strip(&timer, ".timer");
            !registry.iter().any(|(unit, _, _)| *unit == base)
        })
        .count();
    Ok(o(vec![
        ("running", unread()),
        ("gap", empty_gap()),
        ("summary", NULL),
        ("checks", arr()),
        ("orphaned", J::Arr(orphaned)),
        ("emailOnly", n(email_only as f64)),
        ("unwatchedTimers", n(unwatched as f64)),
        (
            "jobs",
            J::Arr(jobs.into_iter().map(|(_, _, j)| j).collect()),
        ),
    ]))
}
