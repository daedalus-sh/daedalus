//! Replays fixtures/icons.json (host/app-icon.ts's probe over a faked fetch,
//! host/workspace-icons.ts's plan and file writer, the screenshot routes'
//! name rules) against daedalus_deploy::icons, and pins the routes' answers
//! and the export's wiring in Node's words.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};

use daedalus_deploy::apps::{App, Site};
use daedalus_deploy::icons::{self, Fetched, Icon, IconHost, Project, Workspace};
use serde_json::{json, Value};

fn exchanges() -> Vec<Value> {
    include_str!("../fixtures/icons.json")
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// A faked network and the hour-long cache.
#[derive(Default)]
struct Net {
    table: HashMap<String, Option<Fetched>>,
    cache: HashMap<String, Option<Icon>>,
    asked: Vec<String>,
    apps: Vec<App>,
    external: Vec<icons::ExternalSite>,
    workspaces: Option<Vec<Workspace>>,
}

impl Net {
    fn with(table: &Value) -> Self {
        let table = table
            .as_object()
            .unwrap()
            .iter()
            .map(|(url, e)| {
                let f = (e != "throw").then(|| Fetched {
                    status: e["status"].as_u64().unwrap() as u16,
                    body: unhex(e["body"].as_str().unwrap()),
                });
                (url.clone(), f)
            })
            .collect();
        Net {
            table,
            ..Net::default()
        }
    }
}

impl IconHost for Net {
    fn get_all(&mut self, urls: &[String]) -> Vec<Option<Fetched>> {
        self.asked.extend(urls.iter().cloned());
        urls.iter()
            .map(|u| self.table.get(u).cloned().flatten())
            .collect()
    }
    fn remembered(&mut self, key: &str) -> Option<Option<Icon>> {
        self.cache.get(key).cloned()
    }
    fn remember(&mut self, key: &str, icon: Option<Icon>) {
        self.cache.insert(key.to_owned(), icon);
    }
}

fn site() -> Site {
    serde_json::from_value(
        json!({ "baseDomain": "example.test", "owner": "octo", "registryHost": "r.example.test" }),
    )
    .unwrap()
}

impl icons::IconRouteHost for Net {
    fn app(&mut self, name: &str) -> Option<App> {
        self.apps.iter().find(|a| a.name == name).cloned()
    }
    fn site(&mut self) -> Site {
        site()
    }
    fn external_host(&mut self, id: &str) -> Option<String> {
        self.external
            .iter()
            .find(|e| e.id == id)
            .map(|e| e.host.clone())
    }
}

impl icons::ExportHost for Net {
    fn workspaces(&mut self) -> Option<Vec<Workspace>> {
        self.workspaces.clone()
    }
    fn apps(&mut self) -> Vec<App> {
        self.apps.clone()
    }
    fn site(&mut self) -> Site {
        site()
    }
    fn external(&mut self) -> Vec<icons::ExternalSite> {
        self.external.clone()
    }
}

fn shape(i: Option<Icon>) -> Value {
    i.map_or(
        Value::Null,
        |i| json!({ "contentType": i.content_type, "body": hex(&i.body) }),
    )
}

fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("deploy-icons-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

fn listing(dir: &Path) -> BTreeMap<String, String> {
    fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap())
        .filter(|e| e.file_type().unwrap().is_file())
        .map(|e| {
            (
                e.file_name().to_string_lossy().into_owned(),
                hex(&fs::read(e.path()).unwrap()),
            )
        })
        .collect()
}

#[test]
fn every_recorded_icon_exchange_replays() {
    let all = exchanges();
    for x in &all {
        let (op, case, args) = (x["op"].as_str().unwrap(), &x["case"], &x["input"]["args"]);
        let got = match op {
            "probe" => {
                let mut net = Net::with(&args["table"]);
                let (name, host) = (
                    args["name"].as_str().unwrap(),
                    args["hostname"].as_str().unwrap(),
                );
                shape(if args["site"] == true {
                    icons::site_icon(&mut net, name, host)
                } else {
                    icons::app_icon(&mut net, name, host, args["exposed"].as_bool().unwrap())
                })
            }
            "plan" => {
                let ws: Vec<Workspace> = args["workspaces"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|w| Workspace {
                        name: w["name"].as_str().unwrap().to_owned(),
                        remote: w["remote"].as_str().map(str::to_owned),
                    })
                    .collect();
                let ps: Vec<Project> = args["projects"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|p| Project {
                        repo: p["repo"].as_str().unwrap().to_owned(),
                        key: p["key"].as_str().unwrap().to_owned(),
                    })
                    .collect();
                json!(icons::icon_plan(&ws, &ps))
            }
            "write" => {
                let dir = scratch("write");
                for (f, b) in args["before"].as_object().unwrap() {
                    fs::write(dir.join(f), unhex(b.as_str().unwrap())).unwrap();
                }
                let want: Vec<(String, Icon)> = args["icons"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|p| {
                        let body = unhex(p[1]["body"].as_str().unwrap());
                        let content_type = icons::sniff(&body).unwrap();
                        assert_eq!(content_type, p[1]["contentType"]);
                        (
                            p[0].as_str().unwrap().to_owned(),
                            Icon { body, content_type },
                        )
                    })
                    .collect();
                let w = icons::write_icons(&dir, &want, &[]).unwrap();
                let v =
                    json!({ "written": w.written, "removed": w.removed, "after": listing(&dir) });
                fs::remove_dir_all(&dir).unwrap();
                v
            }
            "app_name" => json!(daedalus_deploy::builds::is_app_name(args.as_str().unwrap())),
            "run_id" => json!(icons::is_run_id(args.as_str().unwrap())),
            "shot_file" => json!(icons::is_shot_file(args.as_str().unwrap())),
            other => panic!("{other}"),
        };
        assert_eq!(got, x["output"]["value"], "{op} / {case}");
    }
    assert_eq!(all.len(), 44);
}

fn app(name: &str, over: Value) -> App {
    let mut a = json!({
        "id": format!("id-{name}"), "name": name, "stage": "live", "awaitingImage": false, "managedInNix": false,
        "sourceMode": "registry", "deployEnable": true, "image": null, "hostname": null, "postgres": true,
        "objectStorage": false, "litellm": false, "prometheus": false, "mail": false, "authMode": "none",
        "authHealthPath": null, "authIsolated": false, "authAllowedGroups": null, "authBypassRule": null,
        "egressContainer": null, "egressHostPort": null, "limitCpus": null, "limitMemoryMb": null,
        "limitPids": null, "description": "", "notes": {}, "githubRepoId": 7, "buildStrategy": "auto",
        "buildPublish": "live", "railpackEnv": {}, "buildOnBox": true, "updatedAt": "2026-12-01T10:00:00.000Z",
        "envVars": [], "tasks": []
    });
    for (k, v) in over.as_object().unwrap() {
        a[k] = v.clone();
    }
    serde_json::from_value(a).unwrap()
}

const PNG: [u8; 9] = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 1];

