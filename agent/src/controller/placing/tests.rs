//! What the apps of the catalog say of themselves, read as they are in the tree.
use super::*;
use serde_json::json;
use std::path::Path;

const SERVER: &str = "server";

/// Every app of the catalog, as the host exports it.
pub(crate) fn catalog() -> Placing {
    let modules = Path::new(env!("CARGO_MANIFEST_DIR")).join("../nix/modules");
    let (mut apps, mut images) = (BTreeMap::new(), BTreeMap::new());
    for folder in std::fs::read_dir(modules).unwrap() {
        let folder = folder.unwrap().path();
        let id = folder.file_name().unwrap().to_str().unwrap().to_owned();
        let Ok(text) = std::fs::read_to_string(folder.join("module.json")) else {
            continue;
        };
        let manifest = daedalus_plan::manifest::parse(&id, &text).unwrap();
        if manifest["kind"] != "app" {
            continue;
        }
        for (_, c) in records(&manifest["components"]) {
            if let (Some(pin), Some(from)) = (c["pin"].as_str(), c["repository"].as_str()) {
                let digest = "0".repeat(64);
                images.insert(pin.to_owned(), format!("{from}:1.0@sha256:{digest}"));
            }
        }
        let settings = records(&manifest["settings"])
            .filter_map(|(k, s)| Some((k.clone(), s.get("default")?.clone())))
            .collect();
        let entry = Entry {
            enabled: false,
            folders: vec![],
            settings: manifest.get("native").is_none().then_some(settings),
            files: BTreeMap::new(),
            manifest,
        };
        apps.insert(id, entry);
    }
    Placing {
        computer: SERVER.into(),
        timezone: "Europe/Lisbon".into(),
        images,
        domains: BTreeMap::new(),
        models: false,
        apps,
    }
}

impl Placing {
    /// With another word in an app's own file.
    pub(crate) fn word(mut self, app: &str, at: &str, value: Value) -> Self {
        let entry = self.apps.get_mut(app).unwrap();
        let (parent, key) = at.rsplit_once('/').unwrap();
        let of = entry.manifest.pointer_mut(parent).unwrap();
        of[key] = value;
        self
    }
    pub(crate) fn here(mut self, app: &str, enabled: bool, folders: Vec<PathBuf>) -> Self {
        let entry = self.apps.get_mut(app).unwrap();
        (entry.enabled, entry.folders) = (enabled, folders);
        self
    }
}

#[test]
fn an_app_says_itself_whether_another_computer_can_run_it() {
    let all = catalog();
    let (mut can, mut cannot) = (vec![], vec![]);
    for id in all.apps.keys() {
        match &all.cannot(id)[..] {
            [] => can.push(id.as_str()),
            why => cannot.extend(why.iter().map(|w| (id.as_str(), w.clone()))),
        }
    }
    assert_eq!(can, ["memos", "metube", "myspeed", "stirling-pdf"]);
    // What an app of NixOS needs of it is said, never an app's or a file's word.
    let why = |id: &str| all.cannot(id).join(" ");
    assert_eq!(
        why("minecraft"),
        "It needs NixOS, for a port open to the internet and jobs at set times."
    );
    assert_eq!(
        why("ryot"),
        "It keeps its data in the database of server, with other apps."
    );
    assert_eq!(
        why("recyclarr"),
        "It works with other apps, and those are on server."
    );
    assert_eq!(
        why("grocy"),
        "It has to be told who opens it, and only server can tell it yet."
    );
    for (id, why) in &cannot {
        assert!(!why.starts_with("It has no plan"), "{id}: {why}");
        assert!(
            why.ends_with('.') && !why.contains(['`', '/', '_']),
            "{id}: {why}"
        );
    }
    assert_eq!(all.cannot("nobody"), ["The catalog has no such app."]);
}

#[test]
fn a_word_in_its_file_changes_the_answer() {
    let mail = json!({"role": "mail", "version": 1, "missing": "block", "reason": "It sends."});
    let all = catalog().word("memos", "/needs/mail", mail);
    assert_eq!(
        all.cannot("memos"),
        ["It has to send mail, and only server can."]
    );
    let all = catalog().word("memos", "/native", json!({"requires": {"devices": 1}}));
    assert_eq!(
        all.cannot("memos"),
        ["It needs NixOS, for what is plugged into it."]
    );
    let mut all = catalog();
    all.images.remove("memos-database");
    assert_eq!(
        all.cannot("memos"),
        ["server has not chosen a version of it yet."]
    );
}

#[test]
fn the_plan_is_for_that_computer_alone_and_has_no_value() {
    let plan = catalog().plan("memos", "studio", &[]).unwrap();
    assert_eq!(plan.machine, "studio");
    assert_eq!(plan.apps.keys().collect::<Vec<_>>(), ["memos"]);
    let app = &plan.apps["memos"];
    let route = app.route.as_ref().unwrap();
    assert_eq!(
        (route.name.as_str(), &route.door),
        ("memos.localhost", &None)
    );
    assert_eq!(route.who, daedalus_plan::document::Who::Devices);
    // Its password is a name; the computer makes the value (10.12).
    let text = serde_json::to_string(&plan).unwrap();
    assert!(text.contains(r#""POSTGRES_PASSWORD""#), "{text}");
    assert!(!text.contains(SERVER), "{text}");
}

#[test]
fn the_apps_own_files_travel_in_the_plan() {
    let page = json!({"asset": "assets/page.conf", "target": "/etc/page.conf"});
    let mut all = catalog().word("metube", "/resources/page", page).word(
        "metube",
        "/runs/metube/mounts",
        json!(["downloads", "page"]),
    );
    let files = &mut all.apps.get_mut("metube").unwrap().files;
    files.insert("assets/page.conf".into(), "one\ntwo\n".into());
    let plan = all.plan("metube", "studio", &[]).unwrap();
    let file = plan.apps["metube"].files.values().next().unwrap();
    assert!(file.asset.is_none());
    assert!(matches!(&file.text, Some(Filled::Text(t)) if t == "one\ntwo\n"));
}

#[test]
fn what_is_at_the_server_is_seen() {
    let dir = std::env::temp_dir().join(format!("daedalus-placing-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir(&dir).unwrap();
    let folder = dir.join("rows");
    let there = |on: bool| {
        catalog()
            .here("memos", on, vec![folder.clone()])
            .at_the_server("memos")
    };
    assert_eq!(there(false), None);
    std::fs::create_dir(&folder).unwrap();
    assert_eq!(there(false), None, "an empty folder is no data");
    std::fs::write(folder.join("one"), "").unwrap();
    assert_eq!(there(false), Some(There::Data));
    assert_eq!(there(true), Some(There::On));
    // What cannot be looked into is not taken for nothing.
    let file = folder.join("one");
    let odd = catalog().here("memos", false, vec![file]);
    assert_eq!(odd.at_the_server("memos"), Some(There::Data));
    std::fs::remove_dir_all(dir).unwrap();
}
