//! Nine fixed Network Proxy projections sharing one evaluation timestamp.
//! The socket carries no expressions, metric names or user-supplied filters.
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write,
};

pub const LIMIT: usize = 8192;
const MAGIC: &[u8; 8] = b"PROXY01\n";
const QUERIES: [(&str, &str); 9] = [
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
pub struct Summary(u64);
impl Summary {
    pub fn new(time: super::Daily) -> Self {
        Self(time.0)
    }
    pub fn encode(self) -> [u8; 16] {
        super::frame(MAGIC, self.0)
    }
    pub fn decode(frame: [u8; 16], now: u64) -> Option<Self> {
        super::decode(MAGIC, frame, now).map(Self)
    }
    pub fn path(self) -> String {
        let query = QUERIES
            .iter()
            .map(|(key, expr)| format!(r#"label_replace(({expr}),"projection","{key}","","")"#))
            .collect::<Vec<_>>()
            .join(" or ");
        let mut url = String::from("/api/v1/query?query=");
        for byte in query.bytes() {
            if byte.is_ascii_alphanumeric() || byte == b'_' {
                url.push(char::from(byte))
            } else {
                write!(url, "%{byte:02X}").unwrap()
            }
        }
        format!("{url}&time={}", self.0)
    }
    pub fn project(self, bytes: &[u8]) -> Option<Vec<u8>> {
        if bytes.len() > super::MAX_BODY {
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
            let label = if scalar(&field) {
                None
            } else {
                Some(
                    sample
                        .metric
                        .get(&field)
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
            rows.push(Row {
                field,
                label,
                value,
            });
        }
        if !valid(&rows) {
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
struct Row {
    field: String,
    label: Option<String>,
    value: Option<f64>,
}
fn scalar(key: &str) -> bool {
    matches!(key, "rpm" | "open" | "p95" | "reloadAt" | "reloads")
}
fn valid(rows: &[Row]) -> bool {
    let mut seen = BTreeSet::new();
    rows.len() <= 128
        && rows.iter().filter(|r| r.field == "service").count() <= 8
        && rows.iter().all(|row| {
            QUERIES.iter().any(|(k, _)| *k == row.field)
                && row.label.is_none() == scalar(&row.field)
                && row
                    .label
                    .as_ref()
                    .is_none_or(|s| s.len() <= 256 && !s.chars().any(char::is_control))
                && row.value.is_none_or(|n| n.is_finite() && n >= 0.)
                && seen.insert((&row.field, &row.label))
        })
}
#[derive(Default)]
pub struct Projection(Vec<Row>);
impl Projection {
    pub fn reply(bytes: &[u8]) -> Option<Self> {
        if bytes.len() > LIMIT {
            return None;
        }
        let rows: Vec<Row> = serde_json::from_slice(bytes).ok()?;
        valid(&rows).then_some(Self(rows))
    }
    pub fn scalar(&self, name: &str) -> Option<f64> {
        self.0
            .iter()
            .find(|row| row.field == name && row.label.is_none())?
            .value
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
    fn reject_crossed_requests_and_bad_rows() {
        let q = query();
        assert!(Summary::decode(q.encode(), 1800000000).is_some());
        assert!(Summary::decode(q.encode(), 1800000031).is_none());
        assert!(
            Summary::decode(super::super::Daily::now(q.0).unwrap().encode(), 1800000000).is_none()
        );
        assert!(super::super::Daily::decode(q.encode(), 1800000000).is_none());
        assert!(q.path().ends_with("&time=1800000000"));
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