#[test]
fn the_icon_route_answers_as_node_does() {
    let mut net = Net::with(&json!({
        "https://custom.example.org/icon.svg": { "status": 200, "body": hex(b"<svg/>") },
        "https://pages.example.net/favicon.ico": { "status": 200, "body": hex(&[0, 0, 1, 0, 1, 0, 0, 0]) },
    }));
    net.apps = vec![
        app("iris", json!({ "hostname": "custom.example.org" })),
        app("lab", json!({ "stage": "off" })),
    ];
    net.external = vec![icons::ExternalSite {
        id: "pf".into(),
        host: "pages.example.net".into(),
        repo: None,
    }];

    let served = icons::app_icon_route(&mut net, "iris");
    assert_eq!(served.status, 200);
    assert_eq!(served.body, b"<svg/>");
    assert_eq!(
        served.headers,
        vec![
            ("content-type", "image/svg+xml".to_owned()),
            ("cache-control", "public, max-age=3600".to_owned()),
            (
                "content-security-policy",
                "default-src 'none'; style-src 'unsafe-inline'; sandbox".to_owned()
            ),
            ("x-content-type-options", "nosniff".to_owned()),
        ]
    );
    // The container first, then the custom hostname.
    assert_eq!(net.asked[0], "http://app-iris:3000");
    assert!(net.asked.contains(&"https://custom.example.org".to_owned()));

    // A second request is the cache's, and so is a remembered miss.
    let asked = net.asked.len();
    assert_eq!(icons::app_icon_route(&mut net, "iris").status, 200);
    assert_eq!(icons::app_icon_route(&mut net, "lab").status, 404);
    let after_lab = net.asked.len();
    assert!(after_lab > asked);
    // An app that is off is asked only at its container.
    assert!(net.asked[asked..]
        .iter()
        .all(|u| u.starts_with("http://app-lab:3000")));
    assert_eq!(icons::app_icon_route(&mut net, "lab").status, 404);
    assert_eq!(net.asked.len(), after_lab);

    // An off-box site, at its public origin only; anything else is a miss.
    let pf = icons::app_icon_route(&mut net, "pf");
    assert_eq!((pf.status, pf.headers[0].1.as_str()), (200, "image/x-icon"));
    assert_eq!(
        icons::app_icon_route(&mut net, "nobody"),
        icons::Served::miss()
    );
}

