//! Shared monitoring operations for the phone and MCP. The caller's scope
//! and authority are checked by the controller. The private reader repeats
//! shape and privacy checks. No caller-supplied LogQL or arbitrary time range.
use super::{bars, stream::labelled, Bar};
use crate::Daily;
use std::collections::BTreeMap;
const HOUR: u64 = 3600;
const RESET: u64 = 6 * 60;
const SAMPLES: usize = 5;
pub const MAX_BODY: usize = 2 * 1024 * 1024;
/// Seconds the private reader has for one diagnostic frame. The controller
/// waits one more; both stay inside its 25 s per-request limit with the
/// recheck's 3 s. Measured: a 168 h count ~12 s, its resets beside it, the
/// five samples well under a second each.
pub const BUDGET: u64 = 18;
const ERROR_LINE: &str =
    r"(?i)(\berror\b|\bfatal\b|\bpanic\b|\bexception\b|traceback|\bcritical\b)";
const NOISE: &str = r#"errors=0|\berror_code=not_signed_in\b|"level":"info"|level=info|\bINF\b|Session termination failed: 202|invalid api token format|permission denied to vacuum|client denied by server configuration|Fontconfig error|0 failure|failed 0|live probe (miss|summary)|error: resource not found"#;
fn public_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    bytes.len() <= 128
        && bytes.first().is_some_and(u8::is_ascii_alphanumeric)
        && bytes
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(b))
        && !name.starts_with("matrix")
        && !name.starts_with("proton")
}
fn adhoc(name: &str) -> bool {
    name.split_once('_').is_some_and(|(a, b)| {
        [a, b]
            .iter()
            .all(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_lowercase()))
    })
}
fn valid_hours(h: u64) -> bool {
    (1..=168).contains(&h)
}
/// ERROR_LINE's words without the `\b` guards. Loki turns a case-insensitive
/// alternation of literals into plain substring checks, but a `\b` sends every
/// line through the regex engine: a 24 h count over the fleet took 28 s with
/// ERROR_LINE alone and 3 s behind this. A superset, so the count is the same.
const PREFILTER: &str = "(?i)(error|fatal|panic|exception|traceback|critical)";
fn filters() -> String {
    format!(
        "|~ {} |~ {} !~ {}",
        serde_json::json!(PREFILTER),
        serde_json::json!(ERROR_LINE),
        serde_json::json!(NOISE)
    )
}
/// Only literal substring matching. Quoting happens exactly once at the
/// LogQL boundary, then the whole expression is URL-encoded.
pub struct Search {
    time: Daily,
    container: String,
    filter: Filter,
    hours: u64,
    limit: usize,
}
enum Filter {
    Literal(String),
    Errors,
}
impl Search {
    pub fn new(time: Daily, container: &str, text: &str, hours: u64, limit: usize) -> Option<Self> {
        if !public_name(container)
            || !valid_hours(hours)
            || !(1..=200).contains(&limit)
            || text.encode_utf16().count() > 200
            || text.contains('\0')
        {
            return None;
        }
        Some(Self {
            time,
            container: container.into(),
            filter: Filter::Literal(text.into()),
            hours,
            limit,
        })
    }
    pub fn path(&self) -> String {
        let filter = match &self.filter {
            Filter::Literal(text) if text.is_empty() => String::new(),
            Filter::Literal(text) => format!(" |= {}", serde_json::json!(text)),
            Filter::Errors => format!(" {}", filters()),
        };
        let query = crate::encode(&format!(r#"{{container="{}"}}{}"#, self.container, filter));
        let t = self.time.as_of();
        format!("/loki/api/v1/query_range?query={query}&start={}000000000&end={t}000000000&limit={}&direction=backward",t-self.hours*HOUR,self.limit)
    }
    pub fn project(&self, body: &[u8]) -> Option<Vec<(u64, String)>> {
        labelled(
            body,
            self.time.as_of(),
            self.hours * HOUR,
            self.limit,
            MAX_BODY,
            |labels, line| {
                if labels.get("container")? != &self.container || line.len() > 65536 {
                    return None;
                }
                if let Filter::Literal(text) = &self.filter {
                    if !line.contains(text) {
                        return None;
                    }
                }
                // Redact the complete line, including a possible credential across the cut.
                let clean = daedalus_redact::redact(line);
                let mut room = if matches!(self.filter, Filter::Errors) {
                    2048usize
                } else {
                    500
                };
                Some(
                    clean
                        .chars()
                        .take_while(|c| {
                            if c.len_utf16() > room {
                                return false;
                            }
                            room -= c.len_utf16();
                            true
                        })
                        .collect(),
                )
            },
        )
    }
}
/// The controller computes daily offsets in the site's time zone. Never
/// accept them from an HTTP parameter. Offset zero is an ended reset.
pub struct Errors {
    time: Daily,
    hours: u64,
    offsets: Vec<u64>,
}
pub struct Counts {
    pub excluded: u64,
    containers: Vec<Bar>,
    pub more: usize,
    time: Daily,
    hours: u64,
}
impl Errors {
    pub fn new(time: Daily, hours: u64, offsets: Vec<u64>) -> Option<Self> {
        if !valid_hours(hours)
            || offsets.len() > 8
            || offsets.iter().any(|s| *s > hours * HOUR - RESET)
            || offsets
                .windows(2)
                .any(|p| p[1].saturating_sub(p[0]) < 22 * HOUR)
        {
            return None;
        }
        Some(Self {
            time,
            hours,
            offsets,
        })
    }
    pub fn reads(&self) -> usize {
        self.offsets.len() + 1
    }
    pub fn paths(&self) -> impl Iterator<Item = String> + '_ {
        std::iter::once(format!("[{}h]", self.hours))
            .chain(self.offsets.iter().map(|s| format!("[6m] offset {s}s")))
            .map(|period| {
                let selector = r#"{container=~".+",container!~"(matrix|proton).*"}"#;
                let query = crate::encode(&format!(
                    "sum by (container) (count_over_time({selector} {} {period}))",
                    filters()
                ));
                format!(
                    "/loki/api/v1/query?query={query}&time={}000000000",
                    self.time.as_of()
                )
            })
    }
    pub fn project(&self, pages: &[&[u8]]) -> Option<Counts> {
        if pages.len() != self.offsets.len() + 1 {
            return None;
        }
        let get = |body: &[u8]| bars(body, "container", 1024, self.time.as_of());
        let mut rows = get(pages[0])?;
        if rows.iter().any(|r| !public_name(&r.label)) {
            return None;
        }
        let mut totals: BTreeMap<_, _> = rows
            .iter_mut()
            .map(|row| (row.label.as_str(), &mut row.value))
            .collect();
        let mut excluded = 0u64;
        for page in &pages[1..] {
            for r in get(page)? {
                let n = totals.get_mut(r.label.as_str())?;
                **n = n.checked_sub(r.value)?;
                excluded = excluded.checked_add(r.value)?;
            }
        }
        rows.retain(|r| r.value > 0 && !adhoc(&r.label));
        rows.sort_by_key(|r| std::cmp::Reverse(r.value));
        let more = rows.len().saturating_sub(12);
        rows.truncate(12);
        Some(Counts {
            excluded,
            containers: rows,
            more,
            time: self.time,
            hours: self.hours,
        })
    }
}
impl Counts {
    pub fn containers(&self) -> &[Bar] {
        &self.containers
    }
    pub fn samples(&self) -> impl Iterator<Item = Search> + '_ {
        self.containers.iter().take(SAMPLES).map(|r| Search {
            time: self.time,
            container: r.label.clone(),
            hours: self.hours,
            limit: 30,
            filter: Filter::Errors,
        })
    }
}

