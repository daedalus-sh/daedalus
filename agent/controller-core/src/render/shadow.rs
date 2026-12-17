//! Passive comparison on the local controller channel. The caller provides
//! both inputs and reference answers. No store reads, paths, or privileges.
//! Only fixed categories leave this module, including on malformed input.
use super::{nodes, preview, registry};
use crate::apply::files::{ChangeSet, Rendered};
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeSet;

#[derive(Debug, PartialEq, Eq)]
pub enum Difference {
    Invalid,
    Changed,
    Site,
    Blocked,
    Files,
    Summary,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    before: Value,
    desired: Value,
    records: Value,
    manifest: Value,
    moved: BTreeSet<String>,
    rows: Value,
    nodes: Baseline,
    running: Option<String>,
    expected: Value,
    candidate: Option<Candidate>,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Baseline {
    Missing,
    Unreadable,
    Read(String),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Candidate {
    summary: String,
    files: String,
}

fn summary(changes: &[preview::Change]) -> String {
    match changes {
        [] => "no-op re-export".into(),
        [one] if matches!(one.name.as_str(), "site" | "nodes") => one.fields.join(", "),
        [one] => format!("{}: {}", one.name, one.fields.join(", ")),
        many => format!(
            "{} apps updated ({})",
            many.len(),
            many.iter()
                .map(|c| c.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

pub fn compare(snapshot: &str) -> Result<(), Difference> {
    use Difference::*;
    if snapshot.len() > 512 * 1024 {
        return Err(Invalid);
    }
    let input: Input = serde_json::from_str(snapshot).map_err(|_| Invalid)?;
    // The legacy read conflates an absent baseline and a read error.
    // Don't record a match until we have a confirmed committed document.
    if !input.before.is_object() {
        return Err(Invalid);
    }
    let actual = preview::apply(preview::Snapshot {
        committed: Some(&input.before),
        desired: &input.desired,
        records: &input.records,
        manifest: &input.manifest,
        secrets_moved: &input.moved,
        machines: &input.rows,
        nodes_file: match &input.nodes {
            Baseline::Read(s) => preview::NodesFile::Read(s.as_bytes()),
            Baseline::Missing => preview::NodesFile::Missing,
            Baseline::Unreadable => preview::NodesFile::Unreadable,
        },
        running: input.running.as_deref(),
    })
    .ok_or(Invalid)?;
    let reference = &input.expected;
    let answer = serde_json::to_value(&actual).map_err(|_| Invalid)?;
    for (field, mismatch) in [("changed", Changed), ("site", Site), ("blocked", Blocked)] {
        if reference.get(field) != answer.get(field) {
            return Err(mismatch);
        }
    }
    if let Some(candidate) = input.candidate {
        if actual.blocked.is_some() || actual.changed.is_empty() {
            return Err(Blocked);
        }
        if summary(&actual.changed) != candidate.summary {
            return Err(Summary);
        }
        // Freeze the legacy timestamp and provenance for this render.
        // The stamp itself is no proof of the actual Git revision.
        let files: Value = serde_json::from_str(&candidate.files).map_err(|_| Invalid)?;
        let facts = serde_json::from_str(files["daedalus.json"].as_str().ok_or(Invalid)?)
            .map_err(|_| Invalid)?;
        let site = if actual.site.is_empty() {
            None
        } else {
            Some(super::site(&input.desired).ok_or(Invalid)?)
        };
        let rendered = Rendered {
            change: ChangeSet::Registry {
                apps: &registry::render(&input.records).ok_or(Invalid)?,
                nodes: &nodes::render(&input.rows).ok_or(Invalid)?,
            },
            site: site.as_deref(),
            readme: &super::readme(&input.desired).ok_or(Invalid)?,
            stamp: &super::stamp(&facts).ok_or(Invalid)?,
        };
        if !rendered.matches(candidate.files.as_bytes()) {
            return Err(Files);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_malformed_unbounded_and_missing_snapshots() {
        for raw in ["{}", "null", "{", &" ".repeat(512 * 1024 + 1)] {
            assert_eq!(compare(raw), Err(Difference::Invalid));
        }
    }
}
