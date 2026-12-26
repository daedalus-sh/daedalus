//! Which apps of the catalog can run on another computer of the home, and the
//! plan that makes one run there (Daedalus 1.0 card 11.6).
//!
//! There is no list of names. The host exports what each app's own files say
//! (nix/platform/placing.nix), the resolver makes the plan it makes for the
//! server (daedalus_plan), and what cannot be a plan for a computer without
//! NixOS and without this home's other apps is said in words here.

use std::collections::BTreeMap;
use std::path::PathBuf;

use daedalus_plan::document::{Filled, Need, Plan};
use daedalus_plan::resolve::{resolve, Choices, Input};
use daedalus_plan::rows::{self, Home, Row};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// The export, as the host writes it.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct Placing {
    /// The server.
    pub computer: String,
    timezone: String,
    images: BTreeMap<String, String>,
    #[serde(default)]
    domains: BTreeMap<String, Option<String>>,
    /// The home itself answers for its models (controller/home/models.rs), so
    /// an app that asks them runs anywhere. A server's are asked at LiteLLM.
    #[serde(default)]
    pub models: bool,
    pub apps: BTreeMap<String, Entry>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Entry {
    manifest: Value,
    /// On at the server.
    pub enabled: bool,
    /// Where its data would be at the server.
    pub folders: Vec<PathBuf>,
    /// Only an app that is data alone has these two.
    settings: Option<Map<String, Value>>,
    #[serde(default)]
    files: BTreeMap<String, String>,
}

/// Something a person enters for the app.
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(rename = "PlaceAsks"))]
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Asks {
    pub id: String,
    /// The one line that is meant; none when it is a file of several.
    pub variable: Option<String>,
    pub required: bool,
    /// What to do for it, and where, as the app's setup says.
    pub text: Option<String>,
    pub url: Option<String>,
}

/// What it needs of NixOS, for the words a manifest has for it.
const NIXOS: [(&str, &str); 9] = [
    ("devices", "what is plugged into it"),
    ("hostNetwork", "the whole network of its computer"),
    ("game", "a port open to the internet"),
    ("namespace", "a network of its own"),
    ("database", "a database it shares with other apps"),
    ("gateway", "the models your apps share"),
    ("storage", "folders it shares with other apps"),
    ("build", "a program that is built there"),
    ("jobs", "jobs at set times"),
];

fn list(of: &[&str]) -> String {
    match of {
        [] => String::new(),
        [one] => (*one).into(),
        [most @ .., last] => format!("{} and {last}", most.join(", ")),
    }
}

fn records(v: &Value) -> impl Iterator<Item = (&String, &Value)> {
    v.as_object().into_iter().flatten()
}

impl Entry {
    pub fn name(&self) -> &str {
        self.manifest["name"].as_str().unwrap_or_default()
    }
    /// It runs only on the computers of the person it belongs to.
    pub fn private(&self) -> bool {
        self.manifest["private"] == true
    }

    /// What a person enters for it.
    pub fn asks(&self) -> Vec<Asks> {
        let m = &self.manifest;
        let entered = records(&m["secrets"]).filter(|(_, s)| s["source"] == "entered");
        entered
            .map(|(id, s)| {
                let slot = format!("{id}.sops");
                let steps = m["setup"].as_array().into_iter().flatten();
                let step = steps.into_iter().find(|t| t["slot"] == *slot);
                let word = |k: &str| step.and_then(|t| t[k].as_str()).map(str::to_owned);
                Asks {
                    id: id.clone(),
                    variable: s["variable"].as_str().map(str::to_owned),
                    required: s["required"] != false,
                    text: word("text"),
                    url: word("url"),
                }
            })
            .collect()
    }

    /// Why it runs on the server alone, in its own files' words.
    fn only_there(&self, server: &str, models: bool) -> Vec<String> {
        let m = &self.manifest;
        let mut why = Vec::new();
        let mut say = |line: String| {
            if !why.contains(&line) {
                why.push(line);
            }
        };
        if m.get("native").is_some() || m.get("agent").is_some() || self.settings.is_none() {
            let asked = &m["native"]["requires"];
            let words: Vec<&str> = NIXOS
                .iter()
                .filter(|(key, _)| asked.get(key).is_some())
                .map(|(_, words)| *words)
                .collect();
            say(match &words[..] {
                [] => "It needs NixOS.".into(),
                some => format!("It needs NixOS, for {}.", list(some)),
            });
            return why;
        }
        for (_, n) in records(&m["needs"]).filter(|(_, n)| n["missing"] == "block") {
            match n["role"].as_str() {
                // It opens on its own computer, and the gate there is Daedalus.
                Some("ingress" | "sign-in") => {}
                Some("ai-gateway") if models => {}
                Some("database") => say(format!(
                    "It keeps its data in the database of {server}, with other apps."
                )),
                Some("mail") => say(format!("It has to send mail, and only {server} can.")),
                _ => say(format!(
                    "It works with other apps, and those are on {server}."
                )),
            }
        }
        if records(&m["resources"]).any(|(_, r)| r.get("owner").is_some()) {
            say(format!(
                "It uses folders of other apps, and those are on {server}."
            ));
        }
        if records(&m["components"]).any(|(_, c)| c.get("pin").is_none()) {
            say(format!(
                "{server} builds it, and has no copy for another computer."
            ));
        }
        why
    }
}

