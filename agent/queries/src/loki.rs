//! Only projected counts and events can leave the log reader.
pub mod access;
pub mod apps;
pub mod bridge;
pub mod ddns;
pub mod gaming;
pub mod media;
pub mod platform;
pub mod relay;
mod stream;
use crate::{
    prom::{Response, Series},
    Daily, DAY,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use stream::entries;

pub const MAGIC: &[u8; 8] = b"LOGSTAT\n";
pub const LIMIT: usize = 16 * 1024;
pub const BODY: usize = 96 * 1024;
#[derive(Clone, Copy)]
pub struct Logs(Daily);
#[derive(Clone, Copy)]
pub enum Read {
    Levels,
    History,
    Containers,
    Stacks,
}
#[derive(Serialize, Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct Bar {
    label: String,
    value: u64,
}
#[derive(Serialize, Deserialize, Debug)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Report {
    lines1h: u64,
    by_level: Vec<Bar>,
    volume_history: Vec<u64>,
    error_history: Vec<u64>,
    noisiest: Vec<Bar>,
    by_stack: Vec<Bar>,
    unregistered: u64,
}
fn count(text: &str) -> Option<u64> {
    let n = text.parse().ok()?;
    (n <= 9_007_199_254_740_991).then_some(n)
}
fn rows(bytes: &[u8], kind: &str, max: usize) -> Option<Vec<Series>> {
    if bytes.len() > BODY {
        return None;
    }
    let r: Response = serde_json::from_slice(bytes).ok()?;
    (r.status == "success"
        && r.warnings.is_empty()
        && r.data.kind == kind
        && r.data.result.len() <= max)
        .then_some(r.data.result)
}
fn label(row: &Series, key: &str) -> Option<String> {
    if row.metric.is_empty() && key == "container" {
        return Some("host units".into());
    }
    let s = row.metric.get(key)?;
    (row.metric.len() == 1 && !s.is_empty() && s.len() <= 128 && !s.chars().any(char::is_control))
        .then(|| s.clone())
}
fn bars(bytes: &[u8], key: &str, max: usize, at: u64) -> Option<Vec<Bar>> {
    let mut seen = BTreeSet::new();
    let mut out = vec![];
    for row in rows(bytes, "vector", max)? {
        let label = label(&row, key)?;
        let (t, v) = row.value?;
        if t != at || row.values.is_some() || !seen.insert(label.clone()) {
            return None;
        }
        out.push(Bar {
            label,
            value: count(&v)?,
        });
    }
    out.sort_by_key(|v| std::cmp::Reverse(v.value));
    Some(out)
}
impl Logs {
    pub fn new(time: Daily) -> Self {
        Self(time)
    }
    pub fn encode(self) -> [u8; 16] {
        crate::frame(MAGIC, self.0.as_of())
    }
    pub fn decode(frame: [u8; 16], now: u64) -> Option<Self> {
        Some(Self(Daily(crate::decode(MAGIC, frame, now)?)))
    }
    pub fn path(self, read: Read) -> String {
        let t = self.0.as_of();
        let query = crate::encode(match read {
            Read::Levels | Read::History => {
                r#"sum by (level) (count_over_time({level=~".+"}[1h]))"#
            }
            Read::Containers => {
                r#"topk(8, sum by (container) (count_over_time({level="error"}[24h])))"#
            }
            Read::Stacks => r#"sum by (stack) (count_over_time({stack=~".+"}[24h]))"#,
        });
        if matches!(read, Read::History) {
            format!("/loki/api/v1/query_range?query={query}&start={}000000000&end={t}000000000&step=3600",t-DAY)
        } else {
            format!("/loki/api/v1/query?query={query}&time={t}000000000")
        }
    }
    pub fn project(
        self,
        levels: &[u8],
        history: &[u8],
        containers: &[u8],
        stacks: &[u8],
    ) -> Option<Vec<u8>> {
        let t = self.0.as_of();
        let by_level = bars(levels, "level", 32, t)?;
        let noisiest = bars(containers, "container", 8, t)?;
        let mut by_stack = bars(stacks, "stack", 512, t)?;
        let unregistered = by_stack
            .iter()
            .find(|b| b.label == "adhoc")
            .map_or(0, |b| b.value);
        by_stack.truncate(10);
        let mut seen = BTreeSet::new();
        let mut volume = BTreeMap::<u64, u64>::new();
        let mut error_history = vec![];
        // Loki can align both ends outwards to the hourly step. Retain
        // sparse points, just as the two original sum queries do.
        for row in rows(history, "matrix", 32)? {
            let key = label(&row, "level")?;
            if row.value.is_some() || !seen.insert(key.clone()) {
                return None;
            }
            let values = row.values?;
            if values.len() > 26 {
                return None;
            }
            let mut prev = 0;
            for (at, v) in values {
                if at <= prev
                    || at < (t - DAY) / 3600 * 3600
                    || at > t.div_ceil(3600) * 3600
                    || !(at % 3600 == 0 || at % 3600 == t % 3600)
                {
                    return None;
                }
                prev = at;
                let n = count(&v)?;
                *volume.entry(at).or_default() += n;
                if key == "error" {
                    error_history.push(n)
                }
            }
        }
        if volume.len() > 26 {
            return None;
        }
        let report = Report {
            lines1h: by_level.iter().map(|v| v.value).sum(),
            by_level,
            volume_history: volume.into_values().collect(),
            error_history,
            noisiest,
            by_stack,
            unregistered,
        };
        let bytes = serde_json::to_vec(&(t, report)).ok()?;
        self.parse(&bytes)?;
        Some(bytes)
    }
    pub fn parse(self, bytes: &[u8]) -> Option<Report> {
        if bytes.len() > LIMIT {
            return None;
        }
        let (at, r): (u64, Report) = serde_json::from_slice(bytes).ok()?;
        if at != self.0.as_of()
            || r.volume_history.len() > 26
            || r.error_history.len() > r.volume_history.len()
        {
            return None;
        }
        for (bars, max) in [(&r.by_level, 32), (&r.by_stack, 10), (&r.noisiest, 8)] {
            let mut seen = BTreeSet::new();
            if bars.len() > max
                || bars.iter().any(|b| {
                    b.label.is_empty()
                        || b.label.len() > 128
                        || b.label.chars().any(char::is_control)
                        || !seen.insert(&b.label)
                        || b.value > 9_007_199_254_740_991
                })
            {
                return None;
            }
        }
        (r.lines1h == r.by_level.iter().map(|v| v.value).sum::<u64>()
            && r.volume_history
                .iter()
                .chain(&r.error_history)
                .chain([&r.unregistered, &r.lines1h])
                .all(|&v| v <= 9_007_199_254_740_991))
        .then_some(r)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn body(kind: &str, rows: serde_json::Value) -> Vec<u8> {
        serde_json::to_vec(&json!({"status":"success","data":{"resultType":kind,"result":rows}}))
            .unwrap()
    }
    #[test]
    fn fixed_window_and_sparse_buckets() {
        let t = 1_800_000_012;
        let q = Logs::new(Daily::now(t).unwrap());
        assert!(Logs::decode(q.encode(), t + 31).is_none());
        assert!(Logs::decode(Daily::now(t).unwrap().encode(), t).is_none());
        assert!(q.path(Read::History).ends_with("&step=3600"));
        let levels = body(
            "vector",
            json!([{"metric":{"level":"info"},"value":[t,"2"]}]),
        );
        let h = body(
            "matrix",
            json!([{"metric":{"level":"error"},"values":[[t-12,"2"]]},
            {"metric":{"level":"info"},"values":[[t-3612,"4"],[t-12,"1"]]}]),
        );
        let c = body("vector", json!([{"metric":{},"value":[t,"3"]}]));
        let s = body(
            "vector",
            json!([{"metric":{"stack":"adhoc"},"value":[t,"3"]}]),
        );
        let b = q.project(&levels, &h, &c, &s).unwrap();
        let r = q.parse(&b).unwrap();
        assert_eq!((r.lines1h, r.unregistered), (2, 3));
        assert_eq!(r.volume_history, [4, 3]);
        assert_eq!(r.error_history, [2]);
        assert_eq!(r.noisiest[0].label, "host units");
        assert!(Logs::new(Daily::now(t + 1).unwrap()).parse(&b).is_none());
        for bad in [&c, &s, &h] {
            assert!(q.project(bad, &h, &c, &s).is_none())
        }
    }
    #[test]
    fn empty_is_distinct_from_malformed() {
        let t = 1_800_000_000u64;
        let q = Logs::new(Daily::now(t).unwrap());
        let v = body("vector", json!([]));
        let h = body("matrix", json!([]));
        let ok = q.project(&v, &h, &v, &v).unwrap();
        assert_eq!(q.parse(&ok).unwrap().lines1h, 0);
        for rows in [
            json!([{"metric":{"level":"info"},"value":[t,"NaN"]}]),
            json!([{"metric":{"level":"info","raw":"line"},"value":[t,"4"]}]),
            json!([{"metric":{"level":"info"},"value":[t-1,"2"]}]),
            json!([{"metric":{"level":"info"},"value":[t,"1"]},{"metric":{"level":"info"},"value":[t,"1"]}]),
        ] {
            assert!(q.project(&body("vector", rows), &h, &v, &v).is_none());
        }
        assert!(q.project(&vec![0; BODY + 1], &h, &v, &v).is_none());
    }
}
