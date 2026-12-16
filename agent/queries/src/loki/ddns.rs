//! The network tab receives only timings, counts and parsed IPv4 changes.
//! Unit names, selectors and arbitrary journal lines stay in the reader.
use super::{count, rows, Daily, BODY, DAY, LIMIT};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, net::Ipv4Addr};

pub const MAGIC: &[u8; 8] = b"LOGDDNS\n";
#[derive(Clone, Copy)]
pub struct Query(Daily);
#[derive(Clone, Copy)]
pub enum Read {
    Day,
    Week,
    Month,
    Changes,
    LastRun,
}
const CHANGE: &str = "IPv4 address set to ";
const RUN: &str = "Finished Dynamic DNS Client";
const MONTH: u64 = 30 * DAY;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Report {
    pub failures: [u64; 3],
    pub last: Option<u64>,
    pub changes: Vec<(u64, Ipv4Addr)>,
}
impl Query {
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
        let days = match read {
            Read::Day => 1,
            Read::Week => 7,
            Read::Month => 30,
            Read::Changes | Read::LastRun => {
                let (selector, limit, span) = match read {
                    Read::Changes => (
                        r#"{unit="ddclient.service"} |= "IPv4 address set to""#,
                        40,
                        MONTH,
                    ),
                    _ => (
                        r#"{unit="init.scope"} |= "Finished Dynamic DNS Client""#,
                        1,
                        7200,
                    ),
                };
                return format!("/loki/api/v1/query_range?query={}&start={}000000000&end={t}000000000&limit={limit}&direction=backward",crate::encode(selector),t.saturating_sub(span));
            }
        };
        let query = format!(
            r#"sum(count_over_time({{unit="ddclient.service"}} |= "unable to determine IP address" [{days}d]))"#
        );
        format!(
            "/loki/api/v1/query?query={}&time={t}000000000",
            crate::encode(&query)
        )
    }
    fn failures(self, bytes: &[u8]) -> Option<u64> {
        let Some(r) = rows(bytes, "vector", 1)?.pop() else {
            return Some(0);
        };
        let (at, s) = r.value?;
        if !r.metric.is_empty() || at != self.0.as_of() || r.values.is_some() {
            return None;
        }
        count(&s)
    }
    pub fn project(self, counts: [&[u8]; 3], addresses: &[u8], run: &[u8]) -> Option<Vec<u8>> {
        let t = self.0.as_of();
        let [day, week, month] = counts.map(|b| self.failures(b));
        let last = entries(run, t, "init.scope", 7200, 1, |line| {
            line.contains(RUN).then_some(())
        })?
        .first()
        .map(|v| v.0);
        let changes = entries(addresses, t, "ddclient.service", MONTH, 40, |line| {
            let (_, addr) = line.split_once(CHANGE)?;
            addr.split_whitespace().next()?.parse::<Ipv4Addr>().ok()
        })?;
        let report = Report {
            failures: [day?, week?, month?],
            last,
            changes,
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
        let t = at.checked_mul(1000)?;
        let [d, w, m] = r.failures;
        if at != self.0.as_of()
            || d > w
            || w > m
            || m > 9_007_199_254_740_991
            || r.changes.len() > 40
            || r.last
                .is_some_and(|v| !(t.saturating_sub(7200000)..=t).contains(&v))
            || r.changes
                .iter()
                .any(|(v, _)| !(t.saturating_sub(MONTH * 1000)..=t).contains(v))
            || r.changes.windows(2).any(|pair| pair[0].0 <= pair[1].0)
        {
            return None;
        }
        Some(r)
    }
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
    result: Vec<Stream>,
}
#[derive(Deserialize)]
struct Stream {
    stream: BTreeMap<String, String>,
    values: Vec<(String, String)>,
}
fn entries<T>(
    bytes: &[u8],
    t: u64,
    unit: &str,
    span: u64,
    limit: usize,
    parse: impl Fn(&str) -> Option<T>,
) -> Option<Vec<(u64, T)>> {
    if bytes.len() > BODY {
        return None;
    }
    let r: Response = serde_json::from_slice(bytes).ok()?;
    if r.status != "success"
        || !r.warnings.is_empty()
        || r.data.kind != "streams"
        || r.data.result.len() > limit
    {
        return None;
    }
    let mut out = vec![];
    for s in r.data.result {
        if s.stream.get("unit")? != unit || s.values.is_empty() {
            return None;
        }
        for (stamp, line) in s.values {
            if out.len() >= limit || !stamp.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            let ns = stamp.parse::<u64>().ok()?;
            if !(t.saturating_sub(span).checked_mul(1_000_000_000)?
                ..=t.checked_mul(1_000_000_000)?)
                .contains(&ns)
            {
                return None;
            }
            out.push((ns / 1_000_000, parse(&line)?));
        }
    }
    out.sort_by_key(|row| std::cmp::Reverse(row.0));
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn exact_windows_and_no_raw_lines() {
        let t = 1800000000;
        let q = Query::new(Daily::now(t).unwrap());
        let scalar = br#"{"status":"success","data":{"resultType":"vector","result":[]}}"#;
        let streams = |unit: &str, stamp: &str, text: &str| {
            serde_json::to_vec(&json!({"status":"success","data":{"resultType":"streams","result":[{"stream":{"unit":unit},"values":[[stamp,text]]}]}})).unwrap()
        };
        let now = "1799999999999123456";
        let line = "private history IPv4 address set to 192.0.2.3";
        let run = streams("init.scope", now, RUN);
        let result = q
            .project([scalar; 3], &streams("ddclient.service", now, line), &run)
            .unwrap();
        assert!(!std::str::from_utf8(&result).unwrap().contains("private"));
        let r = q.parse(&result).unwrap();
        assert_eq!(r.failures, [0; 3]);
        assert_eq!(r.last, Some(1799999999999));
        assert_eq!(r.changes[0].1, Ipv4Addr::new(192, 0, 2, 3));
        for (unit, stamp, message) in [
            ("other", now, line),
            ("ddclient.service", "0", line),
            ("ddclient.service", now, "IPv4 address set to 1234.5.6.7"),
        ] {
            assert!(q
                .project([scalar; 3], &streams(unit, stamp, message), &run)
                .is_none());
        }
        assert!(Query::decode(q.encode(), t + 31).is_none());
        assert!(super::super::Logs::decode(q.encode(), t).is_none());
    }
}
