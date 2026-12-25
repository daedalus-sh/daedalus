use super::*;
use crate::render::preview::{Built, NodesFile};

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
    running: Running,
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
            running: Running::new(),
        }
    }
    fn inputs<'a>(&'a self, running: Option<&'a str>) -> Inputs<'a> {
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
            built: Built {
                sha: None,
                nodes: &self.built,
                bindings: None,
            },
            running,
            modules: None,
            network: crate::apply::network::Committed::Missing,
            module_keys: self.running.core(),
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
fn a_removed_app_waits_for_an_apply() {
    let mut f = Fixture::new();
    f.manifest = json!([{"name":"gone","managedInNix":false},
        {"name":"never","managedInNix":false,"awaitingImage":true},
        {"name":"byhand","managedInNix":true}]);
    let p = preview(&f.inputs(None)).unwrap().preview;
    let [one] = &p.changed[..] else {
        panic!("{:?}", p.changed.len())
    };
    assert_eq!(
        (one.name.as_str(), &one.fields[..]),
        ("gone", &["removed".to_owned()][..])
    );
    assert!(p.blocked.is_none());
}

#[test]
fn the_preview_names_the_site_field() {
    let mut f = Fixture::new();
    f.draft = Some(mail_draft());
    let p = preview(&f.inputs(None)).unwrap();
    let shown = serde_json::to_value(&p.preview).unwrap();
    assert_eq!(
        shown,
        json!({"changed":[{"name":"site","fields":["mail.sender"],"moves":[{"field":"mail.sender","from":"a@example.test","to":"c@example.test"}]}],"site":["mail.sender"],"blocked":null})
    );
}

#[test]
fn empty_registry_preserves_the_managed_format() {
    let mut f = Fixture::new();
    f.draft = Some(mail_draft());
    f.registry =
        String::from_utf8(registry::managed_document(Default::default()).unwrap()).unwrap();
    let (b, facts) = (base(), facts());
    let result = plan(&f.inputs(None), &binding("op", &b, &facts, true)).unwrap();
    assert_eq!(result.files["apps.json"], f.registry);
}

#[test]
fn a_plan_carries_the_apps_files_and_binds_them() {
    let mut f = Fixture::new();
    f.draft = Some(mail_draft());
    let (b, facts) = (base(), facts());
    let planned = plan(&f.inputs(None), &binding("op", &b, &facts, true)).unwrap();
    assert_eq!(planned.summary, "mail.sender");
    let keys: Vec<_> = planned.files.keys().copied().collect();
    assert_eq!(
        keys,
        ["README.md", "apps.json", "daedalus.json", "site.json"]
    );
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

#[test]
fn the_digest_moves_with_every_binding() {
    let mut f = Fixture::new();
    f.draft = Some(mail_draft());
    let (b, facts) = (base(), facts());
    let digest = |actor, b: &Base, commit| {
        plan(&f.inputs(None), &binding(actor, b, &facts, commit))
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
fn a_review_is_the_plan_whoever_applies_it_and_moves_with_everything_it_shows() {
    let mut f = Fixture::new();
    f.draft = Some(mail_draft());
    let (b, facts) = (base(), facts());
    let review = |f: &Fixture, bind: Binding| plan(&f.inputs(None), &bind).unwrap().review;
    let first = review(&f, binding("op", &b, &facts, true));
    // Who applies, and when, is not what was reviewed.
    let later = Binding {
        written_at: "2026-12-18T00:00:00.000Z",
        ..binding("mcp:claude", &b, &facts, true)
    };
    assert_eq!(first, review(&f, later));
    // The checkout, a file under site/, the draft, its epoch, the commit
    // switch, the running generation: each is another plan.
    let mut head = b.clone();
    head.head = Some("f".repeat(40));
    assert_ne!(first, review(&f, binding("op", &head, &facts, true)));
    let mut file = b.clone();
    file.files.insert("nodes.json", "2".repeat(64));
    assert_ne!(first, review(&f, binding("op", &file, &facts, true)));
    assert_ne!(first, review(&f, binding("op", &b, &facts, false)));
    let epoch = Binding {
        epoch: "draft 2.7",
        ..binding("op", &b, &facts, true)
    };
    assert_ne!(first, review(&f, epoch));
    let generation = Binding {
        generation: "/nix/store/y-nixos-system",
        ..binding("op", &b, &facts, true)
    };
    assert_ne!(first, review(&f, generation));
    // The same field with another value reads the same in the list.
    let mut other = mail_draft();
    other["mail"]["sender"] = json!("d@example.test");
    f.draft = Some(other);
    assert_ne!(first, review(&f, binding("op", &b, &facts, true)));
}

#[test]
fn refusals_are_the_apps() {
    let (b, facts) = (base(), facts());
    let mut f = Fixture::new();
    // Nothing to carry.
    assert_eq!(
        plan(&f.inputs(None), &binding("op", &b, &facts, true)).err(),
        Some(Refusal::Noop)
    );
    f.draft = Some(mail_draft());
    // Busy, with the phase.
    assert_eq!(
        plan(
            &f.inputs(Some("building")),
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
        plan(&wrong.inputs(None), &binding("op", &b, &facts, true)),
        Err(Refusal::Invalid(_))
    ));
    // The controller has not committed the machines yet.
    let mut pending = Fixture::new();
    pending.draft = Some(mail_draft());
    pending.machines =
        json!([{"id":"0000000000000000","name":"desktop","os":"linux","providers":{}}]);
    assert_eq!(
        plan(
            &pending.inputs(None),
            &binding("op", &b, &facts, true)
        )
        .err(),
        Some(Refusal::Unavailable(
            "nodes.json does not hold the machines yet: your home commits it after each change. Try again in a moment.".into()
        ))
    );
}

#[test]
fn the_apply_measures_from_the_built_file() {
    let rows = json!([{"id":"0000000000000000","name":"desktop","os":"linux","providers":{}}]);
    let text = crate::render::nodes::render(&rows).unwrap();
    let mut f = Fixture::new();
    f.machines = rows;
    let sha = crate::nodes_file::sha256_hex(&text);
    let inputs = |built_sha, built| Inputs {
        nodes_file: NodesFile::Read(&text),
        built: Built {
            sha: built_sha,
            nodes: built,
            bindings: None,
        },
        ..f.inputs(None)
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
        ..f.inputs(None)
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
        ..f.inputs(None)
    };
    assert_eq!(
        plan(&blocked, &binding("op", &b, &facts, false)).err(),
        Some(Refusal::Unavailable(
            crate::apply::network::UNREADABLE.into()
        ))
    );
}

/// modules.json as the box commits it, and what the running system says.
const MODULES: &str = "{\"managedBy\":\"daedalus\",\"version\":1,\n  \"modules\": {\n    \"n8n\": {\n      \"enabled\": true,\n      \"parts\": {},\n      \"settings\": {}\n    }\n  }\n}\n";

struct Running {
    http: BTreeSet<String>,
    switches: BTreeMap<String, bool>,
}

impl Running {
    fn new() -> Self {
        Self {
            http: BTreeSet::new(),
            switches: BTreeMap::from([("n8n".into(), true), ("minecraft".into(), true)]),
        }
    }
    fn core_facts(&self) -> Option<crate::site_modules::Facts<'_>> {
        Some(crate::site_modules::Facts {
            http: &self.http,
            switches: &self.switches,
        })
    }
    fn core(&self) -> crate::apply::modules::Keys<'_> {
        crate::apply::modules::Keys {
            modules: crate::apply::network::Committed::Read(MODULES.as_bytes()),
            facts: self.core_facts(),
        }
    }
}

fn holding() -> Value {
    let mut c = committed();
    c["modules"] = json!({"enabled": {"n8n": false},
        "players": {"minecraft": [{"name": "alice", "uuid": "u", "op": true}]}});
    c
}

#[test]
fn the_apply_moves_the_keys_site_json_holds_on_the_first_apply() {
    let mut f = Fixture::new();
    f.committed = holding();
    let (b, facts, running) = (base(), facts(), Running::new());
    let inputs = Inputs {
        module_keys: running.core(),
        ..f.inputs(None)
    };
    let p = preview(&inputs).unwrap().preview;
    assert!(p.site.is_empty() && p.blocked.is_none());
    assert_eq!(p.changed.len(), 1);
    assert_eq!(p.changed[0].name, "modules");
    assert_eq!(
        p.changed[0].fields,
        [
            "n8n switch moves to modules.json",
            "minecraft players move to modules.json"
        ]
    );
    let planned = plan(&inputs, &binding("op", &b, &facts, false)).unwrap();
    // site.json leaves the member and keeps the rest, byte for byte.
    let mut without = holding();
    without.as_object_mut().unwrap().remove("modules");
    assert_eq!(
        planned.files["site.json"].as_bytes(),
        render::site(&without).unwrap()
    );
    let modules: Value = serde_json::from_str(&planned.files["modules.json"]).unwrap();
    assert_eq!(modules["modules"]["n8n"]["enabled"], false);
    assert_eq!(
        modules["modules"]["minecraft"],
        json!({"enabled": true, "parts": {}, "settings": {
            "players": [{"name": "alice", "uuid": "u", "op": true}]}})
    );
    assert!(!planned.files.contains_key("network.json"));
}

#[test]
fn the_apply_puts_an_edit_in_modules_json_and_leaves_site_json() {
    let mut f = Fixture::new();
    let mut draft = committed();
    draft["modules"] = json!({"enabled": {"n8n": false}});
    f.draft = Some(draft);
    let (b, facts, running) = (base(), facts(), Running::new());
    let inputs = Inputs {
        module_keys: running.core(),
        ..f.inputs(None)
    };
    let p = preview(&inputs).unwrap().preview;
    assert_eq!(p.site, ["modules.enabled"]);
    assert_eq!(p.changed.len(), 1, "the site entry's words, no move");
    assert_eq!(p.changed[0].name, "site");
    let planned = plan(&inputs, &binding("op", &b, &facts, false)).unwrap();
    assert!(!planned.files.contains_key("site.json"));
    let modules: Value = serde_json::from_str(&planned.files["modules.json"]).unwrap();
    assert_eq!(modules["modules"]["n8n"]["enabled"], false);

    // A field of site.json's own beside it: site.json without the member.
    let mut both = mail_draft();
    both["modules"] = json!({"enabled": {"n8n": false}});
    f.draft = Some(both);
    let inputs = Inputs {
        module_keys: running.core(),
        ..f.inputs(None)
    };
    let planned = plan(&inputs, &binding("op", &b, &facts, false)).unwrap();
    assert!(planned.files["site.json"].contains("c@example.test"));
    assert!(!planned.files["site.json"].contains("\"modules\""));
    assert!(planned.files.contains_key("modules.json"));
}

#[test]
fn the_apply_blocks_on_what_it_cannot_read() {
    let mut f = Fixture::new();
    f.committed = holding();
    let (b, facts) = (base(), facts());
    for (writer, reason) in [
        (
            crate::apply::modules::Keys {
                modules: crate::apply::network::Committed::Read(MODULES.as_bytes()),
                facts: None,
            },
            crate::apply::modules::NO_FACTS,
        ),
        (
            crate::apply::modules::Keys {
                modules: crate::apply::network::Committed::Unreadable,
                facts: None,
            },
            crate::apply::modules::NO_FACTS,
        ),
    ] {
        let inputs = Inputs {
            module_keys: writer,
            ..f.inputs(None)
        };
        let p = preview(&inputs).unwrap().preview;
        assert_eq!(p.blocked.as_deref(), Some(reason));
        assert_eq!(
            plan(&inputs, &binding("op", &b, &facts, false)).err(),
            Some(Refusal::Unavailable(reason.into()))
        );
    }
    let running = Running::new();
    let unreadable = Inputs {
        module_keys: crate::apply::modules::Keys {
            modules: crate::apply::network::Committed::Unreadable,
            facts: running.core_facts(),
        },
        ..f.inputs(None)
    };
    assert_eq!(
        preview(&unreadable).unwrap().preview.blocked.as_deref(),
        Some(crate::apply::modules::UNREADABLE)
    );
}

#[test]
fn the_apply_puts_a_moved_label_back_to_the_host_s_word() {
    // After the move: site.json holds no modules member, n8n's label lives
    // in modules.json, and the cog's reset names it null in the draft.
    const LABELLED: &str = "{\"managedBy\":\"daedalus\",\"version\":1,\n  \"modules\": {\n    \"n8n\": {\n      \"enabled\": true,\n      \"parts\": {},\n      \"settings\": {\n        \"label\": \"flows\"\n      }\n    }\n  }\n}\n";
    let mut f = Fixture::new();
    let mut draft = committed();
    draft["modules"] = json!({"web": {"n8n": {"label": null, "public": null}}});
    f.draft = Some(draft);
    let (b, facts, running) = (base(), facts(), Running::new());
    let inputs = Inputs {
        module_keys: crate::apply::modules::Keys {
            modules: crate::apply::network::Committed::Read(LABELLED.as_bytes()),
            facts: running.core_facts(),
        },
        ..f.inputs(None)
    };
    let p = preview(&inputs).unwrap().preview;
    let entry = p.changed.iter().find(|c| c.name == "modules").unwrap();
    assert_eq!(
        entry.fields,
        ["n8n hostname label goes back to the host's word"]
    );
    let planned = plan(&inputs, &binding("op", &b, &facts, false)).unwrap();
    assert!(!planned.files.contains_key("site.json"));
    let modules: Value = serde_json::from_str(&planned.files["modules.json"]).unwrap();
    assert_eq!(modules["modules"]["n8n"]["settings"], json!({}));
    assert_eq!(modules["modules"]["n8n"]["enabled"], true);
}

#[test]
fn a_draft_the_move_left_holding_the_moved_keys_is_no_change() {
    // After the migrating Apply: site.json holds no modules member, the
    // switch, the roster and the label are in modules.json and the reach in
    // network.json, and the draft from before the move still holds them all,
    // with the values that moved.
    const MOVED: &str = "{\"managedBy\":\"daedalus\",\"version\":1,\n  \"modules\": {\n    \"minecraft\": {\n      \"enabled\": true,\n      \"parts\": {},\n      \"settings\": {\n        \"players\": [{\"name\": \"alice\", \"uuid\": \"u\", \"op\": true}]\n      }\n    },\n    \"n8n\": {\n      \"enabled\": false,\n      \"parts\": {},\n      \"settings\": {\n        \"label\": \"flows\"\n      }\n    }\n  }\n}\n";
    const NETWORK: &str = "{\"managedBy\":\"daedalus\",\"version\":1,\"overrides\":{\"http\":{\"n8n\":{\"reach\":\"home\"}}}}";
    let modules: Value = serde_json::from_str(MOVED).unwrap();
    let mut f = Fixture::new();
    let mut draft = holding();
    draft["modules"]["web"] = json!({"n8n": {"label": "flows", "public": false}});
    f.draft = Some(draft);
    let (b, facts) = (base(), facts());
    // n8n takes a reach, so network.json is where its exposure lives.
    let running = Running {
        http: BTreeSet::from(["n8n".into()]),
        ..Running::new()
    };
    let core = |draft_modules: Value| {
        let mut d = committed();
        d["modules"] = draft_modules;
        d
    };
    fn on_files<'a>(f: &'a Fixture, modules: &'a Value, running: &'a Running) -> Inputs<'a> {
        Inputs {
            modules: Some(modules),
            network: crate::apply::network::Committed::Read(NETWORK.as_bytes()),
            module_keys: crate::apply::modules::Keys {
                modules: crate::apply::network::Committed::Read(MOVED.as_bytes()),
                facts: running.core_facts(),
            },
            ..f.inputs(None)
        }
    }
    let p = preview(&on_files(&f, &modules, &running)).unwrap().preview;
    assert!(p.site.is_empty(), "{:?}", p.site);
    assert!(
        p.changed.is_empty(),
        "no bar: {:?}",
        p.changed
            .iter()
            .map(|c| (&c.name, &c.fields))
            .collect::<Vec<_>>()
    );
    assert_eq!(
        plan(
            &on_files(&f, &modules, &running),
            &binding("op", &b, &facts, false)
        )
        .err(),
        Some(Refusal::Noop)
    );

    // A draft value that differs from the files is still the change it was.
    f.draft = Some(core(json!({"enabled": {"n8n": true}})));
    let p = preview(&on_files(&f, &modules, &running)).unwrap().preview;
    assert_eq!(p.site, ["modules.enabled"]);
    assert_eq!(p.changed[0].fields, ["n8n on"]);
    let planned = plan(
        &on_files(&f, &modules, &running),
        &binding("op", &b, &facts, false),
    )
    .unwrap();
    let written: Value = serde_json::from_str(&planned.files["modules.json"]).unwrap();
    assert_eq!(written["modules"]["n8n"]["enabled"], true);

    // And the cog's reset, a web entry of nulls, is not filled from the files.
    f.draft = Some(core(
        json!({"web": {"n8n": {"label": null, "public": null}}}),
    ));
    let p = preview(&on_files(&f, &modules, &running)).unwrap().preview;
    assert_eq!(p.site, ["modules.web"]);
    assert_eq!(
        p.changed[0].fields,
        ["n8n at its own name", "n8n exposed as the host says"]
    );
}

