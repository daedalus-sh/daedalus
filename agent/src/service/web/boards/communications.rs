//! Communications (app/src/modules/communications/data/): the relay's month,
//! Proton Bridge's and Matrix's metrics and logs are the controller's inputs;
//! Node writes the skeletons, the mail identity, the jobs that mail on
//! failure, the apps that send mail, and the two status files Bridge's and
//! Matrix's supervisors write (the same reads as `communications.bridge_report`
//! and `communications.matrix_report`).
use super::super::operations::OpError;
use super::super::reports::{self, Report};
use super::{arr, b, field, n, o, opt, pending_gap, s, text, Facts, Load, J, NULL};

pub(super) async fn load(f: &Facts, tab: &str) -> Load {
    match tab {
        "relay" => relay(f).await,
        "proton" => proton(f).await,
        "matrix" => matrix(f).await,
        _ => Err(OpError::Failed),
    }
}

/// `RELAY_WINDOW_DAYS` (lib/dashboard/mail-relay.ts).
const RELAY_WINDOW_DAYS: f64 = 30.0;

/// `loadRelay`: the relay's deliveries are the controller's (`delegated`).
async fn relay(f: &Facts) -> Load {
    let identity = f.site_mail().await;
    let notifier = |k: &str| {
        field(&identity, "notifiers")
            .and_then(|n| field(n, k))
            .cloned()
            .unwrap_or(NULL)
    };
    let mut on_failure: Vec<String> = f
        .monitored_jobs()
        .await
        .into_iter()
        .filter(|(_, email, _)| *email)
        .map(|(unit, _, _)| unit)
        .collect();
    on_failure.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
    let system = o(vec![
        ("smartd", notifier("smartd")),
        ("zed", notifier("zed")),
        (
            "onFailure",
            J::Arr(on_failure.iter().map(|u| s(u)).collect()),
        ),
    ]);
    let relay = o(vec![
        ("identity", identity.clone()),
        ("lastSend", NULL),
        ("sent30d", NULL),
        ("failed30d", NULL),
        ("failures", arr()),
        ("failing", b(false)),
    ]);
    Ok(o(vec![
        ("logState", s("pending")),
        ("windowDays", n(RELAY_WINDOW_DAYS)),
        ("relay", relay),
        ("log", NULL),
        ("days", arr()),
        ("callers", arr()),
        ("system", system),
        ("own", own_mailers(f).await?),
    ]))
}

/// `loadOwnMailers`.
async fn own_mailers(f: &Facts) -> Load {
    let grafana = if f.on("monitoring") {
        o(vec![
            ("contactPoints", NULL),
            ("failed", NULL),
            ("lastFailure", NULL),
        ])
    } else {
        NULL
    };
    // `registeredApps().catch(() => [])`.
    let apps = tokio::task::spawn_blocking(super::super::deploy::reads::registered_apps)
        .await
        .map_err(|_| OpError::Failed)?
        .unwrap_or_default();
    Ok(o(vec![
        ("hcEnabled", b(f.on("healthchecks"))),
        ("healthchecks", NULL),
        ("grafana", grafana),
        (
            "apps",
            J::Arr(
                apps.iter()
                    .filter(|(_, _, mail)| *mail)
                    .map(|(name, _, _)| s(name))
                    .collect(),
            ),
        ),
    ]))
}

/// `NO_RESOURCES` (lib/apps/metrics.ts).
pub(super) fn no_resources() -> J {
    let gauge = || o(vec![("used", NULL), ("limit", NULL), ("spark", arr())]);
    o(vec![
        ("cpu", gauge()),
        ("memory", gauge()),
        ("pids", gauge()),
        ("oomKills", NULL),
    ])
}

/// A supervisor's status file, as `readBridge` / `readMatrix` read it.
async fn report(f: &Facts, which: Report) -> Load {
    let path = match which {
        Report::Bridge => f.ctx.bridge_status.clone(),
        Report::Matrix => f.ctx.matrix_status.clone(),
    };
    let now = super::pages::now_ms() as f64;
    let raw = reports::read(which, path.as_deref(), now).await?;
    reports::parse(raw.get()).ok_or(OpError::Failed)
}

/// `loadProton`.
async fn proton(f: &Facts) -> Load {
    let report = report(f, Report::Bridge).await?;
    let reporting = field(&report, "reporting") == Some(&J::Bool(true));
    let reported = if reporting {
        text(field(&report, "status").and_then(|s| field(s, "version"))).unwrap_or_default()
    } else {
        String::new()
    };
    let (from, running) = if reported.is_empty() {
        ("pin", f.env("PROTON_BRIDGE_VERSION"))
    } else {
        ("bridge", Some(reported))
    };
    Ok(o(vec![
        ("metricsState", s("pending")),
        ("report", report),
        ("gap", pending_gap(opt(running.as_deref()))),
        ("versionFrom", s(from)),
        ("resources", no_resources()),
        ("logState", s("pending")),
        ("logs", NULL),
    ]))
}

/// `loadMatrix`.
async fn matrix(f: &Facts) -> Load {
    let report = report(f, Report::Matrix).await?;
    let reported = text(
        field(&report, "status")
            .and_then(|s| field(s, "homeserver"))
            .and_then(|h| field(h, "version")),
    )
    .unwrap_or_default();
    let synapse = (!reported.is_empty()).then_some(reported);
    let part = |version: Option<String>| {
        o(vec![
            ("gap", pending_gap(opt(version.as_deref()))),
            ("resources", no_resources()),
        ])
    };
    Ok(o(vec![
        ("metricsState", s("pending")),
        ("report", report),
        ("synapse", part(synapse)),
        ("whatsapp", part(f.env("MAUTRIX_WHATSAPP_VERSION"))),
        ("linkedin", part(f.env("MAUTRIX_LINKEDIN_VERSION"))),
    ]))
}
