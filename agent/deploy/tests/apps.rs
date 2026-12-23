//! Replays fixtures/apps.json: what Node's lib/apps/{list,detail,
//! manifest-map,setup}.ts answered on each recorded world, against the same
//! world run through daedalus_deploy::apps. The answers are compared as
//! bytes, key order included; the host calls as values.

use std::collections::HashMap;

use daedalus_deploy::apps::{
    self, App, BuildBrief, Change, DetailHost, FirstImage, ListHost, ManifestEntry, RegisterHost,
    RegisterRequest, RetryHost, RunStatus, SettleHost, SetupApply, SetupHost, Site,
};
use daedalus_deploy::ojson::OJson;
use serde::de::DeserializeOwned;
use serde_json::{json, Value};

fn exchanges() -> Vec<OJson> {
    let text = include_str!("../fixtures/apps.json");
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

/// A typed value out of an ordered one, keeping its order.
fn to<T: DeserializeOwned>(o: &OJson) -> T {
    let s = serde_json::to_string(o).unwrap();
    serde_json::from_str(&s).unwrap_or_else(|e| panic!("{e}: {s}"))
}

fn bytes(o: &OJson) -> String {
    serde_json::to_string(o).unwrap()
}

fn at<'a>(o: &'a OJson, path: &[&str]) -> &'a OJson {
    path.iter().fold(o, |o, k| o.get(k).unwrap_or(&OJson::Null))
}

fn text(o: &OJson) -> Option<String> {
    match o {
        OJson::String(s) => Some(s.clone()),
        _ => None,
    }
}

struct Fake {
    w: OJson,
    calls: Vec<Value>,
    setup_apply: Option<SetupApply>,
    log: Vec<String>,
    /// The register slot, and the rows whose marker the tick cleared.
    register_text: Option<String>,
    cleared: Vec<String>,
}

impl Fake {
    fn new(w: &OJson) -> Self {
        let setup_apply = match w.get("lastSetupApply") {
            Some(OJson::Null) | None => None,
            Some(s) => Some(to(s)),
        };
        Fake {
            w: w.clone(),
            calls: Vec::new(),
            setup_apply,
            log: Vec::new(),
            register_text: text(w.get("registerText").unwrap_or(&OJson::Null)),
            cleared: Vec::new(),
        }
    }
    fn get(&self, k: &str) -> &OJson {
        self.w.get(k).unwrap_or(&OJson::Null)
    }
    fn apps(&self) -> Vec<App> {
        let mut apps: Vec<App> = to(self.get("apps"));
        for a in &mut apps {
            if self.cleared.contains(&a.name) {
                a.awaiting_image = false;
            }
        }
        apps
    }
    fn site(&self) -> Site {
        to(self.get("site"))
    }
    fn manifest(&self) -> Vec<ManifestEntry> {
        to(self.get("manifest"))
    }
    fn metric(&self) -> String {
        text(self.get("metric")).unwrap_or_default()
    }
    fn icon(&self, id: &str) -> bool {
        to::<Vec<String>>(self.get("icons")).iter().any(|i| i == id)
    }
    fn statuses(&mut self, names: &[String]) -> HashMap<String, OJson> {
        self.calls.push(json!({ "statuses": names }));
        names
            .iter()
            .filter_map(|n| self.get("statuses").get(n).map(|s| (n.clone(), s.clone())))
            .collect()
    }
    fn workspaces(&self) -> (String, Vec<OJson>) {
        let w = self.get("workspaces");
        let list = match w.get("workspaces") {
            Some(OJson::Array(a)) => a.clone(),
            _ => Vec::new(),
        };
        (text(at(w, &["root"])).unwrap_or_default(), list)
    }
    fn app_icon(&mut self, name: &str, host: &str, reachable: bool) -> bool {
        self.calls.push(json!({ "icon": [name, host, reachable] }));
        self.icon(name)
    }
}

