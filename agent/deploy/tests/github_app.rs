//! Replays fixtures/github-app.json (record-github-app.mts: Node's real
//! core/settings/github-app.ts and core/site/trusted-accounts.ts on synthetic
//! worlds) through the Rust, with a host fake that reads the same world:
//! the answer, every effect in order, the settings store after, and the log.
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use daedalus_deploy::github_app::{
    self as gh, Conversion, Credentials, Done, GithubAppHost, Installation, JsonReply, Key,
    SiteGithub, Snapshot, Threw, TrustHost, TrustedAccount,
};
use daedalus_deploy::js;
use serde_json::{json, Map, Value};

fn exchanges() -> Vec<Value> {
    let raw = include_str!("../fixtures/github-app.json")
        .replace("@HEAD@", "-----BEGIN RSA PRIVATE KEY-----")
        .replace("@FOOT@", "-----END RSA PRIVATE KEY-----");
    serde_json::from_str(&raw).unwrap()
}

fn norm(v: &Value) -> Value {
    match v {
        Value::Number(n) => json!(n.as_f64().unwrap()),
        Value::Array(a) => Value::Array(a.iter().map(norm).collect()),
        Value::Object(o) => Value::Object(o.iter().map(|(k, v)| (k.clone(), norm(v))).collect()),
        v => v.clone(),
    }
}

/// The first paths where two values part, for a readable failure.
fn diff(a: &Value, b: &Value, path: &str, out: &mut Vec<String>) {
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            for k in x.keys().chain(y.keys().filter(|k| !x.contains_key(*k))) {
                diff(
                    x.get(k).unwrap_or(&Value::Null),
                    y.get(k).unwrap_or(&Value::Null),
                    &format!("{path}.{k}"),
                    out,
                );
            }
        }
        (Value::Array(x), Value::Array(y)) if x.len() == y.len() => {
            for (i, (p, q)) in x.iter().zip(y).enumerate() {
                diff(p, q, &format!("{path}[{i}]"), out);
            }
        }
        _ if a != b => out.push(format!("{path}: node {} / rust {}", short(a), short(b))),
        _ => {}
    }
}

fn short(v: &Value) -> String {
    let s = v.to_string();
    if s.len() > 300 {
        format!("{}…", &s[..s.floor_char_boundary(300)])
    } else {
        s
    }
}

fn de<T: serde::de::DeserializeOwned>(v: &Value) -> T {
    serde_json::from_value(v.clone()).unwrap_or_else(|e| panic!("{e}: {v}"))
}

struct Fake {
    w: Value,
    store: Map<String, Value>,
    calls: Vec<Value>,
    log: Vec<String>,
}

fn key(k: Key) -> String {
    serde_json::to_value(k)
        .unwrap()
        .as_str()
        .unwrap()
        .to_owned()
}

impl Fake {
    fn new(w: &Value) -> Self {
        Self {
            w: w.clone(),
            store: w["store"].as_object().unwrap().clone(),
            calls: Vec::new(),
            log: Vec::new(),
        }
    }
}

