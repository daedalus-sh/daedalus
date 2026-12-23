//! What went wrong in the last month: when an address did not answer, and
//! how much of each day each one did. Computers are not in it: one that is
//! asleep is not broken.
use super::Daily;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const DAY: u64 = 86400;
pub const DAYS: u64 = 30;
/// An address is away once no check of this many seconds was answered.
pub const STEP: u64 = 300;
pub const LIMIT: usize = 256 * 1024;
pub const BODY: usize = 2 * 1024 * 1024;
const NAMES: usize = 512;
/// More than this is an outage of the monitoring, not a list to read.
const MOST: usize = 500;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Read {
    Outages,
    Days,
}
#[derive(Clone, Copy, Debug)]
pub struct Query(pub Read, Daily);

/// From when to when, in seconds since 1970.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Outage {
    pub name: String,
    pub from: u64,
    pub to: u64,
}
/// Each address's days, the oldest first: the share of checks answered,
/// null for a day it was not watched.
pub type Days = BTreeMap<String, Vec<Option<f64>>>;

impl Query {
    pub fn new(read: Read, end: Daily) -> Self {
        Self(read, end)
    }
    fn tag(read: Read) -> &'static [u8; 8] {
        match read {
            Read::Outages => b"BROKE30\n",
            Read::Days => b"UPDAYS1\n",
        }
    }
    pub fn encode(self) -> [u8; 16] {
        super::frame(Self::tag(self.0), self.1.as_of())
    }
    pub fn decode(frame: [u8; 16], now: u64) -> Option<Self> {
        [Read::Outages, Read::Days].into_iter().find_map(|read| {
            super::decode(Self::tag(read), frame, now).map(|end| Self(read, Daily(end)))
        })
    }
    /// The last step of the answer. Outages are looked for at the same moments
    /// whenever one asks: counted from now, a short one came and went with the
    /// second of the question.
    fn end(self) -> u64 {
        match self.0 {
            Read::Outages => self.1.as_of() / STEP * STEP,
            Read::Days => self.1.as_of(),
        }
    }
    /// The first step of the answer.
    fn start(self) -> u64 {
        match self.0 {
            Read::Outages => self.end().saturating_sub(DAYS * DAY),
            Read::Days => self.end().saturating_sub((DAYS - 1) * DAY),
        }
    }
    pub fn path(self) -> String {
        let (query, step) = match self.0 {
            Read::Outages => (
                r#"max by (name) (max_over_time(gatus_results_endpoint_success{group!="machines"}[5m])) == 0"#,
                STEP,
            ),
            Read::Days => (
                r#"max by (name) (avg_over_time(gatus_results_endpoint_success{group!="machines"}[1d]))"#,
                DAY,
            ),
        };
        format!(
            "/api/v1/query_range?query={}&start={}&end={}&step={step}",
            crate::encode(query),
            self.start(),
            self.end()
        )
    }
    pub fn project(self, body: &[u8]) -> Option<Vec<u8>> {
        let mut outages = vec![];
        let mut days = Days::new();
        for row in crate::prom::rows(body, "matrix", NAMES, BODY)? {
            let name = row.metric.get("name")?.clone();
            if name.len() > 128 || name.chars().any(char::is_control) {
                return None;
            }
            let values = row.values?;
            match self.0 {
                Read::Outages => {
                    for (at, _) in values {
                        // The step looks back: it began one step before.
                        let from = at.saturating_sub(STEP);
                        match outages.last_mut() {
                            Some(Outage { name: n, to, .. }) if *n == name && *to == from => {
                                *to = at;
                            }
                            _ => outages.push(Outage {
                                name: name.clone(),
                                from,
                                to: at,
                            }),
                        }
                    }
                }
                Read::Days => {
                    let mut line = vec![None; DAYS as usize];
                    for (at, raw) in values {
                        let i = at.checked_sub(self.start())? / DAY;
                        *line.get_mut(i as usize)? = crate::prom::number(&raw)?;
                    }
                    days.insert(name, line);
                }
            }
        }
        outages.sort_by_key(|o| std::cmp::Reverse(o.from));
        outages.truncate(MOST);
        match self.0 {
            Read::Outages => serde_json::to_vec(&outages),
            Read::Days => serde_json::to_vec(&days),
        }
        .ok()
        .filter(|v| v.len() <= LIMIT)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    const NOW: u64 = 1_800_000_000;

    fn body(rows: serde_json::Value) -> Vec<u8> {
        serde_json::to_vec(
            &json!({"status":"success","data":{"resultType":"matrix","result":rows}}),
        )
        .unwrap()
    }

    #[test]
    fn steps_that_follow_each_other_are_one_outage() {
        let q = Query::new(Read::Outages, Daily::now(NOW).unwrap());
        assert_eq!(Query::decode(q.encode(), NOW).unwrap().0, Read::Outages);
        assert!(q.path().contains("step=300"));
        let at = |n: u64| (NOW - n * STEP, "0");
        let out = q
            .project(&body(json!([
                {"metric":{"name":"notes"},"values":[at(9), at(8), at(2)]},
                {"metric":{"name":"photos"},"values":[at(1)]},
            ])))
            .unwrap();
        let out: Vec<Outage> = serde_json::from_slice(&out).unwrap();
        let said: Vec<_> = out
            .iter()
            .map(|o| (o.name.as_str(), o.from, o.to))
            .collect();
        assert_eq!(
            said,
            [
                ("photos", NOW - 2 * STEP, NOW - STEP),
                ("notes", NOW - 3 * STEP, NOW - 2 * STEP),
                ("notes", NOW - 10 * STEP, NOW - 8 * STEP),
            ]
        );
    }

    #[test]
    fn the_same_outages_whatever_the_second() {
        let path = |now| Query::new(Read::Outages, Daily::now(now).unwrap()).path();
        assert_eq!(path(NOW), path(NOW + STEP - 1));
        assert_ne!(path(NOW), path(NOW + STEP));
    }

    #[test]
    fn a_day_nobody_watched_is_empty() {
        let q = Query::new(Read::Days, Daily::now(NOW).unwrap());
        let out = q
            .project(&body(json!([
                {"metric":{"name":"notes"},"values":[[NOW - DAY, "0.5"], [NOW, "1"]]},
            ])))
            .unwrap();
        let out: Days = serde_json::from_slice(&out).unwrap();
        let line = &out["notes"];
        assert_eq!(line.len(), 30);
        assert_eq!(&line[27..], [None, Some(0.5), Some(1.)]);
    }
}
