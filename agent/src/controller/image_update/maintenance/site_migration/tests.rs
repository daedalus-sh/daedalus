use super::*;
use serde_json::json;
use std::{os::unix::fs::symlink, path::PathBuf};

struct Trial {
    base: PathBuf,
    engine: PathBuf,
    stage: PathBuf,
}
impl Trial {
    fn new() -> Self {
        let base = std::env::temp_dir().join(crate::util::mint_id());
        let engine = base.join("engine");
        let stage = base.join("stage");
        fs::create_dir(&base).unwrap();
        fs::create_dir_all(engine.join("agent/updates/src")).unwrap();
        fs::write(engine.join(CONTRACT), CURRENT).unwrap();
        fs::create_dir_all(stage.join("site")).unwrap();
        let trial = Self {
            base,
            engine,
            stage,
        };
        trial.write(
            SiteFile::Site,
            include_str!("../../../../../tests/site/site.json"),
        );
        trial.write(SiteFile::Dispatch,"{\"managedBy\":\"daedalus\",\"version\":1,\n  \"operations\": {\"read\": \"rust\"}\n}\n");
        trial
    }
    fn write(&self, file: SiteFile, data: &str) {
        fs::write(self.stage.join(file.path()), data).unwrap();
    }
    fn plan(&self) -> Result<Migration> {
        migrate(&self.engine, &self.stage)
    }
    fn change(&self, edit: impl FnOnce(&mut Value)) {
        let mut release = unique::parse(CURRENT).unwrap();
        edit(&mut release["files"]);
        fs::write(self.engine.join(CONTRACT), release.to_string()).unwrap();
    }
    fn upgrade(&self) {
        self.change(|files| {
            let rule = &mut files["dispatch.json"];
            rule["min"] = json!(2);
            rule["max"] = json!(2);
            rule["steps"] = json!([{"from":1,"defaults":{"annotations":{"z":[2,1],"a":true}}}]);
        });
    }
}
impl Drop for Trial {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.base).unwrap();
    }
}

#[test]
fn required_upgrade_is_idempotent_and_reversible_with_exact_bytes() {
    let t = Trial::new();
    let file = t.stage.join(SiteFile::Dispatch.path());
    let source = t.base.join("before");
    fs::hard_link(&file, &source).unwrap();
    let old = fs::read(&source).unwrap();
    t.upgrade();
    let plan = t.plan().unwrap();
    assert_eq!(plan.changes.len(), 1);
    let c = &plan.changes[0];
    assert_eq!(c.file.path(), "site/dispatch.json");
    assert_eq!(c.before, old);
    assert_eq!(fs::read(&source).unwrap(), old);
    assert_eq!(fs::read(&file).unwrap(), c.after);
    assert!(c
        .after
        .starts_with(b"{\"managedBy\":\"daedalus\",\"version\":2,\n"));
    let doc = unique::parse(&c.after).unwrap();
    assert_eq!(doc["operations"]["read"], "rust");
    assert_eq!(doc["annotations"]["z"], json!([2, 1]));
    assert!(t.plan().unwrap().changes.is_empty());
    plan.verify(&t.stage, true).unwrap();
    assert!(plan.verify(&t.stage, false).is_err());
    fs::write(t.engine.join(CONTRACT), CURRENT).unwrap();
    assert!(t.plan().is_err(), "no implicit downgrade");
    fs::write(file, &c.before).unwrap();
    plan.verify(&t.stage, false).unwrap();
    assert!(t.plan().unwrap().changes.is_empty());
    t.write(SiteFile::Storage, "{}");
    assert!(
        plan.verify(&t.stage, false).is_err(),
        "new file must invalidate preview"
    );
}

