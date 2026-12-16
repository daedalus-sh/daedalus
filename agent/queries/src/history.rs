//! Fixed, bounded sparkline requests. One expression per output, grouped
//! by evaluation window. The caller never supplies selectors or PromQL.
use super::Daily;
use serde::Deserialize;
use std::collections::BTreeMap;

pub const LIMIT: usize = 48 * 1024;
pub const RESPONSE: usize = 96 * 1024;
#[derive(Clone, Copy, Debug)]
pub enum Chart {
    Line,
    Wire,
    Proxy,
    Hops,
    Inbound,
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
impl History {
    pub fn new(chart: Chart, time: Daily) -> Self {
        Self(chart, time.as_of())
    }
    pub fn encode(self) -> [u8; 16] {
        super::frame(self.0.spec().0, self.1)
    }
    pub fn decode(frame: [u8; 16], now: u64) -> Option<Self> {
        [Line, Wire, Proxy, Hops, Inbound]
            .into_iter()
            .find_map(|chart| super::decode(chart.spec().0, frame, now).map(|end| Self(chart, end)))
    }
    pub fn path(self) -> String {
        let (_, width, step, queries) = self.0.spec();
        let query = super::encoded_group(queries);
        format!(
            "/api/v1/query_range?query={query}&start={}&end={}&step={step}",
            self.1 - width,
            self.1
        )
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
        let start = self.1 - width;
        let mut result = Lines::new();
        for series in raw.data.result {
            let key = series.metric.get("projection")?;
            if !queries.iter().any(|(name, _)| name == key) || result.contains_key(key) {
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
                if matches!(self.0, Inbound) {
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
        for (name, _) in queries {
            result.entry((*name).to_owned()).or_default();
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
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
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
