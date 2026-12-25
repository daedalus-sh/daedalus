//! What `init` writes, held to the readers that exist: the example host in
//! this repository is that, and the first plan comes out of it.
use daedalus_controller_core::{render, site_modules::render_version};
use daedalus_init::{nixos, Answers, Files};
use daedalus_plan::resolve::{resolve, Input};
use serde_json::{json, Map, Value};
use std::{collections::BTreeMap, fs, path::Path};

fn answers() -> Answers {
    Answers {
        name: "box".into(),
        address: "10.0.0.2".parse().unwrap(),
        interface: Some("eth0".into()),
        owner: "alice".into(),
        timezone: "Etc/UTC".into(),
    }
}

fn files() -> Files {
    let machine = nixos::Machine {
        uid: 1000,
        engine: nixos::ENGINE.into(),
        // Not keys: nothing can be opened with these.
        machine_key: format!("age1{}", "m".repeat(58)),
        recovery_key: format!("age1{}", "r".repeat(58)),
    };
    nixos::files(&answers(), &machine).unwrap()
}

/// The body of a managed file.
fn body(text: &str) -> Map<String, Value> {
    assert!(text.starts_with("{\"managedBy\":\"daedalus\",\"version\":1,\n"));
    let mut doc: Map<String, Value> = serde_json::from_str(text).unwrap();
    doc.remove("managedBy");
    doc.remove("version");
    doc
}

fn merge(into: &mut Value, from: Value) {
    match (into, from) {
        (Value::Object(into), Value::Object(from)) => {
            for (key, value) in from {
                merge(into.entry(key).or_insert(Value::Null), value);
            }
        }
        (into, from) => *into = from,
    }
}

/// The example host: a first site, and what its owner did in the app since
/// (example/site/): a domain and its accounts, more modules and their pins,
/// one app and two machines.
fn example() -> Files {
    let mut files = files();
    let later = |name: &str| -> Value {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("example/site");
        serde_json::from_slice(&fs::read(path.join(name)).unwrap()).unwrap()
    };
    let text = |bytes: Option<Vec<u8>>| String::from_utf8(bytes.unwrap()).unwrap();
    let mut site: Value = serde_json::from_str(&files["site/site.json"]).unwrap();
    merge(&mut site, later("site.json"));
    files.insert("site/site.json".into(), text(render::site(&site)));
    for name in ["modules.json", "images.lock.json"] {
        let path = format!("site/{name}");
        let mut doc = Value::Object(body(&files[&path]));
        merge(&mut doc, later(name));
        files.insert(path, render_version(doc.as_object().unwrap(), 1));
    }
    files.insert(
        "site/apps.json".into(),
        text(render::registry::render(&later("apps.json"))),
    );
    let nodes = later("nodes.json");
    let bindings = serde_json::from_value(nodes["bindings"].clone()).unwrap();
    files.insert(
        "site/nodes.json".into(),
        text(render::nodes::render_with(&nodes["nodes"], &bindings)),
    );
    files
}

/// `DAEDALUS_WRITE_EXAMPLE=1 cargo test -p daedalus-init` writes them.
#[test]
fn the_example_host_is_what_init_writes() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example-host");
    let write = std::env::var_os("DAEDALUS_WRITE_EXAMPLE").is_some();
    for (path, text) in example() {
        let at = root.join(&path);
        if write {
            fs::create_dir_all(at.parent().unwrap()).unwrap();
            fs::write(&at, &text).unwrap();
        }
        let there = fs::read_to_string(&at)
            .unwrap_or_default()
            .replace("\r\n", "\n");
        assert!(
            there == text,
            "example-host/{path} is not what init writes. Run DAEDALUS_WRITE_EXAMPLE=1 cargo test -p daedalus-init"
        );
    }
}

#[test]
fn the_app_reads_the_first_site_and_would_write_it_the_same() {
    let files = files();
    let site = files["site/site.json"].as_bytes();
    let doc: Value = serde_json::from_slice(site).unwrap();
    assert!(render::decodes(&doc));
    assert_eq!(render::site(&doc).unwrap(), site);
    // An Apply writes no other form of the apps.
    assert!(files["site/apps.json"].starts_with(render::registry::MANAGED));
    // Nothing was made up.
    assert_eq!(doc["identity"]["baseDomain"], daedalus_init::HOME);
    for empty in [
        "/identity/owner",
        "/mail/sender",
        "/mail/alertTo",
        "/cloudflare/zoneId",
        "/network/ddns/host",
    ] {
        assert_eq!(doc.pointer(empty), Some(&json!("")), "{empty}");
    }
    assert_eq!(doc["network"]["gateway"], Value::Null);
    let nodes = files["site/nodes.json"].as_bytes();
    assert!(render::nodes::same_as_table(&json!([]), nodes));
    let on = body(&files["site/modules.json"]);
    let on: Vec<_> = on["modules"].as_object().unwrap().keys().collect();
    assert_eq!(on, nixos::MODULES);
}

/// Another system's Controller asks for no module and is told of no NixOS.
#[test]
fn a_site_needs_no_nixos() {
    let mut here = answers();
    here.interface = None;
    let files = daedalus_init::site(&here, &[]).unwrap();
    assert!(files.keys().all(|p| p.starts_with("site/")));
    assert_eq!(body(&files["site/modules.json"])["modules"], json!({}));
}

/// The plan of the first day has nothing in it, and the first app installed
/// on that site resolves.
#[test]
fn the_first_plan_resolves() {
    let files = files();
    let site: Value = serde_json::from_str(&files["site/site.json"]).unwrap();
    let manifest = |id: &str| -> Value {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../nix/modules")
            .join(id)
            .join("module.json");
        daedalus_plan::manifest::parse(id, &fs::read_to_string(path).unwrap()).unwrap()
    };
    let input = |app: Option<&str>| -> Input {
        let modules: BTreeMap<_, _> = app.map(|id| (id, manifest(id))).into_iter().collect();
        let apps: BTreeMap<_, _> = app.map(|id| (id, json!({}))).into_iter().collect();
        let name = site["identity"]["hostname"].as_str().unwrap();
        let row = json!({"home": name, "number": 1});
        let mut homes = json!({"settings": row, "sign-in": row});
        if let Some(id) = app {
            homes[id] = row.clone();
        }
        serde_json::from_value(json!({
            "machine": name,
            "home": {
                "computers": {name: {
                    "timezone": site["identity"]["timezone"],
                    "images": {"stirling-pdf": "docker.io/stirlingtools/stirling-pdf:1@sha256:00"},
                }},
                "homes": homes,
            },
            "modules": modules,
            "apps": apps,
        }))
        .unwrap()
    };
    let empty = serde_json::to_value(resolve(&input(None)).unwrap()).unwrap();
    assert_eq!(empty["apps"], json!({}));
    let one = serde_json::to_value(resolve(&input(Some("stirling-pdf"))).unwrap()).unwrap();
    // It has no domain yet, and opens on this computer.
    let route = &one["apps"]["stirling-pdf"]["route"];
    assert_eq!(route["name"], "stirling-pdf.localhost");
}
