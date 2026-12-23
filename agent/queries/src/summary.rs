//! Fixed tab projections sharing one evaluation timestamp.
//! The socket carries no expressions, metric names or user-supplied filters.
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

// Router cardinality scales with installed services. Only this fixed
// query has the larger budget, never the generic HTTP transport.
pub const MAX_RESPONSE: usize = 128 * 1024;
pub const LIMIT: usize = 96 * 1024;
const MAGIC: &[u8; 8] = b"PROXY02\n";
const QUERIES: [(&str, &str); 11] = [
    ("router", "sum by (router) (increase(traefik_router_requests_total[14d]))"),
    ("cn", "traefik_tls_certs_not_after"),
    ("rpm", "sum(rate(traefik_entrypoint_requests_total[10m])) * 60"),
    ("open", "sum(traefik_open_connections)"),
    ("p95", "histogram_quantile(0.95, sum by (le) (rate(traefik_service_request_duration_seconds_bucket[1h])))"),
    ("reloadAt", "traefik_config_last_reload_success"),
    ("reloads", "traefik_config_reloads_total"),
    ("entrypoint", "sum by (entrypoint) (increase(traefik_entrypoint_requests_total[14d]))"),
    ("service", "topk(8, sum by (service) (rate(traefik_service_requests_total[1h]) * 60))"),
    ("code", "sum by (code) (increase(traefik_service_requests_total[24h]))"),
    ("tls_version", "sum by (tls_version) (traefik_entrypoint_requests_tls_total)"),
];

#[derive(Clone, Copy, Debug)]
pub struct Summary(u64, Group);

