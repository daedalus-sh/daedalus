//! Public traffic only. Bind the fixed app scope to a published route on the
//! reader and recheck that same route against the registry on the controller.
use super::{count, rows, stream::labelled, Daily};
use crate::scope::Name;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
pub const BODY: usize = 16 * 1024 * 1024;
pub const LIMIT: usize = 192 * 1024;
const MAX: usize = 5000;
const WINDOWS: [(&[u8; 8], &str, u64, u64); 3] = [
    (b"APP:24H\n", "24h", 86400, 900),
    (b"APP:07D\n", "7d", 604800, 7200),
    (b"APP:30D\n", "30d", 2592000, 21600),
];
#[derive(Clone, Copy)]
pub struct Query {
    name: Name,
    time: Daily,
    index: usize,
}
pub struct Bound {
    q: Query,
    host: String,
}
#[derive(Clone, Copy)]
pub enum Read {
    Sample,
    Total,
    Rejected,
}
impl Query {
    pub fn new(name: Name, time: Daily, window: &str) -> Option<Self> {
        let index = WINDOWS.iter().position(|w| w.1 == window)?;
        (time.as_of() >= WINDOWS[index].2).then_some(Self { name, time, index })
    }
    pub fn encode(self) -> [u8; 16 + crate::scope::SIZE] {
        self.name
            .frame(crate::frame(WINDOWS[self.index].0, self.time.as_of()))
    }
    pub fn matches(frame: &[u8; 16]) -> bool {
        WINDOWS.iter().any(|w| frame.starts_with(w.0))
    }
    pub fn decode(frame: [u8; 16], now: u64, name: Name) -> Option<Self> {
        let w = WINDOWS.iter().find(|w| frame.starts_with(w.0))?;
        Self::new(name, Daily(crate::decode(w.0, frame, now)?), w.1)
    }
    pub fn bind(self, hosts: &str) -> Option<Bound> {
        let mut map: BTreeMap<String, String> = serde_json::from_str(hosts).ok()?;
        let host = map.remove(self.name.label())?;
        if host.len() > 253
            || !host.contains('.')
            || !host.split('.').all(|s| {
                !s.is_empty()
                    && s.len() <= 63
                    && !s.starts_with('-')
                    && !s.ends_with('-')
                    && s.bytes()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
            })
        {
            return None;
        }
        Some(Bound { q: self, host })
    }
    pub fn parse(self, wire: &[u8], host: &str) -> Option<Report> {
        if wire.len() > LIMIT {
            return None;
        }
        let (t, n, h, r): (u64, String, String, Report) = serde_json::from_slice(wire).ok()?;
        let (_, window, span, step) = WINDOWS[self.index];
        if t != self.time.as_of()
            || n != self.name.label()
            || h != host
            || r.window != window
            || !r.available
            || r.series.len() != (span / step) as usize
            || r.sampled > MAX
            || r.truncated != (r.sampled == MAX)
            || r.sampled != r.total.min(MAX as u64) as usize
            || r.rejected > r.total
            || r.series.iter().try_fold(0usize, |a, b| a.checked_add(*b))? != r.sampled
            || r.by_country.len() > 25
            || r.by_client.len() > 15
            || r.by_path.len() > 15
            || r.by_agent.len() > 10
            || r.clients > r.sampled
            || r.countries != r.geo.len()
            || r.countries > r.sampled
            || r.recent_rejects.len() > 25
            || r.recent_rejects.len() as u64 > r.rejected
            || r.recent_rejects
                .iter()
                .any(|e| e.ms / 1000 < t - span || e.ms > t * 1000 || !e.bad() || !e.safe())
        {
            return None;
        }
        Some(r)
    }
}
impl Bound {
    pub fn path(&self, read: Read) -> String {
        let (_, w, span, _) = WINDOWS[self.q.index];
        let t = self.q.time.as_of();
        let filter = format!(
            r#"{{container="traefik"}} |= `cfweb` | json entryPointName="entryPointName", RequestHost="RequestHost", DownstreamStatus="DownstreamStatus" | entryPointName = `cfweb` | RequestHost = `{}` | __error__="" "#,
            self.host
        );
        if matches!(read, Read::Sample) {
            let q = crate::encode(&format!("{filter}| keep container"));
            return format!("/loki/api/v1/query_range?query={q}&start={}000000000&end={t}000000000&limit={MAX}&direction=backward",t-span);
        }
        let bad = if matches!(read, Read::Rejected) {
            "| DownstreamStatus =~ `[45]..` "
        } else {
            ""
        };
        let q = crate::encode(&format!("sum(count_over_time({filter}{bad}[{w}]))"));
        format!("/loki/api/v1/query?query={q}&time={t}000000000")
    }
    pub fn sample(&self, body: &[u8]) -> Option<Report> {
        let (_, window, span, step) = WINDOWS[self.q.index];
        let t = self.q.time.as_of();
        let records = labelled(body, t, span, MAX, BODY, |labels, line| {
            if labels.get("container")? != "traefik" {
                return None;
            }
            Entry::read(line, &self.host)
        })?;
        Some(aggregate(
            records,
            window,
            (t - span) * 1000,
            step * 1000,
            (span / step) as usize,
        ))
    }
    fn scalar(&self, body: &[u8]) -> Option<u64> {
        let Some(row) = rows(body, "vector", 1)?.pop() else {
            return Some(0);
        };
        let (at, v) = row.value?;
        if at != self.q.time.as_of() || !row.metric.is_empty() || row.values.is_some() {
            return None;
        }
        count(&v)
    }
    pub fn project(&self, mut r: Report, counts: Option<(&[u8], &[u8])>) -> Option<Vec<u8>> {
        if r.truncated {
            let (total, bad) = counts?;
            let total = self.scalar(total)?;
            let bad = self.scalar(bad)?;
            if bad < r.rejected || total.checked_sub(bad)? < r.total - r.rejected {
                return None;
            }
            r.total = total;
            r.rejected = bad;
        }
        let wire =
            serde_json::to_vec(&(self.q.time.as_of(), self.q.name.label(), &self.host, r)).ok()?;
        self.q.parse(&wire, &self.host)?;
        Some(wire)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Report {
    available: bool,
    window: String,
    total: u64,
    rejected: u64,
    clients: usize,
    countries: usize,
    pub truncated: bool,
    sampled: usize,
    series: Vec<usize>,
    by_country: Vec<Country>,
    geo: Vec<Geo>,
    by_client: Vec<Client>,
    by_path: Vec<Path>,
    by_agent: Vec<Agent>,
    pub recent_rejects: Vec<Entry>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Country {
    code: String,
    name: String,
    flag: String,
    count: usize,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Geo {
    code: String,
    count: usize,
    /// Different addresses.
    clients: usize,
    rejected: usize,
    /// The newest one.
    ms: u64,
    /// What was asked for most.
    path: String,
}
/// One country's requests, while they are counted.
#[derive(Default)]
struct From {
    count: usize,
    rejected: usize,
    ms: u64,
    clients: BTreeSet<String>,
    paths: BTreeMap<String, usize>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Client {
    ip: String,
    code: String,
    flag: String,
    count: usize,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Path {
    path: String,
    status: String,
    count: usize,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Agent {
    key: String,
    count: usize,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub ms: u64,
    status: String,
    method: String,
    path: String,
    ip: String,
    code: String,
    flag: String,
    agent: String,
}
fn clean(v: &str) -> String {
    daedalus_redact::redact(v)
        .chars()
        .filter(|c| !c.is_control())
        .take(384)
        .collect()
}
fn flag(code: &str) -> String {
    if code == "XX" || code.len() != 2 || !code.bytes().all(|b| b.is_ascii_uppercase()) {
        return String::new();
    }
    code.bytes()
        .filter_map(|b| char::from_u32(0x1f1e6 + u32::from(b - b'A')))
        .collect()
}
impl Entry {
    fn read(line: &str, host: &str) -> Option<Self> {
        let v: serde_json::Value = serde_json::from_str(line).ok()?;
        if v["RequestHost"] != host || v["entryPointName"] != "cfweb" {
            return None;
        }
        let field = |k: &str| v[k].as_str().unwrap_or_default();
        let code = field("request_Cf-Ipcountry").to_string();
        let status = v["DownstreamStatus"]
            .as_u64()
            .map(|n| n.to_string())
            .unwrap_or_else(|| field("DownstreamStatus").to_string());
        let path = field("RequestPath").split(['?', '#']).next()?;
        let entry = Self {
            ms: 0,
            status,
            method: clean(field("RequestMethod")),
            path: clean(if path.is_empty() { "/" } else { path }),
            ip: field("request_Cf-Connecting-Ip").to_string(),
            flag: flag(&code),
            code,
            agent: clean(field("request_User-Agent")),
        };
        entry.safe().then_some(entry)
    }
    fn bad(&self) -> bool {
        self.status.starts_with(['4', '5'])
    }
    fn safe(&self) -> bool {
        (self.ip.is_empty() || self.ip.parse::<std::net::IpAddr>().is_ok())
            && (self.code.is_empty()
                || self.code == "T1"
                || (self.code.len() == 2 && self.code.bytes().all(|b| b.is_ascii_uppercase())))
            && self.flag == flag(&self.code)
            && self
                .status
                .parse::<u16>()
                .is_ok_and(|s| s == 0 || (100..=599).contains(&s))
            && self.status.len() <= 3
            && !self.path.contains(['?', '#'])
            && [&self.method, &self.path, &self.agent]
                .iter()
                .all(|s| s.chars().count() <= 384 && !s.chars().any(char::is_control))
    }
}
fn top<T>(mut v: Vec<T>, k: usize, count: impl Fn(&T) -> usize) -> Vec<T> {
    v.sort_by_key(|x| std::cmp::Reverse(count(x)));
    v.truncate(k);
    v
}
fn aggregate(
    records: Vec<(u64, Entry)>,
    window: &str,
    start: u64,
    step: u64,
    buckets: usize,
) -> Report {
    let sampled = records.len();
    let mut series = vec![0; buckets];
    let mut countries = BTreeMap::<String, From>::new();
    let mut clients = BTreeMap::new();
    let mut paths = BTreeMap::new();
    let mut agents = BTreeMap::new();
    let mut recent_rejects = vec![];
    let mut rejected = 0;
    for (ms, mut e) in records {
        series[(((ms - start) / step) as usize).min(buckets - 1)] += 1;
        if !e.code.is_empty() {
            let from = countries.entry(e.code.clone()).or_default();
            from.count += 1;
            from.rejected += usize::from(e.bad());
            from.ms = from.ms.max(ms);
            from.clients.insert(e.ip.clone());
            *from.paths.entry(e.path.clone()).or_insert(0) += 1;
        }
        if !e.ip.is_empty() {
            clients.entry(e.ip.clone()).or_insert((e.code.clone(), 0)).1 += 1;
        }
        *paths.entry((e.path.clone(), e.status.clone())).or_insert(0) += 1;
        if !e.agent.is_empty() {
            *agents.entry(e.agent.clone()).or_insert(0) += 1;
        }
        if e.bad() {
            rejected += 1;
            if recent_rejects.len() < 25 {
                e.ms = ms;
                recent_rejects.push(e);
            }
        }
    }
    Report {
        available: true,
        window: window.into(),
        total: sampled as u64,
        rejected,
        clients: clients.len(),
        countries: countries.len(),
        truncated: sampled == MAX,
        sampled,
        series,
        geo: countries
            .iter()
            .map(|(code, from)| Geo {
                code: code.clone(),
                count: from.count,
                clients: from.clients.len(),
                rejected: from.rejected,
                ms: from.ms,
                path: from
                    .paths
                    .iter()
                    .max_by_key(|(_, &n)| n)
                    .map(|(p, _)| p.clone())
                    .unwrap_or_default(),
            })
            .collect(),
        by_country: top(
            countries
                .into_iter()
                .map(|(code, From { count, .. })| Country {
                    name: code.clone(),
                    flag: flag(&code),
                    code,
                    count,
                })
                .collect(),
            25,
            |c| c.count,
        ),
        by_client: top(
            clients
                .into_iter()
                .map(|(ip, (code, count))| Client {
                    ip,
                    flag: flag(&code),
                    code,
                    count,
                })
                .collect(),
            15,
            |c| c.count,
        ),
        by_path: top(
            paths
                .into_iter()
                .map(|((path, status), count)| Path {
                    path,
                    status,
                    count,
                })
                .collect(),
            15,
            |p| p.count,
        ),
        by_agent: top(
            agents
                .into_iter()
                .map(|(key, count)| Agent { key, count })
                .collect(),
            10,
            |a| a.count,
        ),
        recent_rejects,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    const T: u64 = 1_800_000_000;
    const HOST: &str = "demo.example.com";
    fn query(w: &str) -> Query {
        Query::new(Name::parse("demo").unwrap(), Daily::now(T).unwrap(), w).unwrap()
    }
    fn bound(w: &str) -> Bound {
        query(w).bind(r#"{"demo":"demo.example.com"}"#).unwrap()
    }
    fn sample(host: &str, point: &str) -> Vec<u8> {
        let line = json!({"entryPointName":point,"RequestHost":host,"RequestPath":"/index?key=never-disclose","DownstreamStatus":403,"request_Cf-Connecting-Ip":"192.0.2.1","request_Cf-Ipcountry":"DE","request_User-Agent":"Test","RequestMethod":"GET"});
        serde_json::to_vec(&json!({"status":"success","data":{"resultType":"streams","result":[{"stream":{"container":"traefik"},"values":[[format!("{T}000000000"),line.to_string()]]}]}})).unwrap()
    }
    #[test]
    fn scope_and_clock_are_closed() {
        let q = query("7d");
        assert!(q.bind("{}").is_none());
        assert!(q.bind(r#"{"demo":"x.example|bad"}"#).is_none());
        assert!(Query::new(q.name, q.time, "1y").is_none());
        let frame = q.encode()[..16].try_into().unwrap();
        assert!(Query::decode(frame, T + 31, q.name).is_none());
        assert!(Query::decode(frame, T, q.name).is_some());
        assert!(bound("7d").sample(&sample(HOST, "lan")).is_none());
        assert!(bound("7d")
            .sample(&sample("other.example.com", "cfweb"))
            .is_none());
    }
    #[test]
    fn report_scoped_and_bounded() {
        for (w, buckets) in [("24h", 96), ("7d", 84), ("30d", 120)] {
            let b = bound(w);
            let sample = b.sample(&sample(HOST, "cfweb")).unwrap();
            assert_eq!(sample.series.len(), buckets);
            assert_eq!(sample.series.last(), Some(&1));
            assert_eq!(sample.rejected, 1);
            assert_eq!(sample.by_country[0].flag, "🇩🇪");
            let from = &sample.geo[0];
            assert_eq!((from.clients, from.path.as_str()), (1, "/index"));
            assert_eq!(from.rejected, from.count);
            let wire = b.project(sample, None).unwrap();
            assert!(!String::from_utf8_lossy(&wire).contains("never-disclose"));
            assert!(b.q.parse(&wire, "other.example.com").is_none());
            assert!(query(if w == "24h" { "7d" } else { "24h" })
                .parse(&wire, HOST)
                .is_none());
        }
    }
    #[test]
    fn never_label_a_sample_as_the_total() {
        let b = bound("24h");
        let mut s = b.sample(&sample(HOST, "cfweb")).unwrap();
        s.truncated = true;
        s.sampled = MAX;
        s.total = MAX as u64;
        s.series[0] = MAX - 1;
        let scalar = |n| {
            serde_json::to_vec(&json!({"status":"success","data":{"resultType":"vector","result":[{"metric":{},"value":[T,format!("{n}")]}]}})).unwrap()
        };
        let copy = || serde_json::from_value(serde_json::to_value(&s).unwrap()).unwrap();
        assert!(b.project(copy(), None).is_none());
        assert!(b
            .project(copy(), Some((&scalar(4900), &scalar(5))))
            .is_none());
        let wire = b.project(s, Some((&scalar(5100), &scalar(8)))).unwrap();
        let exact = b.q.parse(&wire, HOST).unwrap();
        assert_eq!((exact.total, exact.rejected), (5100, 8));
    }
}