/// 2026-12-24: a hand edit gave a trusted account its new name while a draft
/// held the old one, and the bar showed a change with "Nothing to apply" in it.
#[test]
fn a_draft_older_than_a_hand_edit_of_a_name_is_no_change() {
    let mut f = Fixture::new();
    let mut draft = committed();
    f.committed["github"] = json!({"app": null, "trustedAccounts": [
        {"login": "other", "id": 9}, {"login": "new-name", "id": 7}]});
    draft["github"] = json!({"app": null, "trustedAccounts": [
        {"login": "old-name", "id": 7}, {"login": "other", "id": 9}]});
    f.draft = Some(draft);
    let shown = preview(&f.inputs(None)).unwrap();
    assert!(
        shown.preview.changed.is_empty(),
        "{}",
        serde_json::to_string(&shown.preview).unwrap()
    );
    assert!(matches!(
        crate::render::preview::unchanged_site(&f.committed, &shown.desired, None, None),
        Some(true)
    ));

    // The same name with another number is another account, and a real edit
    // beside the old name does not write that name back.
    f.draft.as_mut().unwrap()["github"]["trustedAccounts"] = json!([
        {"login": "old-name", "id": 7}, {"login": "other", "id": 10}]);
    let shown = preview(&f.inputs(None)).unwrap();
    assert_eq!(
        shown.preview.changed[0].fields,
        ["github: other trusted", "github: other untrusted"]
    );
    assert_eq!(
        shown.desired["github"]["trustedAccounts"][0],
        json!({"login": "new-name", "id": 7})
    );
}