impl ListHost for Fake {
    fn site(&mut self) -> Site {
        Fake::site(self)
    }
    fn list_apps(&mut self) -> Vec<App> {
        let rows = self.apps();
        if let OJson::Object(fields) = &mut self.w {
            if let Some(index) = fields.iter().position(|(k, _)| k == "afterList") {
                let later = fields.remove(index).1;
                fields.iter_mut().find(|(k, _)| k == "apps").unwrap().1 = later;
            }
        }
        rows
    }
    fn manifest(&mut self) -> Vec<ManifestEntry> {
        Fake::manifest(self)
    }
    fn offbox(&mut self) -> (Vec<OJson>, OJson) {
        let o = self.get("offbox");
        (
            to::<Vec<OJson>>(at(o, &["sites"])),
            at(o, &["status"]).clone(),
        )
    }
    fn metrics_selected(&mut self) -> bool {
        self.metric() == "apps-list"
    }
    fn statuses(&mut self, names: &[String]) -> HashMap<String, OJson> {
        Fake::statuses(self, names)
    }
    fn apply_status(&mut self) -> OJson {
        self.get("apply").clone()
    }
    fn app_icon(&mut self, name: &str, hostname: &str, reachable: bool) -> bool {
        Fake::app_icon(self, name, hostname, reachable)
    }
    fn site_icon(&mut self, id: &str, host: &str) -> bool {
        self.calls.push(json!({ "siteIcon": [id, host] }));
        self.icon(id)
    }
    fn workspaces(&mut self) -> (String, Vec<OJson>) {
        Fake::workspaces(self)
    }
    fn latest_deploy(&mut self, name: &str) -> OJson {
        match self.get("deploys").get(name) {
            Some(OJson::String(s)) if s == "throw" => OJson::Null,
            Some(d) => d.clone(),
            None => OJson::Null,
        }
    }
    fn deploy_shot(&mut self, name: &str) -> OJson {
        self.get("shots").get(name).cloned().unwrap_or(OJson::Null)
    }
}

impl SetupHost for Fake {
    fn committed_awaiting(&mut self, name: &str) -> bool {
        text(self.get("committed"))
            .as_deref()
            .and_then(apps::parse_committed)
            .and_then(|c| c.apps.into_iter().find(|(n, _)| n == name))
            .is_some_and(|(_, e)| e.get("awaitingImage") == Some(&OJson::Bool(true)))
    }
    fn register_status(&mut self) -> RunStatus {
        to(self.get("register"))
    }
    fn last_live_build(&mut self, app_id: &str) -> Option<BuildBrief> {
        let builds: Vec<OJson> = match self.get("builds").get(app_id) {
            Some(b) => to(b),
            None => Vec::new(),
        };
        builds
            .iter()
            .find(|b| {
                text(at(b, &["lane"])).as_deref() == Some("main")
                    && text(at(b, &["publish"])).as_deref() == Some("live")
            })
            .map(to)
    }
    fn apply_status(&mut self) -> RunStatus {
        to(self.get("apply"))
    }
    fn last_setup_apply(&mut self) -> Option<SetupApply> {
        self.setup_apply.clone()
    }
}

impl DetailHost for Fake {
    fn site(&mut self) -> Site {
        Fake::site(self)
    }
    fn get_app(&mut self, name: &str) -> Option<App> {
        self.apps().into_iter().find(|a| a.name == name)
    }
    fn manifest(&mut self) -> Vec<ManifestEntry> {
        Fake::manifest(self)
    }
    fn metrics_selected(&mut self) -> bool {
        self.metric() == "apps-get"
    }
    fn statuses(&mut self, names: &[String]) -> HashMap<String, OJson> {
        Fake::statuses(self, names)
    }
    fn apply_status_answer(&mut self) -> OJson {
        self.get("apply").clone()
    }
    fn last_deploy(&mut self, name: &str) -> OJson {
        self.get("lastDeploy")
            .get(name)
            .cloned()
            .unwrap_or(OJson::Null)
    }
    fn pull_failing(&mut self, name: &str) -> OJson {
        OJson::Bool(
            to::<Vec<String>>(self.get("pullFailing"))
                .iter()
                .any(|n| n == name),
        )
    }
    fn publishing(&mut self) -> (Vec<String>, OJson) {
        let p = self.get("publishing");
        (
            to(at(p, &["takenHostnames"])),
            at(p, &["reservedLabels"]).clone(),
        )
    }
    fn app_icon(&mut self, name: &str, hostname: &str, reachable: bool) -> bool {
        Fake::app_icon(self, name, hostname, reachable)
    }
    fn workspaces(&mut self) -> (String, Vec<OJson>) {
        Fake::workspaces(self)
    }
    fn deploy_shot(&mut self, name: &str) -> OJson {
        self.get("shots").get(name).cloned().unwrap_or(OJson::Null)
    }
    fn workspace_root_env(&mut self) -> Option<String> {
        text(at(self.get("env"), &["WORKSPACE_ROOT"]))
    }
}

