//! The list and detail views share one bounded, exact set of registry names.
//! Each batch costs one current and one history request, regardless of row count.
use super::{scope::Name, Daily};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const CURRENT: &[u8; 8] = b"ROWS:UP\n";
pub const HISTORY: &[u8; 8] = b"ROWS:HR\n";
pub const SIZE: usize = 480;
pub const LIMIT: usize = 48 * 1024;
const MAX: usize = 32;
type Names = BTreeSet<String>;

#[derive(Serialize, Deserialize, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Status {
    pub container_up: Option<bool>,
    pub healthy: Option<bool>,
    pub rpm: Option<f64>,
    pub spark: Vec<Option<f64>>,
}
impl Status {
    pub fn state(&self) -> &'static str {
        match (self.container_up, self.healthy) {
            (None, _) => "unknown",
            (Some(false), _) => "stopped",
            (Some(true), Some(false)) => "attention",
            _ => "running",
        }
    }
}
pub type Rows = BTreeMap<String, Status>;
pub struct Batch {
    names: Names,
    time: Daily,
}
impl Batch {
    pub fn split<'a>(time: Daily, names: impl Iterator<Item = &'a str>) -> Option<Vec<Self>> {
        let mut set = Names::new();
        for label in names {
            if !set.insert(Name::parse(label)?.label().to_owned()) {
                return None;
            }
        }
        let mut batches = vec![];
        let mut names = Names::new();
        let mut len = 0;
        for label in set {
            if names.len() == MAX || len + label.len() > SIZE {
                batches.push(Self {
                    time,
                    names: std::mem::take(&mut names),
                });
                len = 0;
            }
            len += label.len() + 1;
            names.insert(label);
        }
        if !names.is_empty() {
            batches.push(Self { time, names });
        }
        Some(batches)
    }
    fn pattern(&self) -> String {
        self.names
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join("|")
    }
    pub fn frame(&self, history: bool) -> [u8; 16 + SIZE] {
        let mut frame = [0; 16 + SIZE];
        frame[..16].copy_from_slice(&super::frame(
            if history { HISTORY } else { CURRENT },
            self.time.as_of(),
        ));
        let pattern = self.pattern();
        frame[16..16 + pattern.len()].copy_from_slice(pattern.as_bytes());
        frame
    }
    pub fn decode(header: [u8; 16], bytes: &[u8; SIZE], now: u64) -> Option<(Self, bool)> {
        let history = &header[..8] == HISTORY;
        let time = Daily(super::decode(
            if history { HISTORY } else { CURRENT },
            header,
            now,
        )?);
        let text = std::str::from_utf8(bytes).ok()?.trim_end_matches('\0');
        let mut batches = Self::split(time, text.split('|'))?;
        let batch = batches.pop()?;
        (batches.is_empty() && batch.pattern() == text).then_some((batch, history))
    }
    pub fn path(&self, history: bool) -> Option<String> {
        let names = self.pattern();
        let end = self.time.as_of();
        let rpm = format!(
            r#"sum by (service) (rate(traefik_service_requests_total{{service=~"({names})-svc@file"}}[5m])) * 60"#
        );
        let mut queries = vec![("rpm", rpm.as_str())];
        let up = format!(r#"container_up{{name=~"app-({names})"}}"#);
        let health = format!(r#"gatus_results_endpoint_success{{key=~"web-apps_({names})"}}"#);
        if !history {
            queries.extend([("up", up.as_str()), ("healthy", health.as_str())]);
        }
        let encoded = super::encoded_group(&queries, None, None, |_| None)?;
        let path = if history {
            format!(
                "/api/v1/query_range?query={encoded}&start={}&end={end}&step=120",
                end - 3600
            )
        } else {
            format!("/api/v1/query?query={encoded}&time={end}")
        };
        (path.len() <= 6144).then_some(path)
    }
    pub fn project(&self, history: bool, body: &[u8]) -> Option<Vec<u8>> {
        if body.len() > super::summary::MAX_RESPONSE {
            return None;
        }
        let raw: Response = serde_json::from_slice(body).ok()?;
        if raw.status != "success"
            || !raw.warnings.is_empty()
            || raw.data.kind != if history { "matrix" } else { "vector" }
        {
            return None;
        }
        let mut rows: Rows = self
            .names
            .iter()
            .map(|n| (n.clone(), Status::default()))
            .collect();
        let mut seen = BTreeSet::new();
        let end = self.time.as_of();
        for series in raw.data.result {
            let m = &series.metric;
            let field = m.get("projection")?.as_str();
            let name = match field {
                "up" if !history => m.get("name")?.strip_prefix("app-")?,
                "healthy" if !history => m.get("key")?.strip_prefix("web-apps_")?,
                "rpm" => m.get("service")?.strip_suffix("-svc@file")?,
                _ => return None,
            };
            let row = rows.get_mut(name)?;
            if !seen.insert((name.to_owned(), field.to_owned())) {
                return None;
            }
            if history {
                let mut prev = end - 3601;
                for (at, v) in series.values? {
                    if at <= prev || at > end || !(end - at).is_multiple_of(120) {
                        return None;
                    }
                    prev = at;
                    row.spark.push(number(&v)?);
                }
            } else {
                let (at, v) = series.value?;
                if at != end {
                    return None;
                }
                let value = number(&v)?;
                if field == "rpm" {
                    row.rpm = value;
                } else {
                    let flag = match value {
                        None => None,
                        Some(0.) => Some(false),
                        Some(1.) => Some(true),
                        _ => return None,
                    };
                    if field == "up" {
                        row.container_up = flag;
                    } else {
                        row.healthy = flag;
                    }
                }
            }
        }
        let body = serde_json::to_vec(&rows).ok()?;
        (body.len() <= LIMIT).then_some(body)
    }
    pub fn reply(&self, history: bool, bytes: &[u8]) -> Option<Rows> {
        if bytes.len() > LIMIT {
            return None;
        }
        let rows: Rows = serde_json::from_slice(bytes).ok()?;
        (rows.keys().eq(self.names.iter())
            && rows.values().all(|row| {
                let shape = if history {
                    row.rpm.is_none()
                        && row.healthy.is_none()
                        && row.container_up.is_none()
                        && row.spark.len() <= 31
                } else {
                    row.spark.is_empty()
                };
                shape
                    && row
                        .spark
                        .iter()
                        .flatten()
                        .chain(row.rpm.iter())
                        .all(|v| v.is_finite() && *v >= 0.)
            }))
        .then_some(rows)
    }
}
fn number(text: &str) -> Option<Option<f64>> {
    if matches!(text, "NaN" | "+Inf" | "-Inf") {
        return Some(None);
    }
    let v = text.parse::<f64>().ok()?;
    (v.is_finite() && v >= 0.).then_some(Some(v))
}
#[derive(Deserialize)]
struct Response {
    status: String,
    #[serde(default)]
    warnings: Vec<String>,
    data: Data,
}
#[derive(Deserialize)]
struct Data {
    #[serde(rename = "resultType")]
    kind: String,
    result: Vec<Series>,
}
#[derive(Deserialize)]
struct Series {
    metric: BTreeMap<String, String>,
    value: Option<(u64, String)>,
    values: Option<Vec<(u64, String)>>,
}
#[cfg(test)]
mod tests {
    use super::*;
    const T: u64 = 1800000000;
    #[test]
    fn bounded_names_and_time() {
        let time = Daily::now(T).unwrap();
        assert!(Batch::split(time, std::iter::empty()).unwrap().is_empty());
        assert!(Batch::split(time, ["a", "a"].into_iter()).is_none());
        assert!(Batch::split(time, ["a|b"].into_iter()).is_none());
        let labels: Vec<_> = (0..17).map(|i| format!("{i:059}")).collect();
        let batches = Batch::split(time, labels.iter().map(String::as_str)).unwrap();
        assert_eq!(batches.len(), 3);
        for batch in batches {
            for history in [true, false] {
                let frame = batch.frame(history);
                let header = frame[..16].try_into().unwrap();
                let body = frame[16..].try_into().unwrap();
                let (decoded, h) = Batch::decode(header, body, T).unwrap();
                assert_eq!(history, h);
                assert_eq!(decoded.names, batch.names);
                assert!(decoded.path(h).is_some());
                assert!(Batch::decode(header, body, T + 31).is_none());
            }
        }
    }
    #[test]
    fn separate_signals_and_reject_foreign_samples() {
        let batch = Batch::split(Daily::now(T).unwrap(), ["a"].into_iter())
            .unwrap()
            .pop()
            .unwrap();
        let sample = r#"{"metric":{"projection":"up","name":"app-a"},"value":[1800000000,"1"]}"#;
        let project = |s: &str| {
            batch.project(
                false,
                format!(
                    r#"{{"status":"success","data":{{"resultType":"vector","result":[{s}]}}}}"#
                )
                .as_bytes(),
            )
        };
        assert!(project(&sample.replace("app-a", "app-b")).is_none());
        assert!(project(&format!("{sample},{sample}")).is_none());
        let bytes = project(sample).unwrap();
        assert!(batch.reply(true, &bytes).is_none());
        let mut rows = batch.reply(false, &bytes).unwrap();
        let row = rows.get_mut("a").unwrap();
        assert_eq!(row.state(), "running");
        row.healthy = Some(false);
        assert_eq!(row.state(), "attention");
        row.container_up = Some(false);
        assert_eq!(row.state(), "stopped");
        row.container_up = None;
        assert_eq!(row.state(), "unknown");
    }
}
