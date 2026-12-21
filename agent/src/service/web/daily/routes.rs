//! Only registered, enabled module/tab pairs can receive a challenge.
//! General and Proxy have independently reversible partial inputs in the parent.
use super::*;

#[derive(Clone, Copy)]
enum Reader {
    Instant(instant::Tab),
    Paired(paired::Tab),
    Media(daedalus_queries::loki::media::Page),
    Mail(relay::Page),
    Remote,
}
use daedalus_queries::loki::gaming::Game;
use Reader::*;

#[derive(Clone, Copy)]
/// The second input of a tab with two (its metrics are the first), each its
/// own reader, selection and state.
enum LogInput {
    Monitoring,
    /// Not a log: Monitoring › Metrics' scrape targets.
    Targets,
    Proton,
    Ddns,
    Player(Game),
}
impl LogInput {
    fn binding(reader: Reader) -> Option<(Self, &'static str, &'static str, &'static str)> {
        Some(match reader {
            Instant(instant::Tab::Logs) => (
                Self::Monitoring,
                "LOKI_STATS",
                "loki-stats-",
                "monitor-complete-",
            ),
            Paired(paired::Tab::Proton) => (
                Self::Proton,
                "PROTON_LOGS",
                "proton-logs-",
                "proton-complete-",
            ),
            Paired(paired::Tab::Inbound) => {
                (Self::Ddns, "DDNS_LOGS", "ddns-logs-", "inbound-complete-")
            }
            Paired(paired::Tab::Minecraft) => (
                Self::Player(Game::Minecraft),
                "GAME_LOGS",
                "minecraft-logs-",
                "minecraft-complete-",
            ),
            Instant(instant::Tab::Factorio) => (
                Self::Player(Game::Factorio),
                "GAME_LOGS",
                "factorio-logs-",
                "factorio-complete-",
            ),
            Paired(paired::Tab::Metrics) => (
                Self::Targets,
                "MONITOR_TARGETS",
                "monitor-targets-",
                "monitor-metrics-targets-",
            ),
            _ => return None,
        })
    }
}

pub(super) struct Route {
    pub(super) module: &'static str,
    tab: &'static str,
    pub(super) prefix: &'static str,
    socket: &'static str,
    reader: Reader,
}

