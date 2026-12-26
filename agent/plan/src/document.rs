//! A machine's plan and what carries it out (Daedalus 1.0 wave 8.5).
//!
//! The plan is one document per machine: what to run there, in full, and no
//! word of how. The resolver writes it (resolve.rs). Secrets are in it by name,
//! never by value.
//!
//! A runner carries a plan out on its own kind of machine. NixOS's is the
//! agent's `controller::nixos_runner`; a machine that has only the agent runs
//! it in containers (`node::containers`), and keeps the plan it holds on disk.
//!
//! An optional field is absent when unused, so its presence asks for
//! something. What no runner knows fails the parse; what this runner cannot
//! do is refused in `Runner::check`, before it has started anything.

use crate::parts;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::ops::Not;

pub const VERSION: u32 = 3;

/// Where an app that may ask the models of the home finds them: this port of
/// 127.0.0.1 in its own network, which nothing else gets to.
pub const MODELS: u16 = 7790;

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    pub version: u32,
    pub machine: String,
    /// What lives on it, with the number of its home there: its apps, and the
    /// jobs it has for the home. The number rises each time a home changes.
    pub homes: BTreeMap<String, u32>,
    /// The time its apps go by, unless one says its own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timezone: Option<String>,
    pub apps: BTreeMap<String, App>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct App {
    pub name: String,
    pub icon: String,
    /// By name: what they are, never where. `config/data` is a part of
    /// `config`. Where each is, its computer knows (places.rs).
    pub folders: BTreeMap<String, Folder>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub files: BTreeMap<String, File>,
    /// By name. How a value reaches the machine is the machine's.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub secrets: BTreeMap<String, Secret>,
    pub runs: BTreeMap<String, Run>,
    pub addresses: BTreeMap<String, Address>,
    /// The box's gate in front of it. Absent: the app signs people in.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sign_in: Option<SignIn>,
    /// Its own clients at the box's sign-in, by client ID.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub clients: BTreeMap<String, Client>,
    /// Drawings of its metrics, by name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub dashboards: BTreeMap<String, Dashboard>,
    /// Absent: it has no page.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub route: Option<Route>,
    /// Effects from a module written for one kind of machine, with why.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub native: BTreeMap<String, String>,
    /// What it can use and does not have here: the need, and what it does not
    /// do without it.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub without: BTreeMap<String, String>,
    /// It may ask the models of the home, at `MODELS` in its own network; this
    /// is its secret that says so. Absent: it asks for none, or an app here
    /// has them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub models: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Folder {
    pub kind: Kind,
    /// The app itself; another app, which lends it; or `person:` and a name.
    /// Only its own is an app's to create and hand over.
    pub owner: String,
    /// The IDs inside the container; the machine maps them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group: Option<u32>,
}

/// What it would cost to lose a folder: how it is copied, and where it goes.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    /// The app is lost without it. A folder with a live database file in it
    /// is this, however large.
    State,
    /// Large files that are written once: photos, films, books.
    Library,
    /// The app makes it again.
    Cache,
}

impl Folder {
    /// The person it belongs to.
    pub fn person(&self) -> Option<&str> {
        self.owner.strip_prefix("person:")
    }
}

/// A value of the app's. The resolver filled in what it knows; the pieces are
/// what only the machine does.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(untagged)]
pub enum Filled {
    Text(String),
    Pieces(Vec<Piece>),
}

