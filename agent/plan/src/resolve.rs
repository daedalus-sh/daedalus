//! The resolver: manifests and this site's choices to one machine's plan.
//! An optional field is left out when unused, so its presence is the request
//! for it. Every refusal says which app, which field and what to do.

use crate::document::*;
use crate::manifest;
use crate::places::own_name;
use crate::rows::{self, Home};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// Everything a plan is made from.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    /// The computer this plan is for.
    pub machine: String,
    pub home: Home,
    /// The manifests of the apps, and of what they need, by ID.
    pub modules: BTreeMap<String, Value>,
    /// Which module does what on this machine: role -> module.
    #[serde(default)]
    pub roles: BTreeMap<String, String>,
    /// What runs on this machine, by ID.
    pub apps: BTreeMap<String, Choices>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Choices {
    /// Settings that differ from the manifest's default, and the commit each
    /// resource's `option` names.
    #[serde(default)]
    pub settings: Map<String, Value>,
    /// Which of its entered secrets the site holds.
    #[serde(default)]
    pub entered: Vec<String>,
    /// Folders that are not the app's own here: folder -> another app, or
    /// `person:` and a name.
    #[serde(default)]
    pub owners: BTreeMap<String, String>,
    /// Who can open it. Absent: what the manifest's own setting for it says
    /// (`services.web.remote`), else only my devices.
    #[serde(default)]
    pub who: Option<Who>,
    /// Also on my home network, for what cannot run Daedalus.
    #[serde(default)]
    pub home_network: bool,
}

/// The machine's plan, or every reason there is none.
pub fn resolve(input: &Input) -> Result<Plan, Vec<String>> {
    let refused = rows::refusals(&input.home, &input.machine);
    if !refused.is_empty() {
        return Err(refused);
    }
    let here = &input.home.computers[&input.machine];
    let mut refused = Vec::new();
    let mut modules = BTreeMap::new();
    for (id, m) in &input.modules {
        match manifest::read(id, m.clone()) {
            Ok(m) => {
                modules.insert(id.as_str(), m);
            }
            Err(why) => refused.push(why),
        }
    }
    let mut apps = BTreeMap::new();
    for (id, choices) in &input.apps {
        let Some(m) = modules.get(id.as_str()) else {
            if !input.modules.contains_key(id) {
                refused.push(format!("{id}: there is no module with this ID"));
            }
            continue;
        };
        let mut app = Resolver {
            input,
            home: &input.home,
            here,
            modules: &modules,
            id,
            m,
            choices,
            refused: Vec::new(),
        };
        let entry = app.app();
        refused.append(&mut app.refused);
        apps.insert(id.clone(), entry);
    }
    conflicts(&apps, &mut refused);
    if refused.is_empty() {
        Ok(Plan {
            version: VERSION,
            machine: input.machine.clone(),
            homes: rows::on(&input.home, &input.machine),
            apps,
        })
    } else {
        Err(refused)
    }
}

/// What two apps of one machine cannot both have.
fn conflicts(apps: &BTreeMap<String, App>, refused: &mut Vec<String>) {
    let mut runs = BTreeMap::new();
    for (id, app) in apps {
        for run in app.runs.keys() {
            if let Some(other) = runs.insert(run, id) {
                refused.push(format!(
                    "{id}: runs.{run} is also the name of a run of {other}"
                ));
            }
        }
        if let (Some(web), Some(metrics)) = (app.addresses.get("web"), app.addresses.get("metrics"))
        {
            if (&web.run, web.port) == (&metrics.run, metrics.port) {
                refused.push(format!(
                    "{id}: scrape.port {} is taken by services.web. Leave scrape.port out to read the metrics there",
                    metrics.port
                ));
            }
        }
    }
}

fn text(v: &Value) -> Option<String> {
    v.as_str().map(str::to_owned)
}

fn texts(v: &Value) -> Vec<String> {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(text)
        .collect()
}

fn number<T: TryFrom<i64>>(v: &Value) -> Option<T> {
    v.as_i64().and_then(|n| T::try_from(n).ok())
}

fn records(v: &Value) -> impl Iterator<Item = (&String, &Value)> {
    v.as_object().into_iter().flatten()
}

/// The folder a resource is, or is a part of: its own name unless it says so.
fn folder_name<'a>(key: &'a str, r: &'a Value) -> &'a str {
    r["folder"].as_str().unwrap_or(key)
}

/// The resources that are the folder `own` or a part of it.
fn folder<'a>(m: &'a Value, own: &'a str) -> impl Iterator<Item = &'a Value> {
    records(&m["resources"])
        .filter(move |(key, r)| r.get("kind").is_some() && own_name(folder_name(key, r)) == own)
        .map(|(_, r)| r)
}

fn has_folder(m: &Value, own: &str) -> bool {
    folder(m, own).next().is_some()
}

/// One app. Its manifest passed the reader, so a word is there with its type
/// or not at all; what the site lacks goes to `refused`.
struct Resolver<'a> {
    input: &'a Input,
    home: &'a Home,
    here: &'a rows::Computer,
    modules: &'a BTreeMap<&'a str, Value>,
    id: &'a str,
    m: &'a Value,
    choices: &'a Choices,
    refused: Vec<String>,
}