const ROUTES: &[Route] = &[
    Route::new(
        "system",
        "claude",
        "remote-events-",
        "REMOTE_EVENTS",
        Remote,
    ),
    Route::new(
        "communications",
        "relay",
        "relay-logs-",
        "RELAY_LOGS",
        Mail(relay::Page::Relay),
    ),
    Route::new(
        "monitoring",
        "alerts",
        "alert-mail-",
        "ALERT_MAIL",
        Mail(relay::Page::Alerts),
    ),
    Route::new(
        "media",
        "cleanup",
        "media-cleanup-",
        "MEDIA_CLEANUP",
        Media(daedalus_queries::loki::media::Page::Cleanup),
    ),
    Route::new(
        "media",
        "wanted",
        "media-wanted-",
        "MEDIA_WANTED",
        Media(daedalus_queries::loki::media::Page::Wanted),
    ),
    Route::new(
        "ai",
        "hermes-agent",
        "hermes-agent-",
        "HERMES_METRICS",
        Paired(paired::Tab::Hermes),
    ),
    Route::new(
        "ai",
        "gateway",
        "gateway-",
        "GATEWAY_METRICS",
        Instant(instant::Tab::Gateway),
    ),
    Route::new(
        "media",
        "downloaders",
        "downloaders-",
        "DOWNLOADS_METRICS",
        Instant(instant::Tab::Downloads),
    ),
    Route::new(
        "gaming",
        "minecraft",
        "minecraft-",
        "MINECRAFT_METRICS",
        Paired(paired::Tab::Minecraft),
    ),
    Route::new(
        "gaming",
        "factorio",
        "factorio-",
        "FACTORIO_METRICS",
        Instant(instant::Tab::Factorio),
    ),
    Route::new(
        "home",
        "photos",
        "photos-",
        "PHOTOS_STORAGE",
        Instant(instant::Tab::Photos),
    ),
    Route::new(
        "media",
        "calibre",
        "calibre-",
        "BOOKS_STORAGE",
        Instant(instant::Tab::Books),
    ),
    Route::new(
        "media",
        "jellyfin",
        "jellyfin-",
        "TV_STORAGE",
        Paired(paired::Tab::Tv),
    ),
    Route::new(
        "communications",
        "matrix",
        "matrix-",
        "MATRIX_METRICS",
        Paired(paired::Tab::Matrix),
    ),
    Route::new(
        "communications",
        "proton",
        "proton-",
        "PROTON_METRICS",
        Paired(paired::Tab::Proton),
    ),
    Route::new(
        "database",
        "garage",
        "garage-",
        "GARAGE",
        Instant(instant::Tab::Garage),
    ),
    Route::new(
        "database",
        "postgres",
        "postgres-",
        "POSTGRES",
        Instant(instant::Tab::Postgres),
    ),
    Route::new(
        "monitoring",
        "logs",
        "monitor-logs-",
        "MONITOR_LOGS",
        Instant(instant::Tab::Logs),
    ),
    Route::new(
        "monitoring",
        "metrics",
        "monitor-metrics-",
        "MONITOR_METRICS",
        Paired(paired::Tab::Metrics),
    ),
    Route::new(
        "monitoring",
        "probes",
        "monitor-probes-",
        "MONITOR_PROBES",
        Instant(instant::Tab::Probes),
    ),
    Route::new(
        "network",
        "intercept",
        "intercept-",
        "INTERCEPT",
        Paired(paired::Tab::Intercept),
    ),
    Route::new(
        "network",
        "outbound",
        "outbound-",
        "OUTBOUND",
        Paired(paired::Tab::Outbound),
    ),
    Route::new(
        "network",
        "wireguard",
        "inbound-",
        "INBOUND",
        Paired(paired::Tab::Inbound),
    ),
    Route::new(
        "system",
        "build",
        "build-",
        "BUILD_METRICS",
        Instant(instant::Tab::Build),
    ),
    Route::new(
        "system",
        "disks",
        "disks-",
        "DISKS",
        Instant(instant::Tab::Disks),
    ),
    Route::new(
        "system",
        "host",
        "host-",
        "HOST_METRICS",
        Paired(paired::Tab::Host),
    ),
    Route::new(
        "system",
        "memory",
        "memory-",
        "MEMORY",
        Instant(instant::Tab::Memory),
    ),
];

impl Route {
    const fn new(
        module: &'static str,
        tab: &'static str,
        prefix: &'static str,
        socket: &'static str,
        reader: Reader,
    ) -> Self {
        Self {
            module,
            tab,
            prefix,
            socket,
            reader,
        }
    }
}

