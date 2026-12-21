use super::*;
use serde_json::json;

fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("apply-inputs-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn the_nodes_export_falls_back_as_the_app_did() {
    let legacy = json!({"writer": "legacy", "built": {"sha256": null, "nodes": []}});
    assert_eq!(nodes_export(None), legacy);
    assert_eq!(nodes_export(Some(json!([]))), legacy);
    assert_eq!(nodes_export(Some(json!({"writer": "node"}))), legacy);
    assert_eq!(
        nodes_export(Some(json!({"writer": "core", "built": {"sha256": 3}}))),
        legacy
    );
    assert_eq!(
        nodes_export(Some(json!({"writer": "core"}))),
        json!({"writer": "core", "built": {"sha256": null, "nodes": []}})
    );
    assert_eq!(
        nodes_export(Some(
            json!({"writer": "core", "built": {"sha256": "ab", "nodes": [{"id": "x"}], "extra": 1}})
        )),
        json!({"writer": "core", "built": {"sha256": "ab", "nodes": [{"id": "x"}]}})
    );
}

#[test]
fn the_status_file_is_idle_unless_it_says_otherwise() {
    let idle = json!({"id": null, "state": "idle", "phase": "", "operation": null, "commit": null});
    let dir = scratch("status");
    assert_eq!(raw_status(Some(&dir)), idle);
    std::fs::write(dir.join("apply-status.json"), "[1]").unwrap();
    assert_eq!(raw_status(Some(&dir)), idle);
    std::fs::write(dir.join("apply-status.json"), "not json").unwrap();
    assert_eq!(raw_status(Some(&dir)), idle);
    std::fs::write(
        dir.join("apply-status.json"),
        r#"{"id":"","state":"running","phase":"build","operation":"0123456789abcdef","commit":7,"extra":true}"#,
    )
    .unwrap();
    assert_eq!(
        raw_status(Some(&dir)),
        json!({"id": null, "state": "running", "phase": "build", "operation": "0123456789abcdef", "commit": null})
    );
    let _ = std::fs::remove_dir_all(&dir);
}

fn export(dir: &Path, data: Value) -> std::path::PathBuf {
    let file = dir.join("apps.json");
    std::fs::write(
        &file,
        json!({"daedalusExport": 1, "schemaVersion": 1, "generatedAt": "2026-12-21T10:00:00.000Z", "data": data})
            .to_string(),
    )
    .unwrap();
    file
}
fn apps_snap(file: Option<&Path>) -> Snap {
    node::read_snapshot(file, &[1.0], &node::nix_apps_shape)
}

/// A hand-declared app as self.json writes one: only the required keys.
fn declared() -> Value {
    json!({"stage": "live", "postgres": true, "litellm": false, "prometheus": true,
        "image": null, "egress": null, "auth": {"mode": "native"},
        "presentation": {"description": "the control plane"}})
}

