use super::*;
use crate::render::preview::{NodesFile, Writer};

/// render.rs's fixture: the shape `site/site.json` has on a host.
fn committed() -> Value {
    json!({"schemaVersion":1,
    "identity":{"hostname":"box","baseDomain":"example.test","operator":{"group":"users","user":"operator"},"timezone":"UTC","owner":"org"},
    "network":{"wanHost":"example.test","lanIp":"192.0.2.1","gateway":null,"interface":null,
     "dhcp":{"active":false,"router":"","start":"","end":"","leaseTime":""},
     "dnsUpstreams":["192.0.2.2","192.0.2.1"],"ddns":{"host":"box.example.test","interval":"300s"}},
    "mail":{"sender":"a@example.test","alertTo":"b@example.test"},
    "cloudflare":{"accountId":"one","zoneId":"two","tunnelId":"three"}})
}

fn facts() -> Value {
    json!({"engine":{"version":"1.0.0","head":"abc","dirty":false,"branch":"main"},
           "config":{"revision":"def"},"nixos":{"version":"26.11"}})
}

fn base() -> Base {
    Base {
        head: Some("0".repeat(40)),
        files: BTreeMap::from([
            ("site.json", "1".repeat(64)),
            ("nodes.json", "absent".into()),
        ]),
    }
}

struct Fixture {
    committed: Value,
    draft: Option<Value>,
    records: Value,
    registry: String,
    manifest: Value,
    moved: BTreeSet<String>,
    machines: Value,
    built: Value,
}

impl Fixture {
    fn new() -> Self {
        let records = json!([]);
        Self {
            committed: committed(),
            draft: None,
            registry: String::from_utf8(registry::render(&records).unwrap()).unwrap(),
            records,
            manifest: json!([]),
            moved: BTreeSet::new(),
            machines: json!([]),
            built: json!([]),
        }
    }
    fn inputs<'a>(&'a self, writer: Writer<'a>, running: Option<&'a str>) -> Inputs<'a> {
        Inputs {
            committed: Some(&self.committed),
            running_site: &self.committed,
            draft: self.draft.as_ref(),
            records: &self.records,
            registry: &self.registry,
            manifest: &self.manifest,
            secrets_moved: &self.moved,
            machines: &self.machines,
            nodes_file: NodesFile::Missing,
            writer,
            running,
            modules: None,
            network: crate::apply::network::Committed::Missing,
        }
    }
}

fn binding<'a>(actor: &'a str, b: &'a Base, f: &'a Value, commit: bool) -> Binding<'a> {
    Binding {
        actor,
        backend_version: "test",
        epoch: "apply-executor/1",
        base: b,
        generation: "/nix/store/x-nixos-system",
        commit,
        written_at: "2026-12-17T00:00:00.000Z",
        facts: f,
    }
}

fn mail_draft() -> Value {
    let mut d = committed();
    d["mail"]["sender"] = json!("c@example.test");
    d
}

#[test]
fn the_overlay_is_siteedit() {
    // No draft: the base, with the blocks the decoder fills in.
    let plain = desired(&committed(), None).unwrap();
    assert_eq!(plain["mail"], committed()["mail"]);
    assert_eq!(plain["github"], json!({"app": null, "trustedAccounts": []}));
    assert_eq!(plain["network"]["dailyResetAt"], "");
    assert_eq!(plain["commits"], json!({"author": "box"}));
    // Editable fields come from the draft; others stay the base's.
    let mut draft = mail_draft();
    draft["identity"]["hostname"] = json!("elsewhere");
    let out = desired(&committed(), Some(&draft)).unwrap();
    assert_eq!(out["mail"]["sender"], "c@example.test");
    assert_eq!(out["identity"]["hostname"], "box");
    // A field the draft lacks is dropped, beside the filled blocks.
    let mut lacking = committed();
    lacking["mail"].as_object_mut().unwrap().remove("alertTo");
    let out = desired(&committed(), Some(&lacking)).unwrap();
    assert!(out["mail"].get("alertTo").is_none());
    assert_eq!(out["github"], json!({"app": null}));
    assert_eq!(out["modules"], json!({}));
    // A null step becomes an object; a scalar step is refused.
    let mut null_step = committed();
    null_step["network"]["dhcp"] = Value::Null;
    let out = desired(&null_step, Some(&committed())).unwrap();
    assert_eq!(out["network"]["dhcp"], committed()["network"]["dhcp"]);
    let mut scalar = committed();
    scalar["network"]["dhcp"] = json!("x");
    assert!(desired(&scalar, Some(&committed())).is_none());
    // A block the decoder would refuse is refused here too.
    let mut null_block = committed();
    null_block["oidc"] = Value::Null;
    assert!(desired(&null_block, None).is_none());
    assert!(desired(&json!([]), None).is_none());
}

