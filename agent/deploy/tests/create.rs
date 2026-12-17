//! Replays fixtures/create.json: Node's create form, preflight, image gate,
//! repository link and create, against daedalus_deploy::create.

use daedalus_deploy::apps::{App, RegisterHost, RegisterRequest, Site};
use daedalus_deploy::create::{
    self, CreateHost, InstallationRepo, LinkHost, PreflightHost, RepoFile,
};
use daedalus_deploy::ojson::OJson;
use daedalus_deploy::registry::NewApp;
use serde_json::{json, Value};

fn exchanges() -> Vec<Value> {
    include_str!("../fixtures/create.json")
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

fn site() -> Site {
    serde_json::from_value(json!({ "baseDomain": "example.test", "owner": "octo", "registryHost": "registry.example.test" })).unwrap()
}

struct W {
    w: Value,
    calls: Vec<Value>,
    log: Vec<String>,
}

impl W {
    fn apps(&self) -> Vec<App> {
        serde_json::from_value(self.w["apps"].clone()).unwrap()
    }
    fn find(&self, name: &str) -> Option<App> {
        self.apps()
            .into_iter()
            .find(|a| a.name == name)
            .or_else(|| {
                serde_json::from_value::<Option<App>>(self.w["created"].clone())
                    .unwrap()
                    .filter(|c| c.name == name)
            })
    }
}

impl PreflightHost for W {
    fn site(&mut self) -> Site {
        site()
    }
    fn image_digest(&mut self, repo: &str, reference: &str) -> Option<String> {
        self.calls.push(json!({ "image": [repo, reference] }));
        self.w["digest"].as_str().map(str::to_owned)
    }
    fn repo_file(&mut self, full: &str, path: &str) -> RepoFile {
        self.calls.push(json!({ "file": [full, path] }));
        match self.w["files"][path].as_str().unwrap_or("absent") {
            "present" => RepoFile::Present,
            "absent" => RepoFile::Absent,
            _ => RepoFile::Unknown,
        }
    }
}

impl LinkHost for W {
    fn installation_repos(&mut self) -> Result<Vec<InstallationRepo>, String> {
        let i = &self.w["installation"];
        if i["ok"] == true {
            Ok(serde_json::from_value(i["repos"].clone()).unwrap())
        } else {
            Err(i["reason"].as_str().unwrap().to_owned())
        }
    }
    fn pin_repo(&mut self, app_id: &str, repo_id: i64) -> bool {
        self.calls.push(json!({ "pin": [app_id, repo_id] }));
        self.w["raced"].is_null()
    }
    fn pinned_repo(&mut self, _name: &str) -> Option<i64> {
        self.w["raced"].as_i64()
    }
    fn log(&mut self, line: &str) {
        self.log.push(line.to_owned());
    }
}

impl RegisterHost for W {
    fn list_apps(&mut self) -> Vec<App> {
        self.apps()
    }
    fn committed_registry(&mut self) -> Option<String> {
        self.w["committed"].as_str().map(str::to_owned)
    }
    fn commit_switch(&mut self) -> Value {
        json!(true)
    }
    fn remember_register(&mut self, _: &str) {}
    fn start_register(&mut self, r: &RegisterRequest) -> Result<String, String> {
        self.calls.push(json!({ "register": r.summary }));
        let s = &self.w["registerStart"];
        if s["ok"] == true {
            Ok(s["id"].as_str().unwrap().into())
        } else {
            Err(s["reason"].as_str().unwrap().into())
        }
    }
}

impl CreateHost for W {
    fn create(&mut self, app: &NewApp) -> Result<String, String> {
        self.calls.push(json!({ "create": app }));
        match self.w["createThrows"].as_str() {
            Some(e) => Err(e.to_owned()),
            // As the recorder's store: the row reads back, the list stays.
            None => Ok(app.name.clone()),
        }
    }
    fn get_app(&mut self, name: &str) -> Option<App> {
        self.find(name)
    }
    fn build_now(&mut self, app: &str, actor: &str) -> Result<(), String> {
        self.calls
            .push(json!({ "build": { "app": app, "actor": actor } }));
        let s = &self.w["buildStart"];
        if s["ok"] == true {
            Ok(())
        } else {
            Err(s["reason"].as_str().unwrap().into())
        }
    }
    fn warn(&mut self, line: &str) {
        self.log.push(line.to_owned());
    }
}

fn ordered(v: &Value) -> OJson {
    serde_json::from_str(&v.to_string()).unwrap()
}

fn replay(op: &str, args: &Value, h: &mut W) -> Value {
    match op {
        "options" => {
            let names: Vec<String> = h.apps().into_iter().map(|a| a.name).collect();
            let manifest: Vec<String> =
                serde_json::from_value(h.w["manifestNames"].clone()).unwrap();
            create::new_app_options(
                &names,
                &manifest,
                ordered(&h.w["reserved"]),
                &ordered(&h.w["repos"]),
            )
            .value()
        }
        "gate" => match create::gated_reference(
            &site(),
            args["name"].as_str().unwrap(),
            args["image"].as_str(),
            args["sourceMode"].as_str().unwrap(),
            args["managedInNix"] == true,
        ) {
            Some(r) => json!({ "image": r.image, "repo": r.repo, "reference": r.reference }),
            None => Value::Null,
        },
        "preflight" => {
            create::preflight(h, args["name"].as_str().unwrap(), args["image"].as_str()).value()
        }
        "link" => {
            let app: App = serde_json::from_value(args["app"].clone()).unwrap();
            create::link_answer(&create::link_app_repo(h, &app)).value()
        }
        "create" => match create::create_app(h, args["app"].as_object().unwrap(), "alice") {
            Ok(v) => v.value(),
            Err(e) => json!({ "threw": e }),
        },
        other => panic!("no replay for {other}"),
    }
}

#[test]
fn every_recorded_create_exchange_replays() {
    let all = exchanges();
    let mut failures = Vec::new();
    for x in &all {
        let (op, case) = (x["op"].as_str().unwrap(), x["case"].as_str().unwrap());
        let mut h = W {
            w: x["input"]["world"].clone(),
            calls: Vec::new(),
            log: Vec::new(),
        };
        let value = replay(op, &x["input"]["args"], &mut h);
        let node = &x["output"];
        if value != node["value"] {
            failures.push(format!(
                "{op} / {case} (value):\n  node: {}\n  rust: {value}",
                node["value"]
            ));
        }
        if Value::Array(h.calls.clone()) != node["calls"] {
            failures.push(format!(
                "{op} / {case} (calls):\n  node: {}\n  rust: {:?}",
                node["calls"], h.calls
            ));
        }
        if json!(h.log) != node["log"] {
            failures.push(format!(
                "{op} / {case} (log):\n  node: {}\n  rust: {:?}",
                node["log"], h.log
            ));
        }
    }
    assert!(all.len() >= 30, "only {}", all.len());
    assert!(
        failures.is_empty(),
        "{} of {} differ:\n{}",
        failures.len(),
        all.len(),
        failures.join("\n")
    );
}
