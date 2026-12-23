//! A registered log source selects one stream label or one fixed unit
//! family. Authorization and the list of available sources belong to the
//! controller. Neither label names nor regular expressions are caller data.
use super::stream::labelled_ns;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub const MAX_LINES: usize = 200;
pub const MAX_BODY: usize = 2 * 1024 * 1024;
pub const MAX_REPLY: usize = 256 * 1024;
const LIMIT: usize = MAX_LINES + 1;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase", deny_unknown_fields)]
pub enum Source {
    Container(String),
    Stack(String),
    Unit(String),
    Job(String),
    Units(Family),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Family {
    #[serde(rename = "garage-.+\\.service")]
    Garage,
    /// The operating system's own, which no configuration names.
    #[serde(rename = "systemd-.+\\.service")]
    System,
    #[serde(rename = "notify-email@.+")]
    Notification,
    #[serde(rename = r"daedalus-enrollment-(stage|activate|abort|return)\.service")]
    Enrollment,
}
impl Source {
    fn selector(&self) -> Option<(&'static str, &str)> {
        let (key, value) = match self {
            Self::Container(s) => ("container", s),
            Self::Stack(s) => ("stack", s),
            Self::Unit(s) => ("unit", s),
            Self::Job(s) => ("job", s),
            Self::Units(Family::Enrollment) => {
                return Some((
                    "unit",
                    r"daedalus-enrollment-(stage|activate|abort|return)\.service",
                ))
            }
            Self::Units(Family::Garage) => return Some(("unit", r"garage-.+\.service")),
            Self::Units(Family::System) => return Some(("unit", r"systemd-.+\.service")),
            Self::Units(Family::Notification) => return Some(("unit", "notify-email@.+")),
        };
        (value.len() <= 255
            && value
                .as_bytes()
                .first()
                .is_some_and(u8::is_ascii_alphanumeric)
            && value
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"._-@:\\".contains(&c)))
        .then_some((key, value.as_str()))
    }
    /// In the registry, or one of many the registry names: an instance of a
    /// listed template (`job@monday.service` of `job@.service`), or a unit of a
    /// listed family.
    pub fn permitted(&self, allowed: &BTreeSet<Self>) -> bool {
        if allowed.contains(self) {
            return true;
        }
        let Self::Unit(name) = self else {
            return false;
        };
        let template = name
            .split_once('@')
            .and_then(|(of, rest)| rest.ends_with(".service").then(|| format!("{of}@.service")));
        template.is_some_and(|t| allowed.contains(&Self::Unit(t)))
            || allowed
                .iter()
                .any(|s| matches!(s, Self::Units(_)) && s.matches(name))
    }
    fn matches(&self, value: &str) -> bool {
        match self {
            Self::Units(Family::Enrollment) => matches!(
                value,
                "daedalus-enrollment-stage.service"
                    | "daedalus-enrollment-activate.service"
                    | "daedalus-enrollment-abort.service"
                    | "daedalus-enrollment-return.service"
            ),
            Self::Units(Family::Garage) => value
                .strip_prefix("garage-")
                .and_then(|s| s.strip_suffix(".service"))
                .is_some_and(|s| !s.is_empty() && !s.contains('\n')),
            Self::Units(Family::System) => value
                .strip_prefix("systemd-")
                .and_then(|s| s.strip_suffix(".service"))
                .is_some_and(|s| !s.is_empty() && !s.contains('\n')),
            Self::Units(Family::Notification) => value
                .strip_prefix("notify-email@")
                .is_some_and(|s| !s.is_empty() && !s.contains('\n')),
            _ => self.selector().is_some_and(|(_, s)| s == value),
        }
    }
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Window {
    #[serde(rename = "1h")]
    Hour,
    #[serde(rename = "24h")]
    Day,
    #[serde(rename = "7d")]
    Week,
    #[serde(rename = "30d")]
    Month,
}
impl Window {
    fn seconds(self) -> u64 {
        match self {
            Self::Hour => 3600,
            Self::Day => 86400,
            Self::Week => 7 * 86400,
            Self::Month => 30 * 86400,
        }
    }
}

pub struct Read<'a> {
    source: &'a Source,
    filter: &'a str,
    end: u64,
    span: u64,
}
// Never pass arbitrary stream labels to the browser.
#[derive(Serialize, Deserialize, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Trace,
    Debug,
    Info,
    Notice,
    Warn,
    Error,
    Fatal,
}

impl Level {
    fn parse(raw: &str) -> Option<Self> {
        if raw.len() > 12 {
            return None;
        }
        Some(match raw.to_ascii_lowercase().as_str() {
            "trace" => Self::Trace,
            "debug" => Self::Debug,
            "info" | "information" => Self::Info,
            "notice" => Self::Notice,
            "warn" | "warning" => Self::Warn,
            "error" | "err" => Self::Error,
            "fatal" | "critical" | "crit" | "panic" | "alert" | "emerg" => Self::Fatal,
            _ => return None,
        })
    }
}