impl Resolver<'_> {
    fn refuse<T: Default>(&mut self, why: String) -> T {
        let why = format!("{}: {why}", self.id);
        if !self.refused.contains(&why) {
            self.refused.push(why);
        }
        T::default()
    }

    fn app(&mut self) -> App {
        self.unsupported();
        self.unknown_choices();
        self.away();
        let m = self.m;
        let web = &m["services"]["web"];
        let who = self.who(web);
        let sso = self.issuer().is_some();
        let gate = web["signIn"] == "box" && who != Who::Everyone;
        if gate && !self.home.homes.contains_key(rows::SIGN_IN) {
            self.refuse::<()>(format!(
                "{} opens behind the home's sign-in, and this home has none. Set sign-in up first",
                self.name()
            ));
        }
        let folders: BTreeMap<_, _> = records(&m["resources"])
            .filter(|(_, r)| r.get("kind").is_some())
            .map(|(name, r)| (folder_name(name, r).to_string(), self.folder(name, r)))
            .collect();
        let files: BTreeMap<_, _> = records(&m["resources"])
            .filter(|(_, r)| {
                ["text", "asset", "repository"]
                    .iter()
                    .any(|k| r.get(*k).is_some())
            })
            .map(|(name, r)| (name.clone(), self.file(name, r)))
            .collect();
        let without = self.without();
        let secrets: BTreeMap<_, _> = records(&m["secrets"])
            .filter_map(|(name, s)| Some((name.clone(), self.secret(name, s)?)))
            .collect();
        App {
            name: text(&m["name"]).unwrap_or_default(),
            icon: text(&m["icon"]).unwrap_or_default(),
            runs: records(&m["runs"])
                .map(|(name, r)| (name.clone(), self.run(name, r, &folders, &files, &secrets)))
                .collect(),
            addresses: self.addresses(),
            sign_in: gate.then(|| self.sign_in(web)),
            clients: records(&m["clients"])
                .filter(|_| sso)
                .map(|(name, c)| (name.clone(), self.client(c)))
                .collect(),
            dashboards: records(&m["dashboards"])
                .map(|(name, d)| {
                    let word = |k: &str| text(&d[k]).unwrap_or_default();
                    let (folder, file) = (word("folder"), word("file"));
                    (name.clone(), Dashboard { folder, file })
                })
                .collect(),
            route: web.is_object().then(|| Route {
                address: "web".into(),
                name: self.host(),
                door: self.address().map(|(_, a)| a.door.clone()),
                who,
                home_network: self.choices.home_network,
                may_be_public: web["allowPublic"] == true,
            }),
            native: records(&m["native"]["requires"])
                .filter_map(|(k, why)| Some((k.clone(), text(why)?)))
                .collect(),
            folders,
            files,
            secrets,
            without,
        }
    }

    fn name(&self) -> &str {
        self.m["name"].as_str().unwrap_or(self.id)
    }

    /// What opens it, by its whole name.
    fn address(&self) -> Option<(&String, &rows::Address)> {
        self.home.address_of(self.id)
    }

    /// Where the home's sign-in answers. Nothing, while it has no address:
    /// then no app can ask it who somebody is.
    fn issuer(&self) -> Option<String> {
        let (name, _) = self.home.address_of(rows::SIGN_IN)?;
        Some(format!("https://{name}"))
    }

    /// An app runs where its data lives, and only there.
    fn away(&mut self) {
        let (name, machine) = (self.name(), &self.input.machine);
        let why = match self.home.homes.get(self.id) {
            Some(row) if row.home == *machine => return,
            Some(row) => format!("{name} lives on {}, not on {machine}", row.home),
            None => format!("{name} has no home yet. Say which computer it lives on"),
        };
        self.refuse(why)
    }

    /// Who can open it: what was chosen, else what the manifest's own setting
    /// says, else only my devices.
    fn who(&mut self, web: &Value) -> Who {
        let public = web["remote"]
            .as_str()
            .is_some_and(|s| self.setting(s) == true);
        let who = self.choices.who.unwrap_or(match public {
            false => Who::Devices,
            true if web["signIn"] == "box" => Who::Invited,
            true => Who::Everyone,
        });
        let name = self.name();
        if who != Who::Devices && self.address().is_none() {
            let why = format!(
                "{name} has no address on the internet, so only your devices can open it. Give it a name under a domain of yours first"
            );
            return self.refuse(why);
        }
        if who == Who::Everyone && web.get("signedInAs").is_some() {
            let why = format!(
                "{name} is told who opens it by the home's sign-in, so it cannot be open to everyone. Choose the people you invite"
            );
            return self.refuse(why);
        }
        who
    }

    /// The needs this machine does not meet, with what the app loses. One it
    /// cannot be without is refused.
    fn without(&mut self) -> BTreeMap<String, String> {
        let m = self.m;
        let name = self.name().to_string();
        let machine = &self.input.machine;
        let mut without = BTreeMap::new();
        for (need, n) in records(&m["needs"]) {
            let Some(role) = n["role"].as_str() else {
                continue;
            };
            let (met, why) = match role {
                "database" => (
                    self.database().is_some(),
                    format!(
                        "{name} and its database must be on the same computer, and {machine} has no database. Turn the database on there, or put {name} where its database is"
                    ),
                ),
                "mail" => (
                    self.home.mail.is_some(),
                    format!("{name} cannot run without mail, and this home sends none. Set mail up first"),
                ),
                // It opens on its own computer, whatever else there is.
                "ingress" => continue,
                // Only an app that asks it who somebody is needs its address;
                // the gate in front of the others is `app`'s to check.
                "sign-in" if records(&m["clients"]).next().is_none() => continue,
                "sign-in" => (
                    self.issuer().is_some(),
                    format!("{name} cannot run without the home's sign-in, which has no address yet. Give it a name under a domain of yours first"),
                ),
                _ => (
                    self.provider(role).is_some(),
                    format!(
                        "{name} cannot run without {need}, and nothing on {machine} does that. {}",
                        n["reason"].as_str().unwrap_or_default()
                    ),
                ),
            };
            if met {
                continue;
            }
            if n["missing"] == "degrade" {
                let reason = text(&n["reason"]).unwrap_or_default();
                without.insert(need.clone(), reason);
            } else {
                self.refuse::<()>(why);
            }
        }
        without
    }

    /// The database of this computer: a name on its own networks.
    fn database(&self) -> Option<String> {
        let here = format!("database/{}", self.input.machine);
        self.home.homes.get(&here)?;
        text(&self.provider("database")?["run"])
    }

    /// What does this on this machine, as its own manifest offers it.
    fn provider(&self, role: &str) -> Option<&Value> {
        let module = self.input.roles.get(role)?;
        self.modules.get(module.as_str())?["provides"].get(role)
    }

    /// The run and port behind one of the app's needs. Nothing, where the need
    /// is not met: `without` has said so.
    fn peer(&mut self, need: &str) -> Option<Peer> {
        let role = manifest::role(self.m, &need.into())?;
        let offer = self.provider(role)?;
        let (run, port) = (text(&offer["run"]), number(&offer["port"]));
        match (run, port) {
            (Some(run), Some(port)) => Some(Peer { run, port }),
            _ => self.refuse(format!(
                "needs.{need}: what does it here does not say where it answers (provides.{role})"
            )),
        }
    }

    /// Words the plan has no place for: only a module's own code answers them,
    /// so without any they would be dropped in silence.
    fn unsupported(&mut self) {
        let m = self.m;
        if m.get("native").is_some() {
            return;
        }
        let mut words = Vec::new();
        for (name, r) in records(&m["runs"]) {
            for word in ["ports", "dependsOn", "externalRoots"] {
                if r.get(word).is_some() {
                    words.push(format!("runs.{name}.{word}"));
                }
            }
        }
        for (name, _) in records(&m["services"]).filter(|(name, _)| *name != "web") {
            words.push(format!("services.{name}"));
        }
        if m["multiple"] == true {
            words.push("multiple".into());
        }
        if m["parts"].as_array().is_some_and(|p| !p.is_empty()) {
            words.push("parts".into());
        }
        for word in words {
            self.refuse::<()>(format!("{word} needs a module with its own code"));
        }
    }

    fn unknown_choices(&mut self) {
        let m = self.m;
        for name in self.choices.settings.keys() {
            let known = m["settings"].get(name).is_some()
                || records(&m["resources"]).any(|(_, r)| r["option"] == **name);
            if !known {
                self.refuse::<()>(format!("there is no setting {name}"));
            }
        }
        for name in self.choices.owners.keys() {
            if !has_folder(m, name) {
                self.refuse::<()>(format!("there is no folder {name}"));
            }
        }
    }

    /// The site's choice, else the manifest's default.
    fn setting(&mut self, name: &str) -> Value {
        let spec = &self.m["settings"][name];
        match self.choices.settings.get(name) {
            None => spec["default"].clone(),
            Some(v) if manifest::accepts(spec, v) => v.clone(),
            Some(_) => self.refuse(format!(
                "the setting {name} is not valid: it takes a {}",
                spec["type"].as_str().unwrap_or_default()
            )),
        }
    }

    /// The commit a resource's `option` names. It has no default.
    fn option(&mut self, name: &str, r: &Value, key: &str) -> String {
        let option = r["option"].as_str().unwrap_or_default();
        let chosen = self.choices.settings.get(option);
        match chosen.and_then(|v| v.get(key)).and_then(text) {
            Some(value) => value,
            None => self.refuse(format!("resources.{name} needs the setting {option}.{key}")),
        }
    }

    /// What the folder is and whose. Where it is, its computer knows.
    fn folder(&mut self, name: &str, r: &Value) -> Folder {
        let own = own_name(folder_name(name, r));
        let chosen = self.choices.owners.get(own).cloned();
        let lent = r.get("owner").is_some() && chosen.is_none();
        let owner = chosen
            .or_else(|| text(&r["owner"]))
            .unwrap_or_else(|| self.id.into());
        let kind = match r["kind"].as_str() {
            Some("library") => Kind::Library,
            Some("cache") => Kind::Cache,
            _ => Kind::State,
        };
        if owner != self.id && !owner.starts_with("person:") {
            match self.modules.get(owner.as_str()) {
                None => self.refuse(format!(
                    "resources.{name} is a folder of {owner}, which is not here"
                )),
                Some(m)
                    if lent
                        && !folder(m, own)
                            .any(|l| l["kind"] == r["kind"] && l.get("owner").is_none()) =>
                {
                    self.refuse(format!(
                        "resources.{name} is not a folder {owner} lends as {}",
                        r["kind"].as_str().unwrap_or_default()
                    ))
                }
                Some(_) => {}
            }
        }
        Folder {
            kind,
            owner,
            user: number(&r["uid"]),
            group: number(&r["gid"]),
        }
    }

    fn file(&mut self, name: &str, r: &Value) -> File {
        let mut commit = |key| r.get("repository").map(|_| self.option(name, r, key));
        File {
            rev: commit("rev"),
            hash: commit("hash"),
            text: text(&r["text"]),
            asset: text(&r["asset"]),
            peers: texts(&r["peers"])
                .into_iter()
                .filter_map(|need| self.peer(&need).map(|p| (need, p)))
                .collect(),
            repository: text(&r["repository"]),
            path: text(&r["path"]),
        }
    }

    /// An entered secret the app can do without is left out where it is
    /// missing. So is what a need brings, where the need is not met.
    fn secret(&mut self, name: &str, s: &Value) -> Option<Secret> {
        let source = match s["source"].as_str()? {
            "entered" => Source::Entered,
            "generated" => Source::Generated,
            "database" => Source::Database,
            _ => Source::Mail,
        };
        if source == Source::Entered && !self.choices.entered.iter().any(|e| e == name) {
            if s["required"] != false {
                self.refuse::<()>(format!(
                    "the secret {name} is missing. Seal it in vault/modules/{}/{name}.sops",
                    self.id
                ));
            }
            return None;
        }
        let here = match source {
            Source::Database => self.database().is_some(),
            Source::Mail => self.home.mail.is_some(),
            _ => true,
        };
        here.then(|| Secret {
            source,
            variable: text(&s["variable"]),
            restarts: s["restarts"] == true,
        })
    }

    fn run(
        &mut self,
        name: &str,
        r: &Value,
        folders: &BTreeMap<String, Folder>,
        files: &BTreeMap<String, File>,
        secrets: &BTreeMap<String, Secret>,
    ) -> Run {
        let mut environment: BTreeMap<_, _> = records(&r["environment"])
            .filter_map(|(k, v)| Some((k.clone(), text(v)?)))
            .collect();
        for (variable, fact) in records(&r["environmentFrom"]) {
            if let Some(value) = self.fact(fact.as_str().unwrap_or_default()) {
                environment.insert(variable.clone(), value);
            }
        }
        Run {
            image: self.image(name, r),
            environment,
            // What is in neither comes from the module's own code.
            mounts: texts(&r["mounts"])
                .into_iter()
                .filter_map(|m| {
                    let resource = &self.m["resources"][&m];
                    let target = text(&resource["target"]).unwrap_or_default();
                    let folder = resource
                        .get("kind")
                        .map(|_| folder_name(&m, resource).to_string());
                    let file = files.contains_key(&m).then_some(m);
                    // Another's is only read, unless the manifest says more.
                    let read_only = match (&folder, resource["mode"].as_str()) {
                        (None, None) => false,
                        (Some(f), None) => folders[f].owner != self.id,
                        (_, Some(mode)) => mode == "ro",
                    };
                    (folder.is_some() || file.is_some()).then_some(Mount {
                        folder,
                        file,
                        target,
                        read_only,
                    })
                })
                .collect(),
            secrets: texts(&r["secrets"])
                .into_iter()
                .filter(|s| secrets.contains_key(s))
                .collect(),
            limits: r.get("limits").map(|l| Limits {
                memory_mb: number(&l["memoryMb"]),
                swap_mb: number(&l["swapMb"]),
                cpus: l["cpus"].as_number().cloned(),
                pids: number(&l["pids"]),
            }),
            waits_for: r.get("waitsFor").and_then(|w| self.wait(name, w)),
            waits_for_sign_in: r["waitsForSignIn"] == true && self.issuer().is_some(),
        }
    }

    fn image(&mut self, run: &str, r: &Value) -> String {
        let component = &self.m["components"][r["component"].as_str().unwrap_or_default()];
        let Some(pin) = component["pin"].as_str() else {
            return self.refuse(format!(
                "runs.{run} uses an image the box builds, and a plan names only pinned ones"
            ));
        };
        match self.here.images.get(pin) {
            Some(image) => image.clone(),
            None => self.refuse(format!(
                "no image is pinned for runs.{run}. Pin {}:<tag>@sha256:<digest> as {pin} in images.lock.json",
                component["repository"].as_str().unwrap_or("its image")
            )),
        }
    }

    fn wait(&mut self, run: &str, need: &Value) -> Option<Wait> {
        let Peer { run: other, port } = self.peer(need.as_str()?)?;
        let role = manifest::role(self.m, need)?;
        match self.provider(role).and_then(|o| text(&o["path"])) {
            Some(path) => Some(Wait {
                run: other,
                port,
                path,
            }),
            None => self.refuse(format!(
                "runs.{run}.waitsFor: {other} does not say which path answers when it is ready (provides.{role}.path)"
            )),
        }
    }

    /// A word of the schema's `facts`: what it is on this site. Nothing, for
    /// one that comes with a need nobody meets here.
    fn fact(&mut self, word: &str) -> Option<String> {
        if let Some(path) = word.strip_prefix("url") {
            return Some(self.url(path));
        }
        let mail = self.home.mail.as_ref();
        match word {
            "host" => Some(self.host()),
            "boxName" => Some(self.input.machine.clone()),
            "timezone" => Some(self.here.timezone.clone()),
            "issuer" => self.issuer(),
            "homeSignIn" => self.issuer().map(|_| "true".into()),
            "databaseHost" => self.database(),
            "mailHost" => mail.map(|m| m.host.clone()),
            "mailPort" => mail.map(|m| m.port.to_string()),
            "mailSender" => mail.map(|m| m.sender.clone()),
            "mailMailbox" => mail.map(|m| {
                let name = self.m["name"].as_str().unwrap_or_default();
                format!("{name} <{}>", m.sender)
            }),
            other => self.refuse(format!("{other} is not something a site can answer")),
        }
    }

    /// Its whole name. One without an address opens on its own computer, by
    /// a name every browser takes there.
    fn host(&self) -> String {
        match self.address() {
            Some((name, _)) => name.clone(),
            None => format!("{}.localhost", self.id),
        }
    }

    /// A path on the app's own name; `/` is the bare address.
    fn url(&self, path: &str) -> String {
        let path = path.strip_prefix('/').unwrap_or(path);
        let slash = if path.is_empty() { "" } else { "/" };
        let scheme = self.address().map_or("http", |_| "https");
        format!("{scheme}://{}{slash}{path}", self.host())
    }

    fn addresses(&self) -> BTreeMap<String, Address> {
        let web = &self.m["services"]["web"];
        let scrape = self.m.get("scrape");
        let own = scrape.is_some_and(|s| s.get("port").is_some());
        let metrics = scrape.map(|s| Metrics {
            path: text(&s["path"]).unwrap_or_else(|| "/metrics".into()),
            interval: text(&s["interval"]),
        });
        let mut all = BTreeMap::new();
        if let Some(scrape) = scrape.filter(|_| own) {
            all.insert(
                "metrics".into(),
                Address {
                    run: text(&scrape["run"]).unwrap_or_default(),
                    port: number(&scrape["port"]).unwrap_or_default(),
                    health: None,
                    health_key: None,
                    isolated: false,
                    subnet: None,
                    metrics: metrics.clone(),
                },
            );
        }
        if web.is_object() {
            all.insert(
                "web".into(),
                Address {
                    run: text(&web["run"]).unwrap_or_default(),
                    port: number(&web["port"]).unwrap_or_default(),
                    health: text(&web["healthPath"]),
                    health_key: web.get("healthKey").map(|k| HealthKey {
                        header: text(&k["header"]).unwrap_or_default(),
                        scheme: text(&k["scheme"]),
                        variable: text(&k["variable"]).unwrap_or_default(),
                    }),
                    isolated: web["isolated"] == true,
                    subnet: text(&web["subnet"]),
                    metrics: metrics.filter(|_| !own),
                },
            );
        }
        all
    }

    fn sign_in(&mut self, web: &Value) -> SignIn {
        SignIn {
            address: "web".into(),
            description: text(&web["description"]).unwrap_or_default(),
            groups: texts(&self.setting(web["groups"].as_str().unwrap_or_default())),
            open_get: text(&web["unauthenticatedGet"]),
            open: web.get("open").map(|o| Open {
                prefixes: texts(&o["prefixes"]),
                paths: texts(&o["paths"]),
                headers: texts(&o["headers"]),
            }),
            signed_in_as: web.get("signedInAs").map(|a| SignedInAs {
                header: text(&a["header"]).unwrap_or_default(),
                user: text(&a["user"])
                    .or_else(|| a["setting"].as_str().and_then(|s| text(&self.setting(s)))),
                claim: text(&a["claim"]),
            }),
        }
    }

    fn client(&mut self, c: &Value) -> Client {
        let urls = |r: &Self, v: &Value| texts(v).iter().map(|p| r.url(p)).collect();
        Client {
            name: text(&c["name"]).unwrap_or_default(),
            description: text(&c["description"]).unwrap_or_default(),
            launch: c["launch"].as_str().map(|p| self.url(p)),
            callbacks: urls(self, &c["callbacks"]),
            logout: urls(self, &c["logout"]),
            groups: c["groups"].as_str().map(|g| texts(&self.setting(g))),
            credentials: c.get("credentials").map(|c| Credentials {
                run: text(&c["run"]).unwrap_or_default(),
                id: text(&c["id"]),
                secret: text(&c["secret"]).unwrap_or_default(),
            }),
            without_pkce: c["pkce"] == false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const APPS: [&str; 12] = [
        "calibre-web",
        "cleanuparr",
        "grocy",
        "healthchecks",
        "janitorr",
        "metube",
        "myspeed",
        "n8n",
        "recyclarr",
        "ryot",
        "seerr",
        "stirling-pdf",
    ];

    /// A site with every app of the catalog that is only data.
    fn site() -> Value {
        let catalog = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../nix/modules");
        let mut modules = Map::new();
        let mut images = Map::new();
        let mut apps = Map::new();
        for id in APPS {
            let source = std::fs::read_to_string(catalog.join(id).join("module.json")).unwrap();
            let m = manifest::parse(id, &source).unwrap();
            for (_, c) in records(&m["components"]) {
                let reference = format!(
                    "{}:1.0@sha256:{}",
                    c["repository"].as_str().unwrap(),
                    "0".repeat(64)
                );
                images.insert(text(&c["pin"]).unwrap(), json!(reference));
            }
            let entered: Vec<_> = records(&m["secrets"])
                .filter(|(_, s)| s["source"] == "entered")
                .map(|(name, _)| name)
                .collect();
            apps.insert(id.into(), json!({ "entered": entered }));
            modules.insert(id.into(), m);
        }
        // What other apps here need: the manifests alone, by what they do.
        let mut roles = Map::new();
        for id in ["app-db", "tv"] {
            let source = std::fs::read_to_string(catalog.join(id).join("module.json")).unwrap();
            modules.insert(id.into(), manifest::parse(id, &source).unwrap());
        }
        for (id, m) in &modules {
            for (role, _) in records(&m["provides"]) {
                roles.insert(role.clone(), json!(id));
            }
        }
        apps["metube"]["owners"] = json!({"downloads": "person:alice"});
        apps["n8n"]["settings"] = json!({"oidcHook": {"rev": "0".repeat(40), "hash": format!("sha256-{}=", "A".repeat(43))}});
        let row = json!({"home": "box", "number": 1});
        let mut homes = Map::new();
        for thing in ["settings", "sign-in", "builds", "database/box", "door/box"] {
            homes.insert(thing.into(), row.clone());
        }
        let mut addresses = Map::new();
        for (id, label) in [("sign-in", "id")]
            .into_iter()
            .chain(APPS.map(|id| (id, id)))
        {
            homes.insert(id.into(), row.clone());
            let label = match id {
                "calibre-web" => "calibre",
                "healthchecks" => "hc",
                _ => label,
            };
            let paged = id == "sign-in" || modules[id]["services"].get("web").is_some();
            if paged {
                let name = format!("{label}.example.org");
                addresses.insert(name, json!({"app": id, "door": "box"}));
            }
        }
        json!({
            "machine": "box",
            "home": {
                "computers": {"box": {"timezone": "Etc/UTC", "images": images}},
                "domains": {"example.org": "cloudflare"},
                "addresses": addresses,
                "homes": homes,
                "mail": {"host": "smtp.example.org", "port": 587, "sender": "box@example.org"},
            },
            "modules": modules,
            "roles": roles,
            "apps": apps,
        })
    }

    fn answer(site: Value) -> Result<Plan, Vec<String>> {
        resolve(&serde_json::from_value(site).unwrap())
    }

    /// Why this site is refused once `path` holds `value` (null: nothing).
    fn refused(path: &str, value: Value) -> Vec<String> {
        let mut site = site();
        let (parent, field) = path.rsplit_once('/').unwrap();
        let parent = site.pointer_mut(parent).unwrap().as_object_mut().unwrap();
        if value.is_null() {
            parent.remove(field);
        } else {
            parent.insert(field.into(), value);
        }
        answer(site).unwrap_err()
    }

    /// The site, with this app at another name, or at none.
    fn moved(site: &mut Value, id: &str, name: Option<&str>) {
        let all = site["home"]["addresses"].as_object_mut().unwrap();
        all.retain(|_, a| a["app"] != id);
        if let Some(name) = name {
            all.insert(name.into(), json!({"app": id, "door": "box"}));
        }
    }

    /// The document NixOS renders in its own check (nix/tests/plan.nix) and
    /// every runner's test reads.
    #[test]
    fn the_catalog_resolves_to_the_document_the_runners_are_tested_on() {
        let written = serde_json::to_value(answer(site()).unwrap()).unwrap();
        let expected: Value =
            serde_json::from_str(include_str!("../../../nix/tests/plan.json")).unwrap();
        assert!(
            written == expected,
            "nix/tests/plan.json is not what the resolver writes:\n{written}"
        );
        assert_eq!(
            serde_json::to_value(Plan::read(&expected).unwrap()).unwrap(),
            expected
        );
    }

    #[test]
    fn what_the_site_chose_wins_over_the_manifest() {
        let mut s = site();
        moved(&mut s, "ryot", Some("log.example.org"));
        s["apps"]["grocy"]["settings"] = json!({"authGroups": ["family"], "exposeRemotely": true});
        s["apps"]["ryot"]["entered"] = json!([]);
        let plan = answer(s).unwrap();
        let ryot = &plan.apps["ryot"];
        assert_eq!(
            ryot.runs["ryot"].environment["FRONTEND_URL"],
            "https://log.example.org"
        );
        assert_eq!(
            ryot.clients["ryot-app"].callbacks,
            ["https://log.example.org/api/auth"]
        );
        // `required: false`: it runs without the secret, and reads the others.
        assert!(!ryot.secrets.contains_key("env"));
        assert_eq!(ryot.runs["ryot"].secrets, ["database", "admin", "mail"]);
        let grocy = &plan.apps["grocy"];
        assert_eq!(grocy.sign_in.as_ref().unwrap().groups, ["family"]);
        assert_eq!(grocy.route.as_ref().unwrap().who, Who::Invited);
    }

    #[test]
    fn each_refusal_names_the_app_the_field_and_the_way_out() {
        for (path, value, why) in [
            (
                "/modules/metube/colour",
                json!("red"),
                "metube: colour is not a field",
            ),
            (
                "/modules/metube/services/web/prot",
                json!(80),
                "metube: services.web.prot is not a field",
            ),
            (
                "/modules/metube/name",
                Value::Null,
                "metube: name is missing",
            ),
            (
                "/apps/metube/settings",
                json!({"colour": "red"}),
                "metube: there is no setting colour",
            ),
            (
                "/apps/metube/owners",
                json!({"films": "person:alice"}),
                "metube: there is no folder films",
            ),
            (
                "/apps/metube/owners",
                json!({"downloads": "elsewhere"}),
                "metube: resources.downloads is a folder of elsewhere, which is not here",
            ),
            (
                "/apps/n8n/settings",
                json!({"oidcHook": {"rev": "abc"}}),
                "n8n: resources.opt-oidc-hooks-js needs the setting oidcHook.hash",
            ),
            (
                "/apps/ryot/settings",
                json!({"authGroups": "family"}),
                "ryot: the setting authGroups is not valid: it takes a stringList",
            ),
            (
                "/apps/janitorr/entered",
                json!([]),
                "janitorr: the secret env is missing. Seal it in vault/modules/janitorr/env.sops",
            ),
            (
                "/modules/janitorr/resources/data/folder",
                json!("films"),
                "janitorr: resources.data is not a folder tv lends as library",
            ),
            (
                "/modules/janitorr/resources/data/kind",
                json!("cache"),
                "janitorr: resources.data is not a folder tv lends as cache",
            ),
            (
                "/home/computers/box/images/seerr",
                Value::Null,
                "seerr: no image is pinned for runs.seerr. Pin ghcr.io/seerr-team/seerr:<tag>@sha256:<digest> as seerr in images.lock.json",
            ),
            (
                "/home/homes/grocy",
                json!({"home": "attic", "number": 1}),
                "grocy: its home attic is not a computer of this home",
            ),
            (
                "/home/homes/grocy",
                Value::Null,
                "grocy.example.org: grocy has no home here",
            ),
            (
                "/home/homes/grocy/number",
                json!(0),
                "grocy: the number of its home starts at 1",
            ),
            (
                "/home/homes/recyclarr",
                Value::Null,
                "recyclarr: Recyclarr has no home yet. Say which computer it lives on",
            ),
            (
                "/home/addresses/food.example.org",
                json!({"app": "grocy", "door": "box"}),
                "grocy: it has two addresses, food.example.org and grocy.example.org. Keep one",
            ),
            (
                "/home/addresses/x.example.org",
                json!({"app": "recyclarr", "door": "attic"}),
                "x.example.org: attic has no door. Turn one on there, or choose another computer's",
            ),
            (
                "/modules/metube/scrape",
                json!({"run": "metube", "port": 8081}),
                "metube: scrape.port 8081 is taken by services.web. Leave scrape.port out to read the metrics there",
            ),
            (
                "/modules/metube/runs/metube/ports",
                json!(["80:80"]),
                "metube: runs.metube.ports needs a module with its own code",
            ),
            (
                "/roles/requests",
                Value::Null,
                "janitorr: Janitorr cannot run without requests, and nothing on box does that. Janitorr stops when nothing answers for requests.",
            ),
            (
                "/modules/seerr/provides/requests/path",
                Value::Null,
                "janitorr: runs.janitorr.waitsFor: seerr does not say which path answers when it is ready (provides.requests.path)",
            ),
            (
                "/modules/seerr/provides/requests",
                json!({}),
                "janitorr: needs.requests: what does it here does not say where it answers (provides.requests)",
            ),
            (
                "/apps/nothing",
                json!({}),
                "nothing: there is no module with this ID",
            ),
        ] {
            assert_eq!(refused(path, value), [why]);
        }
        // A folder of what is not here; both are said, not the first alone.
        let mut s = site();
        s["modules"]["janitorr"]["resources"]["data"]["owner"] = json!("elsewhere");
        s["apps"]["ryot"]["settings"] = json!({"colour": "red"});
        assert_eq!(
            answer(s).unwrap_err(),
            [
                "janitorr: resources.data is a folder of elsewhere, which is not here",
                "ryot: there is no setting colour",
            ]
        );
    }

    /// A site with only this app of the catalog.
    fn alone(id: &str) -> Value {
        let mut s = site();
        let app = s["apps"][id].clone();
        s["apps"] = json!({ id: app });
        s
    }

    fn remove(site: &mut Value, at: &str, field: &str) {
        let parent = site.pointer_mut(at).unwrap().as_object_mut().unwrap();
        assert!(parent.remove(field).is_some(), "{at}/{field}");
    }

    #[test]
    fn a_name_is_refused_early_with_the_reason() {
        for (name, why) in [
            ("ryot.example.com", "its domain is not one of this home's. Add the domain first"),
            ("example.org", "it needs a name in front of the domain, like app.example.org"),
            (
                "log.home.example.org",
                "only one name fits in front of example.org, because its certificate covers no more. Choose log-home.example.org",
            ),
            (
                "log-box.example.org",
                "a name never contains a computer, and box is one. What opens there can move; choose a name that stays true",
            ),
        ] {
            let mut s = alone("ryot");
            moved(&mut s, "ryot", Some(name));
            assert_eq!(answer(s).unwrap_err(), [format!("{name}: {why}")]);
        }
        // A word that only looks like the computer; a second domain; a domain
        // that is itself under another.
        let mut s = alone("ryot");
        s["home"]["domains"]["home.example.org"] = Value::Null;
        s["home"]["domains"]["example.net"] = json!("cloudflare");
        for name in [
            "boxes.example.org",
            "log.home.example.org",
            "log.example.net",
        ] {
            moved(&mut s, "ryot", Some(name));
            let plan = answer(s.clone()).unwrap();
            assert_eq!(plan.apps["ryot"].route.as_ref().unwrap().name, name);
        }
    }

    #[test]
    fn only_my_devices_until_somebody_says_otherwise() {
        let who = |s: &Value| {
            answer(s.clone()).map(|p| {
                let (_, app) = p.apps.into_iter().next().unwrap();
                (app.route.unwrap().who, app.sign_in.is_some())
            })
        };
        let mut s = alone("stirling-pdf");
        assert_eq!(who(&s), Ok((Who::Devices, true)));
        for (word, expected) in [
            ("invited", (Who::Invited, true)),
            // Nothing before the app: that is what it says.
            ("everyone", (Who::Everyone, false)),
            ("devices", (Who::Devices, true)),
        ] {
            s["apps"]["stirling-pdf"]["who"] = json!(word);
            assert_eq!(who(&s), Ok(expected));
        }
        s["apps"]["stirling-pdf"]["who"] = json!("invited");
        moved(&mut s, "stirling-pdf", None);
        assert_eq!(
            who(&s).unwrap_err(),
            ["stirling-pdf: Stirling-PDF has no address on the internet, so only your devices can open it. Give it a name under a domain of yours first"]
        );
        // The choice wins over the manifest's own setting.
        let mut s = alone("grocy");
        s["apps"]["grocy"]["settings"] = json!({"exposeRemotely": true});
        s["apps"]["grocy"]["who"] = json!("devices");
        assert_eq!(who(&s), Ok((Who::Devices, true)));
        s["apps"]["grocy"]["who"] = json!("everyone");
        assert_eq!(
            who(&s).unwrap_err(),
            ["grocy: Grocy is told who opens it by the home's sign-in, so it cannot be open to everyone. Choose the people you invite"]
        );
    }

    /// No domain: an app opens on its own computer, and one that asks the
    /// home's sign-in who somebody is goes without, or says it cannot.
    #[test]
    fn a_home_without_a_domain_has_whole_plans() {
        let bare = |id: &str| {
            let mut s = alone(id);
            s["home"]["domains"] = json!({});
            s["home"]["addresses"] = json!({});
            remove(&mut s, "/home/homes", "door/box");
            s
        };
        let plan = answer(bare("ryot")).unwrap();
        let ryot = &plan.apps["ryot"];
        let route = ryot.route.as_ref().unwrap();
        assert_eq!((&*route.name, &route.door), ("ryot.localhost", &None));
        let run = &ryot.runs["ryot"];
        assert_eq!(run.environment["FRONTEND_URL"], "http://ryot.localhost");
        assert!(!run.waits_for_sign_in && ryot.clients.is_empty());
        for word in ["SERVER_OIDC_ISSUER_URL", "USERS_DISABLE_LOCAL_AUTH"] {
            assert!(!run.environment.contains_key(word), "{word}");
        }
        assert_eq!(
            ryot.goes_without(),
            ["Ryot runs without single-sign-on. People make an account in Ryot itself."]
        );
        assert_eq!(
            answer(bare("n8n")).unwrap_err(),
            ["n8n: n8n cannot run without the home's sign-in, which has no address yet. Give it a name under a domain of yours first"]
        );
        let mut s = bare("stirling-pdf");
        assert!(answer(s.clone()).unwrap().apps["stirling-pdf"]
            .without
            .is_empty());
        remove(&mut s, "/home/homes", "sign-in");
        assert_eq!(
            answer(s).unwrap_err(),
            ["stirling-pdf: Stirling-PDF opens behind the home's sign-in, and this home has none. Set sign-in up first"]
        );
    }

    #[test]
    fn an_app_is_never_away_from_its_database() {
        let why = "Ryot and its database must be on the same computer, and box has no database. Turn the database on there, or put Ryot where its database is";
        let mut s = alone("ryot");
        remove(&mut s, "/home/homes", "database/box");
        assert_eq!(answer(s.clone()).unwrap_err(), [format!("ryot: {why}")]);
        // A database on another computer is no help, and no app follows it.
        s["home"]["computers"]["attic"] = json!({"timezone": "Etc/UTC"});
        s["home"]["homes"]["database/attic"] = json!({"home": "attic", "number": 1});
        assert_eq!(answer(s.clone()).unwrap_err(), [format!("ryot: {why}")]);
        s["home"]["homes"]["ryot"]["home"] = json!("attic");
        assert_eq!(
            answer(s).unwrap_err()[0],
            "ryot: Ryot lives on attic, not on box"
        );
    }

    #[test]
    fn without_mail_ryot_runs_and_says_so() {
        let mut s = alone("ryot");
        remove(&mut s, "/home", "mail");
        let ryot = &answer(s.clone()).unwrap().apps["ryot"];
        assert_eq!(
            ryot.goes_without(),
            ["Ryot runs without mail. It cannot send reminders by mail."]
        );
        assert!(!ryot.secrets.contains_key("mail"));
        let run = &ryot.runs["ryot"];
        assert_eq!(run.secrets, ["database", "admin", "env"]);
        assert!(!run.environment.keys().any(|k| k.contains("SMTP")));
        // The same need, required.
        s["modules"]["ryot"]["needs"]["mail"]["missing"] = json!("block");
        assert_eq!(
            answer(s).unwrap_err(),
            ["ryot: Ryot cannot run without mail, and this home sends none. Set mail up first"]
        );
        assert!(answer(alone("ryot")).unwrap().apps["ryot"]
            .goes_without()
            .is_empty());
    }

    #[test]
    fn two_apps_cannot_name_a_run_the_same() {
        let mut s = site();
        let mut twin = s["modules"]["stirling-pdf"].clone();
        twin["id"] = json!("twin");
        s["modules"]["twin"] = twin;
        s["apps"]["twin"] = json!({});
        s["home"]["homes"]["twin"] = json!({"home": "box", "number": 1});
        assert_eq!(
            answer(s).unwrap_err(),
            ["twin: runs.stirling-pdf is also the name of a run of stirling-pdf"]
        );
    }
}