impl GithubAppHost for Fake {
    fn now(&mut self) -> i64 {
        self.w["now"].as_i64().unwrap()
    }
    fn random_state(&mut self) -> String {
        URL_SAFE_NO_PAD.encode([self.w["seed"].as_u64().unwrap() as u8; 32])
    }
    fn site_owner(&mut self) -> String {
        "acme".into()
    }
    fn site_base_domain(&mut self) -> String {
        "fallback.example".into()
    }
    fn read(&mut self, k: Key) -> Done<Option<Value>> {
        if self.w["storeThrows"] == true {
            return Err(Threw);
        }
        Ok(self.store.get(&key(k)).cloned())
    }
    fn write(&mut self, k: Key, value: Value) -> Done<()> {
        self.calls.push(json!({ "write": key(k) }));
        self.store.insert(key(k), value);
        Ok(())
    }
    fn delete(&mut self, k: Key) -> Done<()> {
        self.calls.push(json!({ "delete": key(k) }));
        self.store.remove(&key(k));
        Ok(())
    }
    fn committed_site(&mut self) -> Done<Option<SiteGithub>> {
        let s = &self.w["site"];
        if s.is_null() {
            return Ok(None);
        }
        Ok(Some(SiteGithub {
            app: de(&s["github"]["app"]),
            trusted_accounts: s["github"]["trustedAccounts"]
                .as_array()
                .map(|a| a.iter().map(de).collect())
                .unwrap_or_default(),
            base_domain: de(&s["identity"]["baseDomain"]),
            control_plane: de(&s["identity"]["controlPlane"]),
        }))
    }
    fn control_plane_hostname(&mut self) -> Done<Option<String>> {
        Ok(de(&self.w["identityHostname"]))
    }
    fn secret_apply_blocker(&mut self) -> Done<Option<String>> {
        Ok(de(&self.w["blocker"]))
    }
    fn owner(&mut self, login: &str) -> Done<JsonReply> {
        self.calls.push(json!({
            "get": format!("https://api.github.com/users/{}", js::encode_uri_component(login))
        }));
        let o = &self.w["owner"];
        Ok(if o["ok"] == true {
            JsonReply::Ok(o["value"].clone())
        } else {
            JsonReply::Status(o["reason"]["status"].as_u64().map(|s| s as u16))
        })
    }
    fn convert(&mut self, code: &str) -> Conversion {
        self.calls.push(json!({
            "post": format!(
                "https://api.github.com/app-manifests/{}/conversions",
                js::encode_uri_component(code)
            )
        }));
        let c = &self.w["conversion"];
        if c["timeout"] == true {
            Conversion::Timeout
        } else if c["unreadable"] == true {
            Conversion::Unreadable
        } else if let Some(s) = c["status"].as_u64() {
            Conversion::Status(s as u16)
        } else {
            Conversion::Body(c["body"].clone())
        }
    }
    fn seal(&mut self, credentials: &Credentials) -> Done<Result<String, String>> {
        self.calls.push(json!({
            "seal": { "file": gh::GITHUB_APP_FILE, "value": credentials }
        }));
        let s = &self.w["seal"];
        Ok(if s["ok"] == true {
            Ok(de(&s["value"]))
        } else {
            Err(de(&s["reason"]))
        })
    }
    fn secret_apply(
        &mut self,
        actor: &str,
        ciphertext: &str,
        site: Option<&SiteGithub>,
    ) -> Result<Result<String, String>, Threw> {
        let site = site.map(|s| json!({ "trustedAccounts": s.trusted_accounts, "app": s.app }));
        self.calls.push(json!({ "apply": {
            "actor": actor, "file": gh::GITHUB_APP_FILE, "name": gh::VAULT_NAME,
            "ciphertext": ciphertext, "site": site,
        }}));
        let a = &self.w["apply"];
        if a == "throw" {
            return Err(Threw);
        }
        Ok(if a["ok"] == true {
            Ok(de(&a["id"]))
        } else {
            Err(de(&a["reason"]))
        })
    }
    fn installation(&mut self) -> Done<Snapshot> {
        Ok(de(&self.w["installation"]))
    }
    fn log(&mut self, line: &str) {
        self.log.push(line.to_owned());
    }
}

impl TrustHost for Fake {
    fn other_installations(&mut self) -> Done<Vec<Installation>> {
        Ok(de(&self.w["others"]))
    }
    fn desired(&mut self) -> Done<(Vec<TrustedAccount>, Option<gh::SiteGithubApp>)> {
        let d = &self.w["desired"];
        Ok((
            d["trustedAccounts"]
                .as_array()
                .map(|a| a.iter().map(de).collect())
                .unwrap_or_default(),
            d["app"].as_object().map(|_| de(&d["app"])),
        ))
    }
    fn save_trusted(&mut self, list: &[TrustedAccount]) -> Done<()> {
        self.calls
            .push(json!({ "save": { "github.trustedAccounts": list } }));
        Ok(())
    }
    fn user(&mut self, login: &str) -> Done<(u16, Option<Value>)> {
        self.calls
            .push(json!({ "anon": format!("/users/{login}") }));
        let u = &self.w["user"];
        Ok((
            u["status"].as_u64().unwrap() as u16,
            Some(u["body"].clone()).filter(|b| !b.is_null()),
        ))
    }
}

fn answer<T: serde::Serialize>(r: Done<Result<T, String>>) -> Value {
    match r {
        Ok(r) => json!({ "ok": gh::result(&r) }),
        Err(Threw) => json!({ "threw": "host" }),
    }
}