#[test]
fn the_screenshot_routes_serve_only_named_pngs() {
    let dir = scratch("shots");
    fs::create_dir_all(dir.join("deploys")).unwrap();
    fs::create_dir_all(dir.join("runs/20261201-120000-iris")).unwrap();
    fs::write(dir.join("deploys/iris.png"), PNG).unwrap();
    fs::write(dir.join("runs/20261201-120000-iris/01-home.png"), PNG).unwrap();

    let deploy = icons::serve_shot(icons::deploy_shot_path(&dir, "iris"), true);
    assert_eq!((deploy.status, deploy.body.as_slice()), (200, &PNG[..]));
    assert_eq!(
        deploy.headers,
        vec![
            ("content-type", "image/png".to_owned()),
            (
                "cache-control",
                "public, max-age=31536000, immutable".to_owned()
            ),
            ("x-content-type-options", "nosniff".to_owned()),
        ]
    );
    let run = icons::serve_shot(
        icons::shot_run_path(&dir, "20261201-120000-iris", "01-home.png"),
        false,
    );
    assert_eq!(run.status, 200);
    assert_eq!(run.headers[1].1, "public, max-age=604800, immutable");

    for refused in [
        icons::deploy_shot_path(&dir, "../iris"),
        icons::shot_run_path(&dir, "..", "01-home.png"),
        icons::shot_run_path(&dir, "20261201-120000-iris", "../x.png"),
    ] {
        assert_eq!(refused, None);
    }
    // A name that passes but has no file is the same 404.
    assert_eq!(
        icons::serve_shot(icons::deploy_shot_path(&dir, "hermes"), true),
        icons::Served::miss()
    );
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn one_export_writes_the_workspaces_icons() {
    let dir = scratch("export");
    let mut net = Net::with(&json!({
        "http://app-iris:3000/icon.png": { "status": 200, "body": hex(&PNG) },
        "https://x.example.net/favicon.svg": { "status": 200, "body": hex(b"<svg/>") },
    }));
    net.apps = vec![app("iris", json!({})), app("hermes", json!({}))];
    net.external = vec![
        icons::ExternalSite {
            id: "pf".into(),
            host: "x.example.net".into(),
            repo: Some("octo/portfolio".into()),
        },
        icons::ExternalSite {
            id: "norepo".into(),
            host: "y.example.net".into(),
            repo: None,
        },
    ];
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("stale.icon"), PNG).unwrap();

    // No snapshot changes nothing.
    assert_eq!(icons::export_once(&mut net, &dir).unwrap(), None);
    assert!(dir.join("stale.icon").exists());

    net.workspaces = Some(vec![
        Workspace {
            name: "iris".into(),
            remote: Some("Octo/Iris".into()),
        },
        Workspace {
            name: "hermes".into(),
            remote: Some("octo/hermes".into()),
        },
        Workspace {
            name: "portfolio".into(),
            remote: Some("octo/portfolio".into()),
        },
        Workspace {
            name: "scratch".into(),
            remote: None,
        },
    ]);
    let w = icons::export_once(&mut net, &dir).unwrap().unwrap();
    assert_eq!(w.written, ["iris", "portfolio"]);
    assert_eq!(w.removed, ["stale"]);
    assert_eq!(
        listing(&dir).keys().cloned().collect::<Vec<_>>(),
        ["iris.icon", "portfolio.icon"]
    );
    // Unchanged bytes are not written again.
    let again = icons::export_once(&mut net, &dir).unwrap().unwrap();
    assert!(again.written.is_empty() && again.removed.is_empty());
    // Just after a restart nothing answers and no site is known: every icon stays.
    let mut down = Net::with(&json!({}));
    down.apps = net.apps.clone();
    down.workspaces = net.workspaces.clone();
    let kept = icons::export_once(&mut down, &dir).unwrap().unwrap();
    assert!(kept.written.is_empty() && kept.removed.is_empty());
    assert_eq!(listing(&dir).len(), 2);
    // A workspace that is gone takes its icon with it.
    down.workspaces
        .as_mut()
        .unwrap()
        .retain(|w| w.name != "iris");
    let gone = icons::export_once(&mut down, &dir).unwrap().unwrap();
    assert_eq!(gone.removed, ["iris"]);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_miss_is_asked_again_within_a_minute() {
    let icon = icons::Icon {
        body: PNG.to_vec(),
        content_type: "image/png",
    };
    assert_eq!(icons::ttl(&Some(icon)), icons::CACHE_TTL);
    assert!(icons::ttl(&None) <= std::time::Duration::from_secs(60));
}
