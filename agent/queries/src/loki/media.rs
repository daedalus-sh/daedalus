//! Service-specific media counts and the most recent scheduled work.
//! Never send the log envelope or its metadata across the socket.
use super::{count, entries, rows, Daily, DAY, LIMIT};
use serde::{Deserialize, Serialize};

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Page {
    Cleanup,
    Wanted,
}
#[derive(Copy, Clone)]
pub struct Query(Page, Daily);
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sync {
    instance: String,
    updated: u64,
    skipped: u64,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Run {
    ok: bool,
    day: String,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub enum Report {
    Cleanup {
        counts: [u64; 4],
        schedules: [Option<bool>; 2],
    },
    Wanted {
        last: Option<Run>,
        errors: u64,
        synced: Vec<Sync>,
    },
}
const WEEK: u64 = 7 * DAY;
const REMOVE: &str = "Removing item with max strikes";
const BLOCK: &str = "blocked item keeps coming back";
const SEARCH: &str = "Replacement search triggered";
const SCHEDULES: [&str; 2] = ["Tag based cleanup", "Episode based cleanup"];
impl Page {
    fn magic(self) -> &'static [u8; 8] {
        match self {
            Self::Wanted => b"LOGWANT\n",
            Self::Cleanup => b"LOGCLEN\n",
        }
    }
}
impl Query {
    pub fn new(page: Page, t: Daily) -> Self {
        Self(page, t)
    }
    pub fn encode(self) -> [u8; 16] {
        crate::frame(self.0.magic(), self.1.as_of())
    }
    pub fn decode(frame: [u8; 16], now: u64) -> Option<Self> {
        [Page::Cleanup, Page::Wanted]
            .into_iter()
            .find_map(|p| Some(Self(p, Daily(crate::decode(p.magic(), frame, now)?))))
    }
    pub fn reads(self) -> usize {
        match self.0 {
            Page::Cleanup => 6,
            Page::Wanted => 3,
        }
    }
    pub fn path(self, i: usize) -> Option<String> {
        let t = self.1.as_of();
        let (service, filter, span, limit) = match (self.0, i) {
            (Page::Cleanup, 0..=3) => (
                if i == 3 { "janitorr" } else { "cleanuparr" },
                format!("|= `{}`", [REMOVE, BLOCK, SEARCH, "Deleting"][i]),
                0,
                0,
            ),
            (Page::Cleanup, 4..=5) => ("janitorr", format!("|= `{}`", SCHEDULES[i - 4]), DAY, 1),
            (Page::Wanted, 0) => (
                "recyclarr",
                r#"|~ `msg="job (succeeded|failed)"`"#.into(),
                30 * DAY,
                1,
            ),
            (Page::Wanted, 1) => ("recyclarr", r#"|~ `\[ERR\]|job failed`"#.into(), 0, 0),
            (Page::Wanted, 2) => (
                "recyclarr",
                "|~ `(Updated|Skipped) [0-9]+ .*Custom Formats`".into(),
                WEEK,
                200,
            ),
            _ => return None,
        };
        let selector = format!(r#"{{container="{service}"}} {filter}"#);
        Some(if limit == 0 {
            let q = crate::encode(&format!(
                "sum(count_over_time({selector} [7d])) or vector(0)"
            ));
            format!("/loki/api/v1/query?query={q}&time={t}000000000")
        } else {
            format!("/loki/api/v1/query_range?query={}&start={}000000000&end={t}000000000&limit={limit}&direction=backward",crate::encode(&selector),t.saturating_sub(span))
        })
    }
    pub fn project(self, b: &[&[u8]]) -> Option<Vec<u8>> {
        if b.len() != self.reads() {
            return None;
        }
        let t = self.1.as_of();
        let scalar = |i: usize| {
            let r = rows(b[i], "vector", 1)?.pop()?;
            let (at, v) = r.value?;
            if at != t || !r.metric.is_empty() || r.values.is_some() {
                return None;
            }
            count(&v)
        };
        let report = match self.0 {
            Page::Cleanup => {
                let schedule = |i: usize| {
                    Some(
                        entries(b[i + 4], t, ("container", "janitorr"), DAY, 1, |line| {
                            line.contains(SCHEDULES[i])
                                .then(|| !line.contains("disabled"))
                        })?
                        .pop()
                        .map(|v| v.1),
                    )
                };
                Report::Cleanup {
                    counts: [scalar(0)?, scalar(1)?, scalar(2)?, scalar(3)?],
                    schedules: [schedule(0)?, schedule(1)?],
                }
            }
            Page::Wanted => {
                let label = ("container", "recyclarr");
                let last = entries(b[0], t, label, 30 * DAY, 1, |line| {
                    let day = line.split_once("time=\"")?.1.split_once('T')?.0;
                    let ok = if line.contains("job succeeded") {
                        true
                    } else if line.contains("job failed") {
                        false
                    } else {
                        return None;
                    };
                    Some(Run {
                        ok,
                        day: day.to_string(),
                    })
                })?
                .pop()
                .map(|v| v.1);
                let changes = entries(b[2], t, label, WEEK, 200, |line| Some(sync(line)))?;
                let mut items: Vec<(Sync, [bool; 2])> = vec![];
                for (_, entry) in changes {
                    let Some((name, verb, n)) = entry else {
                        continue;
                    };
                    let index = items
                        .iter()
                        .position(|(v, _)| v.instance == name)
                        .unwrap_or_else(|| {
                            items.push((
                                Sync {
                                    instance: name,
                                    updated: 0,
                                    skipped: 0,
                                },
                                [false; 2],
                            ));
                            items.len() - 1
                        });
                    let (item, seen) = &mut items[index];
                    if !seen[verb] {
                        seen[verb] = true;
                        if verb == 0 {
                            item.updated = n
                        } else {
                            item.skipped = n
                        }
                    }
                }
                Report::Wanted {
                    last,
                    errors: scalar(1)?,
                    synced: items.into_iter().map(|v| v.0).collect(),
                }
            }
        };
        let bytes = serde_json::to_vec(&(t, report)).ok()?;
        self.parse(&bytes)?;
        Some(bytes)
    }
    pub fn parse(self, b: &[u8]) -> Option<Report> {
        if b.len() > LIMIT {
            return None;
        }
        let (t, r): (u64, Report) = serde_json::from_slice(b).ok()?;
        if t != self.1.as_of() {
            return None;
        }
        let valid = |n: u64| n <= 9_007_199_254_740_991;
        match (self.0, &r) {
            (Page::Cleanup, Report::Cleanup { counts, .. })
                if counts.iter().copied().all(valid) => {}
            (
                Page::Wanted,
                Report::Wanted {
                    last,
                    errors,
                    synced,
                },
            ) => {
                let mut seen = std::collections::BTreeSet::new();
                if !valid(*errors)
                    || synced.len() > 200
                    || synced.iter().any(|v| {
                        !instance(&v.instance)
                            || !seen.insert(&v.instance)
                            || !valid(v.updated)
                            || !valid(v.skipped)
                    })
                {
                    return None;
                }
                if let Some(v) = last {
                    if v.day.len() != 10
                        || !v.day.bytes().enumerate().all(|(i, c)| {
                            if i == 4 || i == 7 {
                                c == b'-'
                            } else {
                                c.is_ascii_digit()
                            }
                        })
                    {
                        return None;
                    }
                }
            }
            _ => return None,
        }
        Some(r)
    }
}
fn instance(s: &str) -> bool {
    (1..=128).contains(&s.len())
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
}
fn sync(line: &str) -> Option<(String, usize, u64)> {
    #[derive(Deserialize)]
    struct Envelope {
        message: String,
    }
    let owned;
    let message = if line.trim_start().starts_with('{') {
        owned = serde_json::from_str::<Envelope>(line).ok()?;
        &owned.message
    } else {
        line
    };
    let mut words = message.split_whitespace();
    while let Some(word) = words.next() {
        if let Some(name) = word.strip_suffix(':').filter(|s| instance(s)) {
            let mut rest = words.clone();
            let verb = match rest.next()? {
                "Updated" => 0,
                "Skipped" => 1,
                _ => continue,
            };
            return Some((name.to_owned(), verb, count(rest.next()?)?));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn structured_counts_never_include_metadata() {
        let now = Daily::now(1800000000).unwrap();
        let q = Query::new(Page::Wanted, now);
        let rows = [
            "movies: Updated 0 Existing Custom Formats",
            "movies: Updated 8 Existing Custom Formats",
            "movies: Skipped 3 Custom Formats",
        ];
        let values: Vec<_> = rows
            .iter()
            .enumerate()
            .map(|(i, s)| {
                json!([
                    (1799999999000000000u64 - i as u64 * 1000000).to_string(),
                    json!({"timestamp":i,"message":s,"private":"marker"}).to_string()
                ])
            })
            .collect();
        let b=serde_json::to_vec(&json!({"status":"success","data":{"resultType":"streams","result":[{"stream":{"container":"recyclarr"},"values":values}]}})).unwrap();
        let empty = br#"{"status":"success","data":{"resultType":"streams","result":[]}}"#;
        let v=br#"{"status":"success","data":{"resultType":"vector","result":[{"metric":{},"value":[1800000000,"0"]}]}}"#;
        let bytes = q.project(&[empty, v, &b]).unwrap();
        assert!(!std::str::from_utf8(&bytes).unwrap().contains("marker"));
        let Report::Wanted { synced, .. } = q.parse(&bytes).unwrap() else {
            panic!()
        };
        assert_eq!(synced.len(), 1);
        assert_eq!(
            (
                synced[0].instance.as_str(),
                synced[0].updated,
                synced[0].skipped
            ),
            ("movies", 0, 3)
        );
        let c = Query::new(Page::Cleanup, now);
        assert!(c.parse(&bytes).is_none());
        assert!(c.project(&[v, v, v, v, empty, empty]).is_some());
        assert!(c.project(&[v, v, v, v, &b, empty]).is_none());
        assert!(c.path(6).is_none() && q.path(3).is_none());
    }
}
