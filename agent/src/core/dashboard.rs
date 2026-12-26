//! The dashboard document: everything the machine's own window shows
//! (the app's This computer page), in one read of the local socket (`dashboard`) — the
//! status document, the last telemetry sample without its long lists, the
//! link's traffic by kind, what the game readers look at, the providers,
//! the service's own use of the machine, and its log since the window's
//! last read.

use serde::{Deserialize, Serialize};

use crate::core::logring::LogLine;
use crate::core::shared::{Shared, TrafficView};
use crate::core::status::StatusDocument;
use crate::core::usage::Usage;
use crate::node::playing::Playing;

/// `dashboard`'s parameters.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DashboardParams {
    /// The last log line the window holds (`LogLine::seq`); 0 for all.
    pub log_after: u64,
}

/// What each reader looks at now, by its integration's id
/// (crate::integrations).
pub type Games = std::collections::BTreeMap<&'static str, Game>;

/// One reader's present, under its integration's name.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, Debug, Serialize)]
pub struct Game {
    pub name: &'static str,
    #[serde(flatten)]
    pub playing: Playing,
}

/// The document (module doc).
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, Debug, Serialize)]
pub struct Dashboard {
    pub status: StatusDocument,
    /// The last sample at the machine's level, without the installed
    /// applications, browsers and services; null before the first or at
    /// `telemetry = "off"`.
    pub telemetry: Option<crate::telemetry::Telemetry>,
    pub telemetry_level: crate::core::config::TelemetryLevel,
    pub traffic: TrafficView,
    pub games: Games,
    pub providers: Option<Vec<crate::node::providers::ProviderReport>>,
    /// The home this computer keeps, or could; None in an agent that cannot.
    pub home: Option<crate::core::home::HomeReport>,
    /// The service's own use of the machine.
    pub service: Usage,
    /// The service's log after `log_after`, oldest first.
    pub log: Vec<LogLine>,
    pub log_level: String,
}

/// Log lines in one answer at most.
const LOG_LINES: usize = 300;

pub fn document(shared: &Shared, p: &DashboardParams) -> Dashboard {
    let cfg = crate::core::config::load_or_default().unwrap_or_default();
    let telemetry = shared.telemetry.get().map(|mut t| {
        t.apps.clear();
        t.browsers.clear();
        t.services.clear();
        t
    });
    Dashboard {
        status: crate::core::status::document(shared),
        telemetry,
        telemetry_level: cfg.telemetry,
        traffic: shared.traffic.view(),
        games: shared
            .integrations
            .iter()
            .map(|h| {
                let name =
                    crate::integrations::find(h.id).map_or(h.id, |i| i.declared().name.as_str());
                let playing = h.playing.get();
                (h.id, Game { name, playing })
            })
            .collect(),
        providers: shared.providers.get(),
        #[cfg(feature = "controller")]
        home: Some(crate::controller::home::report(shared, &cfg)),
        #[cfg(not(feature = "controller"))]
        home: None,
        service: crate::core::usage::now(),
        log: crate::core::logring::after(p.log_after, LOG_LINES),
        log_level: cfg.log_level.as_str().into(),
    }
}

/// A document with one of everything, for the app's smoke run: its page is
/// drawn from this in a real web view, so a list the page reads as something
/// else breaks a build and not a person's window.
pub fn sample() -> Dashboard {
    use crate::node::providers::{LoadedModel, ProviderReport};
    use crate::telemetry::{Battery, Disk, Drive, Gpu, Network, Process, Telemetry, Temperature};
    let at = crate::core::state::now_rfc3339();
    let mut status = StatusDocument {
        agent: crate::SERVICE_NAME.into(),
        version: crate::VERSION.into(),
        hostname: "sample".into(),
        uptime_secs: 60,
        claude: Some(crate::claude::Summary::default()),
        containers: Some(crate::node::containers::ContainersReport {
            on: true,
            apps: vec![crate::node::containers::ContainerApp {
                id: "metube".into(),
                name: "MeTube".into(),
                version: Some("2026.12.17".into()),
                newer: Some(crate::node::containers::ContainerNewer {
                    version: "2026.12.24".into(),
                    changes_data: true,
                }),
                waiting: None,
                without: Vec::new(),
                runs: vec![crate::node::containers::ContainerRun {
                    name: "web".into(),
                    image: "ghcr.io/alexta69/metube:1".into(),
                    running: true,
                }],
                addresses: vec![crate::node::containers::ContainerAddress {
                    name: "web".into(),
                    answers: true,
                }],
            }],
            ..Default::default()
        }),
        front: Some(crate::node::front::FrontReport {
            apps: vec![crate::node::front::Opens {
                id: "metube".into(),
                name: "MeTube".into(),
                computer: None,
                address: Some("http://metube.localhost".into()),
                network: Some(false),
                network_address: None,
            }],
            problem: None,
            home: None,
            models: None,
        }),
        runners: Some(crate::node::runners::RunnersReport {
            enabled: true,
            slots: 1,
            runs: vec![crate::node::runners::RunnerRun {
                name: "sample".into(),
                started_at: at.clone(),
                ..Default::default()
            }],
            ..Default::default()
        }),
        controller: Some(crate::link::LinkStatus {
            state: Some(crate::link::LinkState::Approved),
            connected: true,
            since: Some(at.clone()),
            tunnel: Some(crate::link::TunnelStatus::default()),
            ..Default::default()
        }),
        ..Default::default()
    };
    status.update_ready = Some("99.0.0".into());
    status.facts.os = std::env::consts::OS.into();
    let allow = crate::core::allow::Allow::of(Some(&["state".into(), "claude_sessions".into()]));
    status.allow.entries = allow.entries();
    status.allow.complete = true;
    status.allow.switches = allow.switches();
    let telemetry = Telemetry {
        sampled_at: at.clone(),
        disks: vec![Disk {
            total_bytes: Some(1 << 40),
            ..Default::default()
        }],
        drives: vec![Drive::default()],
        gpus: vec![Gpu::default()],
        temperatures: vec![Temperature::default()],
        network: vec![Network::default()],
        battery: Some(Battery::default()),
        processes: vec![Process::default()],
        errors: vec!["sample".into()],
        ..Default::default()
    };
    Dashboard {
        status,
        telemetry: Some(telemetry),
        telemetry_level: Default::default(),
        traffic: TrafficView {
            history: vec![
                crate::core::shared::Bucket {
                    sent: 1000,
                    games: 100,
                    ..Default::default()
                };
                3
            ],
            bucket_secs: 5,
            ..Default::default()
        },
        games: crate::integrations::ALL
            .iter()
            .map(|i| {
                let playing = Playing {
                    running: true,
                    since: Some(at.clone()),
                    ..Default::default()
                };
                (
                    i.declared().id.as_str(),
                    Game {
                        name: i.declared().name.as_str(),
                        playing,
                    },
                )
            })
            .collect(),
        providers: Some(vec![ProviderReport {
            running: true,
            healthy: true,
            read_at: at.clone(),
            loaded: vec![LoadedModel {
                id: "sample".into(),
                ..Default::default()
            }],
            models: Some(vec![Default::default()]),
            downloads: vec![Default::default()],
            backends: vec![Default::default()],
            ..Default::default()
        }]),
        home: Some(crate::core::home::HomeReport {
            can: true,
            ..Default::default()
        }),
        service: crate::core::usage::now(),
        log: vec![LogLine {
            seq: 1,
            at,
            level: "info".into(),
            text: "sample".into(),
        }],
        log_level: "info".into(),
    }
}