/// What the runner of a computer cannot do, in words.
fn unsupported(need: Need, server: &str) -> String {
    match need {
        Need::Clients
        | Need::SignedInAs
        | Need::Isolated
        | Need::HealthKey
        | Need::WaitsForSignIn
        | Need::Public => {
            format!("It has to be told who opens it, and only {server} can tell it yet.")
        }
        _ => format!("It works with other apps, and those are on {server}."),
    }
}

impl Placing {
    /// The plan with this app alone, for a computer called `on`; or every
    /// reason there is none. `entered` are the values that computer has or
    /// gets.
    pub fn plan(&self, id: &str, on: &str, entered: &[String]) -> Result<Plan, Vec<String>> {
        let Some(app) = self.apps.get(id) else {
            return Err(vec!["The catalog has no such app.".into()]);
        };
        let server = &self.computer;
        let why = app.only_there(server, self.models);
        if !why.is_empty() {
            return Err(why);
        }
        let computer = |c: &str| rows::Computer {
            timezone: self.timezone.clone(),
            images: self.images.clone(),
            front: c == on,
            models: self.models,
        };
        let at = |home: &str| Row {
            home: home.into(),
            number: 1,
        };
        let input = Input {
            machine: on.into(),
            home: Home {
                computers: [server.as_str(), on]
                    .map(|c| (c.to_string(), computer(c)))
                    .into(),
                domains: self.domains.clone(),
                addresses: BTreeMap::new(),
                homes: [
                    (id.to_string(), at(on)),
                    (rows::SIGN_IN.to_string(), at(server)),
                ]
                .into(),
                mail: None,
            },
            modules: [(id.to_string(), app.manifest.clone())].into(),
            // What does something for other apps is at the server.
            roles: BTreeMap::new(),
            apps: [(
                id.to_string(),
                Choices {
                    settings: app.settings.clone().unwrap_or_default(),
                    entered: entered.to_vec(),
                    who: Some(daedalus_plan::document::Who::Devices),
                    files: app.files.clone(),
                    ..Default::default()
                },
            )]
            .into(),
        };
        let mut plan = resolve(&input).map_err(|all| {
            tracing::info!(app = id, why = all.join("; "), "placing: no plan");
            let said = all.into_iter().map(|line| {
                if line.contains("no image is pinned") {
                    return format!("{server} has not chosen a version of it yet.");
                }
                let line = line.strip_prefix(&format!("{id}: ")).unwrap_or(&line);
                format!("It has no plan: {line}.")
            });
            said.collect::<Vec<_>>()
        })?;
        let cannot = plan.needs().into_iter().map(|(_, need)| need);
        let cannot = cannot.filter(|need| !crate::node::containers::carries(*need));
        let mut why: Vec<String> = cannot.map(|need| unsupported(need, server)).collect();
        why.dedup();
        if !why.is_empty() {
            return Err(why);
        }
        // The app's own files travel in the plan.
        for (app, entry) in &mut plan.apps {
            for file in entry.files.values_mut() {
                if let Some(asset) = file.asset.take() {
                    let text = self.apps[app].files.get(&asset);
                    file.text = Some(Filled::Text(text.cloned().unwrap_or_default()));
                }
            }
        }
        Ok(plan)
    }

    /// Why no other computer can run it; none when one can.
    pub fn cannot(&self, id: &str) -> Vec<String> {
        let asks = self.apps.get(id).map(Entry::asks).unwrap_or_default();
        let all: Vec<String> = asks.into_iter().map(|a| a.id).collect();
        self.plan(id, "another-computer", &all)
            .err()
            .unwrap_or_default()
    }

    /// Something of the app is at the server: it is on, or a folder of its
    /// data is there. One that cannot be looked into counts.
    pub fn at_the_server(&self, id: &str) -> Option<There> {
        let app = self.apps.get(id)?;
        if app.enabled {
            return Some(There::On);
        }
        let holds = |dir: &PathBuf| match std::fs::read_dir(dir) {
            Ok(mut inside) => inside.next().is_some(),
            Err(e) => e.kind() != std::io::ErrorKind::NotFound,
        };
        app.folders.iter().any(holds).then_some(There::Data)
    }
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(rename = "AtTheServer"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum There {
    On,
    Data,
}

#[cfg(test)]
pub(crate) mod tests;
