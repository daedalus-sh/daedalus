//! How many lines a read of the log viewer covers: by level over time, and
//! by where they come from. Counts say nothing of what a line holds, so a log
//! the viewer may not open is counted as `hidden`, without its name.
use super::{Level, Read, Source};
use crate::prom::{rows, Series};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

const SOURCES: usize = 1024;
/// The labels that say which log a line is from.
const BY: &str = "container, unit, job, stack, level";
/// Seconds a count may take. A month of every log takes about twenty.
pub const LONGEST: u64 = 45;
/// Bars of the chart, at most.
const BARS: u64 = 60;

#[derive(Serialize, Deserialize, Debug, PartialEq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Counts {
    /// Unix seconds: the first bar starts here, the last ends at `to`.
    pub from: u64,
    pub to: u64,
    /// Seconds in a bar.
    pub step: u64,
    /// Per level, oldest first. `other` is lines that name none.
    pub levels: BTreeMap<String, Vec<u64>>,
    /// The loudest first.
    pub sources: Vec<From>,
    /// Lines of logs this viewer does not open.
    pub hidden: u64,
}
#[derive(Serialize, Deserialize, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct From {
    pub source: Source,
    pub lines: u64,
    pub errors: u64,
    pub warnings: u64,
}

fn level(row: &Series) -> &'static str {
    match row.metric.get("level").and_then(|l| Level::parse(l)) {
        Some(Level::Error | Level::Fatal) => "error",
        Some(Level::Warn) => "warn",
        Some(Level::Info | Level::Notice) => "info",
        Some(Level::Debug | Level::Trace) => "debug",
        None => "other",
    }
}
fn count(text: &str) -> Option<u64> {
    text.parse().ok().filter(|n| *n <= 9_007_199_254_740_991)
}

impl Read<'_> {
    pub fn step(&self) -> u64 {
        match self.span {
            86_400 => 1800,
            604_800 => 3 * 3600,
            2_592_000 => 12 * 3600,
            span => span.div_ceil(BARS).max(1),
        }
    }
    pub fn over_time(&self) -> String {
        let (step, query) = (self.step(), self.lines());
        let query = format!("sum by (level) (count_over_time({query} [{step}s]))");
        format!(
            "/loki/api/v1/query_range?query={}&start={}000000000&end={}000000000&step={step}",
            crate::encode(&query),
            self.end - self.span + step,
            self.end
        )
    }
    /// What ran once under a name of its own (a trial container, a session) is
    /// added up at the store: a month holds tens of thousands of such names,
    /// and none of them is a log the viewer lists.
    pub fn by_source(&self) -> String {
        let query = format!(
            "sum by ({BY}) (count_over_time({} [{}s]))",
            self.lines(),
            self.span
        );
        let query = [
            ("container", "stack", "adhoc"),
            ("unit", "stack", "adhoc"),
            ("unit", "unit", "(run|session)-.+"),
        ]
        .iter()
        .fold(query, |q, (label, of, once)| {
            format!(r#"label_replace({q}, "{label}", "", "{of}", "{once}")"#)
        });
        let query = format!("sum by ({BY}) ({query})");
        format!(
            "/loki/api/v1/query?query={}&time={}000000000",
            crate::encode(&query),
            self.end
        )
    }
    pub fn count(&self, over_time: &[u8], by_source: &[u8]) -> Option<Counts> {
        let (from, step) = (self.end - self.span, self.step());
        let bars = usize::try_from(self.span.div_ceil(step)).ok()?;
        let mut levels = BTreeMap::<String, Vec<u64>>::new();
        for row in rows(over_time, "matrix", 64, super::MAX_BODY)? {
            let bar = levels
                .entry(level(&row).into())
                .or_insert_with(|| vec![0; bars]);
            for (t, v) in &row.values? {
                // The store may move both ends out to a whole step.
                let Some(at) = t.checked_sub(from + 1) else {
                    continue;
                };
                let at = usize::try_from(at / step).ok()?.min(bars - 1);
                bar[at] = bar[at].checked_add(count(v)?)?;
            }
        }
        let mut found = BTreeMap::<Source, From>::new();
        let mut hidden = 0u64;
        for row in rows(by_source, "vector", SOURCES * 4, super::MAX_BODY)? {
            let lines = count(&row.value.as_ref()?.1)?;
            let Some(source) = Source::of(&row.metric).filter(|s| s.permitted(self.allowed)) else {
                hidden = hidden.checked_add(lines)?;
                continue;
            };
            let one = found.entry(source.clone()).or_insert(From {
                source,
                lines: 0,
                errors: 0,
                warnings: 0,
            });
            one.lines = one.lines.checked_add(lines)?;
            match level(&row) {
                "error" => one.errors += lines,
                "warn" => one.warnings += lines,
                _ => {}
            }
        }
        let mut sources: Vec<_> = found.into_values().collect();
        sources.sort_by_key(|s| std::cmp::Reverse(s.lines));
        sources.truncate(SOURCES);
        Some(Counts {
            from,
            to: self.end,
            step,
            levels,
            sources,
            hidden,
        })
    }
    /// A reply names only logs the caller may open.
    pub fn admits(&self, counts: &Counts) -> bool {
        let allowed: &BTreeSet<Source> = self.allowed;
        counts.to == self.end
            && counts.from + self.span == self.end
            && counts.sources.iter().all(|s| s.source.permitted(allowed))
    }
}

#[cfg(test)]
mod tests {
    use super::super::Window;
    use super::*;
    use serde_json::json;
    const END: u64 = 1_800_000_000;

    #[test]
    fn counts_by_level_and_by_source_and_names_no_hidden_one() {
        let allowed = BTreeSet::from([
            Source::Container("web".into()),
            Source::Unit("a.service".into()),
        ]);
        let read = Read::history(&allowed, &Source::Home(true), "", Window::Hour, END).unwrap();
        assert_eq!(read.step(), 60);
        // As the store is asked: a trial container's own name never leaves it.
        let asked = read.by_source();
        assert_eq!(asked.matches("label_replace").count(), 3);
        assert!(asked.contains("adhoc"));
        let time = json!({"status":"success","data":{"resultType":"matrix","result":[
            {"metric":{"level":"error"},"values":[[END - 3540, "2"],[END, "3"]]},
            {"metric":{"level":"unknown"},"values":[[END + 60, "7"]]},
        ]}});
        let by = json!({"status":"success","data":{"resultType":"vector","result":[
            {"metric":{"container":"web","unit":"podman-web.service","level":"error"},"value":[END,"5"]},
            {"metric":{"container":"web","level":"info"},"value":[END,"10"]},
            {"metric":{"unit":"a.service","level":"warning"},"value":[END,"1"]},
            {"metric":{"container":"private","level":"info"},"value":[END,"4"]},
        ]}});
        let got = read
            .count(time.to_string().as_bytes(), by.to_string().as_bytes())
            .unwrap();
        assert_eq!(got.levels["error"].len(), 60);
        assert_eq!((got.levels["error"][0], got.levels["error"][59]), (2, 3));
        assert_eq!(got.levels["other"][59], 7);
        assert_eq!(got.hidden, 4);
        assert_eq!(got.sources.len(), 2);
        assert_eq!((got.sources[0].lines, got.sources[0].errors), (15, 5));
        assert_eq!(got.sources[1].warnings, 1);
        assert!(read.admits(&got));
        assert!(!serde_json::to_string(&got).unwrap().contains("private"));
    }
}