/// One word each, so no text can be taken for one.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum Piece {
    Text(String),
    /// The value of one of the app's secrets, by its name. It is filled in
    /// when the app starts, in memory.
    Secret {
        secret: String,
    },
    /// Where another app of this machine answers.
    Peer {
        peer: Peer,
    },
    Home {
        home: Fact,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Fact {
    /// The addresses a visit comes from: the machine's own proxy.
    Proxy,
}

impl App {
    /// One of its values is where its visits come from.
    pub fn asks_for_proxy(&self) -> bool {
        let variables = self.runs.values().flat_map(|r| r.environment.values());
        let mut all = variables.chain(self.files.values().filter_map(|f| f.text.as_ref()));
        all.any(|v| v.pieces().iter().any(|p| matches!(p, Piece::Home { .. })))
    }
}

impl Filled {
    pub fn pieces(&self) -> &[Piece] {
        match self {
            Filled::Text(_) => &[],
            Filled::Pieces(all) => all,
        }
    }

    pub fn secrets(&self) -> impl Iterator<Item = &str> {
        self.pieces().iter().filter_map(|p| match p {
            Piece::Secret { secret } => Some(secret.as_str()),
            _ => None,
        })
    }

    pub(crate) fn has_peer(&self) -> bool {
        let peer = |p: &Piece| matches!(p, Piece::Peer { .. });
        self.pieces().iter().any(peer)
    }
}

impl PartialEq<&str> for Filled {
    fn eq(&self, other: &&str) -> bool {
        matches!(self, Filled::Text(text) if text == other)
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Run {
    pub image: String,
    pub environment: BTreeMap<String, Filled>,
    pub mounts: Vec<Mount>,
    /// Of the app's secrets, in order: a later one wins.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub secrets: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limits: Option<Limits>,
    /// The app's parts that answer before this one starts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub depends_on: Vec<String>,
    /// When it answers. Absent: as soon as it runs.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ready: Option<Ready>,
    /// For the image's own program; no shell reads them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub arguments: Vec<String>,
    /// The most it has to finish, when it is not the usual.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stop_seconds: Option<u32>,
    /// Another app's service that must answer before this one starts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub waits_for: Option<Wait>,
    /// So must the box's sign-in.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub waits_for_sign_in: bool,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Wait {
    pub run: String,
    pub port: u16,
    pub path: String,
}

/// It is ready when this port takes a call, or this path answers a GET well.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Ready {
    pub port: u16,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

/// Another app on this machine, and which word of its address is meant.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Peer {
    pub run: String,
    pub port: u16,
    pub gives: Gives,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Gives {
    Url,
    Host,
    Port,
}

/// A file of the app's own, read-only in the container.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct File {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<Filled>,
    /// A file of the app's catalog entry, as it is there.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub asset: Option<String>,
    /// Or one file, `path`, of a public repository at a commit.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repository: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rev: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hash: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Secret {
    pub source: Source,
    /// The name its value goes by: in the file the machine writes, or in the
    /// one a person sealed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub variable: Option<String>,
    /// A new value restarts what reads it.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub restarts: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Source {
    /// A person entered it, sealed with the site.
    Entered,
    /// The machine makes it once.
    Generated,
    /// The app's own database.
    Database,
    /// The box's mail relay.
    Mail,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Dashboard {
    pub folder: String,
    pub file: String,
}

/// A folder or a file, never both.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Mount {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    pub target: String,
    #[serde(default, skip_serializing_if = "Not::not")]
    pub read_only: bool,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Limits {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memory_mb: Option<u64>,
    /// Memory and swap together.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub swap_mb: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    /// As it was written: 2, or 1.5.
    pub cpus: Option<serde_json::Number>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pids: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Address {
    pub run: String,
    pub port: u16,
    /// A GET; any answer under 500 is alive.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub health: Option<String>,
    /// What the GET carries: the prober holds the variable's value.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub health_key: Option<HealthKey>,
    /// Only the proxy may reach it.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub isolated: bool,
    /// The private network asked for, when the machine has none for it yet.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subnet: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metrics: Option<Metrics>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct HealthKey {
    pub header: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scheme: Option<String>,
    pub variable: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Metrics {
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub interval: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SignIn {
    pub address: String,
    pub description: String,
    pub groups: Vec<String>,
    /// One path anyone may GET.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub open_get: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub open: Option<Open>,
    #[serde(rename = "as", skip_serializing_if = "Option::is_none")]
    pub signed_in_as: Option<SignedInAs>,
}

/// What passes the gate without a sign-in; the app checks it itself.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Open {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub prefixes: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub headers: Vec<String>,
}

/// The header that tells the app who passed the gate.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SignedInAs {
    pub header: String,
    /// One account for everybody.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
    /// Or what the sign-in says of the person: `email`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub claim: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Client {
    pub name: String,
    pub description: String,
    /// Where its tile opens.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub launch: Option<String>,
    pub callbacks: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub logout: Vec<String>,
    /// Who may use it; absent, everybody with an account.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub groups: Option<Vec<String>>,
    /// The run that holds its secret.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub credentials: Option<Credentials>,
    /// The app sends no code challenge, so none is asked for.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub without_pkce: bool,
}

/// The variables a run reads a client's ID and secret from.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Credentials {
    pub run: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub secret: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Route {
    pub address: String,
    /// Its whole name; `<app>.localhost`, where it has no address.
    pub name: String,
    /// The computer a visit comes in through. Absent: none does, and it opens
    /// on its own computer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub door: Option<String>,
    #[serde(default, skip_serializing_if = "Who::is_devices")]
    pub who: Who,
    /// Also on the home network, for what cannot run Daedalus.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub home_network: bool,
    /// The site may give it a public address.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub may_be_public: bool,
}

/// Who can open an app.
#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Who {
    /// Only my devices: nothing is public.
    #[default]
    Devices,
    /// People I invite: a public address, and the sign-in before the app.
    Invited,
    /// Everyone: a public address with no sign-in before the app. One that
    /// signs people in itself still does.
    Everyone,
}

impl Who {
    fn is_devices(&self) -> bool {
        *self == Who::Devices
    }
}

/// What an optional field asks of a runner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Need<'a> {
    /// Of another app, or of a person.
    OthersFolder,
    Files,
    Secret(Source),
    Limits,
    WaitsFor,
    WaitsForSignIn,
    /// Where another app of the machine answers.
    OthersAddress,
    HealthKey,
    Isolated,
    Metrics,
    OpenGet,
    Open,
    SignedInAs,
    Clients,
    Dashboards,
    MayBePublic,
    /// Others than my devices can open it.
    Public,
    HomeNetwork,
    /// Visits come in through another computer.
    OthersDoor,
    /// It may ask the models of the home.
    Models,
    Native(&'a str),
}

impl App {
    /// The secret it asks the models of the home with, and its parts that do.
    pub fn asks_models(&self) -> Option<(&str, Vec<&str>)> {
        let own = self.models.as_deref()?;
        let says = |f: &Filled| match f {
            Filled::Text(_) => false,
            Filled::Pieces(all) => all
                .iter()
                .any(|p| matches!(p, Piece::Secret { secret } if secret == own)),
        };
        let asks = |r: &Run| r.environment.values().any(says) || r.secrets.iter().any(|s| s == own);
        let runs = self.runs.iter().filter(|(_, r)| asks(r));
        Some((own, runs.map(|(name, _)| name.as_str()).collect()))
    }

    /// What it runs without, in a person's words.
    pub fn goes_without(&self) -> Vec<String> {
        let line =
            |(need, lost): (&String, &String)| format!("{} runs without {need}. {lost}", self.name);
        self.without.iter().map(line).collect()
    }
}

impl Run {
    /// The most it has to finish.
    pub fn stops_in(&self) -> u32 {
        self.stop_seconds.unwrap_or(30)
    }
}

impl Plan {
    /// The document, or why it is not one this version can read.
    pub fn read(document: &serde_json::Value) -> Result<Self, String> {
        // First, so a newer document is called that and not a bad field.
        match document["version"].as_u64() {
            // Each version so far only added words to the one before.
            Some(v) if (1..=VERSION.into()).contains(&v) => {}
            Some(v) if v > VERSION.into() => {
                return Err(format!(
                    "the plan is version {v}, and this Daedalus reads {VERSION}. Update Daedalus on this computer first. Nothing was changed"
                ))
            }
            _ => return Err(format!("the plan is version {}", document["version"])),
        }
        let plan =
            Plan::deserialize(document).map_err(|e| format!("the plan is not valid: {e}"))?;
        for (id, app) in &plan.apps {
            if !plan.homes.contains_key(id) {
                return Err(format!(
                    "the plan is not valid: apps.{id} does not live here"
                ));
            }
            let address = |field: &str, name: &str| {
                (!app.addresses.contains_key(name)).then(|| {
                    format!("apps.{id}.{field} names the address {name}, which is not there")
                })
            };
            let mounts = app.runs.iter().flat_map(|(run, r)| {
                r.mounts.iter().filter_map(move |m| {
                    let (kind, name, there) = match (&m.folder, &m.file) {
                        (Some(f), None) => ("folder", f, app.folders.contains_key(f)),
                        (None, Some(f)) => ("file", f, app.files.contains_key(f)),
                        _ => {
                            return Some(format!(
                                "apps.{id}.runs.{run} mounts neither one folder nor one file at {}",
                                m.target
                            ))
                        }
                    };
                    (!there).then(|| {
                        format!("apps.{id}.runs.{run} mounts the {kind} {name}, which is not there")
                    })
                })
            });
            let secrets = app.runs.iter().flat_map(|(run, r)| {
                let named = r.environment.values().flat_map(Filled::secrets);
                let all = r.secrets.iter().map(String::as_str).chain(named);
                all.map(move |s| (format!("runs.{run}"), s))
            });
            let in_files = app.files.iter().flat_map(|(file, f)| {
                let all = f.text.iter().flat_map(Filled::secrets);
                all.map(move |s| (format!("files.{file}"), s))
            });
            let secrets = secrets
                .chain(in_files)
                .filter(|(_, s)| !app.secrets.contains_key(*s))
                .map(|(at, s)| format!("apps.{id}.{at} reads the secret {s}, which is not there"));
            let holders = app.clients.iter().filter_map(|(client, c)| {
                let run = &c.credentials.as_ref()?.run;
                (!app.runs.contains_key(run)).then(|| {
                    format!("apps.{id}.clients.{client} names the run {run}, which is not there")
                })
            });
            let runs = app
                .addresses
                .iter()
                .filter(|(_, a)| !app.runs.contains_key(&a.run))
                .map(|(name, a)| {
                    format!(
                        "apps.{id}.addresses.{name} names the run {}, which is not there",
                        a.run
                    )
                });
            let folders = app.folders.iter().filter_map(|(name, f)| {
                let plain = |s: &str| !matches!(s, "" | "." | "..") && !s.contains(['/', ':']);
                (!name.split('/').all(plain) || !plain(f.person().unwrap_or(&f.owner)))
                    .then(|| format!("apps.{id}.folders.{name} has no name or no owner"))
            });
            let waits: BTreeMap<&str, Vec<&str>> = app
                .runs
                .iter()
                .map(|(run, r)| {
                    let on = r.depends_on.iter().map(String::as_str);
                    (run.as_str(), on.collect())
                })
                .collect();
            let unknown = waits.iter().flat_map(|(run, on)| {
                let gone = on.iter().filter(|d| !app.runs.contains_key(**d));
                gone.map(move |d| {
                    format!("apps.{id}.runs.{run} waits for the part {d}, which is not there")
                })
            });
            let circle =
                parts::said(&parts::circle(&waits)).map(|why| format!("in apps.{id} {why}"));
            let gate = app.sign_in.as_ref();
            let dangling = gate
                .and_then(|s| address("signIn", &s.address))
                .into_iter()
                .chain(
                    app.route
                        .as_ref()
                        .and_then(|r| address("route", &r.address)),
                )
                .chain(folders)
                .chain(mounts)
                .chain(secrets)
                .chain(runs)
                .chain(holders)
                .chain(unknown)
                .chain(circle)
                .next();
            if let Some(why) = dangling {
                return Err(format!("the plan is not valid: {why}"));
            }
        }
        Ok(plan)
    }

    /// What in this plan is an older copy than what the computer already had.
    pub fn older_than(&self, had: &Self) -> Vec<String> {
        let older = |(thing, had): (&String, &u32)| {
            let now = self.homes.get(thing).filter(|now| *now < had)?;
            Some(format!(
                "homes.{thing}: this is copy {now}, and this computer already had copy {had}. The newer one stays"
            ))
        };
        had.homes.iter().filter_map(older).collect()
    }

    /// Every optional thing the plan asks for, and where.
    pub fn needs(&self) -> Vec<(String, Need<'_>)> {
        let mut all = Vec::new();
        for (id, app) in &self.apps {
            let mut need = |asked: bool, path: String, need| {
                if asked {
                    all.push((format!("apps.{id}.{path}"), need));
                }
            };
            for (name, f) in &app.folders {
                need(
                    f.owner != *id,
                    format!("folders.{name}.owner"),
                    Need::OthersFolder,
                );
            }
            need(!app.files.is_empty(), "files".into(), Need::Files);
            for (name, s) in &app.secrets {
                need(true, format!("secrets.{name}"), Need::Secret(s.source));
            }
            for (name, r) in &app.runs {
                need(
                    r.limits.is_some(),
                    format!("runs.{name}.limits"),
                    Need::Limits,
                );
            }
            for (name, r) in &app.runs {
                need(
                    r.waits_for.is_some(),
                    format!("runs.{name}.waitsFor"),
                    Need::WaitsFor,
                );
                need(
                    r.waits_for_sign_in,
                    format!("runs.{name}.waitsForSignIn"),
                    Need::WaitsForSignIn,
                );
                for (variable, v) in &r.environment {
                    need(
                        v.has_peer(),
                        format!("runs.{name}.environment.{variable}"),
                        Need::OthersAddress,
                    );
                }
            }
            for (name, f) in &app.files {
                need(
                    f.text.as_ref().is_some_and(Filled::has_peer),
                    format!("files.{name}.text"),
                    Need::OthersAddress,
                );
            }
            for (name, a) in &app.addresses {
                need(
                    a.health_key.is_some(),
                    format!("addresses.{name}.healthKey"),
                    Need::HealthKey,
                );
                need(
                    a.isolated,
                    format!("addresses.{name}.isolated"),
                    Need::Isolated,
                );
                need(
                    a.metrics.is_some(),
                    format!("addresses.{name}.metrics"),
                    Need::Metrics,
                );
            }
            need(
                app.sign_in.as_ref().is_some_and(|s| s.open_get.is_some()),
                "signIn.openGet".into(),
                Need::OpenGet,
            );
            let gate = app.sign_in.as_ref();
            need(
                gate.is_some_and(|s| s.open.is_some()),
                "signIn.open".into(),
                Need::Open,
            );
            need(
                gate.is_some_and(|s| s.signed_in_as.is_some()),
                "signIn.as".into(),
                Need::SignedInAs,
            );
            need(!app.clients.is_empty(), "clients".into(), Need::Clients);
            need(app.models.is_some(), "models".into(), Need::Models);
            need(
                !app.dashboards.is_empty(),
                "dashboards".into(),
                Need::Dashboards,
            );
            let route = app.route.as_ref();
            need(
                route.is_some_and(|r| r.may_be_public),
                "route.mayBePublic".into(),
                Need::MayBePublic,
            );
            need(
                route.is_some_and(|r| r.who != Who::Devices),
                "route.who".into(),
                Need::Public,
            );
            need(
                route.is_some_and(|r| r.home_network),
                "route.homeNetwork".into(),
                Need::HomeNetwork,
            );
            let door = route.and_then(|r| r.door.as_ref());
            need(
                door.is_some_and(|d| *d != self.machine),
                "route.door".into(),
                Need::OthersDoor,
            );
            for effect in app.native.keys() {
                need(true, format!("native.{effect}"), Need::Native(effect));
            }
        }
        all
    }
}

/// A plan that passed `check` and can be applied.
#[derive(Debug, PartialEq)]
pub struct Checked {
    /// Why it can only start at the machine's next boot, when it can.
    pub at_boot: Option<String>,
}

/// Where a runner looks for an answer.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Probe {
    pub name: String,
    pub host: String,
    pub path: String,
}

/// What a runner found not well, by name.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct Observed {
    /// Not running.
    pub down: Vec<String>,
    /// Running or not, it does not answer.
    pub silent: Vec<String>,
}

/// Carries a plan out on its machine. An `Err` is the reason in words.
pub trait Runner {
    fn name(&self) -> &'static str;
    fn supports(&self, need: Need) -> bool;

    /// Everything that can be done before anything that runs is touched:
    /// build, pull, validate. Called by `check` alone.
    fn prepare(&mut self, plan: &Plan) -> Result<Checked, String>;

    /// Refuse the plan whole when it asks for what this runner cannot do;
    /// else prepare it. Nothing that runs is touched.
    fn check(&mut self, plan: &Plan) -> Result<Checked, String> {
        let refused: Vec<String> = plan
            .needs()
            .into_iter()
            .filter(|(_, need)| !self.supports(*need))
            .map(|(path, _)| path)
            .collect();
        if !refused.is_empty() {
            return Err(format!(
                "plan for {}: its runner ({}) cannot carry out {}. Nothing was started.",
                plan.machine,
                self.name(),
                refused.join(", ")
            ));
        }
        self.prepare(plan)
    }

    /// Make the checked plan run.
    fn apply(&mut self) -> Result<(), String>;

    /// What is not well: down now and not in `known`, or silent at a probe.
    /// `settle` gives what just started its time to come up.
    fn observe(
        &mut self,
        known: &[String],
        probes: &[Probe],
        settle: bool,
    ) -> Result<Observed, String>;

    /// Make what ran before this plan run again.
    fn undo(&mut self) -> Result<(), String>;
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    /// What the resolver writes for the catalog (its own test).
    fn document() -> Value {
        serde_json::from_str(include_str!("../../../nix/tests/plan.json")).unwrap()
    }

    /// Only containers: none of the optional things, and it counts what it did.
    #[derive(Default)]
    struct Plain {
        prepared: usize,
    }
    impl Runner for Plain {
        fn name(&self) -> &'static str {
            "plain"
        }
        fn supports(&self, need: Need) -> bool {
            !matches!(
                need,
                Need::Native(_) | Need::Limits | Need::Secret(_) | Need::SignedInAs
            )
        }
        fn prepare(&mut self, _: &Plan) -> Result<Checked, String> {
            self.prepared += 1;
            Ok(Checked { at_boot: None })
        }
        fn apply(&mut self) -> Result<(), String> {
            Ok(())
        }
        fn observe(&mut self, _: &[String], _: &[Probe], _: bool) -> Result<Observed, String> {
            Ok(Observed::default())
        }
        fn undo(&mut self) -> Result<(), String> {
            Ok(())
        }
    }

    #[test]
    fn what_the_resolver_writes_is_read_whole() {
        let plan = Plan::read(&document()).unwrap();
        let metube = &plan.apps["metube"];
        assert_eq!(metube.folders["downloads"].person(), Some("alice"));
        let books = &plan.apps["calibre-web"].folders;
        assert_eq!(books["calibre-library"].kind, Kind::State);
        assert_eq!(books["cwa-book-ingest"].kind, Kind::Library);
        let gate = metube.sign_in.as_ref().unwrap();
        assert_eq!(gate.open_get.as_deref(), Some("/history"));
        let own = &plan.apps["cleanuparr"];
        assert!(own.sign_in.is_none());
        assert_eq!(
            own.clients["cleanuparr-app"].logout,
            ["https://cleanuparr.example.org"]
        );
        assert_eq!(metube.addresses["web"].port, 8081);
        let needs: Vec<String> = plan.needs().into_iter().map(|(path, _)| path).collect();
        assert_eq!(
            needs,
            [
                "apps.calibre-web.addresses.web.healthKey",
                "apps.calibre-web.addresses.web.isolated",
                "apps.calibre-web.signIn.open",
                "apps.calibre-web.signIn.as",
                "apps.cleanuparr.addresses.web.isolated",
                "apps.cleanuparr.clients",
                "apps.grocy.files",
                "apps.grocy.addresses.web.isolated",
                "apps.grocy.signIn.open",
                "apps.grocy.signIn.as",
                "apps.healthchecks.secrets.database",
                "apps.healthchecks.secrets.env",
                "apps.healthchecks.secrets.mail",
                "apps.healthchecks.addresses.web.isolated",
                "apps.healthchecks.signIn.open",
                "apps.healthchecks.signIn.as",
                "apps.janitorr.folders.data.owner",
                "apps.janitorr.files",
                "apps.janitorr.secrets.env",
                "apps.janitorr.runs.janitorr.limits",
                "apps.janitorr.runs.janitorr.waitsFor",
                "apps.janitorr.files.config-application-yml.text",
                "apps.metube.folders.downloads.owner",
                "apps.metube.signIn.openGet",
                "apps.myspeed.addresses.web.metrics",
                "apps.myspeed.route.mayBePublic",
                "apps.n8n.files",
                "apps.n8n.secrets.database",
                "apps.n8n.secrets.env",
                "apps.n8n.secrets.mail",
                "apps.n8n.clients",
                "apps.recyclarr.files",
                "apps.recyclarr.secrets.api-key",
                "apps.recyclarr.secrets.env",
                "apps.recyclarr.files.settings.text",
                "apps.recyclarr.addresses.metrics.metrics",
                "apps.recyclarr.dashboards",
                "apps.ryot.secrets.admin",
                "apps.ryot.secrets.database",
                "apps.ryot.secrets.env",
                "apps.ryot.secrets.mail",
                "apps.ryot.runs.ryot.waitsForSignIn",
                "apps.ryot.signIn.open",
                "apps.ryot.clients",
                "apps.seerr.files",
                "apps.seerr.secrets.database",
            ]
        );
    }

    #[test]
    fn a_plan_a_runner_cannot_carry_out_is_refused_before_it_starts() {
        let mut runner = Plain::default();
        let document = || {
            let mut d = document();
            d["apps"]
                .as_object_mut()
                .unwrap()
                .retain(|id, _| matches!(id.as_str(), "grocy" | "metube"));
            d
        };
        let mut d = document();
        d["apps"]["metube"]["runs"]["metube"]["limits"] = json!({"memoryMb": 512});
        assert_eq!(
            runner.check(&Plan::read(&d).unwrap()).unwrap_err(),
            "plan for box: its runner (plain) cannot carry out apps.grocy.signIn.as, apps.metube.runs.metube.limits. Nothing was started."
        );
        assert_eq!(runner.prepared, 0);
        let mut d = document();
        d["apps"]["metube"]["native"] = json!({"devices": "a disc drive"});
        assert!(runner
            .check(&Plan::read(&d).unwrap())
            .unwrap_err()
            .contains("apps.metube.native.devices"));
        let mut d = document();
        d["apps"].as_object_mut().unwrap().remove("grocy");
        assert!(runner.check(&Plan::read(&d).unwrap()).is_ok());
        assert_eq!(runner.prepared, 1);
    }

    #[test]
    fn an_unknown_field_another_version_and_a_dangling_name_are_refused() {
        let refused = |path: &str, value: Value| {
            let mut d = document();
            let (parent, field) = path.rsplit_once('/').unwrap();
            d.pointer_mut(parent).unwrap()[field] = value;
            Plan::read(&d).unwrap_err()
        };
        assert!(
            refused("/apps/metube/runs/metube/devices", json!(["/dev/dri"]))
                .contains("unknown field `devices`")
        );
        assert!(refused("/extra", json!(1)).contains("unknown field `extra`"));
        assert_eq!(
            refused("/version", json!(4)),
            "the plan is version 4, and this Daedalus reads 3. Update Daedalus on this computer first. Nothing was changed"
        );
        assert_eq!(refused("/version", json!(0)), "the plan is version 0");
        for text in [
            json!([{"secret": "none"}]),
            json!(["a", {"secret": "none"}]),
        ] {
            assert!(refused("/apps/metube/runs/metube/environment/A", text)
                .contains("apps.metube.runs.metube reads the secret none, which is not there"));
        }
        for piece in [
            json!({"secret": "x", "default": "y"}),
            json!({"if": "x"}),
            json!({"home": "colour"}),
        ] {
            let why = refused("/apps/metube/runs/metube/environment/A", json!([piece]));
            assert!(why.contains("the plan is not valid"), "{why}");
        }
        assert!(refused("/apps/metube/route/address", json!("api"))
            .contains("apps.metube.route names the address api"));
        assert!(refused("/apps/metube/folders", json!({}))
            .contains("apps.metube.runs.metube mounts the folder downloads"));
        // A folder's place is its computer's to know, and never in a plan.
        assert!(
            refused("/apps/metube/folders/downloads/path", json!("/data/tv"))
                .contains("unknown field `path`")
        );
        assert!(
            refused("/apps/metube/folders/downloads/kind", json!("data"))
                .contains("unknown variant `data`")
        );
        assert!(
            refused("/apps/metube/folders/downloads/owner", json!("person:"))
                .contains("apps.metube.folders.downloads has no name or no owner")
        );
        assert!(refused("/apps/grocy/files", json!({}))
            .contains("apps.grocy.runs.grocy mounts the file auth-class"));
        assert!(refused("/apps/recyclarr/secrets", json!({}))
            .contains("apps.recyclarr.runs.recyclarr reads the secret env"));
        assert!(refused("/apps/n8n/clients/n8n/credentials/run", json!("x"))
            .contains("apps.n8n.clients.n8n names the run x"));
        assert!(refused("/apps/metube/addresses/web/run", json!("x"))
            .contains("apps.metube.addresses.web names the run x"));
        let on = "/apps/metube/runs/metube/dependsOn";
        assert!(refused(on, json!(["x"]))
            .contains("apps.metube.runs.metube waits for the part x, which is not there"));
        assert!(refused(on, json!(["metube"]))
            .contains("in apps.metube the part metube waits for itself"));
    }
}
