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
#[derive(Clone, Debug, Serialize)]
pub struct Game {
    pub name: &'static str,
    #[serde(flatten)]
    pub playing: Playing,
}

/// The document (module doc).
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
        service: crate::core::usage::now(),
        log: crate::core::logring::after(p.log_after, LOG_LINES),
        log_level: cfg.log_level.as_str().into(),
    }
}
