//! The plan of three apps on four computers (computers/README.md). What it cannot do yet is in computers/not-yet.json.

use daedalus_plan::document::{Kind, Who};
use daedalus_plan::manifest;
use daedalus_plan::places::{self, Place, Places};
use daedalus_plan::resolve::{resolve, Input};
use serde::{Deserialize, Serialize};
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

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Address {
    app: String,
    door: String,
}

#[derive(Deserialize, Serialize)]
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

/// The manifest's folders, by name.
fn folders(m: &Value) -> BTreeSet<&str> {
    records(&m["resources"])
        .filter(|(_, r)| r.get("kind").is_some())
        .map(|(key, r)| r["folder"].as_str().unwrap_or(key))
        .collect()
}

/// What the resolver reads, for one app on its computer: the home's rows as
/// they are written, and the pins, which only a real computer has.
fn input(home: &Home, id: &str, m: &Value) -> Value {
    let pins: BTreeMap<_, _> = records(&m["components"])
        .map(|(_, c)| {
            let image = c["repository"].as_str().unwrap();
            let digest = "0".repeat(64);
            (
                c["pin"].as_str().unwrap(),
                format!("{image}:1.0@sha256:{digest}"),
            )
        })
        .collect();
    let computers: BTreeMap<_, _> = home
        .computers
        .iter()
        .map(|(name, c)| (name, json!({"timezone": c.timezone, "images": pins})))
        .collect();
    let mut rows = json!({
        "computers": computers,
        "domains": home.domains,
        "addresses": home.addresses,
        "homes": home.homes,
    });
    if let Some(mail) = &home.mail {
        rows["mail"] = mail.clone();
    }
    // Every secret a person enters is there.
    let entered: Vec<_> = records(&m["secrets"])
        .filter(|(_, s)| s["source"] == "entered")
        .map(|(name, _)| name)
        .collect();
    let owners: BTreeMap<_, _> = home.apps[id]
        .folders
        .iter()
        .filter(|(_, f)| f.owner != id)
        .map(|(name, f)| (name, &f.owner))
        .collect();
    json!({
        "machine": home.homes[id].home,
        "home": rows,
        "modules": {id: m, "app-db": module("app-db")},
        "roles": {"database": "app-db"},
        "apps": {id: {"entered": entered, "owners": owners}},
    })
}

/// The computer's own record of the folders that are somewhere else.
fn recorded(app: &App) -> BTreeMap<String, Place> {
    let place = |at: &String| Place {
        at: at.clone(),
        disk: None,
    };
    app.folders
        .iter()
        .filter_map(|(name, f)| Some((name.clone(), place(f.at.as_ref()?))))
        .collect()
}

/// Why there is no true plan for this app here; nothing, when there is one.
fn reasons(home: &Home, id: &str) -> Vec<String> {
    let read: Input = serde_json::from_value(input(home, id, &module(id))).unwrap();
    let plan = match resolve(&read) {
        Ok(plan) => plan,
        Err(refused) => return refused,
    };

    // There is a plan. It must say what is true.
    let mut why = Vec::new();
    let app = &plan.apps[id];
    let row = &home.homes[id];
    if plan.homes.get(id) != Some(&row.number) {
        why.push(format!("the plan does not say it is copy {}", row.number));
    }
    if !plan
        .homes
        .keys()
        .all(|t| home.homes[t].home == plan.machine)
    {
        why.push("the plan names what lives elsewhere".into());
    }
    let route = app.route.as_ref().unwrap();
    let own = home.addresses.iter().find(|(_, a)| a.app == id);
    let (name, door) = match own {
        Some((name, a)) => (name.clone(), Some(&a.door)),
        None => (format!("{id}.localhost"), None),
    };
    if route.name != name || route.door.as_ref() != door {
        why.push(format!(
            "the plan answers at {} by {:?}, not at {name} by {door:?}",
            route.name, route.door
        ));
    }
    if route.who != Who::Devices || route.home_network {
        why.push("it is open to more than my devices, and nobody said so".into());
    }
    let root = &home.computers[&plan.machine].folder;
    let places = Places::from([(id.to_string(), recorded(&home.apps[id]))]);
    for (name, f) in &home.apps[id].folders {
        let made = &app.folders[name];
        let kind = match made.kind {
            Kind::State => "state",
            Kind::Library => "library",
            Kind::Cache => "cache",
        };
        if kind != f.kind || made.owner != f.owner {
            why.push(format!(
                "the plan has the folder {name} as {kind} of {}, not as {} of {}",
                made.owner, f.kind, f.owner
            ));
        }
        let shelf = if f.kind == "cache" { "cache" } else { "apps" };
        let usual = || format!("{root}/{shelf}/{id}/{name}");
        let place = places::find(root, &places, id, name, made).map(|p| p.path);
        if place != Ok(f.at.clone().unwrap_or_else(usual)) {
            why.push(format!("the folder {name} would be at {place:?}"));
        }
    }
    why
}

#[test]
fn each_app_has_a_plan_on_each_computer_or_is_on_the_list() {
    let list: Vec<NotYet> = serde_json::from_str(&read("computers/not-yet.json")).unwrap();
    let mut accepted = BTreeSet::new();
    for n in &list {
        assert!(!n.wave.is_empty(), "{n:?}: no wave");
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

/// Ryot on the Mac of a home that sends no mail; and the same app put where
/// its database is not.
#[test]
fn an_app_says_what_it_goes_without_and_stays_with_its_database() {
    let mac = home("one-mac");
    let mut input = input(&mac, "ryot", &module("ryot"));
    let made = |input: &Value| resolve(&serde_json::from_value(input.clone()).unwrap());
    assert_eq!(
        made(&input).unwrap().apps["ryot"].goes_without(),
        ["Ryot runs without mail. It cannot send reminders by mail."]
    );
    input["home"]["homes"]
        .as_object_mut()
        .unwrap()
        .remove("database/studio");
    assert_eq!(
        made(&input).unwrap_err(),
        ["ryot: Ryot and its database must be on the same computer, and studio has no database. Turn the database on there, or put Ryot where its database is"]
    );
}

/// On a Linux with no domain Ryot opens on the computer itself, with accounts of
/// its own; Calibre-Web, moved once, is the second copy.
#[test]
fn a_stranger_gets_a_plan_and_a_moved_app_its_number() {
    let made = |name: &str, id: &str| {
        let input = input(&home(name), id, &module(id));
        resolve(&serde_json::from_value(input).unwrap()).unwrap()
    };
    let plan = made("strangers-linux", "ryot");
    let ryot = &plan.apps["ryot"];
    assert_eq!(
        ryot.runs["ryot"].environment["FRONTEND_URL"],
        "http://ryot.localhost"
    );
    assert_eq!(
        ryot.goes_without(),
        [
            "Ryot runs without mail. It cannot send reminders by mail.",
            "Ryot runs without single-sign-on. People make an account in Ryot itself.",
        ]
    );
    let now = made("two-homes", "calibre-web");
    let mut old = now.clone();
    old.homes.insert("calibre-web".into(), 1);
    assert!(now.older_than(&old).is_empty());
    assert_eq!(
        old.older_than(&now),
        ["homes.calibre-web: this is copy 1, and this computer already had copy 2. The newer one stays"]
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
            let needs: BTreeSet<_> = records(&m["needs"])
                .filter_map(|(_, n)| match n["role"].as_str() {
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
                app.folders.keys().eq(folders(&m)),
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
