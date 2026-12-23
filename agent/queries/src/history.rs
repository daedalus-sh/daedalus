//! Fixed, bounded sparkline requests. One expression per output, grouped
//! by evaluation window. The caller never supplies selectors or PromQL.
use super::Daily;
use serde::Deserialize;
use std::collections::BTreeMap;

pub const LIMIT: usize = 48 * 1024;
pub const RESPONSE: usize = 96 * 1024;
#[derive(Clone, Copy, Debug)]
pub enum Chart {
    Matrix,
    Hermes,
    Proton,
    Metrics,
    Node(super::scope::Name),
    App(super::scope::Name),
    AppDb(super::scope::Name),
    Players,
    Library,
    Host,
    Vitals,
    Line,
    Wire,
    Proxy,
    Hops,
    Inbound,
    Outbound,
    Intercept,
}
use Chart::*;
type Spec = (
    &'static [u8; 8],
    u64,
    u64,
    &'static [(&'static str, &'static str)],
);
impl Chart {
    fn spec(self) -> Spec {
        match self {
            Matrix => (b"MTRXHST\n", 3600, 120, super::resources::MATRIX.history),
            Hermes=>(b"HERMHST\n",3600,120,super::resources::HERMES.history),
            Proton => (b"PRTNHST\n", 3600, 120, super::resources::PROTON.history),
            Metrics => (
                b"SERIES7\n",
                604800,
                3600,
                &[("seriesTrend", "prometheus_tsdb_head_series")],
            ),
            Node(_)=>(b"NODECPU\n",21600,120,&[("cpu",r#"daedalus_agent_cpu_usage_percent{node="@scope"}"#)]),
            App(_)=>(b"APP:USE\n",3600,120,super::resources::APP.history),
            AppDb(_)=>(b"APP:DBH\n",30*86400,43200,&[("sizeTrend",r#"pg_database_size_bytes{datname="@scope"}"#)]),
            Players=>(b"PLAYERS\n",86400,300,&[("online","max(minecraft_status_players_online_count)")]),
            Library=>(b"TVMONTH\n",30*86400,43200,&[("growth","node_filesystem_size_bytes{mountpoint=@mount} - node_filesystem_avail_bytes{mountpoint=@mount}")]),
            Outbound => (
                b"EXITDAY\n",
                14 * 86400,
                86400,
                &[("uptime", "avg_over_time(gluetun_vpn_status[1d])")],
            ),
            Intercept => (
                b"INTCHRS\n",
                86400,
                3600,
                &[
                    ("flows", "sum(increase(intercept_requests_total[1h]))"),
                    ("failed", "sum(increase(intercept_failed_total[1h]))"),
                ],
            ),
            Inbound => (
                b"INBDAY1\n",
                14 * 86400,
                86400,
                &[
                    ("peers", "max_over_time(wireguard_connected_peers[1d])"),
                    (
                        "requests",
                        "sum(increase(cloudflared_tunnel_total_requests[1d]))",
                    ),
                ],
            ),
            Line => (
                b"LINE001\n",
                7 * 86400,
                3600,
                &[
                    ("downHistory", "myspeed_download"),
                    ("upHistory", "myspeed_upload"),
                    ("pingHistory", "myspeed_ping"),
                ],
            ),
            Wire => (
                b"WIRE001\n",
                86400,
                300,
                &[
                    (
                        "inHistory",
                        r#"sum(rate(node_network_receive_bytes_total{device!="lo"}[5m])) * 8 / 1e6"#,
                    ),
                    (
                        "outHistory",
                        r#"sum(rate(node_network_transmit_bytes_total{device!="lo"}[5m])) * 8 / 1e6"#,
                    ),
                ],
            ),
            Host => (
                b"CPUHIST\n",
                21600,
                120,
                &[("cpuSpark", super::summary::CPU)],
            ),
            // The machine over a day: its hottest part, processor, memory and line.
            Vitals => (
                b"VITALS1\n",
                86400,
                900,
                &[
                    ("heat", "max(node_hwmon_temp_celsius > 0)"),
                    ("cpu", super::summary::CPU),
                    (
                        "memory",
                        "sum(node_memory_MemTotal_bytes - node_memory_MemAvailable_bytes)",
                    ),
                    (
                        "network",
                        r#"sum(rate(node_network_receive_bytes_total{device!="lo"}[5m]) + rate(node_network_transmit_bytes_total{device!="lo"}[5m])) * 8 / 1e6"#,
                    ),
                ],
            ),
            Proxy => (
                b"RPM0001\n",
                21600,
                120,
                &[(
                    "spark",
                    "sum(rate(traefik_service_requests_total[5m])) * 60",
                )],
            ),
            Hops => (
                b"HOPS001\n",
                21600,
                300,
                &[
                    (
                        "gateway",
                        r#"network_hop_rtt_seconds{hop="gateway"} * 1000"#,
                    ),
                    (
                        "internet",
                        r#"network_hop_rtt_seconds{hop="internet"} * 1000"#,
                    ),
                ],
            ),
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub struct History(Chart, u64);
#[derive(Deserialize)]
struct ResponseBody {
    status: String,
    #[serde(default)]
    warnings: Vec<String>,
    data: Matrix,
}
#[derive(Deserialize)]
struct Matrix {
    #[serde(rename = "resultType")]
    kind: String,
    result: Vec<Series>,
}
#[derive(Deserialize)]
struct Series {
    metric: BTreeMap<String, String>,
    values: Vec<(u64, String)>,
}
pub type Lines = BTreeMap<String, Vec<Option<f64>>>;
fn valid_jobs(lines: &Lines) -> bool {
    lines.len() <= 128
        && lines.iter().all(|(job, points)| {
            !job.is_empty()
                && job.len() <= 256
                && !job.chars().any(char::is_control)
                && points.len() <= 15
                && points.iter().flatten().all(|v| (0.0..=1.0).contains(v))
        })
}
impl History {
    pub fn new(chart: Chart, time: Daily) -> Self {
        Self(chart, time.as_of())
    }
    pub fn encode(self) -> [u8; 16] {
        super::frame(self.0.spec().0, self.1)
    }
    pub fn scope(self) -> Option<super::scope::Name> {
        match self.0 {
            Node(name) | App(name) | AppDb(name) => Some(name),
            _ => None,
        }
    }
    pub fn decode_node(frame: [u8; 16], now: u64, name: super::scope::Name) -> Option<Self> {
        let id = super::scope::Name::node(name.label())?;
        let chart = Node(id);
        Some(Self(chart, super::decode(chart.spec().0, frame, now)?))
    }
    pub fn decode_app(frame: [u8; 16], now: u64, name: super::scope::Name) -> Option<Self> {
        [App(name), AppDb(name)].into_iter().find_map(|chart| {
            super::decode(chart.spec().0, frame, now)
                .filter(|t| *t >= chart.spec().1)
                .map(|end| Self(chart, end))
        })
    }
    pub fn decode(frame: [u8; 16], now: u64) -> Option<Self> {
        [
            Players, Library, Metrics, Hermes, Proton, Matrix, Host, Vitals, Line, Wire, Proxy,
            Hops, Inbound, Outbound, Intercept,
        ]
        .into_iter()
        .find_map(|chart| {
            super::decode(chart.spec().0, frame, now)
                .filter(|t| *t >= chart.spec().1)
                .map(|end| Self(chart, end))
        })
    }
    pub fn path(
        self,
        resolve: impl FnOnce(super::StorageRoot) -> Option<String>,
    ) -> Option<String> {
        if let Node(name) = self.0 {
            super::scope::Name::node(name.label())?;
        }
        let (_, width, step, queries) = self.0.spec();
        let root = matches!(self.0, Library).then_some(super::StorageRoot::Tv);
        let query = super::encoded_group(queries, self.scope(), root, resolve)?;
        Some(format!(
            "/api/v1/query_range?query={query}&start={}&end={}&step={step}",
            self.1.checked_sub(width)?,
            self.1
        ))
    }
    pub fn project(self, body: &[u8]) -> Option<Vec<u8>> {
        if body.len() > RESPONSE {
            return None;
        }
        let raw: ResponseBody = serde_json::from_slice(body).ok()?;
        if raw.status != "success" || !raw.warnings.is_empty() || raw.data.kind != "matrix" {
            return None;
        }
        let (_, width, step, queries) = self.0.spec();
        let start = self.1.checked_sub(width)?;
        let mut result = Lines::new();
        for series in raw.data.result {
            let key = series.metric.get("projection")?;
            if !queries.iter().any(|(name, _)| name == key) {
                return None;
            }
            // Only this fixed expression can produce several series, one per exporter job.
            let key = if matches!(self.0, Outbound) {
                series.metric.get("job")?
            } else {
                key
            };
            if result.contains_key(key) {
                return None;
            }
            let mut prev = None;
            let mut values = Vec::new();
            for (t, text) in series.values {
                if t < start
                    || t > self.1
                    || !(t - start).is_multiple_of(step)
                    || prev.is_some_and(|p| t <= p)
                {
                    return None;
                }
                // Daily charts need calendar positions even when scrapes are missing.
                if matches!(self.0, Inbound | Outbound | Intercept) {
                    values.resize(((t - start) / step) as usize, None);
                }
                prev = Some(t);
                values.push(match text.as_str() {
                    "NaN" | "+Inf" | "-Inf" => None,
                    _ => Some(
                        text.parse::<f64>()
                            .ok()
                            .filter(|n| n.is_finite() && *n >= 0.)?,
                    ),
                });
            }
            result.insert(key.clone(), values);
        }
        if matches!(self.0, Outbound) {
            if !valid_jobs(&result) {
                return None;
            }
        } else {
            for (name, _) in queries {
                result.entry((*name).to_owned()).or_default();
            }
        }
        serde_json::to_vec(&result)
            .ok()
            .filter(|b| b.len() <= LIMIT)
    }
    pub fn reply(self, body: &[u8]) -> Option<Lines> {
        if body.len() > LIMIT {
            return None;
        }
        let result: Lines = serde_json::from_slice(body).ok()?;
        let (_, width, step, queries) = self.0.spec();
        if matches!(self.0, Outbound) {
            return valid_jobs(&result).then_some(result);
        }
        (result.len() == queries.len()
            && queries.iter().all(|(name, _)| {
                result.get(*name).is_some_and(|v| {
                    v.len() <= (width / step + 1) as usize
                        && v.iter().flatten().all(|n| n.is_finite() && *n >= 0.)
                })
            }))
        .then_some(result)
    }
}
#[test]
fn library_needs_a_whole_window_and_a_bound_root() {
    let time = Daily::now(super::WINDOW).unwrap();
    let q = History::new(Library, time);
    assert!(History::decode(q.encode(), time.as_of()).is_none());
    assert!(q.path(|_| Some("/media".into())).is_none());
    let q = History::new(Library, Daily::now(1800000000).unwrap());
    assert!(q.path(|_| None).is_none());
    let path = q.path(|_| Some("/tank/tv".into())).unwrap();
    assert_eq!(path.matches("%2Ftank%2Ftv").count(), 2);
    assert!(path.ends_with("start=1797408000&end=1800000000&step=43200"));
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn tunnel_histories_reject_duplicate_or_invalid_jobs() {
        let end = 1800000000;
        let q = History::new(Outbound, Daily::now(end).unwrap());
        let encode = |rows| {
            serde_json::to_vec(
                &json!({"status":"success","data":{"resultType":"matrix","result":rows}}),
            )
            .unwrap()
        };
        let row = json!({"metric":{"projection":"uptime","job":"vpn-a","instance":"private"},"values":[[end,"0.5"]]});
        let bytes = q.project(&encode(json!([row]))).unwrap();
        assert!(!std::str::from_utf8(&bytes).unwrap().contains("private"));
        let decoded = q.reply(&bytes).unwrap();
        assert_eq!(decoded["vpn-a"][14], Some(0.5));
        assert!(q.project(&encode(json!([row, row]))).is_none());
        assert!(q.reply(br#"{"vpn":[1.1]}"#).is_none());
        assert!(q.reply(br#"{"":[1]}"#).is_none());
    }
    #[test]
    fn accepts_gaps_but_no_duplicate_streams_or_arbitrary_labels() {
        let end = 1800000000;
        let q = History::new(Line, Daily::now(end).unwrap());
        assert!(History::decode(q.encode(), end + 31).is_none());
        let encode = |rows| {
            serde_json::to_vec(
                &json!({"status":"success","data":{"resultType":"matrix","result":rows}}),
            )
            .unwrap()
        };
        let row = json!({"metric":{"projection":"upHistory","extra":"private"},"values":[[end-7200,"0"],[end,"NaN"]]});
        let raw = q.project(&encode(json!([row]))).unwrap();
        let lines = q.reply(&raw).unwrap();
        assert_eq!(lines["upHistory"], [Some(0.), None]);
        assert!(lines["downHistory"].is_empty());
        assert!(q.project(&encode(json!([row, row]))).is_none());
        assert!(q
            .project(&encode(
                json!([{"metric":{"projection":"upHistory"},"values":[[end-1,"1"]]}])
            ))
            .is_none());
        assert!(History::new(Wire, Daily::now(end).unwrap())
            .reply(&raw)
            .is_none());
    }
}
