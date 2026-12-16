//! One fixed warning window. Strip formatting and redact before grouping.
//! Keep only the message and an optional error, never arbitrary log fields.
use super::{entries, Daily, DAY};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
const MAGIC: &[u8; 8] = b"LOGMAIL\n";
const MAX: usize = 2000;
pub const BODY: usize = 2 * 1024 * 1024;
pub const LIMIT: usize = 256 * 1024;
#[derive(Clone, Copy)]
pub struct Query(Daily);

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
enum Level {
    Warn,
    Error,
}
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "kebab-case")]
enum Verdict {
    Routine,
    SignIn,
}
#[derive(Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Group {
    level: Level,
    message: String,
    detail: Option<String>,
    count: usize,
    last_at: u64,
    verdict: Option<Verdict>,
}
#[derive(Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Report {
    window_hours: u8,
    warnings: usize,
    errors: usize,
    routine: usize,
    capped: bool,
    groups: Vec<Group>,
}
fn plain(raw: &str) -> String {
    let mut s = String::new();
    let mut rest = raw;
    while let Some((head, tail)) = rest.split_once("\x1b[") {
        s.push_str(head);
        let n = tail
            .bytes()
            .take_while(|c| c.is_ascii_digit() || *c == b';')
            .count();
        rest = tail[n..].strip_prefix('m').unwrap_or(tail);
    }
    s.push_str(rest);
    s
}
fn first_field(text: &str) -> Option<usize> {
    let b = text.as_bytes();
    for (i, ch) in b.iter().enumerate() {
        if !ch.is_ascii_whitespace() {
            continue;
        }
        let name = &b[i + 1..];
        if name
            .first()
            .is_some_and(|v| v.is_ascii_alphabetic() || *v == b'_')
        {
            let n = name
                .iter()
                .take_while(|v| v.is_ascii_alphanumeric() || b"_.".contains(v))
                .count();
            if name.get(n) == Some(&b'=') {
                return Some(i);
            }
        }
    }
    None
}
fn detail(mut text: &str) -> Option<String> {
    while !text.is_empty() {
        let (key, rest) = text.trim_start().split_once('=')?;
        let (v, end) = if let Some(body) = rest.strip_prefix('"') {
            let mut escape = false;
            let n = body.find(|c| {
                if escape {
                    escape = false;
                    return false;
                }
                escape = c == '\\';
                c == '"'
            })?;
            let (quoted, end) = rest.split_at(n + 2);
            (serde_json::from_str::<String>(quoted).ok()?, end)
        } else {
            let (v, end) = rest.split_at(rest.find(char::is_whitespace).unwrap_or(rest.len()));
            (v.to_owned(), end)
        };
        if key == "error" {
            return Some(v);
        }
        text = end;
    }
    None
}
fn safe(text: &str) -> String {
    daedalus_redact::redact(text)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(512)
        .collect()
}
fn parse(raw: &str) -> Option<Group> {
    let line = plain(raw);
    let (name, rest) = line.trim().split_once('[')?;
    let level = match name {
        "WARN" | "WARNING" => Level::Warn,
        "ERRO" | "ERROR" | "FATA" | "FATAL" | "PANI" | "PANIC" => Level::Error,
        _ => return None,
    };
    let text = rest.split_once(']')?.1.trim();
    let (message, fields) = text.split_at(first_field(text).unwrap_or(text.len()));
    let lower = text.to_ascii_lowercase();
    let verdict = if lower.contains("failed to refresh auth") {
        Some(Verdict::SignIn)
    } else if lower.contains("invalid access token")
        && lower
            .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .any(|s| s == "401")
    {
        Some(Verdict::Routine)
    } else {
        None
    };
    Some(Group {
        message: safe(message),
        detail: detail(fields).as_deref().map(safe),
        level,
        verdict,
        count: 1,
        last_at: 0,
    })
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
    pub fn path(self) -> String {
        let selector = crate::encode(r#"{stack="proton-bridge"} |~ `(WARN|ERRO|FATA|PANI)\S*\[`"#);
        let t = self.0.as_of();
        format!("/loki/api/v1/query_range?query={selector}&start={}000000000&end={t}000000000&direction=backward&limit={MAX}",t-DAY)
    }
    pub fn project(self, b: &[u8]) -> Option<Vec<u8>> {
        let t = self.0.as_of();
        let lines = entries(b, t, ("stack", "proton-bridge"), DAY, MAX, |s| {
            Some(parse(s))
        })?;
        let mut r = Report {
            window_hours: 24,
            warnings: 0,
            errors: 0,
            routine: 0,
            groups: vec![],
            capped: lines.len() == MAX,
        };
        let mut index = BTreeMap::<(Level, String), usize>::new();
        for (at, line) in lines {
            let Some(mut line) = line else { continue };
            if line.verdict == Some(Verdict::Routine) {
                r.routine += 1
            } else if line.level == Level::Warn {
                r.warnings += 1
            } else {
                r.errors += 1
            }
            let key = (line.level, line.message.clone());
            if let Some(&i) = index.get(&key) {
                let g = &mut r.groups[i];
                g.count += 1;
                if line.verdict == Some(Verdict::SignIn) {
                    g.verdict = line.verdict
                }
            } else {
                line.last_at = at;
                index.insert(key, r.groups.len());
                r.groups.push(line)
            }
        }
        let bytes = serde_json::to_vec(&(t, r)).ok()?;
        self.parse(&bytes)?;
        Some(bytes)
    }
    pub fn parse(self, b: &[u8]) -> Option<Report> {
        if b.len() > LIMIT {
            return None;
        }
        let (t, r): (u64, Report) = serde_json::from_slice(b).ok()?;
        if t != self.0.as_of() || r.window_hours != 24 || r.groups.len() > MAX {
            return None;
        }
        let mut seen = BTreeSet::new();
        let mut prev = t * 1000;
        let mut total = 0;
        for g in &r.groups {
            if !(1..=MAX).contains(&g.count)
                || !((t - DAY) * 1000..=prev).contains(&g.last_at)
                || !seen.insert((g.level, &g.message))
                || std::iter::once(&g.message)
                    .chain(g.detail.iter())
                    .any(|v| v.chars().any(char::is_control) || safe(v) != *v)
            {
                return None;
            }
            total += g.count;
            prev = g.last_at;
        }
        (total <= MAX && r.warnings.checked_add(r.errors)?.checked_add(r.routine)? == total)
            .then_some(r)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_projection_and_binding() {
        let t = 1_800_000_000;
        let q = Query::new(Daily::now(t).unwrap());
        assert!(Query::decode(q.encode(), t).is_some());
        assert!(Query::decode(Daily::now(t).unwrap().encode(), t).is_none());
        let mut body = serde_json::json!({"status":"success","data":{"resultType":"streams","result":[{"stream":{"stack":"proton-bridge"},"values":[
            ["1799999998000000000","WARN[t] Auth error=\"failed to refresh auth\""],
            ["1799999999000000000","WARN[t] Auth user=private error=\"Invalid access token\" code=401"],
            ["1799999997000000000","ERRO[t] Lost connection"]
        ]}]}});
        let wire = q.project(&serde_json::to_vec(&body).unwrap()).unwrap();
        assert!(!std::str::from_utf8(&wire).unwrap().contains("private"));
        let r = q.parse(&wire).unwrap();
        assert_eq!(
            (r.errors, r.warnings, r.routine, r.groups.len()),
            (1, 1, 1, 2)
        );
        assert_eq!(r.groups[0].verdict, Some(Verdict::SignIn));
        assert_eq!(r.groups[0].detail.as_deref(), Some("Invalid access token"));
        assert!(Query::new(Daily::now(t + 1).unwrap())
            .parse(&wire)
            .is_none());
        body["data"]["result"][0]["stream"]["stack"] = serde_json::json!("other");
        assert!(q.project(&serde_json::to_vec(&body).unwrap()).is_none());
        assert!(q.parse(&vec![0; LIMIT + 1]).is_none());
    }
    #[test]
    fn colour_fields_and_redaction() {
        let line =
            parse("\x1b[33mWARN\x1b[0m[time] Got reply  status=401 error=\"Invalid access token\"")
                .unwrap();
        assert_eq!(line.verdict, Some(Verdict::Routine));
        assert_eq!(line.detail.as_deref(), Some("Invalid access token"));
        assert_eq!(line.message, "Got reply");
        let line = parse(
            "ERRO[time] Auth status=401 error=\"failed to refresh auth: Invalid access token\"",
        )
        .unwrap();
        assert_eq!(line.verdict, Some(Verdict::SignIn));
        let secret = format!("ghp_{}", "z".repeat(30));
        let line = parse(&format!("ERRO[time] Failure {secret} error=\"{secret}\"")).unwrap();
        assert_eq!(line.message, "Failure [redacted]");
        assert_eq!(line.detail.as_deref(), Some("[redacted]"));
        assert!(parse("INFO[time] warning").is_none());
    }
}