#[derive(Serialize, Deserialize, Debug)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Entry {
    // Decimal text preserves exact order across the JavaScript boundary.
    pub at_ns: String,
    pub line: String,
    pub shortened: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<Level>,
}
#[derive(Serialize, Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct Page {
    pub entries: Vec<Entry>,
    pub truncated: bool,
}

impl<'a> Read<'a> {
    /// The caller supplies only the current actor's permitted sources.
    pub fn history(
        allowed: &BTreeSet<Source>,
        source: &'a Source,
        filter: &'a str,
        window: Window,
        end: u64,
    ) -> Option<Self> {
        if !source.permitted(allowed) {
            return None;
        }
        source.selector()?;
        if filter.contains('\0') || filter.encode_utf16().count() > 200 {
            return None;
        }
        let span = window.seconds();
        end.checked_sub(span)?;
        end.checked_mul(1_000_000_000)?;
        Some(Self {
            source,
            filter,
            end,
            span,
        })
    }
    /// Tail boundaries use whole Unix seconds, like the fixed query reader.
    pub fn interval(
        allowed: &BTreeSet<Source>,
        source: &'a Source,
        filter: &'a str,
        start: u64,
        end: u64,
    ) -> Option<Self> {
        let span = end.checked_sub(start)?;
        if !(1..=60).contains(&span) {
            return None;
        }
        let mut read = Self::history(allowed, source, filter, Window::Hour, end)?;
        read.span = span;
        Some(read)
    }
    pub fn path(&self) -> String {
        let (label, value) = self.source.selector().expect("validated source");
        let op = if matches!(self.source, Source::Units(_)) {
            "=~"
        } else {
            "="
        };
        let mut query = format!("{{{label}{op}{}}}", serde_json::json!(value));
        if !self.filter.is_empty() {
            query.push_str(&format!(" |= {}", serde_json::json!(self.filter)));
        }
        format!("/loki/api/v1/query_range?query={}&start={}000000000&end={}000000000&direction=backward&limit={LIMIT}",crate::encode(&query),self.end-self.span,self.end)
    }
    pub fn project(&self, bytes: &[u8]) -> Option<Page> {
        let (key, _) = self.source.selector()?;
        let mut rows = labelled_ns(
            bytes,
            self.end,
            self.span,
            LIMIT,
            MAX_BODY,
            |labels, line| {
                if !self.source.matches(labels.get(key)?) || !line.contains(self.filter) {
                    return None;
                }
                // Validate every row before truncation. Redact entire lines before
                // imposing a display limit, even where the limit splits a credential.
                let mut clean = daedalus_redact::redact(line);
                let mut at = clean.len().min(4096);
                while !clean.is_char_boundary(at) {
                    at -= 1;
                }
                let shortened = at != clean.len();
                clean.truncate(at);
                Some((
                    clean,
                    shortened,
                    labels.get("level").and_then(|v| Level::parse(v)),
                ))
            },
        )?;
        rows.sort_by_key(|row| std::cmp::Reverse(row.0));
        if rows
            .first()
            .is_some_and(|(ns, _)| *ns >= self.end * 1_000_000_000)
        {
            return None;
        }
        let mut truncated = rows.len() > MAX_LINES;
        rows.truncate(MAX_LINES);
        let mut entries = Vec::with_capacity(rows.len());
        let mut budget = MAX_REPLY - 64;
        for (at, (line, shortened, level)) in rows {
            let entry = Entry {
                at_ns: at.to_string(),
                line,
                shortened,
                level,
            };
            let len = serde_json::to_vec(&entry).ok()?.len() + 1;
            if len > budget {
                truncated = true;
                break;
            }
            budget -= len;
            entries.push(entry);
        }
        entries.reverse();
        Some(Page { entries, truncated })
    }
}