impl RegisterHost for Fake {
    fn list_apps(&mut self) -> Vec<App> {
        let rows = self.apps();
        if let OJson::Object(fields) = &mut self.w {
            if let Some(index) = fields.iter().position(|(k, _)| k == "afterList") {
                let later = fields.remove(index).1;
                fields.iter_mut().find(|(k, _)| k == "apps").unwrap().1 = later;
            }
        }
        rows
    }
    fn committed_registry(&mut self) -> Option<String> {
        text(self.get("committed"))
    }
    fn commit_switch(&mut self) -> Value {
        self.get("commit").value()
    }
    fn remember_register(&mut self, text: &str) {
        self.register_text = Some(text.to_owned());
    }
    fn start_register(&mut self, request: &RegisterRequest) -> Result<String, String> {
        self.calls.push(json!({ "register": request }));
        answer(self.get("registerStart"))
    }
}

/// A recorded `{ok, id}` / `{ok, reason}`.
fn answer(o: &OJson) -> Result<String, String> {
    if o.get("ok") == Some(&OJson::Bool(true)) {
        Ok(text(at(o, &["id"])).unwrap_or_default())
    } else {
        Err(text(at(o, &["reason"])).unwrap_or_default())
    }
}

impl RetryHost for Fake {
    fn get_app(&mut self, name: &str) -> Option<App> {
        self.apps().into_iter().find(|a| a.name == name)
    }
    fn manifest(&mut self) -> Vec<ManifestEntry> {
        Fake::manifest(self)
    }
    fn build_now(&mut self, app: &str, actor: &str) -> Result<(), String> {
        self.calls
            .push(json!({ "build": { "app": app, "actor": actor } }));
        answer(self.get("buildStart")).map(drop)
    }
    fn current_changes(&mut self) -> Vec<Change> {
        to(self.get("changes"))
    }
    fn run_apply(&mut self, actor: &str) -> Result<String, String> {
        self.calls.push(json!({ "apply": actor }));
        answer(self.get("applyStart"))
    }
    fn set_setup_apply(&mut self, last: Option<SetupApply>) {
        self.setup_apply = last;
    }
    fn log(&mut self, line: &str) {
        self.log.push(line.to_owned());
    }
}

const REGISTRY_URL: &str = "https://registry.example.test";

impl SettleHost for Fake {
    fn site(&mut self) -> Site {
        to(self.get("site"))
    }
    fn image_presence(&mut self, repo: &str, reference: &str) -> FirstImage {
        self.calls.push(json!({
            "head": format!("{REGISTRY_URL}/v2/{repo}/manifests/{reference}"),
            "method": "HEAD",
        }));
        // A number is the status; "throw" is no answer; none named is 404.
        match self
            .get("images")
            .get(&format!("{repo}:{reference}"))
            .map(OJson::value)
        {
            None => FirstImage::Missing,
            Some(Value::Number(n)) => match n.as_u64().unwrap() {
                200..=299 => FirstImage::Present,
                404 => FirstImage::Missing,
                _ => FirstImage::Unknown,
            },
            Some(_) => FirstImage::Unknown,
        }
    }
    fn mark_first_image(&mut self, observed: &App) -> bool {
        let name = observed.name.as_str();
        self.calls.push(json!({ "mark": name }));
        let awaiting = self
            .apps()
            .iter()
            .any(|a| a == observed && a.awaiting_image);
        if !awaiting || self.get("markRaced") == &OJson::Bool(true) {
            return false;
        }
        self.cleared.push(name.to_owned());
        true
    }
    fn remembered_register(&mut self) -> Option<String> {
        self.register_text.clone()
    }
}

