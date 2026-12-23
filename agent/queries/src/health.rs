//! How one service was: thirty days of whether it answered, and the last day
//! of how fast, how often and with how much. A service is its probe and its
//! containers, both checked names: no expression crosses the socket.
use super::{prom::number, scope::Name, Daily, DAY};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const DAYS: &[u8; 8] = b"SVC:30D\n";
pub const HOURS: &[u8; 8] = b"SVC:24H\n";
pub const SIZE: usize = 480;
pub const LIMIT: usize = 32 * 1024;
const COUNT: u64 = 30;
const STEP: u64 = 900;

/// Each line's values, oldest first. A moment nothing was measured is null.
pub type Lines = BTreeMap<String, Vec<Option<f64>>>;

#[derive(Clone, Debug, PartialEq)]
pub struct Health {
    /// The end of today where the reader of the page lives.
    pub day_end: u64,
    pub probe: Option<Name>,
    pub containers: Vec<Name>,
    pub time: Daily,
}

#[derive(Serialize, Deserialize, PartialEq, Debug)]
#[serde(deny_unknown_fields)]
struct Sent(Lines);

impl Health {
    pub fn new(
        time: Daily,
        day_end: u64,
        probe: Option<&str>,
        containers: &[String],
    ) -> Option<Self> {
        let probe = match probe {
            Some(p) => Some(Name::parse(p)?),
            None => None,
        };
        let containers = containers
            .iter()
            .map(|c| Name::parse(c))
            .collect::<Option<Vec<_>>>()?;
        let q = Self {
            day_end,
            probe,
            containers,
            time,
        };
        let now = time.as_of();
        ((now..=now + DAY + 3600).contains(&day_end) && q.text().len() <= SIZE).then_some(q)
    }
    fn text(&self) -> String {
        format!(
            "{}/{}/{}",
            self.day_end,
            self.probe.as_ref().map_or("", Name::label),
            self.pattern()
        )
    }
    fn pattern(&self) -> String {
        self.containers
            .iter()
            .map(Name::label)
            .collect::<Vec<_>>()
            .join("|")
    }
    pub fn frame(&self, days: bool) -> [u8; 16 + SIZE] {
        let mut frame = [0; 16 + SIZE];
        frame[..16].copy_from_slice(&super::frame(
            if days { DAYS } else { HOURS },
            self.time.as_of(),
        ));
        let text = self.text();
        frame[16..16 + text.len()].copy_from_slice(text.as_bytes());
        frame
    }
    pub fn decode(header: [u8; 16], bytes: &[u8; SIZE], now: u64) -> Option<(Self, bool)> {
        let days = &header[..8] == DAYS;
        let time = Daily(super::decode(if days { DAYS } else { HOURS }, header, now)?);
        let text = std::str::from_utf8(bytes).ok()?.trim_end_matches('\0');
        let mut parts = text.splitn(3, '/');
        let day_end = parts.next()?.parse().ok()?;
        let probe = parts.next().filter(|p| !p.is_empty());
        let containers: Vec<String> = parts
            .next()?
            .split('|')
            .filter(|c| !c.is_empty())
            .map(str::to_owned)
            .collect();
        let q = Self::new(time, day_end, probe, &containers)?;
        (q.text() == text).then_some((q, days))
    }
    fn range(&self, days: bool) -> (u64, u64, u64) {
        if days {
            (self.day_end - (COUNT - 1) * DAY, self.day_end, DAY)
        } else {
            let end = self.time.as_of() / STEP * STEP;
            (end - DAY, end, STEP)
        }
    }
    pub fn path(&self, days: bool) -> Option<String> {
        let mut queries: Vec<(&str, String)> = vec![];
        if let Some(p) = &self.probe {
            let p = p.label();
            if days {
                queries.push((
                    "up",
                    format!(r#"max(avg_over_time(gatus_results_endpoint_success{{key="web-apps_{p}"}}[1d]))"#),
                ));
            } else {
                queries.push((
                    "answers",
                    format!(r#"1000 * max(avg_over_time(gatus_results_duration_seconds{{key="web-apps_{p}"}}[15m]))"#),
                ));
                queries.push((
                    "requests",
                    format!(r#"60 * sum(rate(traefik_service_requests_total{{service=~"{p}(-cf)?-svc@file"}}[15m]))"#),
                ));
            }
        }
        if !days && !self.containers.is_empty() {
            let names = self.pattern();
            queries.push((
                "memory",
                format!(r#"sum(container_memory_usage_bytes{{name=~"{names}"}})"#),
            ));
            queries.push((
                "cpu",
                format!(r#"100 * sum(rate(container_cpu_usage_seconds_total{{name=~"{names}"}}[15m])) / scalar(count(count by (cpu) (node_cpu_seconds_total)))"#),
            ));
        }
        if queries.is_empty() {
            return None;
        }
        let queries: Vec<(&str, &str)> = queries.iter().map(|(k, q)| (*k, q.as_str())).collect();
        let query = super::encoded_group(&queries, None, None, |_| None)?;
        let (start, end, step) = self.range(days);
        Some(format!(
            "/api/v1/query_range?query={query}&start={start}&end={end}&step={step}"
        ))
    }
    fn count(&self, days: bool) -> usize {
        let (start, end, step) = self.range(days);
        ((end - start) / step + 1) as usize
    }
    pub fn project(&self, days: bool, body: &[u8]) -> Option<Vec<u8>> {
        let (start, end, step) = self.range(days);
        let mut lines = Lines::new();
        for series in super::prom::rows(body, "matrix", 4, super::summary::MAX_RESPONSE)? {
            let mut line = vec![None; self.count(days)];
            for (at, v) in series.values? {
                if at < start || at > end || !(at - start).is_multiple_of(step) {
                    return None;
                }
                line[((at - start) / step) as usize] = number(&v)?;
            }
            let key = series.metric.get("projection")?.clone();
            if lines.insert(key, line).is_some() {
                return None;
            }
        }
        let body = serde_json::to_vec(&Sent(lines)).ok()?;
        (body.len() <= LIMIT).then_some(body)
    }
    pub fn reply(&self, days: bool, bytes: &[u8]) -> Option<Lines> {
        if bytes.len() > LIMIT {
            return None;
        }
        let Sent(lines) = serde_json::from_slice(bytes).ok()?;
        let known: &[&str] = if days {
            &["up"]
        } else {
            &["answers", "requests", "memory", "cpu"]
        };
        lines
            .iter()
            .all(|(k, l)| {
                known.contains(&k.as_str())
                    && l.len() == self.count(days)
                    && l.iter().flatten().all(|v| v.is_finite() && *v >= 0.)
            })
            .then_some(lines)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const NOW: u64 = 1_800_000_000;

    fn asked() -> Health {
        let time = Daily::now(NOW).unwrap();
        Health::new(
            time,
            NOW + 100,
            Some("films"),
            &["films".into(), "films-db".into()],
        )
        .unwrap()
    }

    #[test]
    fn only_checked_names_cross() {
        let q = asked();
        for days in [true, false] {
            let f = q.frame(days);
            let head = f[..16].try_into().unwrap();
            let rest = f[16..].try_into().unwrap();
            assert_eq!(Health::decode(head, &rest, NOW), Some((q.clone(), days)));
        }
        let time = Daily::now(NOW).unwrap();
        for bad in ["a\"}", "a|b", "a/b", ".*"] {
            assert!(Health::new(time, NOW, Some(bad), &[]).is_none());
            assert!(Health::new(time, NOW, None, &[bad.into()]).is_none());
        }
        assert!(Health::new(time, NOW - 1, None, &[]).is_none());
        assert!(q.path(true).unwrap().contains("films"));
        assert!(Health::new(time, NOW, None, &[])
            .unwrap()
            .path(true)
            .is_none());
    }

    #[test]
    fn a_day_nothing_was_measured_stays_empty() {
        let q = asked();
        let body = format!(
            r#"{{"status":"success","data":{{"resultType":"matrix","result":[{{"metric":{{"projection":"up"}},"values":[[{},"0.5"],[{},"1"]]}}]}}}}"#,
            q.day_end - DAY,
            q.day_end
        );
        let lines = q
            .reply(true, &q.project(true, body.as_bytes()).unwrap())
            .unwrap();
        assert_eq!(lines["up"].len(), 30);
        assert_eq!(lines["up"][27..], [None, Some(0.5), Some(1.)]);
        assert!(q.reply(false, br#"{"up":[]}"#).is_none());
    }
}
