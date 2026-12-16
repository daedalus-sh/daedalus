//! Exact, authorized app scopes. Names cannot carry LogQL syntax.
use super::{count, entries, rows, Daily};
use crate::scope::Name;
use serde::{Deserialize, Serialize};
const HOUR: u64 = 3600;
const COUNT: &[u8; 8] = b"APP:VOL\n";
const EVENTS: &[u8; 8] = b"APP:DEP\n";
pub const LIMIT: usize = 192 * 1024;
#[derive(Clone, Copy)]
pub struct Query {
    name: Name,
    time: Daily,
    events: bool,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Report {
    Volume(u64),
    Activity(Vec<(u64, String)>),
}
fn safe(s: &str) -> String {
    daedalus_redact::redact(s)
        .chars()
        .filter(|c| !c.is_control())
        .take(768)
        .collect()
}
impl Query {
    pub fn new(name: Name, time: Daily, events: bool) -> Self {
        Self { name, time, events }
    }
    pub fn encode(self) -> [u8; 16 + crate::scope::SIZE] {
        self.name.frame(crate::frame(
            if self.events { EVENTS } else { COUNT },
            self.time.as_of(),
        ))
    }
    pub fn decode(frame: [u8; 16], now: u64, name: Name) -> Option<Self> {
        let events = frame.starts_with(EVENTS);
        let time = Daily(crate::decode(
            if events { EVENTS } else { COUNT },
            frame,
            now,
        )?);
        Some(Self::new(name, time, events))
    }
    fn unit(self) -> String {
        format!("app-{}-deploy.service", self.name.label())
    }
    pub fn path(self) -> String {
        let t = self.time.as_of();
        if self.events {
            let q = crate::encode(&format!(r#"{{unit="{}"}}"#, self.unit()));
            format!("/loki/api/v1/query_range?query={q}&start={}000000000&end={t}000000000&limit=60&direction=backward",t-6*HOUR)
        } else {
            let q = crate::encode(&format!(
                r#"sum(count_over_time({{service_name="{}"}}[1h]))"#,
                self.name.label()
            ));
            format!("/loki/api/v1/query?query={q}&time={t}000000000")
        }
    }
    pub fn project(self, body: &[u8]) -> Option<Vec<u8>> {
        let t = self.time.as_of();
        let report = if self.events {
            let mut lines = entries(body, t, ("unit", &self.unit()), 6 * HOUR, 60, |line| {
                Some(safe(line))
            })?;
            lines.sort_by_key(|r| r.0);
            Report::Activity(lines)
        } else {
            let n = match rows(body, "vector", 1)?.pop() {
                None => 0,
                Some(r) => {
                    let (at, v) = r.value?;
                    if at != t || !r.metric.is_empty() || r.values.is_some() {
                        return None;
                    }
                    count(&v)?
                }
            };
            Report::Volume(n)
        };
        let wire = serde_json::to_vec(&(t, self.name.label(), report)).ok()?;
        self.parse(&wire)?;
        Some(wire)
    }
    pub fn parse(self, wire: &[u8]) -> Option<Report> {
        if wire.len() > LIMIT {
            return None;
        }
        let (t, name, r): (u64, String, Report) = serde_json::from_slice(wire).ok()?;
        if t != self.time.as_of() || name != self.name.label() {
            return None;
        }
        let valid = match &r {
            Report::Activity(v) => {
                self.events
                    && v.len() <= 60
                    && v.windows(2).all(|p| p[0].0 <= p[1].0)
                    && v.iter().all(|(at, s)| {
                        ((t - 6 * HOUR) * 1000..=t * 1000).contains(at) && safe(s) == *s
                    })
            }
            Report::Volume(n) => !self.events && *n <= 9_007_199_254_740_991,
        };
        valid.then_some(r)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn app_and_view_are_bound_and_empty_is_zero() {
        let t = Daily::now(1800000000).unwrap();
        let name = Name::parse("alpha").unwrap();
        let q = Query::new(name, t, true);
        let other = Query::new(Name::parse("beta").unwrap(), t, true);
        let volume = Query::new(name, t, false);
        let input=br#"{"status":"success","data":{"resultType":"streams","result":[{"stream":{"unit":"app-alpha-deploy.service"},"values":[["1799999999000000000","Authorization: Bearer hidden"],["1799999998000000000","start"]]}]}}"#;
        let bytes = q.project(input).unwrap();
        assert!(!std::str::from_utf8(&bytes).unwrap().contains("hidden"));
        let Report::Activity(events) = q.parse(&bytes).unwrap() else {
            panic!()
        };
        assert_eq!(events[0].1, "start");
        assert!(
            other.project(input).is_none()
                && other.parse(&bytes).is_none()
                && volume.parse(&bytes).is_none()
        );
        let empty = volume
            .project(br#"{"status":"success","data":{"resultType":"vector","result":[]}}"#)
            .unwrap();
        assert!(matches!(volume.parse(&empty), Some(Report::Volume(0))));
        assert!(volume.project(b"{}").is_none());
    }
}
