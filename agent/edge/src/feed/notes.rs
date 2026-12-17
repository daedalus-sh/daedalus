//! Operator comparison only. A full window and truncated notes are two
//! separate kinds of incomplete coverage. Neither authorizes an upgrade.
use super::{source, Snapshot, Source};
use daedalus_queries::release::{notes, Coverage, Release};
use serde_json::{json, Value};
use std::{io, sync::Arc};

const DISPLAY: usize = 8;

pub(super) fn project(
    source: &Source,
    view: &Snapshot,
    version: Option<&str>,
) -> io::Result<Value> {
    let range = view
        .range(source, version.unwrap_or_default())
        .map_err(io::Error::other)?;
    let note = match version {
        Some(v) if !range.running_known => Some(
            source
                .unplaced_note(v)
                .ok_or_else(|| io::Error::other("cannot place installed version"))?,
        ),
        _ => None,
    };
    let prefix = source.rule().prefix.unwrap_or("v");
    let numeric = |r: Release<'_>| {
        r.version_tag
            .strip_prefix(prefix)
            .unwrap_or(r.version_tag)
            .to_owned()
    };
    let installed = version
        .filter(|_| range.running_known)
        .and_then(|v| source.running(v, &view.page.releases));
    let visible = if version.is_none() && source.notes_when_unknown {
        &range.unpositioned
    } else {
        &range.newer
    };
    let mut releases = Vec::new();
    for row in visible
        .iter()
        .rev()
        .copied()
        .chain(range.installed)
        .take(DISPLAY)
    {
        let date = view
            .page
            .releases
            .iter()
            .find(|r| r.tag_name == row.tag && r.html_url == row.link)
            .and_then(|r| r.published_at.as_deref())
            .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
            .map(|time| time.date_naive().to_string())
            .unwrap_or_default();
        let mut item = notes::parse(row.notes.unwrap_or_default());
        item["version"] = json!(numeric(row));
        item["url"] = json!(row.link);
        item["date"] = json!(date);
        releases.push(item);
    }
    let behind = range.newer.iter().copied().map(numeric).collect::<Vec<_>>();
    Ok(json!({
        "gap":{"installed":installed, "latest":range.latest_seen.map(numeric), "behind":behind,
               "releases":releases,"note":note},
        "partial":range.coverage==Coverage::Partial,
        "runningKnown":range.running_known,
        "notesOmitted":visible.len()+usize::from(range.installed.is_some())>DISPLAY,
        "installedFound":range.installed.is_some(),
        "stale":range.stale, "ageSeconds":view.age
    }))
}

pub(super) fn check(args: &[String]) -> io::Result<()> {
    let (component, version) = match args {
        [id] => (id, None),
        [id, v] if !v.is_empty() && v.len() <= 128 && v.bytes().all(|b| b.is_ascii_graphic()) => {
            (id, Some(v.as_str()))
        }
        _ => {
            return Err(io::Error::other(
                "expected component and optional installed version",
            ))
        }
    };
    let binding = source(component)?;
    if binding.branch.is_some() {
        return Err(io::Error::other("not a release source"));
    }
    let page = binding
        .fetch()
        .map_err(|_| io::Error::other("release check failed"))?;
    let view = Snapshot {
        page: Arc::new(page),
        age: 0,
        failed_refresh: None,
    };
    println!("{}", project(&binding, &view, version)?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn snapshot() -> Snapshot {
        let page=source("alloy").unwrap().decode(serde_json::to_vec(&(0..11)
            .map(|i|json!({
                "tag_name":format!("v1.0.{i}"),"html_url":format!("https://github.com/grafana/alloy/releases/tag/v1.0.{i}"),
                "published_at":"2026-01-02T00:00:00Z","body":"## Changes\n- Some notes",
                "draft":i==10,"prerelease":i==8
            })).collect::<Vec<_>>()).unwrap().as_slice(),true).unwrap();
        Snapshot {
            page: Arc::new(page),
            age: 17,
            failed_refresh: Some(super::super::Failure::Unavailable),
        }
    }
    #[test]
    fn unplaced_calendar_tag_is_a_warning_without_an_upgrade_list() {
        let binding = source("hermes-agent").unwrap();
        let view = Snapshot {
            page: Arc::new(binding.decode(&b"[]"[..], false).unwrap()),
            age: 0,
            failed_refresh: None,
        };
        let row = project(&binding, &view, Some("v2026.9.15")).unwrap();
        assert_eq!(row["runningKnown"], false);
        assert_eq!(row["gap"]["installed"], Value::Null);
        assert_eq!(row["gap"]["behind"], json!([]));
        assert_eq!(row["gap"]["note"],"v2026.9.15 is not among NousResearch/hermes-agent's releases — cannot say how far behind");
        for bad in ["latest", "v1..2", "1.2.3?x", "1.2.3\n"] {
            assert!(project(&binding, &view, Some(bad)).is_err());
        }
    }

    #[test]
    fn distinguishes_missing_installed_notes_from_hidden_older_releases() {
        let binding = source("alloy").unwrap();
        let view = snapshot();
        let all = project(&binding, &view, Some("1.0.0")).unwrap();
        assert_eq!(all["gap"]["latest"], "1.0.9");
        assert_eq!(all["gap"]["behind"].as_array().unwrap().len(), 8);
        assert_eq!(all["gap"]["releases"].as_array().unwrap().len(), 8);
        assert_eq!(all["gap"]["releases"][0]["date"], "2026-01-02");
        for key in ["stale", "partial", "notesOmitted", "installedFound"] {
            assert_eq!(all[key], true);
        }
        let prior = project(&binding, &view, Some("1.0.8")).unwrap();
        assert_eq!(prior["gap"]["behind"], json!(["1.0.9"]));
        assert_eq!(prior["gap"]["releases"][1]["version"], "1.0.8");
        assert_eq!(prior["notesOmitted"], false);
        let missing = project(&binding, &view, Some("1.0.12")).unwrap();
        assert_eq!(missing["installedFound"], false);
        assert_eq!(missing["notesOmitted"], false);
        assert!(project(&binding, &view, Some("latest")).is_err());
    }
}