pub const MAGIC: &[u8; 8] = b"LOG:OPS\n";
pub const INPUT: usize = 2048;
pub const OUTPUT: usize = 1024 * 1024;
#[derive(serde::Deserialize, serde::Serialize)]
#[serde(tag = "op", deny_unknown_fields)]
pub enum Request {
    #[serde(rename = "logs.search")]
    Search {
        container: String,
        text: String,
        hours: u64,
        limit: usize,
    },
    #[serde(rename = "errors.summary")]
    Summary {
        hours: u64,
        offsets: Vec<u64>,
        samples: bool,
    },
}
pub enum Plan {
    Search(Search),
    Summary(Errors, bool),
}
impl Request {
    pub fn plan(&self, time: Daily) -> Option<Plan> {
        match self {
            Self::Search {
                container,
                text,
                hours,
                limit,
            } => Some(Plan::Search(Search::new(
                time, container, text, *hours, *limit,
            )?)),
            Self::Summary {
                hours,
                offsets,
                samples,
            } => Some(Plan::Summary(
                Errors::new(time, *hours, offsets.clone())?,
                *samples,
            )),
        }
    }
    pub fn encode(&self, time: Daily, nonce: [u8; 16]) -> Option<[u8; 16 + INPUT]> {
        self.plan(time)?;
        let bytes = serde_json::to_vec(&(nonce, self)).ok()?;
        let mut frame = [0; 16 + INPUT];
        frame[..16].copy_from_slice(&crate::frame(MAGIC, time.as_of()));
        frame.get_mut(16..16 + bytes.len())?.copy_from_slice(&bytes);
        Some(frame)
    }
    pub fn decode(
        header: [u8; 16],
        payload: &[u8; INPUT],
        now: u64,
    ) -> Option<(Daily, [u8; 16], Self)> {
        let time = Daily(crate::decode(MAGIC, header, now)?);
        let n = payload.iter().position(|b| *b == 0).unwrap_or(INPUT);
        if payload[n..].iter().any(|b| *b != 0) {
            return None;
        }
        let (nonce, req): ([u8; 16], Self) = serde_json::from_slice(&payload[..n]).ok()?;
        req.plan(time)?;
        Some((time, nonce, req))
    }
}
pub type Lines = Vec<(u64, String)>;
#[derive(serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub enum Reply {
    Search(Lines),
    Summary {
        excluded: u64,
        containers: Vec<Bar>,
        more: usize,
        samples: Vec<Lines>,
    },
}
impl Counts {
    pub fn reply(self, samples: Vec<Lines>) -> Reply {
        Reply::Summary {
            excluded: self.excluded,
            containers: self.containers,
            more: self.more,
            samples,
        }
    }
}
impl Request {
    pub fn verify(&self, time: Daily, nonce: [u8; 16], body: &[u8]) -> Option<Reply> {
        if body.len() > OUTPUT {
            return None;
        }
        let (t, id, reply): (u64, [u8; 16], Reply) = serde_json::from_slice(body).ok()?;
        if id != nonce || t != time.as_of() {
            return None;
        }
        let valid = |lines: &Lines, hours: u64, limit: usize, chars: usize| {
            lines.len() <= limit
                && lines.windows(2).all(|w| w[0].0 >= w[1].0)
                && lines.iter().all(|(ms, s)| {
                    ((t - hours * HOUR) * 1000..=t * 1000).contains(ms)
                        && s.encode_utf16().count() <= chars
                })
        };
        match (self.plan(time)?, &reply) {
            (Plan::Search(s), Reply::Search(lines)) if valid(lines, s.hours, s.limit, 500) => {
                Some(reply)
            }
            (
                Plan::Summary(e, with_samples),
                Reply::Summary {
                    excluded,
                    containers,
                    more,
                    samples,
                },
            ) => {
                let mut names = std::collections::BTreeSet::new();
                if *excluded > 9_007_199_254_740_991
                    || (*more != 0 && containers.len() != 12)
                    || *more > 1012
                    || containers.len() > 12
                    || containers.iter().any(|c| {
                        !public_name(&c.label)
                            || adhoc(&c.label)
                            || !names.insert(&c.label)
                            || c.value == 0
                            || c.value > 9_007_199_254_740_991
                    })
                    || !containers.windows(2).all(|w| w[0].value >= w[1].value)
                    || samples.len()
                        != if with_samples {
                            containers.len().min(SAMPLES)
                        } else {
                            0
                        }
                    || !samples.iter().all(|v| valid(v, e.hours, 30, 2048))
                {
                    return None;
                }
                Some(reply)
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    const NOW: u64 = 1_800_000_000;
    fn time() -> Daily {
        Daily::now(NOW).unwrap()
    }
    fn logs(name: &str, line: &str) -> Vec<u8> {
        serde_json::to_vec(&json!({"status":"success","data":{"resultType":"streams","result":[{"stream":{"container":name},"values":[["1799999999123456789",line]]}]}})).unwrap()
    }
    fn counts(name: &str, n: u64) -> Vec<u8> {
        serde_json::to_vec(&json!({"status":"success","data":{"resultType":"vector","result":[{"metric":{"container":name},"value":[NOW,n.to_string()]}]}})).unwrap()
    }
    #[test]
    fn named_read_is_literal_and_never_crosses_logs() {
        for name in [
            "matrix",
            "matrix-bridge",
            "proton",
            "proton-mail",
            "",
            "a|b",
            "a\n",
            "a\"}",
        ] {
            assert!(Search::new(time(), name, "", 24, 1).is_none());
        }
        let needle = "\" | json\n";
        let s = Search::new(time(), "demo", needle, 1, 1).unwrap();
        assert!(s.path().contains("%5C%22%20%7C%20json%5Cn"));
        assert!(s.project(&logs("demo", "unrelated")).is_none());
        assert!(s.project(&logs("matrix", needle)).is_none());
        assert_eq!(
            s.project(&logs("demo", needle)).unwrap()[0].0,
            1799999999123
        );
        let s = Search::new(time(), "demo", "", 168, 200).unwrap();
        let line = format!(
            "{}Authorization: Bearer abcdefghijklmnopqrstuvwxyz",
            " ".repeat(470)
        );
        let got = s.project(&logs("demo", &line)).unwrap();
        assert!(!got[0].1.contains("abcdef"));
        assert!(s.project(b"{}").is_none());
        assert!(Search::new(time(), "demo", "", 169, 1).is_none());
        assert!(Search::new(time(), "demo", "", 1, 201).is_none());
    }
    #[test]
    fn reject_wrong_shape_stale_and_unbound_frames() {
        let req = Request::Summary {
            hours: 24,
            offsets: vec![],
            samples: true,
        };
        let id = [9; 16];
        let frame = req.encode(time(), id).unwrap();
        let head = frame[..16].try_into().unwrap();
        let mut body: [u8; INPUT] = frame[16..].try_into().unwrap();
        assert!(Request::decode(head, &body, NOW).is_some());
        assert!(Request::decode(head, &body, NOW + 31).is_none());
        body[INPUT - 1] = 1;
        assert!(Request::decode(head, &body, NOW).is_none());
        let reply = Reply::Search(vec![]);
        let wire = serde_json::to_vec(&(NOW, id, reply)).unwrap();
        assert!(req.verify(time(), id, &wire).is_none());
        let reply = Reply::Summary {
            excluded: 0,
            containers: vec![Bar {
                label: "demo".into(),
                value: 2,
            }],
            more: 0,
            samples: vec![],
        };
        let wire = serde_json::to_vec(&(NOW, id, reply)).unwrap();
        assert!(req.verify(time(), id, &wire).is_none());
    }
    #[test]
    fn the_cheap_prefilter_runs_first_and_covers_every_word() {
        // Each word ERROR_LINE matches is one PREFILTER matches, so the
        // literal pass drops no counted line.
        let words = |re: &str| -> Vec<String> {
            let inner = re.trim_start_matches("(?i)(").trim_end_matches(')');
            inner.split('|').map(|w| w.replace(r"\b", "")).collect()
        };
        assert_eq!(words(ERROR_LINE), words(PREFILTER));
        assert!(!PREFILTER.contains('\\'));
        let f = filters();
        let (pre, exact) = (
            f.find("|~ \"(?i)(error|").unwrap(),
            f.find(r"\\berror").unwrap(),
        );
        assert!(pre < exact && exact < f.find("!~").unwrap());
        let e = Errors::new(time(), 24, vec![3600]).unwrap();
        for p in e.paths() {
            assert!(p.contains(&crate::encode(&f)));
        }
        let q = Search {
            time: time(),
            container: "demo".into(),
            filter: Filter::Errors,
            hours: 1,
            limit: 30,
        };
        assert!(q.path().contains(&crate::encode(&f)));
    }
    #[test]
    fn resets_are_bounded_consistent_and_private() {
        let e = Errors::new(time(), 24, vec![3600]).unwrap();
        assert_eq!(e.paths().count(), 2);
        assert!(Errors::new(time(), 24, vec![3600, 3601]).is_none());
        assert!(Errors::new(time(), 24, vec![86400]).is_none());
        let all = counts("demo", 8);
        let part = counts("demo", 3);
        assert!(e.project(&[&all]).is_none());
        assert!(e.project(&[&part, &all]).is_none());
        let private = counts("proton-mail", 1);
        assert!(e.project(&[&private, &private]).is_none());
        let c = e.project(&[&all, &part]).unwrap();
        assert_eq!(c.containers()[0].value, 5);
        assert_eq!(c.excluded, 3);
        let q = c.samples().next().unwrap();
        assert!(q.path().contains("limit=30"));
        assert!(q.project(&logs("other", "error")).is_none());
        assert!(q.project(&logs("demo", "error")).is_some());
    }
}