pub mod tail;
pub mod wire;
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    const END: u64 = 1800000000;
    fn body(label: &str, value: &str, rows: Vec<(String, String)>) -> Vec<u8> {
        serde_json::to_vec(&json!({"status":"success","data":{"resultType":"streams","result":[{"stream":{(label):value},"values":rows}]}})).unwrap()
    }
    fn row(ns: u64, s: &str) -> (String, String) {
        ((END * 1_000_000_000 - ns).to_string(), s.to_string())
    }
    #[test]
    fn emits_only_known_levels() {
        let target = Source::Stack("demo".into());
        let allowed = BTreeSet::from([target.clone()]);
        let read = Read::history(&allowed, &target, "", Window::Hour, END).unwrap();
        for (level, expected) in [
            ("WARNING", Some(Level::Warn)),
            ("err", Some(Level::Error)),
            ("private-label", None),
        ] {
            let mut data: serde_json::Value =
                serde_json::from_slice(&body("stack", "demo", vec![row(1, "ok")])).unwrap();
            data["data"]["result"][0]["stream"]["level"] = json!(level);
            let page = read.project(&serde_json::to_vec(&data).unwrap()).unwrap();
            assert_eq!(page.entries[0].level, expected);
            assert!(!serde_json::to_string(&page)
                .unwrap()
                .contains("private-label"));
        }
    }
    #[test]
    fn source_and_filter_belong_to_the_approved_read() {
        let target = Source::Unit("daedalus-build@.service".into());
        let allowed = BTreeSet::from([target.clone()]);
        assert!(Read::history(
            &allowed,
            &Source::Stack("kernel".into()),
            "",
            Window::Month,
            END
        )
        .is_none());
        let read = Read::history(&allowed, &target, "literal", Window::Hour, END).unwrap();
        let rows = vec![row(5, "literal older"), row(1, "literal newer")];
        assert!(read
            .project(&body("unit", "unrelated", rows.clone()))
            .is_none());
        assert!(read
            .project(&body(
                "unit",
                "daedalus-build@.service",
                vec![row(1, "something else")]
            ))
            .is_none());
        let data = read
            .project(&body("unit", "daedalus-build@.service", rows))
            .unwrap();
        assert_eq!(data.entries[0].line, "literal older");
        assert_eq!(data.entries[1].at_ns, "1799999999999999999");
        assert!(!data.truncated);
        assert!(serde_json::from_str::<Source>(r#"{"units":".+"}"#).is_err());
        let bad = Source::Container("x\"} | logfmt".into());
        assert!(
            Read::history(&BTreeSet::from([bad.clone()]), &bad, "", Window::Hour, END).is_none()
        );
    }
    #[test]
    fn only_catalog_families_and_the_returned_unit_must_match() {
        for (family, good, bad) in [
            (
                Family::Enrollment,
                "daedalus-enrollment-activate.service",
                "daedalus-enrollment-approve.service",
            ),
            (
                Family::Garage,
                "garage-bootstrap.service",
                "garage-bootstrapXservice",
            ),
            (
                Family::Notification,
                "notify-email@1.service",
                "other@1.service",
            ),
        ] {
            let source = Source::Units(family);
            let allowed = BTreeSet::from([source.clone()]);
            let read = Read::history(&allowed, &source, "", Window::Week, END).unwrap();
            assert!(read
                .project(&body("unit", good, vec![row(1, "ok")]))
                .is_some());
            assert!(read
                .project(&body("unit", bad, vec![row(1, "ok")]))
                .is_none());
        }
    }
    #[test]
    fn a_registry_names_one_of_many_without_listing_each() {
        let unit = |s: &str| Source::Unit(s.into());
        let allowed = BTreeSet::from([
            unit("mail@.service"),
            unit("backup.service"),
            Source::Units(Family::System),
        ]);
        for name in [
            "backup.service",
            "mail@backup.service.service",
            "systemd-journald.service",
        ] {
            assert!(unit(name).permitted(&allowed), "{name}");
        }
        for name in [
            "podman-chat.service",
            "user@1000.service",
            "mail@backup.timer",
            "systemd-journald.socket",
        ] {
            assert!(!unit(name).permitted(&allowed), "{name}");
        }
        assert!(!Source::Container("backup.service".into()).permitted(&allowed));
        // The answer must still carry the unit that was asked for.
        let source = unit("systemd-journald.service");
        let read = Read::history(&allowed, &source, "", Window::Hour, END).unwrap();
        let rows = vec![row(1, "ok")];
        assert!(read
            .project(&body("unit", "systemd-journald.service", rows.clone()))
            .is_some());
        assert!(read
            .project(&body("unit", "systemd-logind.service", rows))
            .is_none());
    }
    #[test]
    fn truncation_is_visible_and_keeps_most_recent_complete_utf8() {
        let source = Source::Container("example".into());
        let allowed = BTreeSet::from([source.clone()]);
        let read = Read::history(&allowed, &source, "", Window::Day, END).unwrap();
        let line = "例".repeat(1500);
        let page = read
            .project(&body(
                "container",
                "example",
                (0..=200).map(|n| row(n + 1, &line)).collect(),
            ))
            .unwrap();
        assert!(page.truncated && page.entries.iter().all(|r| r.shortened));
        assert_eq!(page.entries.last().unwrap().at_ns, row(1, "").0);
        assert!(serde_json::to_vec(&page).unwrap().len() <= MAX_REPLY);
    }
}