#[test]
fn the_preview_names_the_site_field() {
    let mut f = Fixture::new();
    f.draft = Some(mail_draft());
    let p = preview(&f.inputs(Writer::Legacy, None)).unwrap();
    let shown = serde_json::to_value(&p.preview).unwrap();
    assert_eq!(
        shown,
        json!({"changed":[{"name":"site","fields":["mail.sender"]}],"site":["mail.sender"],"blocked":null})
    );
}

#[test]
fn a_plan_carries_the_apps_files_and_binds_them() {
    let mut f = Fixture::new();
    f.draft = Some(mail_draft());
    let (b, facts) = (base(), facts());
    for (writer, nodes) in [
        (Writer::Legacy, true),
        (
            Writer::Core {
                built_sha: None,
                built: &f.built,
            },
            false,
        ),
    ] {
        let planned = plan(&f.inputs(writer, None), &binding("op", &b, &facts, true)).unwrap();
        assert_eq!(planned.summary, "mail.sender");
        let keys: Vec<_> = planned.files.keys().copied().collect();
        let mut want = vec!["README.md", "apps.json", "daedalus.json", "site.json"];
        if nodes {
            want.push("nodes.json");
            want.sort_unstable();
        }
        assert_eq!(keys, want);
        let site: Value = serde_json::from_str(&planned.files["site.json"]).unwrap();
        assert_eq!(site["mail"]["sender"], "c@example.test");
        let stamp: Value = serde_json::from_str(&planned.files["daedalus.json"]).unwrap();
        assert_eq!(stamp["writtenBy"], json!({"actor":"op","door":"apply"}));
        let body: Value = serde_json::from_str(
            &payload(
                &planned,
                &binding("op", &b, &facts, true),
                "0123456789abcdef",
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(body["operation"], "0123456789abcdef");
        assert_eq!(body["base"]["files"]["nodes.json"], "absent");
        assert_eq!(body["commit"], true);
    }
}

#[test]
fn the_digest_moves_with_every_binding() {
    let mut f = Fixture::new();
    f.draft = Some(mail_draft());
    let (b, facts) = (base(), facts());
    let digest = |actor, b: &Base, commit| {
        plan(
            &f.inputs(Writer::Legacy, None),
            &binding(actor, b, &facts, commit),
        )
        .unwrap()
        .digest
    };
    let first = digest("op", &b, true);
    assert_eq!(first, digest("op", &b, true));
    assert_ne!(first, digest("other", &b, true));
    assert_ne!(first, digest("op", &b, false));
    let mut moved = b.clone();
    moved.head = Some("f".repeat(40));
    assert_ne!(first, digest("op", &moved, true));
}

#[test]
fn refusals_are_the_apps() {
    let (b, facts) = (base(), facts());
    let mut f = Fixture::new();
    // Nothing to carry.
    assert_eq!(
        plan(
            &f.inputs(Writer::Legacy, None),
            &binding("op", &b, &facts, true)
        )
        .err(),
        Some(Refusal::Noop)
    );
    f.draft = Some(mail_draft());
    // Busy, with the phase.
    assert_eq!(
        plan(
            &f.inputs(Writer::Legacy, Some("building")),
            &binding("op", &b, &facts, true)
        )
        .err(),
        Some(Refusal::Busy(
            "an apply is already running (building)".into()
        ))
    );
    // A registry that is not its rows.
    let mut wrong = Fixture::new();
    wrong.draft = Some(mail_draft());
    wrong.registry.push(' ');
    assert!(matches!(
        plan(
            &wrong.inputs(Writer::Legacy, None),
            &binding("op", &b, &facts, true)
        ),
        Err(Refusal::Invalid(_))
    ));
    // The controller has not committed the machines yet.
    let mut pending = Fixture::new();
    pending.draft = Some(mail_draft());
    pending.machines =
        json!([{"id":"0000000000000000","name":"desktop","os":"linux","providers":{}}]);
    let built = json!([]);
    assert_eq!(
        plan(
            &pending.inputs(Writer::Core { built_sha: None, built: &built }, None),
            &binding("op", &b, &facts, true)
        )
        .err(),
        Some(Refusal::Unavailable(
            "nodes.json does not hold the machines yet: the controller commits it after each change. Try again in a moment.".into()
        ))
    );
}

#[test]
fn the_core_writer_measures_from_the_built_file() {
    let rows = json!([{"id":"0000000000000000","name":"desktop","os":"linux","providers":{}}]);
    let text = nodes::render(&rows).unwrap();
    let mut f = Fixture::new();
    f.machines = rows;
    let sha = crate::nodes_file::sha256_hex(&text);
    let inputs = |built_sha, built| Inputs {
        nodes_file: NodesFile::Read(&text),
        ..f.inputs(Writer::Core { built_sha, built }, None)
    };
    // Built from these bytes: nothing.
    let built = json!([{"id":"0000000000000000","name":"desktop","os":"linux","providers":{}}]);
    let p = preview(&inputs(Some(&sha), &built)).unwrap().preview;
    assert!(p.changed.is_empty() && p.blocked.is_none());
    // Built before it joined.
    let empty = json!([]);
    let p = preview(&inputs(None, &empty)).unwrap().preview;
    assert_eq!(p.changed[0].fields, ["desktop joined"]);
    // A built table that cannot be read blocks.
    let bad = json!([{"id":"x"}]);
    let p = preview(&inputs(None, &bad)).unwrap().preview;
    assert!(p
        .blocked
        .unwrap()
        .starts_with("Invalid or unsupported nodes.json"));
}

#[test]
fn a_network_edit_rides_the_apply_as_its_own_file() {
    let file = "{\"managedBy\":\"daedalus\",\"version\":1,\n  \"allocations\": {},\n  \"exits\": {},\n  \"overrides\": {}\n}\n";
    let mut f = Fixture::new();
    // The site document unchanged, a run moved.
    let mut draft = committed();
    draft["networkFile"] =
        json!({"exits": {}, "overrides": {"runs": {"sonarr": {"exit": "gluetun"}}}});
    f.draft = Some(draft);
    let (b, facts) = (base(), facts());
    let inputs = Inputs {
        network: crate::apply::network::Committed::Read(file.as_bytes()),
        ..f.inputs(Writer::Legacy, None)
    };
    let p = preview(&inputs).unwrap();
    assert!(p.preview.site.is_empty());
    assert_eq!(p.preview.changed.len(), 1, "the network edit alone");
    assert_eq!(p.preview.changed[0].name, "network");
    assert_eq!(p.preview.changed[0].fields, ["sonarr through gluetun"]);
    let planned = plan(&inputs, &binding("op", &b, &facts, false)).unwrap();
    let written: Value = serde_json::from_str(&planned.files["network.json"]).unwrap();
    assert_eq!(written["overrides"]["runs"]["sonarr"]["exit"], "gluetun");
    assert!(!planned.files.contains_key("site.json"));
    // A file that cannot be read blocks, with its reason as the entry.
    let blocked = Inputs {
        network: crate::apply::network::Committed::Unreadable,
        ..f.inputs(Writer::Legacy, None)
    };
    assert_eq!(
        plan(&blocked, &binding("op", &b, &facts, false)).err(),
        Some(Refusal::Unavailable(
            crate::apply::network::UNREADABLE.into()
        ))
    );
    // No member: the file is not read at all.
    f.draft = Some(committed());
    let untouched = Inputs {
        network: crate::apply::network::Committed::Unreadable,
        ..f.inputs(Writer::Legacy, None)
    };
    assert!(preview(&untouched).unwrap().preview.blocked.is_none());
}