fn replay(op: &str, args: &Value, h: &mut Fake) -> Value {
    match op {
        "status" => json!({ "ok": gh::status(h).unwrap() }),
        "start" => answer(gh::start(h, "alice", &gh::start_input(args).unwrap())),
        "callback" => {
            let actor = (h.w["gate"]["ok"] == true)
                .then(|| h.w["gate"]["value"].as_str().unwrap().to_owned());
            let location = gh::callback(h, actor.as_deref(), args.as_str().unwrap());
            json!({ "ok": { "status": 302, "location": location } })
        }
        "retry" => answer(gh::retry(h, "alice")),
        "discard" => answer(gh::discard(h, "alice")),
        // The inner function, as recorded: key_input (the validator) is pinned below.
        "paste" => answer(gh::paste_key(
            h,
            "alice",
            &Credentials {
                pem: de(&args["pem"]),
                webhook_secret: de(&args["webhookSecret"]),
                client_secret: de(&args["clientSecret"]),
            },
        )),
        "trust_installation" => {
            json!({ "ok": gh::outcome(&gh::trust_installation(h, args.as_i64().unwrap()).unwrap()) })
        }
        "untrust_account" => {
            json!({ "ok": gh::outcome(&gh::untrust_account(h, args.as_i64().unwrap()).unwrap()) })
        }
        "trust_account" => {
            json!({ "ok": gh::outcome(&gh::trust_account(h, args.as_str().unwrap()).unwrap()) })
        }
        other => panic!("no replay for {other}"),
    }
}

#[test]
fn every_recorded_github_app_exchange_replays() {
    let mut failures = Vec::new();
    let all = exchanges();
    for x in &all {
        let (op, case) = (x["op"].as_str().unwrap(), x["case"].as_str().unwrap());
        let mut h = Fake::new(&x["input"]["world"]);
        let value = replay(op, &x["input"]["args"], &mut h);
        let node = &x["output"];
        let got = json!({
            "value": value,
            "calls": h.calls,
            "store": h.store,
        });
        let want = json!({
            "value": node["value"],
            "calls": node["calls"],
            "store": node["store"],
        });
        if norm(&got) != norm(&want) {
            let mut d = Vec::new();
            diff(&norm(&want), &norm(&got), "", &mut d);
            failures.push(format!("{op} / {case}:\n  {}", d.join("\n  ")));
        }
        if h.log != de::<Vec<String>>(&node["log"]) {
            failures.push(format!(
                "{op} / {case} (log):\n  node: {}\n  rust: {:?}",
                node["log"], h.log
            ));
        }
    }
    assert!(all.len() >= 90, "only {} exchanges", all.len());
    assert!(
        failures.is_empty(),
        "{} of {} differ:\n{}",
        failures.len(),
        all.len(),
        failures.join("\n")
    );
}

/// The reply bytes the page reads: keys in Node's order.
#[test]
fn the_status_keeps_nodes_key_order() {
    let x = exchanges()
        .into_iter()
        .find(|x| x["op"] == "status" && x["case"] == "installed")
        .unwrap();
    let mut h = Fake::new(&x["input"]["world"]);
    let got = serde_json::to_string(&gh::status(&mut h).unwrap()).unwrap();
    let keys: Vec<&str> = got
        .match_indices("\":")
        .map(|(i, _)| &got[got[..i].rfind('"').unwrap() + 1..i])
        .collect();
    assert_eq!(
        &keys[..7],
        [
            "state",
            "owner",
            "defaultName",
            "nameMax",
            "appsUrl",
            "identity",
            "id"
        ]
    );
    assert!(got.contains("\"installUrl\":\"https://github.com/apps/daedalus-example/installations/new\",\"settingsUrl\""));
    assert!(got
        .contains("\"mintedAt\":\"2026-06-01T00:00:00.000Z\",\"hasToken\":true,\"stale\":false}"));
}

#[test]
fn the_callback_names_no_code_or_state_in_its_log() {
    let x = exchanges()
        .into_iter()
        .find(|x| x["op"] == "callback" && x["case"] == "wrong state")
        .unwrap();
    let mut h = Fake::new(&x["input"]["world"]);
    gh::callback(
        &mut h,
        Some("alice"),
        "code=secret-code-123&state=secret-state-456",
    );
    assert!(!h.log.concat().contains("secret-"), "{:?}", h.log);
}

/// The server fn's own validator, which the recordings call around.
#[test]
fn the_key_input_holds_nodes_limits() {
    let ok = gh::key_input(
        &json!({"pem": "x".repeat(16384), "webhookSecret": "w", "clientSecret": "c"}),
    );
    assert!(ok.is_ok());
    let long = gh::key_input(
        &json!({"pem": "x".repeat(16385), "webhookSecret": "w", "clientSecret": "c"}),
    );
    assert_eq!(long.unwrap_err().path, "pem");
    let secret =
        gh::key_input(&json!({"pem": "p", "webhookSecret": "w".repeat(1025), "clientSecret": "c"}));
    assert_eq!(secret.unwrap_err().path, "webhookSecret");
    assert!(gh::key_input(&json!({"pem": "p", "webhookSecret": "w"})).is_err());
}