#[derive(Clone)]
pub(super) struct Enabled {
    mail_scope: Option<[u8; 32]>,
    pub(super) route: &'static Route,
    path: Option<PathBuf>,
    logs: Option<(LogInput, PathBuf, &'static str)>,
}
impl Enabled {
    // The authorization check still runs on every request. Never reuse a
    // reading across sessions or between a browser and the private reader.
    #[cfg(test)]
    pub(super) fn mail_bound(&self) -> bool {
        self.mail_scope.is_some()
    }
    pub(super) fn bind_mail(&mut self, headers: &hyper::HeaderMap, nonce: &str) {
        if !matches!(self.route.reader, Mail(_)) {
            return;
        }
        use sha2::{Digest, Sha256};
        let mut key = Sha256::new();
        let mut credential = false;
        for name in [
            "host",
            "x-controller-revision",
            "x-controller-required",
            "cookie",
            "authorization",
            "x-reader-token",
        ] {
            for value in headers.get_all(name) {
                key.update(name.as_bytes());
                key.update((value.as_bytes().len() as u64).to_be_bytes());
                key.update(value.as_bytes());
                credential |= matches!(name, "cookie" | "authorization" | "x-reader-token")
                    && !value.is_empty();
            }
        }
        if !credential {
            key.update(nonce.as_bytes())
        }
        self.mail_scope = Some(key.finalize().into());
    }
    pub(super) fn configured(socket: impl Fn(&str) -> Option<PathBuf>) -> Vec<Self> {
        ROUTES
            .iter()
            .filter_map(|route| {
                let path = socket(route.socket);
                let logs = LogInput::binding(route.reader).and_then(|(input, key, only, both)| {
                    Some((
                        input,
                        socket(key)?,
                        if path.is_some() { both } else { only },
                    ))
                });
                if path.is_none() && logs.is_none() {
                    return None;
                }
                Some(Self {
                    route,
                    path,
                    logs,
                    mail_scope: None,
                })
            })
            .collect()
    }
    pub(super) fn select(enabled: &[Self], input: &Value) -> Option<Self> {
        let object = input.as_object()?;
        if object.len() != 2 {
            return None;
        }
        let module = object.get("module")?.as_str()?;
        let tab = object.get("tab")?.as_str()?;
        enabled
            .iter()
            .find(|e| e.route.module == module && e.route.tab == tab)
            .cloned()
    }
    pub(super) fn prefix(&self) -> &'static str {
        self.logs.as_ref().map_or(self.route.prefix, |v| v.2)
    }
    pub(super) async fn populate(self, data: &mut Value, time: Daily) -> Result<()> {
        ensure!(data["tab"] == self.route.tab, "unrelated tab response");
        if let Some((input, logs, _)) = self.logs {
            return match input {
                LogInput::Monitoring => loki::populate(data, self.path, logs, time).await,
                LogInput::Targets => targets::populate(data, self.path, logs, time).await,
                LogInput::Proton => bridge::populate(data, self.path, logs, time).await,
                LogInput::Ddns => ddns::populate(data, self.path, logs, time).await,
                LogInput::Player(game) => gaming::populate(game, data, self.path, logs, time).await,
            };
        }
        let path = self.path.context("missing selected reader")?;
        match self.route.reader {
            Instant(tab) => tab.populate(data, path, time).await,
            Paired(tab) => tab.populate(data, path, time).await,
            Mail(page) => {
                relay::populate(
                    page,
                    data,
                    path,
                    time,
                    self.mail_scope.context("unbound mail read")?,
                )
                .await
            }
            Remote => {
                platform::populate(
                    daedalus_queries::loki::platform::Input::Remote,
                    data,
                    path,
                    time,
                )
                .await
            }
            Media(page) => media::populate(page, data, path, time).await,
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    #[tokio::test]
    async fn registered_routes_are_unique_and_exact() {
        let mut keys = BTreeSet::new();
        let mut sockets = BTreeSet::new();
        let mut prefixes = BTreeSet::new();
        let enabled = Enabled::configured(|key| Some(key.into()));
        for r in ROUTES {
            assert!(
                keys.insert((r.module, r.tab))
                    && sockets.insert(r.socket)
                    && prefixes.insert(r.prefix)
            );
            let input = json!({"module":r.module,"tab":r.tab});
            let active = Enabled::select(&enabled, &input).unwrap();
            assert_eq!(active.path.as_deref(), Some(Path::new(r.socket)));
            assert!(Enabled::select(&[], &input).is_none());
            assert!(Enabled::select(
                &enabled,
                &json!({"module":r.module,"tab":r.tab,"extra":true})
            )
            .is_none());
            assert!(Enabled::select(&enabled, &json!({"module":"other","tab":r.tab})).is_none());
            let mut data = json!({"tab":"other","metricsState":"pending"});
            assert!(active
                .populate(&mut data, Daily::now(1800000000).unwrap())
                .await
                .is_err());
        }
    }
}
