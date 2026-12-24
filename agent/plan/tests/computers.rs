//! The plan of three apps on four computers (computers/README.md), made with
//! today's code. What it cannot do yet is in computers/not-yet.json.

use daedalus_plan::manifest;
use daedalus_plan::resolve::{resolve, Input};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

const HOMES: [&str; 4] = ["this-server", "one-mac", "two-homes", "strangers-linux"];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Home {
    #[serde(rename = "about")]
    _about: String,
    computers: BTreeMap<String, Computer>,
    mail: Option<Value>,
    domains: BTreeMap<String, String>,
    addresses: BTreeMap<String, Address>,
    homes: BTreeMap<String, Row>,
    apps: BTreeMap<String, App>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Computer {
    system: String,
    chip: String,
    timezone: String,
    folder: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Address {
    app: String,
    door: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    home: String,
    number: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct App {
    needs: BTreeSet<String>,
    folders: BTreeMap<String, Folder>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Folder {
    kind: String,
    owner: String,
    at: Option<String>,
}

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(deny_unknown_fields)]
struct NotYet {
    computer: String,
    app: String,
    why: String,
    wave: String,
}

fn read(file: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(file);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn home(name: &str) -> Home {
    serde_json::from_str(&read(&format!("computers/{name}.json")))
        .unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn module(id: &str) -> Value {
    let source = read(&format!("../../nix/modules/{id}/module.json"));
    manifest::parse(id, &source).unwrap()
}

fn records(v: &Value) -> impl Iterator<Item = (&String, &Value)> {
    v.as_object().into_iter().flatten()
}

/// The manifest's folders, and where in a shared folder each one is.
fn folders(m: &Value) -> BTreeMap<&str, Option<&str>> {
    records(&m["resources"])
        .filter(|(_, r)| r.get("uid").or(r.get("data")).is_some())
        .map(|(name, r)| (name.as_str(), r["data"].as_str()))
        .collect()
}

/// What today's resolver reads, for one app on its computer. A fact the home
/// does not have is left out.
fn input(home: &Home, id: &str, m: &Value) -> Value {
    let at = home.homes[id].home.as_str();
    let computer = &home.computers[at];
    let here = |a: &Address| home.homes[&a.app].home == at;
    let mut site = json!({
        "name": at,
        "timezone": computer.timezone,
        "stateRoot": computer.folder,
        "labels": {},
        "data": {},
        "images": {},
    });
    // A computer has one domain today: the first that an app on it uses.
    let used = |domain: &&String| {
        home.addresses
            .iter()
            .any(|(name, a)| here(a) && name.ends_with(&format!(".{domain}")))
    };
    if let Some(domain) = home.domains.keys().find(used) {
        site["baseDomain"] = json!(domain);
    }
    for (name, a) in &home.addresses {
        if a.app == "sign-in" {
            site["issuer"] = json!(format!("https://{name}"));
        } else if a.app == id {
            site["labels"][id] = json!(name.split('.').next());
        }
    }
    if home.homes.contains_key(&format!("database/{at}")) {
        site["databaseHost"] = json!("pg");
    }
    if let Some(mail) = &home.mail {
        site["mail"] = mail.clone();
    }
    // A shared folder is known by its name: here, by what it holds.
    for (name, data) in folders(m) {
        let (Some(data), Some(place)) = (data, &home.apps[id].folders[name].at) else {
            continue;
        };
        let (root, rest) = data.split_once('/').unwrap();
        if let Some(path) = place.strip_suffix(&format!("/{rest}")) {
            site["data"][root] = json!(path);
        }
    }
    for (_, c) in records(&m["components"]) {
        let pin = c["pin"].as_str().unwrap();
        site["images"][pin] = json!(format!(
            "{}:1.0@sha256:{}",
            c["repository"].as_str().unwrap(),
            "0".repeat(64)
        ));
    }
    // Every secret a person enters is there.
    let entered: Vec<_> = records(&m["secrets"])
        .filter(|(_, s)| s["source"] == "entered")
        .map(|(name, _)| name)
        .collect();
    json!({
        "machine": at,
        "site": site,
        "modules": {id: m},
        "apps": {id: {"entered": entered}},
    })
}

/// Why today's code has no true plan for this app here; nothing, when it has.
/// What is missing is said, then filled in, so that one reason hides no other.
fn reasons(home: &Home, id: &str) -> Vec<String> {
    let m = module(id);
    let mut why = Vec::new();
    let mut input = input(home, id, &m);
    let read = loop {
        let error = match serde_json::from_value::<Input>(input.clone()) {
            Ok(read) => break read,
            Err(e) => e.to_string(),
        };
        let (field, stand_in) = [
            ("baseDomain", json!("none.invalid")),
            ("issuer", json!("https://id.none.invalid")),
            ("databaseHost", json!("none.invalid")),
            (
                "mail",
                json!({"host": "none.invalid", "port": 25, "sender": "none@none.invalid"}),
            ),
        ]
        .into_iter()
        .find(|(field, _)| error == format!("missing field `{field}`"))
        .unwrap_or_else(|| panic!("{id}: {error}"));
        why.push(format!(
            "a plan needs the site's {field}, and there is none"
        ));
        input["site"][field] = stand_in;
    };
    let plan = match resolve(&read) {
        Ok(plan) => plan,
        Err(refused) => {
            why.extend(
                refused
                    .iter()
                    .map(|r| r.replacen(&format!("{id}: "), "", 1)),
            );
            let mut filled = read.clone();
            for data in folders(&m).into_values().flatten() {
                let root = data.split('/').next().unwrap();
                filled
                    .site
                    .data
                    .entry(root.into())
                    .or_insert_with(|| format!("/none/{root}"));
            }
            match resolve(&filled) {
                Ok(plan) => plan,
                Err(_) => return why,
            }
        }
    };

    // There is a plan. It must say what is true.
    let app = &plan.apps[id];
    let written = serde_json::to_value(app).unwrap();
    for (name, a) in home.addresses.iter().filter(|(_, a)| a.app == id) {
        let made = format!("{}.{}", read.site.labels[id], read.site.base_domain);
        if made != *name {
            why.push(format!("the plan answers at {made}, not at {name}"));
        }
        if a.door != plan.machine && written["route"]["door"] != a.door {
            why.push(format!("the plan does not say that its door is {}", a.door));
        }
    }
    for (name, f) in &home.apps[id].folders {
        let made = &app.folders[name];
        if f.at.as_ref().is_some_and(|at| *at != made.path) {
            why.push(format!("the plan has the folder {name} at another place"));
        }
        if f.owner.starts_with("person:") && !made.given {
            why.push(format!(
                "the plan would create and re-own the folder {name}, which is a person's"
            ));
        }
    }
    why
}

#[test]
fn each_app_has_a_plan_on_each_computer_or_is_on_the_list() {
    let list: Vec<NotYet> = serde_json::from_str(&read("computers/not-yet.json")).unwrap();
    let mut accepted = BTreeSet::new();
    for n in &list {
        assert!(
            ["9.3", "9.4", "9.5"].contains(&n.wave.as_str()),
            "{n:?}: no such wave"
        );
        let entry = (n.computer.clone(), n.app.clone(), n.why.clone());
        assert!(accepted.insert(entry), "{n:?} is there twice");
    }
    let mut found = BTreeSet::new();
    for name in HOMES {
        let home = home(name);
        for id in home.apps.keys() {
            for why in reasons(&home, id) {
                found.insert((name.to_string(), id.clone(), why));
            }
        }
    }
    let lines = |of: Vec<&(String, String, String)>| -> String {
        of.iter()
            .map(|(computer, app, why)| format!("\n  {computer}, {app}: {why}"))
            .collect()
    };
    let new = lines(found.difference(&accepted).collect());
    let gone = lines(accepted.difference(&found).collect());
    assert!(
        new.is_empty(),
        "these worked before, and do not now:{new}\nentries that no longer match:{gone}"
    );
    assert!(
        gone.is_empty(),
        "these work now. Delete them from computers/not-yet.json:{gone}"
    );
}

/// The descriptions agree with the catalog and with themselves.
#[test]
fn the_descriptions_are_true() {
    let mut kinds = BTreeMap::new();
    for name in HOMES {
        let h = home(name);
        for (computer, c) in &h.computers {
            assert!(
                ["nixos", "linux", "macos"].contains(&c.system.as_str())
                    && ["x86_64", "arm64"].contains(&c.chip.as_str()),
                "{name}: {computer}"
            );
        }
        for (thing, row) in &h.homes {
            assert!(
                h.computers.contains_key(&row.home) && row.number > 0,
                "{name}: {thing}"
            );
        }
        for (address, a) in &h.addresses {
            let (_, domain) = address.split_once('.').unwrap();
            assert!(h.domains.contains_key(domain), "{name}: {address}");
            assert!(h.homes.contains_key(&a.app), "{name}: {address}");
            assert!(
                h.homes.contains_key(&format!("door/{}", a.door)),
                "{name}: {address}"
            );
        }
        let apps: Vec<_> = h.apps.keys().map(String::as_str).collect();
        assert_eq!(apps, ["calibre-web", "ryot", "stirling-pdf"], "{name}");
        for (id, app) in &h.apps {
            let m = module(id);
            let needs: BTreeSet<_> = records(&m["secrets"])
                .filter_map(|(_, s)| match s["source"].as_str() {
                    Some("database") => Some("postgres".to_string()),
                    Some("mail") => Some("mail".to_string()),
                    _ => None,
                })
                .collect();
            assert_eq!(app.needs, needs, "{name}: {id}");
            let database = format!("database/{}", h.homes[id].home);
            assert!(
                !app.needs.contains("postgres") || h.homes.contains_key(&database),
                "{name}: {id} is away from its database"
            );
            assert!(
                app.folders.keys().eq(folders(&m).keys()),
                "{name}: the folders of {id}"
            );
            for (folder, f) in &app.folders {
                assert!(["state", "library", "cache"].contains(&f.kind.as_str()));
                assert!(f.owner.starts_with("person:") || h.apps.contains_key(&f.owner));
                // What a folder holds is the app's to say, not the computer's.
                let kind = kinds
                    .entry((id.clone(), folder.clone()))
                    .or_insert_with(|| f.kind.clone());
                assert_eq!(*kind, f.kind, "{name}: {id}, {folder}");
            }
        }
    }
}