#[derive(Debug, Clone, Copy)]
enum Group {
    Proxy,
    General,
    Inbound,
    Outbound,
    Intercept,
    Postgres,
    Garage,
    Hermes,
    Caller,
    Proton,
    Matrix,
    Metrics,
    Probes,
    Logs,
    Minecraft,
    Images,
    Packages,
    App(super::scope::Name, bool),
    AppDb(super::scope::Name),
    Gateway,
    Downloads,
    Factorio,
    Status,
    Storage(super::StorageRoot),
    Build,
    Host,
    Memory,
    Disks,
    Health,
}
pub(super) const CPU: &str = r#"100 * (1 - avg(rate(node_cpu_seconds_total{mode="idle"}[5m])))"#;
const MEMORY: &[u8; 8] = b"MEMORY1\n";
const DISKS: &[u8; 8] = b"DISKS01\n";
const POSTGRES: &[u8; 8] = b"PGSTAT1\n";
const GARAGE: &[u8; 8] = b"BUCKET1\n";
const OUTBOUND: &[u8; 8] = b"EXIT001\n";
const INTERCEPT: &[u8; 8] = b"INTC001\n";
const LIVENESS: (&str, &str) = ("live", "container_up");
const INBOUND: &[u8; 8] = b"INBOUND\n";
const INSTANT: [(&str, &str); 10] = [
    ("configured", "wireguard_configured_peers"),
    ("enabled", "wireguard_enabled_peers"),
    ("connected", "wireguard_connected_peers"),
    ("rx", "wireguard_received_bytes"),
    ("tx", "wireguard_sent_bytes"),
    ("handshake", "wireguard_latest_handshake_seconds"),
    (
        "requestsPerHour",
        "sum(rate(cloudflared_tunnel_total_requests[6h])) * 3600",
    ),
    ("errors", "sum(cloudflared_tunnel_request_errors)"),
    (
        "inFlight",
        "sum(cloudflared_tunnel_concurrent_requests_per_tunnel)",
    ),
    ("rttMs", "avg(quic_client_smoothed_rtt)"),
];
const CURRENT: &[u8; 8] = b"BOARD01\n";
const GENERAL: [(&str, &str); 13] = [
    ("ping", "myspeed_ping"),
    ("down", "myspeed_download"),
    ("up", "myspeed_upload"),
    (
        "inMbps",
        r#"sum(rate(node_network_receive_bytes_total{device!="lo"}[5m])) * 8 / 1e6"#,
    ),
    (
        "outMbps",
        r#"sum(rate(node_network_transmit_bytes_total{device!="lo"}[5m])) * 8 / 1e6"#,
    ),
    (
        "inDay",
        r#"sum(increase(node_network_receive_bytes_total{device!="lo"}[24h]))"#,
    ),
    (
        "outDay",
        r#"sum(increase(node_network_transmit_bytes_total{device!="lo"}[24h]))"#,
    ),
    (
        "linkMbps",
        r#"max(node_network_speed_bytes{device!="lo"}) * 8 / 1e6"#,
    ),
    (
        "proxyRpm",
        "sum(rate(traefik_service_requests_total[10m])) * 60",
    ),
    ("hopUp", r#"network_hop_up{hop=~"gateway|internet"}"#),
    (
        "hopRtt",
        r#"network_hop_rtt_seconds{hop=~"gateway|internet"} * 1000"#,
    ),
    // One-off containers leave hundreds of names in a day: past the row limit nothing is shown.
    (
        "incoming",
        "topk(100, sum by (name) (increase(container_network_receive_bytes_total[24h])))",
    ),
    (
        "outgoing",
        "topk(100, sum by (name) (increase(container_network_transmit_bytes_total[24h])))",
    ),
];
// Keep totals separate until after the ledger resolves rotations. Restrict
// the tool series to MCP, and never forward arbitrary credential labels.
const CALLER: &[(&str, &str)] = &[
    (
        "latSum",
        r#"sum by (hashed_api_key) (increase(litellm_request_total_latency_metric_sum{hashed_api_key=~"[0-9a-f]{64}|litellm_proxy_master_key|litellm-internal-health-check|None"}[14d]))"#,
    ),
    (
        "latCount",
        r#"sum by (hashed_api_key) (increase(litellm_request_total_latency_metric_count{hashed_api_key=~"[0-9a-f]{64}|litellm_proxy_master_key|litellm-internal-health-check|None"}[14d]))"#,
    ),
];
const GATEWAY:&[(&str,&str)]=&[
    ("inFlight","sum(litellm_in_flight_requests)"),
    CALLER[0],CALLER[1],
    ("toolMean",r#"sum by (model) (increase(litellm_request_total_latency_metric_sum{model=~"MCP: .+"}[14d])) / sum by (model) (increase(litellm_request_total_latency_metric_count{model=~"MCP: .+"}[14d]))"#),
    ("overhead","sum(increase(litellm_overhead_latency_metric_sum[14d])) / sum(increase(litellm_overhead_latency_metric_count[14d]))"),
];
const GROUPS: &[Group] = &[
    Group::Postgres,
    Group::Garage,
    Group::Memory,
    Group::Disks,
    Group::Proxy,
    Group::General,
    Group::Inbound,
    Group::Outbound,
    Group::Intercept,
    Group::Hermes,
    Group::Caller,
    Group::Proton,
    Group::Matrix,
    Group::Metrics,
    Group::Probes,
    Group::Logs,
    Group::Minecraft,
    Group::Images,
    Group::Packages,
    Group::Gateway,
    Group::Downloads,
    Group::Factorio,
    Group::Status,
    Group::Storage(super::StorageRoot::Books),
    Group::Storage(super::StorageRoot::Photos),
    Group::Storage(super::StorageRoot::Tv),
    Group::Build,
    Group::Host,
    Group::Health,
];
impl Group {
    fn tag(self) -> &'static [u8; 8] {
        match self {
            Group::Postgres => POSTGRES,
            Group::Garage => GARAGE,
            Group::Memory => MEMORY,
            Group::Disks => DISKS,
            Group::Proxy => MAGIC,
            Group::General => CURRENT,
            Group::Inbound => INBOUND,
            Group::Outbound => OUTBOUND,
            Group::Intercept => INTERCEPT,
            Group::Hermes => b"HERMES1\n",
            Group::Caller => b"CALLER1\n",
            Group::Proton => b"PROTON1\n",
            Group::Matrix => b"MATRIX1\n",
            Group::Metrics => b"METRICS\n",
            Group::Minecraft => b"MCPINGS\n",
            Group::Images => b"ZOTREPO\n",
            Group::Packages => b"NPMHTTP\n",
            Group::App(_, false) => b"APP:CPU\n",
            Group::App(_, true) => b"APP:CPD\n",
            Group::AppDb(_) => b"APP:SQL\n",
            Group::Gateway => b"LLMSTAT\n",
            Group::Downloads => b"DLTUNNL\n",
            Group::Factorio => b"FACTRUN\n",
            Group::Status => b"DOTSTAT\n",
            Group::Logs => b"LOGSHIP\n",
            Group::Probes => b"PROBES1\n",
            Group::Storage(super::StorageRoot::Books) => b"BOOKS01\n",
            Group::Storage(super::StorageRoot::Photos) => b"PHOTO01\n",
            Group::Storage(super::StorageRoot::Tv) => b"TVSTORE\n",
            Group::Build => b"HWBUILD\n",
            Group::Host => b"HOST001\n",
            Group::Health => b"GATUSUP\n",
        }
    }

    fn queries(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Group::Matrix=>super::resources::MATRIX.current,
            Group::Hermes=>super::resources::HERMES.current,
            Group::Caller=>CALLER,
            Group::Proton=>super::resources::PROTON.current,
            Group::Metrics=>super::monitoring::METRICS,
            Group::Probes=>super::monitoring::PROBES,
            Group::Images=>&[
                ("storage","zot_repo_storage_bytes"),
                ("pulls","sum by (repo) (zot_repo_downloads_total)"),
                ("pushes","sum(zot_repo_uploads_total)"),
                ("requestsPerHour","sum(rate(zot_http_requests_total[1h])) * 3600"),
                ("errorsPerHour",r#"sum(rate(zot_http_requests_total{code=~"5.."}[1h])) * 3600"#),
            ],
            Group::Packages=>&[
                ("requestsPerHour",r#"sum(rate(traefik_service_requests_total{service=~"verdaccio.*"}[1h])) * 3600"#),
                ("errorsPerHour",r#"sum(rate(traefik_service_requests_total{service=~"verdaccio.*",code=~"5.."}[1h])) * 3600"#),
            ],
            Group::App(_,false)=>super::resources::APP.current,
            Group::App(_,true)=>super::resources::APP_PG.current,
            Group::AppDb(_)=>super::scope::DATABASE,
            Group::Gateway=>GATEWAY,
            Group::Downloads=>&[("vpn","min by (job) (gluetun_vpn_status)")],
            Group::Factorio=>&[("factorioUp",r#"max(container_up{name="factorio"})"#)],
            Group::Minecraft=>&[
                ("healthy","max(minecraft_status_healthy)"),
                ("players","max(minecraft_status_players_online_count)"),
                ("maxPlayers","max(minecraft_status_players_max_count)"),
                ("ping","max(minecraft_status_response_time_seconds)"),
                ("reported",r#"max by (server_version) (minecraft_status_healthy{server_version!=""})"#),
            ],
            Group::Status=>super::monitoring::STATUS,
            Group::Logs=>super::monitoring::LOGS,
            Group::Storage(_)=>&[
                ("capacity","node_filesystem_size_bytes{mountpoint=@mount}"),
                ("free","node_filesystem_avail_bytes{mountpoint=@mount}"),
            ],
            Group::Build => &[
                ("temperature","node_hwmon_temp_celsius"),
                ("fan","node_hwmon_fan_rpm"),
                ("voltage","node_hwmon_in_volts"),
                ("sensorLabel","node_hwmon_sensor_label"),
                ("gpuWatts",r#"gpumon_power{type="gpu"}"#),
                ("packageWatts",r#"gpumon_power{type="pkg"}"#),
                ("gpuMHz",r#"gpumon_frequency{type="actual"}"#),
                ("clients","gpumon_clients_count"),
                ("engine",r#"topk(1,gpumon_engine_usage{attrib="busy"})"#),
                ("cpuPct",CPU),
                ("cpuMHz","avg(node_cpu_scaling_frequency_hertz) / 1e6"),
            ],
            Group::Health => &[("gatus", r#"max_over_time(gatus_results_endpoint_success{group!="machines"}[3m])"#)],
            Group::Host => &[
                ("cpuPct",CPU),
                ("m1","node_load1"),
                ("m5","node_load5"),
                ("m15","node_load15"),
                ("uptimeSeconds","node_time_seconds - node_boot_time_seconds"),
                ("cores","count(count by (cpu) (node_cpu_seconds_total))"),
                ("cpuWait","100 * rate(node_pressure_cpu_waiting_seconds_total[5m])"),
                ("ioWait","100 * rate(node_pressure_io_waiting_seconds_total[5m])"),
                ("memoryWait","100 * rate(node_pressure_memory_waiting_seconds_total[5m])"),
                ("failedUnits","systemd_failed_units"),
                LIVENESS,
                ("thermal",r#"topk(6,label_join(node_hwmon_temp_celsius > 0,"thermal","/","chip","sensor"))"#),
            ],
            Group::Memory => &[
            ("total","node_memory_MemTotal_bytes"),
            ("available","node_memory_MemAvailable_bytes"),
            ("cached","node_memory_Cached_bytes"),
            ("dirty","node_memory_Dirty_bytes"),
            ("swapTotal","node_memory_SwapTotal_bytes"),
            ("swapFree","node_memory_SwapFree_bytes"),
            ("arcSize","node_zfs_arc_size"),
            ("arcMax","node_zfs_arc_c_max"),
            ("arcMin","node_zfs_arc_c_min"),
            ("hitRate","100 * rate(node_zfs_arc_hits[30m]) / (rate(node_zfs_arc_hits[30m]) + rate(node_zfs_arc_misses[30m]))"),
            ("limit","container_memory_limit_bytes"),
            ("usage","container_memory_usage_bytes"),
            ("oomKills","sum(container_oom_kills_total)"),
            ("killed","topk(10, container_oom_kills_total > 0)"),
            ("containers","count(container_up)"),
            ],
            Group::Disks => &[
            ("readBytes","rate(node_disk_read_bytes_total[5m])"),
            ("writtenBytes","rate(node_disk_written_bytes_total[5m])"),
            ("utilPct","100 * rate(node_disk_io_time_seconds_total[5m])"),
            ("smartd",r#"systemd_unit_state{name="smartd.service",state="active"}"#),
            ],
            Group::Postgres => &[
                ("sizeBytes", "pg_database_size_bytes"),
                ("backends", "pg_stat_database_numbackends"),
                ("hits", "pg_stat_database_blks_hit"),
                ("reads", "pg_stat_database_blks_read"),
                ("commits", "pg_stat_database_xact_commit"),
                ("rollbacks", "pg_stat_database_xact_rollback"),
                ("deadlocks", "pg_stat_database_deadlocks"),
                ("connections", "sum(pg_stat_activity_count)"),
                ("maxConnections", "pg_settings_max_connections"),
                ("longestTxSeconds", "max(pg_stat_activity_max_tx_duration)"),
                ("locks", "sum(pg_locks_count)"),
                ("tempBytes", "sum(pg_stat_database_temp_bytes)"),
                ("pgUp", "pg_up"),
            ],
            Group::Garage => &[
                ("bytes", "garage_bucket_bytes"),
                ("objects", "garage_bucket_objects"),
                ("unfinishedUploads", "garage_bucket_unfinished_uploads"),
                ("unfinishedBytes", "garage_bucket_unfinished_upload_bytes"),
                ("quotaBytes", "garage_bucket_quota_bytes"),
                ("keys", "garage_bucket_keys"),
                ("available", r#"max(cluster_available{job="garage"})"#),
                (
                    "diskAvail",
                    r#"max(garage_local_disk_avail{job="garage",volume="data"})"#,
                ),
                (
                    "diskTotal",
                    r#"max(garage_local_disk_total{job="garage",volume="data"})"#,
                ),
                (
                    "requestsPerHour",
                    r#"sum(rate(api_s3_request_counter{job="garage"}[1h])) * 3600"#,
                ),
                (
                    "errorsPerHour",
                    r#"sum(rate(api_s3_error_counter{job="garage",status_code=~"5.."}[1h])) * 3600"#,
                ),
                (
                    "erroredBlocks",
                    r#"max(block_resync_errored_blocks{job="garage"})"#,
                ),
                (
                    "resyncQueue",
                    r#"max(block_resync_queue_length{job="garage"})"#,
                ),
                ("stamp", "max(garage_bucket_metrics_timestamp_seconds)"),
                ("consoleUp", r#"container_up{name="garage-ui"}"#),
            ],
            Group::Proxy => &QUERIES,
            Group::General => &GENERAL,
            Group::Inbound => &INSTANT,
            Group::Outbound => &[
                LIVENESS,
                ("vpn", "gluetun_vpn_status"),
                ("uptime", "avg_over_time(gluetun_vpn_status[7d])"),
            ],
            Group::Intercept => &[
                LIVENESS,
                ("flows", "sum(increase(intercept_requests_total[24h]))"),
                ("failed", "sum(increase(intercept_failed_total[24h]))"),
            ],
        }
    }
}
impl Summary {
    pub fn new(time: super::Daily) -> Self {
        Self(time.0, Group::Proxy)
    }
    pub fn matrix(time: super::Daily) -> Self {
        Self(time.0, Group::Matrix)
    }
    pub fn hermes(time: super::Daily) -> Self {
        Self(time.0, Group::Hermes)
    }
    pub fn caller(time: super::Daily) -> Self {
        Self(time.0, Group::Caller)
    }
    pub fn proton(time: super::Daily) -> Self {
        Self(time.0, Group::Proton)
    }
    pub fn metrics(time: super::Daily) -> Self {
        Self(time.0, Group::Metrics)
    }
    pub fn probes(time: super::Daily) -> Self {
        Self(time.0, Group::Probes)
    }
    pub fn minecraft(time: super::Daily) -> Self {
        Self(time.0, Group::Minecraft)
    }
    pub fn images(time: super::Daily) -> Self {
        Self(time.0, Group::Images)
    }
    pub fn packages(time: super::Daily) -> Self {
        Self(time.0, Group::Packages)
    }
    pub fn app(time: super::Daily, name: super::scope::Name, postgres: bool) -> Self {
        Self(time.0, Group::App(name, postgres))
    }
    pub fn app_db(time: super::Daily, name: super::scope::Name) -> Self {
        Self(time.0, Group::AppDb(name))
    }
    pub fn scope(self) -> Option<super::scope::Name> {
        match self.1 {
            Group::App(name, _) | Group::AppDb(name) => Some(name),
            _ => None,
        }
    }
    pub fn decode_app(frame: [u8; 16], now: u64, name: super::scope::Name) -> Option<Self> {
        [
            Group::App(name, false),
            Group::App(name, true),
            Group::AppDb(name),
        ]
        .into_iter()
        .find_map(|g| super::decode(g.tag(), frame, now).map(|end| Self(end, g)))
    }
    pub fn gateway(time: super::Daily) -> Self {
        Self(time.0, Group::Gateway)
    }
    pub fn downloads(time: super::Daily) -> Self {
        Self(time.0, Group::Downloads)
    }
    pub fn factorio(time: super::Daily) -> Self {
        Self(time.0, Group::Factorio)
    }
    pub fn status(time: super::Daily) -> Self {
        Self(time.0, Group::Status)
    }
    pub fn logs(time: super::Daily) -> Self {
        Self(time.0, Group::Logs)
    }
    pub fn storage(time: super::Daily, root: super::StorageRoot) -> Self {
        Self(time.0, Group::Storage(root))
    }
    pub fn build(time: super::Daily) -> Self {
        Self(time.0, Group::Build)
    }
    pub fn host(time: super::Daily) -> Self {
        Self(time.0, Group::Host)
    }
    pub fn memory(time: super::Daily) -> Self {
        Self(time.0, Group::Memory)
    }
    /// Every gatus probe outside the `machines` group, as the MCP `health`
    /// tool reads it (`lib/dashboard/health.ts`).
    pub fn health(time: super::Daily) -> Self {
        Self(time.0, Group::Health)
    }
    pub fn disks(time: super::Daily) -> Self {
        Self(time.0, Group::Disks)
    }
    pub fn postgres(time: super::Daily) -> Self {
        Self(time.0, Group::Postgres)
    }
    pub fn garage(time: super::Daily) -> Self {
        Self(time.0, Group::Garage)
    }
    pub fn outbound(time: super::Daily) -> Self {
        Self(time.0, Group::Outbound)
    }
    pub fn intercept(time: super::Daily) -> Self {
        Self(time.0, Group::Intercept)
    }
    pub fn inbound(time: super::Daily) -> Self {
        Self(time.0, Group::Inbound)
    }
    pub fn general(time: super::Daily) -> Self {
        Self(time.0, Group::General)
    }
    pub fn reply(self, bytes: &[u8]) -> Option<Projection> {
        Projection::parse(bytes, self.1)
    }
    pub fn encode(self) -> [u8; 16] {
        super::frame(self.1.tag(), self.0)
    }
    pub fn decode(frame: [u8; 16], now: u64) -> Option<Self> {
        GROUPS
            .iter()
            .find_map(|&g| super::decode(g.tag(), frame, now).map(|t| Self(t, g)))
    }
    pub fn path(
        self,
        resolve: impl FnOnce(super::StorageRoot) -> Option<String>,
    ) -> Option<String> {
        let root = if let Group::Storage(root) = self.1 {
            Some(root)
        } else {
            None
        };
        let url = format!(
            "/api/v1/query?query={}",
            super::encoded_group(self.1.queries(), self.scope(), root, resolve)?
        );
        Some(format!("{url}&time={}", self.0))
    }
    pub fn project(self, bytes: &[u8]) -> Option<Vec<u8>> {
        if bytes.len() > MAX_RESPONSE {
            return None;
        }
        let response: Response = serde_json::from_slice(bytes).ok()?;
        if response.status != "success"
            || !response.warnings.is_empty()
            || response.data.result_type != "vector"
        {
            return None;
        }
        let mut rows = Vec::new();
        for sample in response.data.result {
            let field = sample.metric.get("projection")?.clone();
            let label = if field == "engine" {
                sample
                    .metric
                    .get("engine")
                    .or_else(|| sample.metric.get("name"))
                    .cloned()
                    .or_else(|| Some("?".into()))
            } else if sensor(&field) {
                Some(sample.metric.get("sensor")?.clone())
            } else if scalar(self.1, &field) {
                None
            } else {
                Some(
                    sample
                        .metric
                        .get(match field.as_str() {
                            "sizeBytes" | "backends" | "hits" | "reads" | "commits"
                            | "rollbacks" | "deadlocks" => "datname",
                            "bytes" | "objects" | "unfinishedUploads" | "unfinishedBytes"
                            | "quotaBytes" | "keys" => "bucket",
                            "readBytes" | "writtenBytes" | "utilPct" => "device",
                            "limit" | "usage" | "killed" => "name",
                            "latSum" | "latCount" => "hashed_api_key",
                            "toolMean" => "model",
                            "storage" | "pulls" => "repo",
                            "cluster" => "datname",
                            "reported" => "server_version",
                            "probe" | "gatus" | "failing" | "slowest" | "worst" | "expiry" => {
                                "name"
                            }
                            "pipeline" | "scrapes" | "vpn" | "uptime" => "job",
                            "live" | "incoming" | "outgoing" | "rx" | "tx" | "handshake" => "name",
                            "hopUp" | "hopRtt" => "hop",
                            _ => field.as_str(),
                        })
                        .cloned()
                        .unwrap_or_else(|| "?".into()),
                )
            };
            if sample.value.0 != self.0 {
                return None;
            }
            let value = match sample.value.1.as_str() {
                "NaN" | "+Inf" | "-Inf" => None,
                raw => Some(raw.parse().ok()?),
            };
            let sans =
                (field == "cn").then(|| sample.metric.get("sans").cloned().unwrap_or_default());
            let peer = if field == "rx" {
                Some(PeerInfo {
                    ipv4: match sample.metric.get("ipv4Address") {
                        Some(ip) if !ip.is_empty() => Some(ip.parse().ok()?),
                        _ => None,
                    },
                    enabled: match sample.metric.get("enabled") {
                        Some(flag) => flag.parse().ok()?,
                        None => true,
                    },
                })
            } else {
                None
            };
            let chip = if sensor(&field) {
                Some(sample.metric.get("chip")?.clone())
            } else {
                None
            };
            let title = if field == "sensorLabel" {
                Some(sample.metric.get("label")?.clone())
            } else {
                None
            };
            rows.push(Row {
                chip,
                title,
                peer,
                sans,
                field,
                label,
                value,
            });
        }
        if !valid(&rows, self.1) {
            return None;
        }
        serde_json::to_vec(&rows).ok().filter(|v| v.len() <= LIMIT)
    }
}
#[derive(Deserialize)]
struct Response {
    status: String,
    #[serde(default)]
    warnings: Vec<String>,
    data: Vector,
}
#[derive(Deserialize)]
struct Vector {
    #[serde(rename = "resultType")]
    result_type: String,
    result: Vec<Sample>,
}
#[derive(Deserialize)]
struct Sample {
    metric: BTreeMap<String, String>,
    value: (u64, String),
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct PeerInfo {
    ipv4: Option<std::net::Ipv4Addr>,
    enabled: bool,
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Row {
    #[serde(skip_serializing_if = "Option::is_none")]
    chip: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    peer: Option<PeerInfo>,
    field: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    sans: Option<String>,
    label: Option<String>,
    value: Option<f64>,
}
fn scalar(group: Group, key: &str) -> bool {
    match group {
        Group::Status => return matches!(key, "interceptScrape" | "gamePing" | "gameScrape"),
        Group::Caller => return false,
        Group::Gateway => return matches!(key, "inFlight" | "overhead"),
        Group::Images => return !matches!(key, "storage" | "pulls"),
        Group::Packages => return true,
        Group::App(..) => return true,
        Group::AppDb(_) => return key != "cluster",
        Group::Minecraft => return key != "reported",
        Group::Factorio => return true,
        Group::Metrics => return key != "scrapes",
        Group::Storage(_) | Group::Logs => return true,
        Group::Probes => return matches!(key, "up" | "down" | "uptime24h"),
        _ => {}
    }
    if matches!(group, Group::Proton | Group::Matrix | Group::Hermes) {
        return true;
    }
    matches!(
        key,
        "gpuWatts"
            | "packageWatts"
            | "gpuMHz"
            | "clients"
            | "cpuMHz"
            | "cpuPct"
            | "m1"
            | "m5"
            | "m15"
            | "uptimeSeconds"
            | "cores"
            | "cpuWait"
            | "ioWait"
            | "memoryWait"
            | "failedUnits"
            | "total"
            | "cached"
            | "dirty"
            | "swapTotal"
            | "swapFree"
            | "arcSize"
            | "arcMax"
            | "arcMin"
            | "hitRate"
            | "oomKills"
            | "containers"
            | "smartd"
            | "connections"
            | "maxConnections"
            | "longestTxSeconds"
            | "locks"
            | "tempBytes"
            | "pgUp"
            | "available"
            | "diskAvail"
            | "diskTotal"
            | "errorsPerHour"
            | "erroredBlocks"
            | "resyncQueue"
            | "stamp"
            | "consoleUp"
            | "flows"
            | "failed"
            | "configured"
            | "enabled"
            | "connected"
            | "requestsPerHour"
            | "errors"
            | "inFlight"
            | "rttMs"
            | "ping"
            | "down"
            | "up"
            | "inMbps"
            | "outMbps"
            | "inDay"
            | "outDay"
            | "linkMbps"
            | "proxyRpm"
            | "rpm"
            | "open"
            | "p95"
            | "reloadAt"
            | "reloads"
    )
}
fn sensor(key: &str) -> bool {
    matches!(key, "temperature" | "sensorLabel" | "fan" | "voltage")
}
fn valid_name(s: &str) -> bool {
    !s.is_empty() && s.len() <= 256 && !s.chars().any(char::is_control)
}
fn valid_sensor(row: &Row) -> bool {
    if !sensor(&row.field) {
        return row.chip.is_none() && row.title.is_none();
    }
    row.chip.as_deref().is_some_and(valid_name)
        && row.label.as_deref().is_some_and(valid_name)
        && match row.title.as_deref() {
            Some(t) => row.field == "sensorLabel" && valid_name(t),
            None => row.field != "sensorLabel",
        }
}
fn valid(rows: &[Row], group: Group) -> bool {
    let mut seen = BTreeSet::new();
    rows.len() <= 768
        && rows.iter().filter(|r|r.field=="cluster").count()<=10
        && rows.iter().filter(|r|r.field=="expiry").count()<=1
        && ["scrapes","slowest","worst"].iter().all(|k|rows.iter().filter(|r|r.field==*k).count()<=8)
        && rows.iter().filter(|r|r.field=="engine").count()<=1
        && rows.iter().filter(|r|r.field=="thermal").count()<=6
        && rows.iter().filter(|r| r.field == "killed").count() <= 10
        && rows.iter().filter(|r| r.field == "cn").count() <= 64
        && rows.iter().filter(|r| r.field == "service").count() <= 8
        && rows.iter().all(|row| {
            group.queries().iter().any(|(k, _)| *k == row.field)
                && valid_sensor(row)
                && row.label.is_none() == scalar(group,&row.field)
                && match row.field.as_str(){
                    "hopUp"|"hopRtt"=>matches!(row.label.as_deref(),Some("gateway"|"internet")),
                    "latSum"|"latCount"=>row.label.as_deref().is_some_and(|key|matches!(key,"litellm_proxy_master_key"|"litellm-internal-health-check"|"None")||(key.len()==64 && key.bytes().all(|b|b.is_ascii_hexdigit()))),
                    "toolMean"=>row.label.as_deref().is_some_and(|label|label.starts_with("MCP: ")),
                    "reported"|"probe"|"pipeline"|"live"|"vpn"|"uptime"=>row.label.as_deref().is_some_and(|s|!s.is_empty() && s!="?") && row.value.is_none_or(|n|n<=1.),
                    "thermal"=>row.label.as_deref().and_then(|s|s.split_once('/')).is_some_and(|(chip,sensor)|!chip.is_empty()&&!sensor.is_empty()&&!sensor.contains('/')) && row.value.is_some_and(|v|v>0.),
                    "smartd"=>row.value.is_none_or(|v|v==0. || v==1.),
                    "cluster"|"storage"|"pulls"|"readBytes"|"writtenBytes"|"utilPct"|"limit"|"usage"|"killed"|
                    "sizeBytes"|"deadlocks" if matches!(group,Group::AppDb(_))=>true,
                    "sizeBytes"|"backends"|"hits"|"reads"|"commits"|"rollbacks"|"deadlocks"|"bytes"|"objects"|"unfinishedUploads"|"unfinishedBytes"|"quotaBytes"|"keys"|"incoming"|"outgoing"|"rx"|"tx"|"handshake"=>row.label.as_deref().is_some_and(|s|!s.is_empty() && s!="?"),
                    _=>true,
                }
                && row
                    .label
                    .as_ref()
                    .is_none_or(|s| s.len() <= 256 && !s.chars().any(char::is_control))
                && row.value.is_none_or(|n| n.is_finite() && (n >= 0. || (row.field=="connectionLimit" && n == -1.) || matches!(row.field.as_str(),"expiry"|"lagSeconds"|"temperature"|"voltage")))
                && (row.field=="rx")==row.peer.is_some()
                && (row.field=="cn")==row.sans.is_some()
                && row.sans.as_ref().is_none_or(|s|s.len()<=4096 && !s.chars().any(char::is_control) && s.split(',').count()<=128)
                // Two certs for the same names may coexist during renewal.
                && (matches!(row.field.as_str(),"cn"|"scrapes"|"slowest"|"failing"|"worst"|"gatus") || seen.insert((&row.field,&row.chip,&row.label)))
        })
}
#[derive(Default)]
pub struct Projection(Vec<Row>);
impl Projection {
    #[cfg(test)]
    fn reply(bytes: &[u8]) -> Option<Self> {
        Self::parse(bytes, Group::Proxy)
    }
    fn parse(bytes: &[u8], group: Group) -> Option<Self> {
        if bytes.len() > LIMIT {
            return None;
        }
        let rows: Vec<Row> = serde_json::from_slice(bytes).ok()?;
        valid(&rows, group).then_some(Self(rows))
    }
    pub fn scalar(&self, name: &str) -> Option<f64> {
        self.0
            .iter()
            .find(|row| row.field == name && row.label.is_none())?
            .value
    }
    /// A labelled field's rows in the order Prometheus gave them, each label
    /// with its value (`None`: not a number).
    pub fn labelled<'a>(
        &'a self,
        field: &'a str,
    ) -> impl Iterator<Item = (&'a str, Option<f64>)> + 'a {
        self.0
            .iter()
            .filter(move |r| r.field == field)
            .filter_map(|r| Some((r.label.as_deref()?, r.value)))
    }
    pub fn peers(&self) -> impl Iterator<Item = (&str, Option<std::net::Ipv4Addr>, bool, f64)> {
        self.0.iter().filter_map(|r| {
            let peer = r.peer.as_ref()?;
            Some((r.label.as_deref()?, peer.ipv4, peer.enabled, r.value?))
        })
    }
    pub fn certs(&self) -> impl Iterator<Item = (&str, &str, f64)> {
        self.0
            .iter()
            .filter_map(|r| Some((r.label.as_deref()?, r.sans.as_deref()?, r.value?)))
    }
    pub fn sensors<'a>(
        &'a self,
        field: &'a str,
    ) -> impl Iterator<Item = ((&'a str, &'a str), f64)> {
        self.0
            .iter()
            .filter(move |row| row.field == field)
            .filter_map(|row| Some(((row.chip.as_deref()?, row.label.as_deref()?), row.value?)))
    }
    pub fn sensor_labels(&self) -> impl Iterator<Item = ((&str, &str), &str)> {
        self.0.iter().filter_map(|row| {
            Some((
                (row.chip.as_deref()?, row.label.as_deref()?),
                row.title.as_deref()?,
            ))
        })
    }
    pub fn bars(&self, name: &str) -> Vec<(&str, f64)> {
        let mut bars: Vec<_> = self
            .0
            .iter()
            .filter(|r| r.field == name)
            .filter_map(|r| {
                let label = r.label.as_deref()?;
                let label = if name == "service" {
                    label.strip_suffix("-svc@file").unwrap_or(label)
                } else {
                    label
                };
                Some((label, r.value?))
            })
            .collect();
        bars.sort_by(|a, b| b.1.total_cmp(&a.1));
        bars
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn query() -> Summary {
        Summary::new(super::super::Daily::now(1800000000).unwrap())
    }
    fn body(rows: serde_json::Value) -> Vec<u8> {
        serde_json::to_vec(
            &json!({"status":"success","data":{"resultType":"vector","result":rows}}),
        )
        .unwrap()
    }
    #[test]
    fn health_keeps_every_probe_and_a_name_twice() {
        let now = super::super::Daily::now(1800000000).unwrap();
        let q = Summary::health(now);
        assert!(q
            .path(|_| None)
            .unwrap()
            .contains("group%21%3D%22machines%22"));
        let row = |name: &str, v: &str| json!({"metric":{"projection":"gatus","name":name},"value":[1800000000,v]});
        let raw = q
            .project(&body(json!([row("b", "1"), row("a", "0"), row("a", "1")])))
            .unwrap();
        let p = q.reply(&raw).unwrap();
        assert_eq!(
            p.labelled("gatus").collect::<Vec<_>>(),
            [("b", Some(1.0)), ("a", Some(0.0)), ("a", Some(1.0))]
        );
        // Another group's field is refused.
        assert!(q
            .project(&body(
                json!([{"metric":{"projection":"probe","name":"a"},"value":[1800000000,"1"]}])
            ))
            .is_none());
    }
    #[test]
    fn games_keep_the_reported_version_and_reject_other_inputs() {
        let now = super::super::Daily::now(1800000000).unwrap();
        let q = Summary::minecraft(now);
        let raw=q.project(&body(json!([
            {"metric":{"projection":"reported","server_version":"Paper 26.2","instance":"private"},"value":[1800000000,"1"]},
            {"metric":{"projection":"players"},"value":[1800000000,"0"]}
        ]))).unwrap();
        assert!(!String::from_utf8_lossy(&raw).contains("private"));
        let game = q.reply(&raw).unwrap();
        assert_eq!(game.bars("reported"), [("Paper 26.2", 1.)]);
        assert_eq!(game.scalar("players"), Some(0.));
        assert_eq!(game.scalar("ping"), None);
        assert!(Summary::factorio(now).reply(&raw).is_none());
    }
    #[test]
    fn hardware_discards_unreviewed_labels() {
        let q = Summary::build(super::super::Daily::now(1800000000).unwrap());
        let sample = json!({"metric":{"projection":"sensorLabel","chip":"board","sensor":"fan1","label":"Quiet","instance":"private"},"value":[1800000000,"1"]});
        let raw = q.project(&body(json!([sample]))).unwrap();
        assert!(!String::from_utf8_lossy(&raw).contains("private"));
        let projection = q.reply(&raw).unwrap();
        assert_eq!(
            projection.sensor_labels().next(),
            Some((("board", "fan1"), "Quiet"))
        );
        assert!(q.project(&body(json!([sample, sample]))).is_none());
        assert!(q
            .reply(br#"[{"field":"fan","chip":"b","label":"fan1","title":"injected","value":0}]"#)
            .is_none());
        assert!(q
            .reply(br#"[{"field":"fan","chip":"b","label":"fan1","value":-1}]"#)
            .is_none());
    }
    #[test]
    fn storage_selector_is_bound_and_escaped() {
        use super::super::{Daily, StorageRoot};
        let q = Summary::storage(Daily::now(1800000000).unwrap(), StorageRoot::Books);
        for invalid in ["", "relative", "/tmp/../etc", "/test\n"] {
            assert!(q.path(|_| Some(invalid.into())).is_none());
        }
        assert!(q.path(|_| None).is_none());
        let path = q
            .path(|root| {
                assert!(matches!(root, StorageRoot::Books));
                Some(r#"/data/a"b"#.into())
            })
            .unwrap();
        assert_eq!(
            path.matches("mountpoint%3D%22%2Fdata%2Fa%5C%22b%22")
                .count(),
            2
        );
    }
    #[test]
    fn every_tag_round_trips() {
        let now = 1800000000;
        for &g in GROUPS {
            let q = Summary(now, g);
            assert_eq!(
                Summary::decode(q.encode(), now)
                    .unwrap()
                    .path(|_| Some("/test".into())),
                q.path(|_| Some("/test".into()))
            );
        }
    }
    #[test]
    fn current_is_distinct_from_proxy_and_drops_extra_labels() {
        let q = Summary::general(super::super::Daily::now(1800000000).unwrap());
        let q = Summary::decode(q.encode(), 1800000000).unwrap();
        let raw=q.project(&body(json!([
            {"metric":{"projection":"hopUp","hop":"gateway","private":"discard"},"value":[1800000000,"1"]},
            {"metric":{"projection":"incoming","name":"demo"},"value":[1800000000,"100"]}
        ]))).unwrap();
        assert!(query().reply(&raw).is_none());
        assert!(!std::str::from_utf8(&raw).unwrap().contains("discard"));
        assert_eq!(q.reply(&raw).unwrap().bars("incoming"), [("demo", 100.)]);
        assert!(q
            .reply(br#"[{"field":"hopUp","label":"unexpected","value":1}]"#)
            .is_none());
        assert!(q.reply(br#"[{"field":"rpm","value":1}]"#).is_none());
    }
    #[test]
    fn reject_crossed_requests_and_bad_rows() {
        let q = query();
        assert!(Summary::decode(q.encode(), 1800000000).is_some());
        assert!(Summary::decode(q.encode(), 1800000031).is_none());
        assert!(
            Summary::decode(super::super::Daily::now(q.0).unwrap().encode(), 1800000000).is_none()
        );
        assert!(super::super::Daily::decode(q.encode(), 1800000000).is_none());
        assert!(q.path(|_| None).unwrap().ends_with("&time=1800000000"));
        let row = json!({"metric":{"projection":"rpm"},"value":[1800000000,"1"]});
        for rows in [
            json!([row, row]),
            json!([{"metric":{"projection":"rpm"},"value":[1799999999,"1"]}]),
            json!([{"metric":{"projection":"other"},"value":[1800000000,"1"]}]),
        ] {
            assert!(q.project(&body(rows)).is_none());
        }
        for bytes in [
            r#"[{"field":"rpm","value":-1}]"#,
            r#"[{"field":"unknown","value":1}]"#,
            r#"[{"field":"code","value":1}]"#,
            r#"[{"field":"open","label":"extra","value":1}]"#,
        ] {
            assert!(Projection::reply(bytes.as_bytes()).is_none())
        }
    }
    #[test]
    fn certificate_projection_drops_unreviewed_labels() {
        let q = query();
        let raw = body(json!([
            {"metric":{"projection":"cn","cn":"x","sans":"a,b","serial":"private"},"value":[1800000000,"42"]},
            {"metric":{"projection":"router","router":"r"},"value":[1800000000,"0"]}
        ]));
        let projected = q.project(&raw).unwrap();
        assert!(!std::str::from_utf8(&projected).unwrap().contains("private"));
        let p = Projection::reply(&projected).unwrap();
        assert_eq!(p.certs().collect::<Vec<_>>(), [("x", "a,b", 42.)]);
        assert_eq!(p.bars("router"), [("r", 0.)]);
        assert!(
            Projection::reply(br#"[{"field":"router","label":"r","sans":"a","value":1}]"#)
                .is_none()
        );
        assert!(Projection::reply(br#"[{"field":"cn","label":"c","value":1}]"#).is_none());
    }
    #[test]
    fn emptiness_and_nonfinite_are_distinct_from_zero() {
        let q = query();
        let bytes = q
            .project(&body(json!([
              {"metric":{"projection":"open"},"value":[1800000000,"0"]},
              {"metric":{"projection":"p95"},"value":[1800000000,"NaN"]},
              {"metric":{"projection":"service","service":"a-svc@file"},"value":[1800000000,"1"]},
              {"metric":{"projection":"service","service":"b"},"value":[1800000000,"3"]},
              {"metric":{"projection":"code","code":"403"},"value":[1800000000,"+Inf"]}
            ])))
            .unwrap();
        let p = Projection::reply(&bytes).unwrap();
        assert_eq!(p.scalar("open"), Some(0.0));
        assert_eq!(p.scalar("rpm"), None);
        assert_eq!(p.scalar("p95"), None);
        assert_eq!(p.bars("service"), [("b", 3.0), ("a", 1.0)]);
        assert!(p.bars("code").is_empty());
        assert_eq!(q.project(&body(json!([]))).unwrap(), b"[]");
    }
}