fn result<T: Into<OJson>>(r: Result<T, String>) -> OJson {
    match r {
        Ok(v) => OJson::obj(vec![("ok", OJson::Bool(true)), ("value", v.into())]),
        Err(reason) => OJson::obj(vec![
            ("ok", OJson::Bool(false)),
            ("reason", OJson::str(reason)),
        ]),
    }
}

struct Unit;
impl From<Unit> for OJson {
    fn from(_: Unit) -> OJson {
        OJson::Null
    }
}
struct Id(Option<String>);
impl From<Id> for OJson {
    fn from(i: Id) -> OJson {
        OJson::opt_str(i.0.as_deref())
    }
}

fn replay(op: &str, args: &OJson, h: &mut Fake) -> OJson {
    match op {
        "drift" => {
            let record: App = to(at(args, &["record"]));
            let manifest: Option<ManifestEntry> = match at(args, &["manifest"]) {
                OJson::Null => None,
                m => Some(to(m)),
            };
            OJson::Array(
                apps::drift_of(&record, manifest.as_ref())
                    .into_iter()
                    .map(OJson::str)
                    .collect(),
            )
        }
        "export" => {
            let records: Vec<App> = to(at(args, &["records"]));
            OJson::str(apps::render_registry_file(
                OJson::int(2),
                apps::export_apps(&records),
            ))
        }
        "list" => apps::list(h),
        "detail" => apps::detail(h, &text(at(args, &["name"])).unwrap()).unwrap_or(OJson::Null),
        "register" => result(apps::register_awaiting(h, "alice").map(Id)),
        "retry" => result(
            apps::retry_setup(h, &text(at(args, &["name"])).unwrap(), "alice").map(|()| Unit),
        ),
        "settle" => {
            setup_tick(h);
            OJson::Null
        }
        other => panic!("no replay for {other}"),
    }
}

#[test]
fn every_recorded_apps_exchange_replays() {
    let all = exchanges();
    let mut failures = Vec::new();
    for x in &all {
        let op = text(at(x, &["op"])).unwrap();
        let case = text(at(x, &["case"])).unwrap();
        let mut h = Fake::new(at(x, &["input", "world"]));
        let value = replay(&op, at(x, &["input", "args"]), &mut h);
        let node = at(x, &["output"]);
        let (want, got) = (bytes(at(node, &["value"])), bytes(&value));
        if want != got {
            failures.push(format!(
                "{op} / {case} (value):\n  node: {want}\n  rust: {got}"
            ));
        }
        let calls = Value::Array(h.calls.clone());
        if at(node, &["calls"]).value() != calls {
            failures.push(format!(
                "{op} / {case} (calls):\n  node: {}\n  rust: {calls}",
                bytes(at(node, &["calls"]))
            ));
        }
        let setup = serde_json::to_value(&h.setup_apply).unwrap();
        if at(node, &["setupApply"]).value() != setup {
            failures.push(format!("{op} / {case} (setup apply): rust {setup}"));
        }
        if at(node, &["registerText"]).value() != json!(h.register_text) {
            failures.push(format!(
                "{op} / {case} (register slot): rust {:?}",
                h.register_text
            ));
        }
        if at(node, &["log"]).value() != json!(h.log) {
            failures.push(format!("{op} / {case} (log): rust {:?}", h.log));
        }
    }
    assert!(all.len() >= 83, "only {} exchanges", all.len());
    assert!(
        failures.is_empty(),
        "{} of {} differ:\n{}",
        failures.len(),
        all.len(),
        failures.join("\n")
    );
}

