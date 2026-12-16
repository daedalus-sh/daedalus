//! Fixed observations of the monitoring stack. Provider API calls are separate.
type Queries = &'static [(&'static str, &'static str)];
pub(super) const METRICS: Queries = &[
    ("series", "prometheus_tsdb_head_series"),
    (
        "samplesPerSec",
        r#"sum(rate(prometheus_tsdb_head_samples_appended_total{type="float"}[10m]))"#,
    ),
    ("storageBytes", "sum(prometheus_tsdb_storage_blocks_bytes)"),
    ("retention", "prometheus_tsdb_retention_limit_seconds"),
    ("scrapes", "topk(8, scrape_duration_seconds)"),
    ("oldest", "prometheus_tsdb_lowest_timestamp_seconds"),
];
pub(super) const PROBES: Queries = &[
    (
        "up",
        "count(gatus_results_endpoint_success == 1) or vector(0)",
    ),
    (
        "down",
        "count(gatus_results_endpoint_success == 0) or vector(0)",
    ),
    (
        "uptime24h",
        "100 * avg(avg_over_time(gatus_results_endpoint_success[24h]))",
    ),
    ("failing", "gatus_results_endpoint_success == 0"),
    (
        "worst",
        "bottomk(8, 100 * avg_over_time(gatus_results_endpoint_success[7d]))",
    ),
    ("slowest", "topk(8, gatus_results_duration_seconds)"),
    (
        "expiry",
        "bottomk(1, gatus_results_certificate_expiration_seconds)",
    ),
];
pub(super) const LOGS:Queries=&[
 ("ingestRate","sum(rate(loki_distributor_bytes_received_total[10m]))"),
 ("lagSeconds","sum(rate(loki_write_entry_propagation_latency_seconds_sum[10m])) / sum(rate(loki_write_entry_propagation_latency_seconds_count[10m]))"),
 ("sentPerSec","sum(rate(loki_write_sent_entries_total[10m]))"),
 ("journalPerSec","sum(rate(loki_source_journal_target_lines_total[10m]))"),
 ("filteredPerSec","sum(rate(loki_process_dropped_lines_total[10m])) or vector(0)"),
 ("dropped24h","sum(increase(loki_write_dropped_entries_total[24h]))"),
 ("retries24h","sum(increase(loki_write_batch_retries_total[24h]))"),
 ("configOk","min(alloy_config_last_load_successful)"),
];

// Only the observations cross the socket. The controller binds them to
// the active manifests, never to a browser-supplied expression.
pub(super) const STATUS: Queries = &[
    (
        "probe",
        "min by (name) (max_over_time(gatus_results_endpoint_success[3m]))",
    ),
    ("vpn", "min by (job) (gluetun_vpn_status)"),
    ("live", "min by (name) (container_up)"),
    (
        "hopUp",
        r#"min by (hop) (network_hop_up{hop=~"gateway|internet"})"#,
    ),
    ("pipeline", r#"min by (job) (up{job=~"alloy|loki"})"#),
    (
        "interceptScrape",
        r#"max(max_over_time(up{job="intercept"}[3m]))"#,
    ),
    (
        "gamePing",
        "max(max_over_time(minecraft_status_healthy[3m]))",
    ),
    ("gameScrape", r#"max(up{job="minecraft"})"#),
];