#[test]
fn release_paths_ranges_and_steps_cannot_override_the_schema() {
    let t = Trial::new();
    for (key, value) in [
        ("min", json!(0)),
        ("max", json!(0)),
        ("max", json!(2)),
        ("min", json!(2)),
        ("legacy", json!([1])),
        ("optional", json!({"anything":"object"})),
        ("script", json!("exit")),
        ("path", json!("../../custom/policy.nix")),
        ("steps", json!([])),
    ] {
        t.change(|files| {
            let rule = &mut files["dispatch.json"];
            if key == "steps" {
                rule["max"] = json!(2);
            }
            rule[key] = value;
        });
        assert!(t.plan().is_err(), "{key}");
    }
    for step in [
        json!({"from":1,"defaults":{"operations":{}}}),
        json!({"from":2,"defaults":{}}),
        json!({"from":1,"defaults":{"../escape":0}}),
        json!({"from":1,"defaults":{"version":99}}),
    ] {
        t.change(|files| {
            let rule = &mut files["dispatch.json"];
            rule["max"] = json!(2);
            rule["steps"] = json!([step]);
        });
        assert!(t.plan().is_err());
    }
    t.change(|files| files["../../custom/policy.nix"] = files["site.json"].clone());
    assert!(t.plan().is_err());
    fs::write(
        t.engine.join(CONTRACT),
        String::from_utf8_lossy(CURRENT).replace("\"format\": 1", "\"format\": 1, \"format\": 1"),
    )
    .unwrap();
    assert!(t.plan().is_err());
}

#[test]
fn modules_are_checked_across_owners_even_when_inactive() {
    let t = Trial::new();
    let doc="{\"managedBy\":\"daedalus\",\"version\":1,\n\"modules\":{\"other\":{\"enabled\":false,\"settings\":{\"old\":[2,1]}}}}\n";
    t.write(SiteFile::Modules, doc);
    let plan = t.plan().unwrap();
    assert_eq!(plan.inactive, ["other"]);
    assert!(plan.changes.is_empty());
    t.write(SiteFile::Modules, &doc.replace("false", "true"));
    assert!(format!("{:#}", t.plan().err().unwrap()).contains("modules.other"));
    let declare = |dir: PathBuf| {
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("module.json"), r#"{"id":"other"}"#).unwrap();
    };
    declare(t.stage.join("modules/other"));
    assert!(t.plan().unwrap().inactive.is_empty());
    declare(t.engine.join("nix/modules/other"));
    assert!(t.plan().is_err());
}

#[test]
fn invalid_data_does_not_stage_an_earlier_change_or_disclose_values() {
    let t = Trial::new();
    t.change(|files| {
        let rule = &mut files["site.json"];
        rule["min"] = json!(2);
        rule["max"] = json!(2);
        rule["steps"] = json!([{"from":1,"defaults":{"extra":true}}]);
    });
    let first = t.stage.join(SiteFile::Site.path());
    let before = fs::read(&first).unwrap();
    for body in [
        r#""operations":{"x":"node","\u0078":"rust"}"#,
        r#""operations":{"x":"example-private-text"}"#,
        r#""operations":[],"extra":1"#,
        r#""operations":{},"extra":"example-private-text""#,
    ] {
        t.write(
            SiteFile::Dispatch,
            &format!("{{\"managedBy\":\"daedalus\",\"version\":1,{body}}}\n"),
        );
        let err = format!("{:#}", t.plan().err().unwrap());
        assert!(err.contains("site/dispatch.json"));
        assert!(!err.contains("example-private-text"));
        assert_eq!(fs::read(&first).unwrap(), before);
    }
}

#[test]
fn only_an_archive_and_regular_inputs_are_accepted() {
    let t = Trial::new();
    t.upgrade();
    fs::create_dir(t.stage.join(".git")).unwrap();
    assert!(t.plan().is_err());
    fs::remove_dir(t.stage.join(".git")).unwrap();
    symlink(
        t.stage.join(SiteFile::Site.path()),
        t.stage.join(SiteFile::Storage.path()),
    )
    .unwrap();
    assert!(t.plan().is_err());
    let t = Trial::new();
    fs::rename(t.engine.join("agent"), t.base.join("other")).unwrap();
    symlink(t.base.join("other"), t.engine.join("agent")).unwrap();
    assert!(t.plan().is_err());
}