/// The detail's bytes carry the store's note order and Node's field order,
/// and a register writes the file nix reads.
#[test]
fn the_answers_keep_nodes_bytes() {
    let all = exchanges();
    let find = |op: &str, case: &str| {
        all.iter()
            .find(|x| {
                text(at(x, &["op"])).as_deref() == Some(op)
                    && text(at(x, &["case"])).as_deref() == Some(case)
            })
            .unwrap()
            .clone()
    };
    let x = find("detail", "settled and up");
    let mut h = Fake::new(at(&x, &["input", "world"]));
    let got = bytes(&apps::detail(&mut h, "iris").unwrap());
    assert!(got.starts_with(r#"{"applyStatus":{"state":"idle","id":"apply-1"},"repo":"octo/iris","workspace":{"name":"iris","remote":"OCTO/iris""#), "{got}");
    assert!(got.contains(r#""notes":{"zeta":"1","alpha":"2"}"#), "{got}");
    assert!(
        got.contains(r#""takenHostnames":["other.example.test"]"#),
        "{got}"
    );

    let x = find("register", "a new app");
    let mut h = Fake::new(at(&x, &["input", "world"]));
    apps::register_awaiting(&mut h, "alice").unwrap();
    let file = h.calls[0]["register"]["appsJson"].as_str().unwrap();
    assert!(
        file.starts_with("{\n  \"_generated\": \"GENERATED FILE"),
        "{file}"
    );
    assert!(
        file.contains("\"fresh\": {\n      \"stage\": \"live\",\n      \"awaitingImage\": true,"),
        "{file}"
    );
    assert_eq!(h.calls[0]["register"]["summary"], "fresh: new");
}

/// `deleteApp`'s refusals, in Node's words (lib/repo/apps.ts), and the
/// register after it, whose refusal the delete does not carry.
#[test]
fn a_delete_refuses_what_is_not_the_registrys() {
    use daedalus_deploy::apps::DeleteHost;
    struct D(Fake, Vec<String>);
    impl RegisterHost for D {
        fn list_apps(&mut self) -> Vec<App> {
            self.0
                .apps()
                .into_iter()
                .filter(|a| !self.1.contains(&a.id))
                .collect()
        }
        fn committed_registry(&mut self) -> Option<String> {
            RegisterHost::committed_registry(&mut self.0)
        }
        fn commit_switch(&mut self) -> Value {
            json!(true)
        }
        fn remember_register(&mut self, _: &str) {}
        fn start_register(&mut self, r: &RegisterRequest) -> Result<String, String> {
            self.0.calls.push(json!({ "register": r.summary }));
            Err("a register is running".into())
        }
    }
    impl DeleteHost for D {
        fn get_app(&mut self, name: &str) -> Option<App> {
            self.0.apps().into_iter().find(|a| a.name == name)
        }
        fn delete(&mut self, id: &str) {
            self.1.push(id.to_owned());
        }
    }
    let x = exchanges()
        .into_iter()
        .find(|x| text(at(x, &["op"])).as_deref() == Some("register"))
        .unwrap();
    let mut d = D(Fake::new(at(&x, &["input", "world"])), Vec::new());
    assert_eq!(
        apps::delete_app(&mut d, "nope", "alice"),
        Err("no app named nope".into())
    );
    assert_eq!(
        apps::delete_app(&mut d, "daedalus", "alice"),
        Err("daedalus is declared by hand in Nix — remove it there, not here".into())
    );
    assert!(d.1.is_empty());
    assert_eq!(apps::delete_app(&mut d, "fresh", "alice"), Ok(()));
    assert_eq!(d.1, ["id-fresh"]);
    assert_eq!(
        d.0.calls,
        [json!({ "register": "fresh: removed before its first image" })]
    );
}

/// host/registry.ts's guard on what may be asked of `manifests/`.
#[test]
fn the_registry_guard_takes_what_nodes_does() {
    let ok = apps::manifest_ref_ok;
    assert!(ok("fresh", "latest"));
    assert!(ok("forks/fresh-app.v2/x_y", "sha-abc"));
    assert!(ok("a", &format!("sha256:{}", "0".repeat(64))));
    assert!(ok("a", &"x".repeat(128)));
    assert!(!ok("a", &"x".repeat(129)));
    assert!(!ok("Fresh", "latest"));
    assert!(!ok("a..b", "latest"));
    assert!(!ok("a/", "latest"));
    assert!(!ok("-a", "latest"));
    assert!(!ok("a", ":latest"));
    assert!(!ok("a", "../x"));
    assert!(!ok("a", ""));
}

// The same scheduler that dispatches builds also runs the full recorded
// setup worlds. Fold a running live build just before checking the image.
use daedalus_deploy::{
    builds::{decode_build_status, BuildRequest, BuildStatus},
    dispatch::AppBuildFacts,
    ledger::Ledger,
    queue::BuildRow,
    scheduler::{run_tick, BuildHost, Follow, HostStatus, SchedulerState, SetupUnavailable, Start},
};
use std::collections::BTreeMap;

struct Tick<'a> {
    host: &'a mut Fake,
    status: Option<BuildStatus>,
}

impl BuildHost for Tick<'_> {
    fn setup_host(&mut self) -> Result<&mut dyn SettleHost, SetupUnavailable> {
        Ok(self.host)
    }
    fn read_status(&mut self) -> HostStatus {
        HostStatus {
            status: self.status.take(),
            stale: false,
            error: None,
        }
    }
    fn follow(&mut self, _: &str) -> Follow {
        panic!("unexpected follow")
    }
    fn start_build(&mut self, _: &BuildRequest) -> Start {
        panic!("unexpected build")
    }
    fn installed(&mut self) -> bool {
        true
    }
    fn apps(&mut self) -> BTreeMap<String, AppBuildFacts> {
        BTreeMap::new()
    }
    fn buildable_names(&mut self) -> Vec<String> {
        Vec::new()
    }
    fn warnings(&mut self, _: &str, _: &BuildStatus) -> Option<Value> {
        None
    }
    fn report(&mut self, _: &BuildRow) {}
    fn forget_icon(&mut self, _: &str) {}
    fn log(&mut self, key: &str, _: &str) {
        assert_ne!(key, "setup");
    }
}

fn setup_tick(host: &mut Fake) {
    let source: Vec<Value> =
        serde_json::from_str(include_str!("../fixtures/scheduler.json")).unwrap();
    let base = &source
        .iter()
        .find(|x| x["case"] == "running: succeeded live")
        .unwrap()["input"];
    let now = base["now"].as_i64().unwrap();
    let mut status = None;
    let mut ledger = Ledger::in_memory().unwrap();
    let history = host.get("builds").value();
    for (app_id, rows) in history.as_object().unwrap() {
        for (index, brief) in rows.as_array().unwrap().iter().enumerate() {
            let mut row = base["rows"][0].clone();
            row["appId"] = json!(app_id);
            row["app"] = json!("fresh");
            row["publish"] = brief["publish"].clone();
            row["lane"] = brief["lane"].clone();
            row["createdAt"] = json!(now - 2000 - index as i64);
            if brief["publish"] == "live" && brief["state"] == "succeeded" {
                let mut data = base["status"]["data"].clone();
                data["app"] = row["app"].clone();
                status = Some(decode_build_status(&data).unwrap());
            } else if brief["state"] != "running" {
                row["state"] = brief["state"].clone();
                row["id"] = json!(format!("candidate-{index}"));
            }
            ledger
                .import_row(&serde_json::from_value(row).unwrap())
                .unwrap();
        }
    }
    let mut tick = Tick { host, status };
    run_tick(
        &mut tick,
        &mut ledger,
        &mut SchedulerState::fresh(now),
        now,
        &mut || panic!("unexpected enqueue"),
    )
    .unwrap();
}

#[test]
fn publication_cannot_clear_a_replacement_images_marker() {
    let inputs = exchanges();
    let case = inputs
        .iter()
        .find(|row| {
            text(at(row, &["case"])).as_deref() == Some("image present, marker cleared, apply")
        })
        .unwrap();
    let mut fake = Fake::new(at(case, &["input", "world"]));
    let mut observed = fake
        .apps()
        .into_iter()
        .find(|app| app.awaiting_image)
        .unwrap();
    observed.image = Some("registry.example.test/fresh:older".into());
    assert!(!fake.mark_first_image(&observed));
    assert!(fake.cleared.is_empty());
}