#[test]
fn a_secret_moved_is_one_whose_file_is_not_what_the_generation_built() {
    let dir = scratch("secrets");
    let site = dir.join("site");
    let vault = site.join("vault").join("apps");
    std::fs::create_dir_all(&vault).unwrap();
    std::fs::write(vault.join("same-env.sops"), b"one").unwrap();
    std::fs::write(vault.join("changed-env.sops"), b"two").unwrap();
    std::fs::write(vault.join("new-env.sops"), b"three").unwrap();
    std::fs::write(vault.join("README.md"), b"not a secret").unwrap();
    let sha = |b: &[u8]| format!("{:x}", Sha256::digest(b));
    let file = export(
        &dir,
        json!({
            "nixManaged": {},
            "operatorSecretApps": ["same", "changed", "gone"],
            "operatorSecretHashes": {"same": sha(b"one"), "changed": sha(b"old"), "gone": sha(b"x")},
        }),
    );
    let moved: Vec<_> = secret_changes(&apps_snap(Some(&file)), Some(&site))
        .into_iter()
        .collect();
    assert_eq!(moved, ["changed", "gone", "new"]);

    // A generation older than the hashes claims nothing.
    let file = export(
        &dir,
        json!({"nixManaged": {}, "operatorSecretApps": ["same"]}),
    );
    assert!(secret_changes(&apps_snap(Some(&file)), Some(&site)).is_empty());
    // Nor does an export its decoder refuses, or none at all.
    let file = export(&dir, json!({"nixManaged": [], "operatorSecretHashes": {}}));
    assert!(secret_changes(&apps_snap(Some(&file)), Some(&site)).is_empty());
    assert!(secret_changes(&apps_snap(None), Some(&site)).is_empty());
    // J2: an export whose hand-declared app `manifestApp` refuses is the
    // fallback for the whole shape (Node's `nixApps().available` is false),
    // so it claims nothing either.
    let file = export(
        &dir,
        json!({"nixManaged": {"daedalus": {"stage": "beta"}},
            "operatorSecretApps": ["same"], "operatorSecretHashes": {"same": sha(b"x")}}),
    );
    assert!(secret_changes(&apps_snap(Some(&file)), Some(&site)).is_empty());
    // No secrets anywhere: every committed file is new.
    let file = export(&dir, json!({"nixManaged": {}}));
    assert_eq!(
        secret_changes(&apps_snap(Some(&file)), Some(&site)).len(),
        3
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_export_decoder_refuses_what_the_app_refused() {
    let dir = scratch("shape");
    let refused = |data: Value| matches!(apps_snap(Some(&export(&dir, data))), Snap::Error);
    assert!(refused(json!({})));
    assert!(refused(
        json!({"nixManaged": {}, "operatorSecretApps": [1]})
    ));
    assert!(refused(
        json!({"nixManaged": {}, "operatorSecretHashes": {"a": 1}})
    ));
    assert!(refused(
        json!({"nixManaged": {}, "publicClientSettings": []})
    ));
    // J2: the whole shape, as apps.ts decodes it: each approval is a map of
    // strings, and each hand-declared app is a `manifestApp`.
    assert!(refused(
        json!({"nixManaged": {}, "publicClientSettings": {"a": {"K": 1}}})
    ));
    assert!(refused(json!({"nixManaged": {"x": {"stage": "live"}}})));
    let Snap::Decoded(d) = apps_snap(Some(&export(
        &dir,
        json!({"nixManaged": {"daedalus": declared()}, "operatorSecretApps": ["a"],
            "operatorSecretHashes": {"a": "h"}}),
    ))) else {
        panic!("decodes")
    };
    assert_eq!(d["operatorSecretApps"], json!(["a"]));
    assert_eq!(d["publicClientSettings"], json!({}));
    assert_eq!(d["nixManaged"]["daedalus"]["sourceMode"], "registry");
    // Missing is not an error (the manifest reads on); a broken envelope,
    // an unknown version and unparseable JSON are.
    assert!(matches!(
        apps_snap(Some(&dir.join("none.json"))),
        Snap::Missing
    ));
    let file = dir.join("apps.json");
    for text in [
        "{",
        r#"{"daedalusExport": 1, "schemaVersion": 2, "data": {"nixManaged": {}}}"#,
        r#"{"daedalusExport": "1", "schemaVersion": 1, "data": {"nixManaged": {}}}"#,
        r#"{"daedalusExport": 1, "schemaVersion": 1, "generatedAt": 3, "data": {"nixManaged": {}}}"#,
        r#"{"daedalusExport": 1, "schemaVersion": 1}"#,
    ] {
        std::fs::write(&file, text).unwrap();
        assert!(matches!(apps_snap(Some(&file)), Snap::Error), "{text}");
    }
    std::fs::write(&file, r#"{"nixManaged": {}}"#).unwrap();
    assert!(
        matches!(apps_snap(Some(&file)), Snap::Decoded(_)),
        "a bare file"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_manifest_app_decodes_as_the_app_decoded_it() {
    let app = |v: Value| node::manifest_app(Some(&v));
    // Every fallback filled in, every key present.
    let d = app(declared()).unwrap();
    assert_eq!(
        d,
        json!({"stage": "live", "awaitingImage": false, "sourceMode": "registry",
            "postgres": true, "objectStorage": false, "litellm": false, "prometheus": true,
            "mail": false, "hostname": null, "deploy": null, "image": null, "egress": null,
            "env": [], "auth": {"mode": "native", "healthPath": null, "isolated": false,
                "allowedGroups": null, "bypassRule": null},
            "presentation": {"description": "the control plane"},
            "resources": {"cpus": null, "memoryMb": null, "pids": null},
            "tasks": [], "notes": {}})
    );
    // `num`, not an integer: J's `memoryMb` and `hostPort` approximations.
    let mut v = declared();
    v["resources"] = json!({"cpus": 0.5, "memoryMb": 512.5});
    v["egress"] = json!({"container": "gluetun", "hostPort": 8080.5});
    let d = app(v).unwrap();
    assert_eq!(
        d["resources"],
        json!({"cpus": 0.5, "memoryMb": 512.5, "pids": null})
    );
    assert_eq!(d["egress"]["hostPort"], json!(8080.5));
    // A task's timeout is `int` with the platform's default; env notes
    // default to null.
    let mut v = declared();
    v["tasks"] = json!([{"id": "t", "schedule": "*-*-* 04:30:00", "command": ["x"]},
        {"id": "u", "schedule": "s", "command": [], "timeoutSec": 60.0}]);
    v["env"] = json!([{"key": "A", "value": "1"}]);
    let d = app(v).unwrap();
    assert_eq!(d["tasks"][0]["timeoutSec"], json!(900));
    assert_eq!(d["tasks"][1]["timeoutSec"], json!(60));
    assert_eq!(d["env"], json!([{"key": "A", "value": "1", "note": null}]));
    // The literals and types it refused.
    for (key, bad) in [
        ("stage", json!("beta")),
        ("sourceMode", json!("git")),
        ("awaitingImage", json!(null)),
        ("auth", json!({"mode": "oidc"})),
        (
            "tasks",
            json!([{"id": "t", "schedule": "s", "command": [], "timeoutSec": 1.5}]),
        ),
        ("notes", json!({"a": 1})),
        ("resources", json!({"pids": "9"})),
    ] {
        let mut v = declared();
        v[key] = bad;
        assert!(app(v).is_none(), "{key}");
    }
}

#[test]
fn the_manifest_is_node_s_entries_sorted_and_one_a_name() {
    let dir = scratch("manifest");
    let applied = dir.join("applied.json");
    let mut cat = declared();
    cat["resources"] = json!({"memoryMb": 256.0});
    std::fs::write(
        &applied,
        json!({"schemaVersion": 2, "apps": {"zeta": declared(), "Cat": cat, "daedalus": declared()}})
            .to_string(),
    )
    .unwrap();
    let mut own = declared();
    own["presentation"]["description"] = json!("from nix");
    let apps = Snap::Decoded(
        node::nix_apps_shape(Some(&json!({"nixManaged": {"daedalus": own},
            "operatorSecretApps": ["zeta"]})))
        .unwrap(),
    );
    let m = node::wire(manifest_of(&apps, Some(&applied)).unwrap());
    let names: Vec<_> = m
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Cat", "daedalus", "zeta"]);
    // The nix-declared entry of a name wins, at its first place.
    assert_eq!(m[1]["managedInNix"], true);
    assert_eq!(m[1]["presentation"]["description"], "from nix");
    assert_eq!(m[2]["operatorSecrets"], true);
    assert_eq!(m[0]["operatorSecrets"], false);
    // 256.0 crossed the socket as 256, which a typed reader takes as i64.
    assert_eq!(m[0]["resources"]["memoryMb"], json!(256));
    assert!(m[0]["resources"]["memoryMb"].is_i64());
    // A missing export is the fallback; a refused one fails the read, as
    // `readNixManifest` threw.
    assert_eq!(
        manifest_of(&Snap::Missing, Some(&applied))
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        3
    );
    assert!(manifest_of(&Snap::Error, Some(&applied)).is_err());
    assert!(manifest_of(&Snap::Missing, None).is_err());
    // `decodeRegistryFile`: version 2 only (an absent one is 1), each entry
    // a `manifestApp`.
    for doc in [
        json!({"apps": {}}),
        json!({"schemaVersion": 3, "apps": {}}),
        json!({"schemaVersion": 2, "apps": {"x": {"stage": "live"}}}),
        json!({"schemaVersion": 2}),
    ] {
        std::fs::write(&applied, doc.to_string()).unwrap();
        assert!(
            manifest_of(&Snap::Missing, Some(&applied)).is_err(),
            "{doc}"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A managed apps.json, the bytes the controller's ledger renders.
fn managed(apps: Value) -> String {
    let apps: std::collections::BTreeMap<String, Value> = serde_json::from_value(apps).unwrap();
    String::from_utf8(daedalus_controller_core::render::registry::managed_document(apps).unwrap())
        .unwrap()
}
fn entry(name: &str) -> Value {
    json!({"sourceMode": "registry", "env": [{"key": "LOG_LEVEL", "value": "info"}],
        "variables": {"optionalBundle": format!("vault/apps/{name}-env.sops")},
        "build": {"buildOnBox": true, "buildPublish": "live", "buildStrategy": "railpack",
            "railpackEnv": {}}})
}

#[test]
fn the_managed_registry_is_node_s_check_and_messages() {
    use daedalus_deploy::desired::PublicClientSettings;
    let none = PublicClientSettings::default();
    let check = |text: &str| node::managed_registry(text, &none);
    // Malformed, then not a registry.
    assert_eq!(check("{"), Err("Malformed apps.json"));
    assert_eq!(check("[]"), Err("Invalid apps.json"));
    assert_eq!(check(r#"{"apps": []}"#), Err("Invalid apps.json"));
    // The legacy format is not managed, and its own shape is held.
    assert_eq!(
        check(r#"{"schemaVersion": 2, "apps": {"a": {}}}"#),
        Ok(false)
    );
    assert_eq!(check(r#"{"schemaVersion": 2.0, "apps": {}}"#), Ok(false));
    for bad in [
        r#"{"schemaVersion": 1, "apps": {}}"#,
        r#"{"apps": {}}"#,
        r#"{"schemaVersion": 2, "apps": {"a": []}}"#,
        r#"{"schemaVersion": 2, "apps": {"a": {"build": {}}}}"#,
        r#"{"schemaVersion": 2, "apps": {"a": {"variables": null}}}"#,
    ] {
        assert_eq!(check(bad), Err("Invalid legacy apps.json"), "{bad}");
    }
    // The managed bytes, exactly.
    let good = managed(json!({"iris": entry("iris"), "plutus": entry("plutus")}));
    assert_eq!(check(&good), Ok(true));
    assert_eq!(check(&managed(json!({}))), Ok(true));
    for bad in [
        good.replace("\"version\":1", "\"version\":2"),
        good.replace("\n}\n", "\n}"),
        good.replace("  \"apps\"", "   \"apps\""),
        good.replace("\"managedBy\":\"daedalus\"", "\"managedBy\":\"someone\""),
        good.replace("\"schemaVersion\": 2", "\"schemaVersion\": 3"),
        // Only managedBy marks it: still the managed check.
        r#"{"managedBy":"daedalus","apps":{}}"#.to_owned(),
    ] {
        assert_eq!(check(&bad), Err("Invalid managed apps.json"), "{bad}");
    }
    // Each entry: the source, every variable permitted, the vault slot and
    // the four build keys (J's gap: the permit detail).
    let mut secret = entry("iris");
    secret["env"] = json!([{"key": "API_TOKEN", "value": "abc"}]);
    let mut slot = entry("iris");
    slot["variables"]["optionalBundle"] = json!("vault/apps/other-env.sops");
    let mut local = entry("iris");
    local["sourceMode"] = json!("local");
    let mut keys = entry("iris");
    keys["build"]["extra"] = json!(1);
    let mut no_env = entry("iris");
    no_env["env"] = json!({});
    let mut note = entry("iris");
    note["env"] = json!([{"key": "A", "value": 1}]);
    for bad in [secret.clone(), slot, local, keys, no_env, note] {
        assert_eq!(
            check(&managed(json!({"iris": bad}))),
            Err("Invalid apps.json source, vault reference or build")
        );
    }
    // A credential the host approved, by its value's sha256, passes; any
    // other value of it does not.
    let approved: PublicClientSettings = serde_json::from_value(json!({"iris": {
        "API_TOKEN": format!("{:x}", Sha256::digest(b"abc"))}}))
    .unwrap();
    let text = managed(json!({"iris": secret}));
    assert_eq!(node::managed_registry(&text, &approved), Ok(true));
    let other: PublicClientSettings =
        serde_json::from_value(json!({"iris": {"API_TOKEN": "00"}})).unwrap();
    assert!(node::managed_registry(&text, &other).is_err());
    // The build settings themselves.
    let mut build = entry("iris");
    build["build"]["buildStrategy"] = json!("nix");
    assert_eq!(
        check(&managed(json!({"iris": build}))),
        Err("Invalid apps.build settings")
    );
    // The policy is the export's, only while it decodes.
    let dir = scratch("policy");
    let file = export(
        &dir,
        json!({"nixManaged": {}, "publicClientSettings": {"iris": {"API_TOKEN": "h"}}}),
    );
    let want: PublicClientSettings =
        serde_json::from_value(json!({"iris": {"API_TOKEN": "h"}})).unwrap();
    assert!(node::policy(&apps_snap(Some(&file))) == want);
    assert!(node::policy(&Snap::Error) == none);
    // And the site's file, read as Node read it.
    let site = dir.join("site");
    std::fs::create_dir_all(&site).unwrap();
    assert_eq!(
        managed_registry(None, &none).unwrap_err(),
        "Rust deployment requires a managed registry"
    );
    assert_eq!(
        managed_registry(Some(&site), &none).unwrap_err(),
        "Rust deployment requires a managed registry"
    );
    std::fs::write(site.join("apps.json"), &good).unwrap();
    assert!(managed_registry(Some(&site), &none).is_ok());
    std::fs::write(
        site.join("apps.json"),
        r#"{"schemaVersion": 2, "apps": {}}"#,
    )
    .unwrap();
    assert_eq!(
        managed_registry(Some(&site), &none).unwrap_err(),
        "Rust deployment requires a managed registry"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_answer_crosses_as_json_stringify_wrote_it() {
    assert_eq!(node::wire(json!(1.0)), json!(1));
    assert!(node::wire(json!(1.0)).is_i64());
    assert_eq!(node::wire(json!(-0.0)), json!(0));
    assert_eq!(node::wire(json!(1.5)), json!(1.5));
    // Past 2^53 the double's shortest digits: 2^60 crossed as
    // 1152921504606847000, which serde reads back as that integer.
    assert_eq!(
        node::wire(json!(1_152_921_504_606_846_976_u64)),
        json!(1_152_921_504_606_847_000_u64)
    );
    // Past u64, serde read the digits as a double.
    assert!(node::wire(json!(u64::MAX)).is_f64());
    assert_eq!(node::wire(json!({"a": [2.0, "x"]})), json!({"a": [2, "x"]}));
}

#[test]
fn the_engine_version_is_the_package_the_app_ran_out_of() {
    let dir = scratch("engine");
    let pkg = dir.join("package.json");
    assert_eq!(
        engine_version(None, Some("0.1.0".into())).as_deref(),
        Some("0.1.0")
    );
    assert_eq!(engine_version(None, Some(String::new())), None);
    assert_eq!(engine_version(None, None), None);
    // Dev mode: the checkout's file, read at the time.
    std::fs::write(&pkg, r#"{"name": "app", "version": "0.2.0-dev"}"#).unwrap();
    assert_eq!(
        engine_version(Some(&pkg), Some("0.1.0".into())).as_deref(),
        Some("0.2.0-dev")
    );
    for text in [r#"{"version": 2}"#, r#"{"version": ""}"#, "null", "{"] {
        std::fs::write(&pkg, text).unwrap();
        assert_eq!(
            engine_version(Some(&pkg), Some("0.1.0".into())),
            None,
            "{text}"
        );
    }
    assert_eq!(
        engine_version(Some(&dir.join("gone.json")), Some("0.1.0".into())),
        None
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_status_file_is_read_as_utf8_text_lossily() {
    let dir = scratch("lossy");
    let mut bytes = b"{\"state\": \"running\", \"phase\": \"build ".to_vec();
    bytes.push(0xff);
    bytes.extend_from_slice(b"\", \"id\": \"a\"}");
    std::fs::write(dir.join("apply-status.json"), bytes).unwrap();
    let s = raw_status(Some(&dir));
    assert_eq!(s["state"], "running");
    assert_eq!(s["phase"], "build \u{fffd}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_machines_rows_resolve_as_nodes_json_writes_them() {
    assert_eq!(resolve_rows(Vec::new()).unwrap(), json!([]));
    let phone = json!({"state": "approved", "os": "ios", "hostname": "phone"});
    let pending = json!({"state": "pending", "os": "linux", "hostname": "new"});
    let rows = [phone, pending]
        .into_iter()
        .map(|v| v.as_object().unwrap().clone())
        .collect();
    assert_eq!(resolve_rows(rows).unwrap(), json!([]));
    let bad = vec![json!({"os": "linux"}).as_object().unwrap().clone()];
    assert!(resolve_rows(bad).is_err());
}

#[test]
fn an_empty_value_is_null() {
    assert_eq!(non_empty(None), Value::Null);
    assert_eq!(non_empty(Some(&J::str(""))), Value::Null);
    assert_eq!(non_empty(Some(&J::str("26.11"))), json!("26.11"));
}

#[test]
fn a_secret_file_s_name_is_read_as_readdir_gave_it_to_the_app() {
    use std::os::unix::ffi::OsStrExt;
    let dir = scratch("lossy-names");
    let vault = dir.join("site").join("vault").join("apps");
    std::fs::create_dir_all(&vault).unwrap();
    let name = std::ffi::OsStr::from_bytes(b"caf\xff-env.sops");
    std::fs::write(vault.join(name), b"x").unwrap();
    let file = export(&dir, json!({"nixManaged": {}}));
    let moved: Vec<_> = secret_changes(&apps_snap(Some(&file)), Some(&dir.join("site")))
        .into_iter()
        .collect();
    assert_eq!(moved, ["caf\u{fffd}"]);
    let _ = std::fs::remove_dir_all(&dir);
}
