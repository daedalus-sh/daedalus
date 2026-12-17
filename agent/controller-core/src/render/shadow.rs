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

/// The commit subject's words for what an Apply carries (the app's `summarise`).
pub fn summary(changes: &[preview::Change]) -> String {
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
        writer: preview::Writer::Legacy,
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
                nodes: Some(&nodes::render(&input.rows).ok_or(Invalid)?),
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

    use serde_json::json;

    /// A committed site (render.rs's fixture: the shape `site/site.json`
    /// has on a host), a draft that changes the mail sender, no app rows,
    /// no machines and no nodes.json, and the reference answer the legacy
    /// preview gives for it.
    fn snapshot() -> Value {
        let before = json!({"schemaVersion":1,
        "identity":{"hostname":"box","baseDomain":"example.test","operator":{"group":"users","user":"operator"},"timezone":"UTC","owner":"org"},
        "network":{"wanHost":"example.test","lanIp":"192.0.2.1","gateway":null,"interface":null,
         "dhcp":{"active":false,"router":"","start":"","end":"","leaseTime":""},
         "dnsUpstreams":["192.0.2.2","192.0.2.1"],"ddns":{"host":"box.example.test","interval":"300s"}},
        "mail":{"sender":"a@example.test","alertTo":"b@example.test"},
        "cloudflare":{"accountId":"one","zoneId":"two","tunnelId":"three"}});
        let mut desired = before.clone();
        desired["mail"]["sender"] = json!("c@example.test");
        json!({
            "before": before,
            "desired": desired,
            "records": [],
            "manifest": [],
            "moved": [],
            "rows": [],
            "nodes": "missing",
            "running": null,
            "expected": {
                "changed": [{"name": "site", "fields": ["mail.sender"]}],
                "site": ["mail.sender"],
                "blocked": null
            },
            "candidate": null
        })
    }

    #[test]
    fn matches_a_reference_answer_that_agrees() {
        assert_eq!(compare(&snapshot().to_string()), Ok(()));
        // An unchanged draft agrees with an empty answer too.
        let mut same = snapshot();
        same["desired"] = same["before"].clone();
        same["expected"] = json!({"changed": [], "site": [], "blocked": null});
        assert_eq!(compare(&same.to_string()), Ok(()));
    }

    #[test]
    fn names_the_field_that_disagrees() {
        let cases = [
            ("changed", json!([]), Difference::Changed),
            ("site", json!(["mail.alertTo"]), Difference::Site),
            (
                "blocked",
                json!("an apply is already running"),
                Difference::Blocked,
            ),
        ];
        for (field, wrong, expected) in cases {
            let mut input = snapshot();
            input["expected"][field] = wrong;
            assert_eq!(compare(&input.to_string()), Err(expected), "{field}");
        }
        let mut busy = snapshot();
        busy["running"] = json!("building");
        assert_eq!(compare(&busy.to_string()), Err(Difference::Blocked));
        let mut candidate = snapshot();
        candidate["candidate"] = json!({"summary": "mail.alertTo", "files": "{}"});
        assert_eq!(compare(&candidate.to_string()), Err(Difference::Summary));
    }

    #[test]
    fn refuses_malformed_unbounded_and_missing_snapshots() {
        for raw in ["{}", "null", "{", &" ".repeat(512 * 1024 + 1)] {
            assert_eq!(compare(raw), Err(Difference::Invalid));
        }
    }
}