#[test]
fn current_managed_files_and_reference_validation() {
    let t = Trial::new();
    t.write(
        SiteFile::Nodes,
        include_str!("../../../../../tests/site/host.json"),
    );
    for (file, fields) in [
        (SiteFile::Infrastructure, json!({"roles":{},"accounts":{}})),
        (SiteFile::Modules, json!({"modules":{}})),
        (
            SiteFile::Network,
            json!({"allocations":{},"overrides":{},"exits":{}}),
        ),
        (
            SiteFile::Storage,
            json!({"arcMaxBytes":1,"datasets":{},"replications":{},"roots":{}}),
        ),
        (SiteFile::Images, json!({"images":{}})),
        (SiteFile::Apps, json!({"apps":{},"schemaVersion":2})),
    ] {
        t.write(
            file,
            &daedalus_controller_core::site_modules::render_version(fields.as_object().unwrap(), 1),
        );
    }
    assert!(t.plan().unwrap().changes.is_empty());
    t.write(
        SiteFile::Nodes,
        &include_str!("../../../../../tests/site/host.json")
            .replace("\"machine\":\"pc-a\"", "\"machine\":\"missing\""),
    );
    assert!(t.plan().is_err());
}

#[test]
fn only_declared_legacy_inputs_are_left_in_place() {
    let t = Trial::new();
    t.write(SiteFile::Site,&json!({
        "schemaVersion":1,
        "identity":{"hostname":"home","owner":"operator","baseDomain":"example.org","timezone":"UTC","operator":{"user":"user","group":"group"}},
        "network":{"lanIp":"192.0.2.1","interface":null,"gateway":null,"wanHost":"test.example.org","ddns":{"host":"","interval":""},"dhcp":{"active":false,"router":"","start":"","end":"","leaseTime":""},"dnsUpstreams":[]},
        "mail":{"sender":"","alertTo":""},
        "cloudflare":{"accountId":"","zoneId":"","tunnelId":""}
    }).to_string());
    t.write(SiteFile::Apps, r#"{"schemaVersion":2,"apps":{}}"#);
    t.write(SiteFile::Nodes,r#"{"schemaVersion":1,"nodes":[{"name":"home","id":"0123456789abcdef","os":"linux","providers":{"lemonade":{"port":13305}}}]}"#);
    assert!(t.plan().unwrap().changes.is_empty());
    // Format 2 (stored model bindings, wave 6.6.6) is a legacy format too.
    t.write(SiteFile::Nodes,r#"{"schemaVersion":2,"nodes":[{"name":"home","id":"0123456789abcdef","os":"linux","providers":{"lemonade":{"port":13305}}}],"bindings":{}}"#);
    assert!(t.plan().unwrap().changes.is_empty());
    t.change(|files| files["nodes.json"]["legacy"] = json!([1]));
    assert!(t.plan().is_err());
    t.change(|files| files["nodes.json"]["legacy"] = json!([]));
    assert!(t.plan().is_err());
}

#[test]
fn fingerprint_binds_exact_documents_and_lock_but_no_unrelated_files() {
    let t = Trial::new();
    fs::write(t.stage.join("flake.lock"), b"old").unwrap();
    let original = fingerprint(&t.stage).unwrap();
    assert_eq!(original.len(), 64);
    fs::write(t.stage.join("site/unrelated.json"), b"ignored").unwrap();
    assert_eq!(fingerprint(&t.stage).unwrap(), original);
    for path in SiteFile::ALL
        .map(SiteFile::path)
        .into_iter()
        .chain(["flake.lock"])
    {
        let path = t.stage.join(path);
        let before = read(&path).unwrap();
        fs::write(&path, []).unwrap();
        assert_ne!(fingerprint(&t.stage).unwrap(), original);
        if let Some(bytes) = before {
            fs::write(path, bytes).unwrap()
        } else {
            fs::remove_file(path).unwrap()
        }
    }
    assert_eq!(fingerprint(&t.stage).unwrap(), original);
    symlink(
        t.stage.join("flake.lock"),
        t.stage.join(SiteFile::Storage.path()),
    )
    .unwrap();
    assert!(fingerprint(&t.stage).is_err());
}

#[test]
fn legacy_registry_checks_nested_types_and_unknown_fields() {
    let t = Trial::new();
    let row = json!({"stage":"lab","postgres":false,"litellm":false,"prometheus":false,"auth":{"mode":"none"},"presentation":{"description":""}});
    let mut app = json!({"schemaVersion":2,"apps":{"sample":row}});
    t.write(SiteFile::Apps, &app.to_string());
    assert!(t.plan().is_ok());
    app["apps"]["sample"]["auth"]["extra"] = true.into();
    t.write(SiteFile::Apps, &app.to_string());
    assert!(t.plan().is_err());
    app["apps"]["sample"]["auth"] = json!({"mode":123});
    t.write(SiteFile::Apps, &app.to_string());
    assert!(t.plan().is_err());
}

/// The updater runs this step over the box's own site files, so a file whose
/// format it does not list refuses every engine update (nodes.json's format 2
/// did, 2026-12-19 to 21). Each file as the engine writes it today passes,
/// unchanged; a new site file needs its sample here to compile.
#[test]
fn every_current_format_and_the_example_host_pass_untouched() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let t = Trial::new();
    for file in SiteFile::ALL {
        let body = match file {
            SiteFile::Site => include_str!("../../../../../tests/site/site.json").to_owned(),
            SiteFile::Nodes => {
                let rows = json!([{"id":"a2272f1b0bdac468","name":"pc","os":"windows","providers":{"lemonade":{"port":13305,"offer":true}}}]);
                String::from_utf8(daedalus_controller_core::render::nodes::render(&rows).unwrap())
                    .unwrap()
            }
            SiteFile::Apps => String::from_utf8(
                daedalus_controller_core::render::registry::managed_document(
                    serde_json::from_value(json!({})).unwrap(),
                )
                .unwrap(),
            )
            .unwrap(),
            SiteFile::Infrastructure => managed(json!({"roles":{},"accounts":{}})),
            SiteFile::Modules => managed(json!({"modules":{}})),
            SiteFile::Network => managed(json!({"allocations":{},"overrides":{},"exits":{}})),
            SiteFile::Storage => {
                managed(json!({"arcMaxBytes":1,"datasets":{},"replications":{},"roots":{}}))
            }
            SiteFile::Images => managed(json!({"images":{}})),
            SiteFile::Dispatch => managed(json!({"operations":{"read":"rust"}})),
        };
        t.write(file, &body);
        // Each on its own, so a refusal names the file that caused it.
        assert!(t.plan().unwrap().changes.is_empty(), "{}", file.path());
    }
    // The example host's own, against this checkout's contract and modules.
    let example = repo.join("example-host/site");
    let t = Trial::new();
    fs::remove_dir_all(t.stage.join("site")).unwrap();
    fs::create_dir(t.stage.join("site")).unwrap();
    let mut seen = 0;
    for entry in fs::read_dir(example).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|e| e != "json") {
            continue;
        }
        let name = path.file_name().unwrap().to_str().unwrap();
        assert!(
            SiteFile::ALL.iter().any(|f| f.name() == name),
            "site/{name} is not in the updater's list"
        );
        fs::copy(&path, t.stage.join("site").join(name)).unwrap();
        seen += 1;
    }
    assert!(seen >= 4);
    assert!(migrate(repo, &t.stage).unwrap().changes.is_empty());
}

fn managed(fields: Value) -> String {
    daedalus_controller_core::site_modules::render_version(fields.as_object().unwrap(), 1)
}
