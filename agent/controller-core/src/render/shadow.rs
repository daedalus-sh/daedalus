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
    /// Present when the controller writes nodes.json (wave 6.3.3): the file
    /// the running generation was built from, as the `nodes` export holds
    /// it. Absent, the Apply writes it (`preview::Writer::Legacy`).
    #[serde(default)]
    core: Option<Built>,
    /// `modules.json` as committed (`preview::Snapshot::modules`).
    #[serde(default)]
    modules: Option<Value>,
    /// The draft's network.json edit (its `networkFile` member, or null)
    /// and the committed file it lays over. Absent: no edit.
    #[serde(default)]
    network: Option<Net>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Net {
    file: Baseline,
    edit: Value,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Built {
    sha256: Option<String>,
    nodes: Value,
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
        [one] if matches!(one.name.as_str(), "site" | "nodes" | "network") => one.fields.join(", "),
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
    let net_draft = input
        .network
        .as_ref()
        .filter(|n| !n.edit.is_null())
        .map(|n| serde_json::json!({ crate::apply::network::MEMBER: n.edit }));
    let net = crate::apply::network::plan(
        match input.network.as_ref().map(|n| &n.file) {
            Some(Baseline::Read(s)) => crate::apply::network::Committed::Read(s.as_bytes()),
            Some(Baseline::Unreadable) => crate::apply::network::Committed::Unreadable,
            Some(Baseline::Missing) | None => crate::apply::network::Committed::Missing,
        },
        net_draft.as_ref(),
    );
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
        writer: match &input.core {
            None => preview::Writer::Legacy,
            // The app's inputs carry no bindings: compared as unknown.
            Some(built) => preview::Writer::Core {
                built_sha: built.sha256.as_deref(),
                built: &built.nodes,
                built_bindings: None,
            },
        },
        running: input.running.as_deref(),
        modules: input.modules.as_ref(),
        network: match &net {
            Ok(None) => preview::Network::Unchanged,
            Ok(Some(p)) => preview::Network::Planned(p),
            Err(reason) => preview::Network::Blocked(reason),
        },
        // Compared beside Node, whose Apply keeps the keys in site.json.
        module_keys: preview::ModuleKeys::Unchanged,
        keys_in: preview::KeysIn::Site,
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
        // The controller's commit is the file: an Apply carries none.
        let nodes_file = match input.core {
            None => Some(nodes::render(&input.rows).ok_or(Invalid)?),
            Some(_) => None,
        };
        let rendered = Rendered {
            change: ChangeSet::Registry {
                apps: &registry::render(&input.records).ok_or(Invalid)?,
                nodes: nodes_file.as_deref(),
            },
            site: site.as_deref(),
            network: net
                .as_ref()
                .ok()
                .and_then(|n| n.as_ref())
                .map(|n| n.render.as_bytes()),
            // The Node Apply this compares never writes modules.json.
            modules: None,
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
    fn the_core_writer_is_compared_as_the_box_runs_it() {
        // nodes.json already holds the table (the controller committed it);
        // the generation running was built before the machine joined.
        let rows = json!([{"id":"0000000000000000","name":"desktop","os":"linux","providers":{}}]);
        let text = String::from_utf8(nodes::render(&rows).unwrap()).unwrap();
        let mut input = snapshot();
        input["desired"] = input["before"].clone();
        input["rows"] = rows;
        input["nodes"] = json!({ "read": text });
        input["core"] = json!({"sha256": null, "nodes": []});
        input["expected"] = json!({
            "changed": [{"name": "nodes", "fields": ["desktop joined"]}],
            "site": [],
            "blocked": null
        });
        assert_eq!(compare(&input.to_string()), Ok(()));
        // Measured as the legacy writer, the file is the table: no change.
        let mut legacy = input.clone();
        legacy.as_object_mut().unwrap().remove("core");
        assert_eq!(compare(&legacy.to_string()), Err(Difference::Changed));
        // The core writer's Apply carries no nodes.json.
        let facts = json!({"writtenBy":{"actor":"op","door":"apply"},
            "writtenAt":"2026-09-01T00:00:00Z","engine":{"version":null,"head":null,"dirty":null,"branch":null},
            "config":{"revision":null},"nixos":{"version":null}});
        let text_of = |b: Option<Vec<u8>>| String::from_utf8(b.unwrap()).unwrap();
        let files = |with_nodes: bool| {
            let mut f = json!({
                "apps.json": text_of(registry::render(&json!([]))),
                "README.md": text_of(super::super::readme(&input["desired"])),
                "daedalus.json": text_of(super::super::stamp(&facts)),
            });
            if with_nodes {
                f["nodes.json"] = json!(text);
            }
            f.to_string()
        };
        let mut apply = input.clone();
        apply["candidate"] = json!({"summary": "desktop joined", "files": files(false)});
        assert_eq!(compare(&apply.to_string()), Ok(()));
        apply["candidate"]["files"] = json!(files(true));
        assert_eq!(compare(&apply.to_string()), Err(Difference::Files));
    }

    #[test]
    fn rosters_are_worded_against_the_module_settings() {
        let mut input = snapshot();
        input["desired"] = input["before"].clone();
        let a = json!({"name": "alice", "uuid": "a"});
        let b = json!({"name": "bob", "uuid": "b"});
        input["desired"]["modules"] = json!({"players": {"mc": [a, b]}});
        input["modules"] = json!({"managedBy": "daedalus", "version": 1,
            "modules": {"mc": {"enabled": true, "parts": {}, "settings": {"players": [a]}}}});
        input["expected"] = json!({
            "changed": [{"name": "site", "fields": ["mc: bob in"]}],
            "site": ["modules.players"],
            "blocked": null
        });
        assert_eq!(compare(&input.to_string()), Ok(()));
        // Emptied over the settings: everyone named there goes.
        input["desired"]["modules"] = json!({"players": {"mc": []}});
        input["expected"]["changed"] = json!([{"name": "site", "fields": ["mc: alice out"]}]);
        assert_eq!(compare(&input.to_string()), Ok(()));
    }

    #[test]
    fn refuses_malformed_unbounded_and_missing_snapshots() {
        for raw in ["{}", "null", "{", &" ".repeat(512 * 1024 + 1)] {
            assert_eq!(compare(raw), Err(Difference::Invalid));
        }
    }

    #[test]
    fn compares_a_network_edit() {
        let file = "{\"managedBy\":\"daedalus\",\"version\":1,\n  \"exits\": {},\n  \"overrides\": {}\n}\n";
        let mut s = snapshot();
        s["network"] = json!({"file": {"read": file},
            "edit": {"exits": {}, "overrides": {"runs": {"sonarr": {"exit": "gluetun"}}}}});
        s["expected"]["changed"] = json!([
            {"name": "site", "fields": ["mail.sender"]},
            {"name": "network", "fields": ["sonarr through gluetun"]}
        ]);
        assert_eq!(compare(&s.to_string()), Ok(()));
        // A file that cannot be read is a blocked Apply, worded on the bar.
        s["network"]["file"] = json!("unreadable");
        assert_eq!(compare(&s.to_string()), Err(Difference::Changed));
        // No edit: the file is not looked at.
        s["network"]["edit"] = Value::Null;
        s["expected"]["changed"] = json!([{"name": "site", "fields": ["mail.sender"]}]);
        assert_eq!(compare(&s.to_string()), Ok(()));
    }
}
