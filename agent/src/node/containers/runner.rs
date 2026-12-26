//! The runner (plan/src/document.rs `Runner`) that carries a plan out in rootless
//! podman containers. Everything it does to the machine goes through
//! `Machine`, so what follows is the same against a fake one (tests.rs).
//!
//! **A change is written down first.** `apply` saves the plan as `next`,
//! brings it up, waits for it to answer and only then calls it `current`.
//! Interrupted anywhere, the next start finds `next` and goes back to
//! `current` (`recover`). `undo` is one saved word, then the same work:
//! interrupted, it goes on.
//!
//! **Only what changed is touched.** Each container carries a digest of all
//! it was started with; one that runs with the digest wanted is left alone.
//! A container, network or folder that is there and was not made here is a
//! refusal, never something to take over.
//!
//! **There is room for it, or nothing is brought** (node/checks/): `may_add`
//! before anything is asked of podman, `prepare` with the size of its images,
//! and `apply` once more, since a disk may fill in between.
//!
//! **The parts of an app** share its network and start in order: one that
//! names another in `dependsOn` starts when that one is ready. A part that
//! dies later starts again by itself, and the others keep running.
//!
//! **A folder kept elsewhere is only looked at** (plan/src/places.rs): never
//! made, never handed over, never removed. While the disk recorded for it is
//! not the one there, its app waits, stopped, and the other apps run.

use super::render::{self, Here, Rendered, MACHINE, REVISION};
use super::state::{nothing, Made, State};
use super::tested::{self, Tested};
use super::Carry;
use crate::node::checks::{self, Added, Layer, MB};
use daedalus_plan::document::{
    App, Checked, Filled, Folder, Need, Observed, Plan, Probe, Run, Runner, Source,
};
use daedalus_plan::places::{self, Found, Place, Places};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

/// A `podman` that only reads or starts something.
const QUICK: Duration = Duration::from_secs(120);
/// More than the most a run may take to stop (two minutes).
const STOP: Duration = Duration::from_secs(180);
/// One image over a slow line.
const PULL: Duration = Duration::from_secs(45 * 60);
/// How long what just started has to answer.
pub const SETTLE: Duration = Duration::from_secs(180);
const LOOK: Duration = Duration::from_secs(3);
/// Shared with NixOS, so a part is ready by the same rule there.
const ANSWERS: &str = include_str!("../../../../nix/lib/plan/assets/answers.sh");
const OWN_INITS: &str = include_str!("../../../../nix/lib/plan/assets/own-inits");
/// Restarted this often while it is waited for, it is not going to stay up.
const RESTARTS: u32 = 3;
/// A part that ended this often in `WITHIN` is left alone for `PAUSE`:
/// podman starts it again the moment it ends, several times a second.
const CRASHES: usize = 5;
const WITHIN: Duration = Duration::from_secs(300);
const PAUSE: Duration = Duration::from_secs(60);

/// What the machine offers once it can run containers at all.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Ready {
    /// As images name it: `amd64`, `arm64`.
    pub architecture: String,
    /// The cgroup controllers the apps' user may use.
    pub controllers: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Look {
    Nothing,
    Folder,
    /// Something a folder cannot be, in words.
    Other(String),
}

/// The process boundary: what the runner asks of the machine.
pub trait Machine {
    /// This computer as the checks see it.
    fn here(&mut self) -> checks::Here {
        crate::os::here()
    }
    /// Bytes free where images and folders are.
    fn room(&mut self) -> Option<u64> {
        self.here().disk
    }
    /// The same where a folder is that a person picked, or Daedalus's own.
    fn free_at(&mut self, path: &str) -> Option<u64> {
        crate::os::free_at(std::path::Path::new(path))
    }
    /// What there is to download of an image.
    fn layers(&mut self, image: &str, architecture: &str) -> Result<Vec<Layer>, String> {
        // Podman may have been told that a registry is elsewhere.
        let ask = ["info", "--format", "{{json .Registries}}"].map(String::from);
        let told = self.podman(&ask, None, QUICK)?;
        checks::layers(image, architecture, &told)
    }
    /// This processor, as an image's list of builds names it.
    fn architecture(&self) -> &'static str {
        if cfg!(target_arch = "aarch64") {
            "arm64"
        } else {
            "amd64"
        }
    }
    /// Whether it can run containers, or why not and what fixes it.
    fn ready(&mut self) -> Result<Ready, String>;
    /// `podman ARGS` as the apps' user; its stdout. `env` is given to a
    /// `run` as a file only it can read, gone when it returns.
    fn podman(
        &mut self,
        args: &[String],
        env: Option<&str>,
        limit: Duration,
    ) -> Result<String, String>;
    /// This machine's Daedalus folder, and the one for the plan's files.
    fn root(&self) -> String;
    fn files(&self) -> String;
    /// The folder for those with a secret in them: memory, not a disk.
    fn private(&self) -> String;
    /// The folders that are not in it, as they were recorded.
    fn places(&mut self) -> Result<Places, String>;
    fn save_places(&mut self, places: &Places) -> Result<(), String>;
    /// The ID of the disk `path` is on: of the nearest folder there is.
    fn disk(&mut self, path: &str) -> Option<String>;
    /// Why a folder at `path` may not be given to an app here, if so.
    fn off_limits(&self, _path: &str) -> Option<String> {
        None
    }
    /// What is at `path`, no symlink followed.
    fn look(&mut self, path: &str) -> Look;
    fn now(&self) -> Instant {
        Instant::now()
    }
    /// Whether the process a container is still is there, where it can be seen.
    fn alive(&self, _pid: u32) -> bool {
        true
    }
    /// The machine's ID for one inside a container.
    fn host_id(&mut self, inside: u32) -> Result<u32, String>;
    /// What a person does so that `id` may `may` (setfacl's word) in `path`.
    fn give(&self, id: u32, may: &str, path: &str) -> String {
        // Never `chown`: the folder stays its person's.
        format!(
            "To let it, run: sudo setfacl -R -m u:{id}:{may},d:u:{id}:{may} '{}'",
            path.replace('\'', "'\\''")
        )
    }
    /// Where another disk is connected at or in `path`, if one is.
    fn mounted_in(&mut self, _path: &str) -> Option<String> {
        None
    }
    /// The end of what a container wrote.
    fn wrote(&mut self, container: &str) -> Result<String, String>;
    /// Whole or not at all, over what was there.
    fn write_file(&mut self, path: &str, text: &str) -> Result<(), String>;
    /// Remove every file of the plan's, in either folder, not in `paths`.
    fn keep_files(&mut self, paths: &BTreeSet<String>);
    fn save(&mut self, state: &State) -> Result<(), String>;
    /// Everything the apps wrote so far on the disk: a power cut now takes
    /// none of it.
    fn written(&mut self) -> Result<(), String>;
    /// Podman was not brought here yet, so nothing of it is there to remove.
    fn bare(&self) -> bool {
        false
    }
    /// A secret's lines, `NAME=value`; None when it is not on this machine.
    fn secret(&mut self, app: &str, name: &str) -> Result<Option<String>, String>;
    fn mint(&mut self, app: &str, name: &str, variable: &str) -> Result<(), String>;
    /// When it was made here (RFC 3339, or empty when the note does not
    /// say); None when nothing says that it ever was.
    fn made(&mut self, app: &str, name: &str) -> Option<String>;
    /// Note that the value that is there was made here.
    fn note_made(&mut self, app: &str, name: &str) -> Result<(), String>;
    fn secret_path(&self, app: &str, name: &str) -> String;
    /// The apps that have secrets here, and all of one app's gone.
    fn with_secrets(&mut self) -> Vec<String>;
    fn forget_secrets(&mut self, app: &str) -> Result<(), String>;
    /// A person takes an app off here: what the home ordered hears it, so that
    /// it does not come back (node/orders.rs).
    fn left(&mut self, _app: &str) -> Result<(), String> {
        Ok(())
    }
    /// Whether a container's port is also one of the 127.0.0.1 it runs beside:
    /// inside a Mac's small Linux, where no person's program is. On Linux the
    /// front goes into the app's own network, and nothing leads there else.
    fn publishes(&self) -> bool {
        false
    }
    /// A GET of `path` came back under 500 (`Containers::at`).
    fn answers(&mut self, at: &str, path: &str) -> bool;
    fn sleep(&mut self, time: Duration);
    /// The service stops, or the switch went off: leave everything as it is.
    fn stopping(&self) -> bool;
}

pub struct Containers<M> {
    pub m: M,
    pub state: State,
    /// As it is on disk.
    saved: State,
    checked: Option<Plan>,
    /// Apps that wait for a folder or a secret, and the words for a person.
    pub waiting: BTreeMap<String, String>,
    /// The versions a server has proven.
    pub tested: &'static Tested,
    /// The processes of the parts that ran at the last look.
    pids: Vec<u32>,
    /// How often each container ended lately.
    crashes: BTreeMap<String, Crashes>,
}

/// A container as `podman ps --format json` has it.
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Listed {
    names: Vec<String>,
    #[serde(default)]
    labels: Option<BTreeMap<String, String>>,
    state: String,
    #[serde(default)]
    pid: u32,
    #[serde(default)]
    restarts: u32,
}

#[derive(Default)]
struct Crashes {
    /// Podman's own count at the last look.
    seen: Option<u32>,
    at: Vec<Instant>,
    held: Option<Instant>,
}

impl Crashes {
    fn count(&mut self, restarts: u32, now: Instant) {
        let new = restarts.saturating_sub(self.seen.unwrap_or(restarts));
        self.seen = Some(restarts);
        let new = (new as usize).min(CRASHES);
        self.at.extend(std::iter::repeat_n(now, new));
    }

    /// Whether it is left alone now.
    fn held(&mut self, now: Instant) -> bool {
        self.at.retain(|at| now.duration_since(*at) < WITHIN);
        if self.at.len() >= CRASHES {
            // Ending once after the rest is enough for the next.
            self.at = vec![now; CRASHES - 1];
            self.held = Some(now + PAUSE);
        }
        self.held.is_some_and(|until| now < until)
    }
}

#[derive(Deserialize)]
struct ListedNetwork {
    name: String,
    #[serde(default)]
    labels: Option<BTreeMap<String, String>>,
    #[serde(default)]
    subnets: Vec<Subnet>,
}

#[derive(Deserialize)]
struct Subnet {
    subnet: String,
}

struct Have {
    ours: bool,
    revision: String,
    running: bool,
    /// Podman says it runs, and its process is gone.
    lost: bool,
}

/// How an answer ends when a plan did not start and the one before does.
const AGAIN: &str = " What ran before runs again.";

/// The image of each of an app's runs.
fn images(app: &App) -> BTreeMap<String, String> {
    let runs = app.runs.iter();
    runs.map(|(run, r)| (run.clone(), r.image.clone()))
        .collect()
}

/// A refusal of the checks, in their own words.
fn nothing_started(why: &str) -> String {
    format!("{why} Nothing was started.")
}

fn words(args: &[&str]) -> Vec<String> {
    args.iter().map(|a| a.to_string()).collect()
}

/// `app/run`, as `observe` names what is down.
fn run_name(app: &str, run: &str) -> String {
    format!("{app}/{run}")
}

/// `why` with the app's name where it says a field of the plan, for its owner.
fn in_words(id: &str, app: &App, mut why: String) -> String {
    // The longest name first: `web2` starts as `web` does.
    for run in app.runs.keys().rev() {
        let name = match app.runs.len() {
            1 => app.name.clone(),
            _ => format!("{} ({run})", app.name),
        };
        why = why.replace(&format!("apps.{id}.runs.{run}"), &name);
    }
    for address in app.addresses.keys().rev() {
        why = why.replace(&format!("apps.{id}.addresses.{address}"), &app.name);
    }
    why
}

/// An app's runs, each after those it starts after.
fn in_order(app: &App) -> Vec<(&String, &Run)> {
    let mut left: Vec<_> = app.runs.iter().collect();
    let mut all: Vec<(&String, &Run)> = Vec::new();
    while !left.is_empty() {
        let (now, later): (Vec<_>, Vec<_>) = left.into_iter().partition(|(_, r)| {
            (r.depends_on.iter()).all(|on| all.iter().any(|(name, _)| *name == on))
        });
        if now.is_empty() {
            // A circle, which no plan that was read has.
            all.extend(later);
            break;
        }
        all.extend(now);
        left = later;
    }
    all
}

/// Whether a run is up, and is what its app's other parts wait for.
struct Seen {
    /// What it does not do yet, if anything.
    not: Option<String>,
    /// It stops as soon as it starts.
    dies: bool,
}

impl<M: Machine> Containers<M> {
    pub fn new(m: M, state: State) -> Self {
        Self {
            m,
            saved: state.clone(),
            state,
            checked: None,
            waiting: BTreeMap::new(),
            tested: tested::tested(),
            pids: Vec::new(),
            crashes: BTreeMap::new(),
        }
    }

    /// The plan that runs, with one app on its newer tested version.
    pub fn updated(&self, app: &str) -> Result<Plan, String> {
        let plan = self.state.current.as_ref().ok_or("no app runs here")?;
        self.tested.updated(plan, app, self.m.architecture())
    }

    /// An app's name, for a person.
    pub fn called<'a>(&'a self, app: &'a str) -> &'a str {
        let plan = self.state.current.as_ref();
        plan.and_then(|p| p.apps.get(app)).map_or(app, |a| &a.name)
    }

    /// Bring it, start it, and go back when it does not answer. In between a
    /// power cut finds the same record any change leaves.
    pub fn update(&mut self, id: &str) -> Result<(), String> {
        let plan = self.updated(id)?;
        self.check(&plan)
            .map_err(|e| in_words(id, &plan.apps[id], e))?;
        self.apply().map_err(|e| {
            let app = &plan.apps[id];
            let why = e.strip_suffix(AGAIN).map_or(e.clone(), |why| {
                format!("The new version did not start, so the one before runs again: {why}")
            });
            in_words(id, app, why)
        })?;
        self.state.moved.insert(id.into(), images(&plan.apps[id]));
        self.save()
    }

    /// Whether a part that ran at the last look has ended since.
    pub fn ended(&mut self) -> bool {
        self.pids.iter().any(|pid| !self.m.alive(*pid))
    }

    fn podman(&mut self, args: &[&str]) -> Result<String, String> {
        self.m.podman(&words(args), None, QUICK)
    }

    pub(super) fn save(&mut self) -> Result<(), String> {
        if self.state != self.saved {
            self.m
                .save(&self.state)
                .map_err(|e| format!("the runner's record was not saved: {e}"))?;
            self.saved = self.state.clone();
        }
        Ok(())
    }

    /// Whose the containers here are: the machine the plan is for.
    fn machine(&self) -> Option<&str> {
        [&self.state.next, &self.state.current, &self.state.previous]
            .into_iter()
            .flatten()
            .next()
            .map(|p| p.machine.as_str())
    }

    fn containers(&mut self, machine: &str) -> Result<BTreeMap<String, Have>, String> {
        // `--external`: one that podman was still making when the power went.
        // It holds its name, and nothing else lists it.
        let text = self.podman(&["ps", "--all", "--external", "--format=json"])?;
        let all: Option<Vec<Listed>> =
            serde_json::from_str(&text).map_err(|e| format!("podman ps answered: {e}"))?;
        let (m, pids, crashes) = (&mut self.m, &mut self.pids, &mut self.crashes);
        let now = m.now();
        pids.clear();
        Ok(all
            .unwrap_or_default()
            .into_iter()
            .filter_map(|c| {
                let labels = c.labels.unwrap_or_default();
                let name = c.names.into_iter().next()?;
                let half_made = c.state == "storage" && name.starts_with("daedalus-");
                let ours = half_made || labels.get(MACHINE).is_some_and(|m| m == machine);
                // Without its helper beside it nobody tells podman of its end.
                let said = c.state == "running";
                let running = said && m.alive(c.pid);
                if ours {
                    let all = crashes.entry(name.clone()).or_default();
                    all.count(c.restarts, now);
                }
                if ours && running {
                    pids.push(c.pid);
                }
                let have = Have {
                    ours,
                    revision: labels.get(REVISION).cloned().unwrap_or_default(),
                    running,
                    lost: said && !running,
                };
                Some((name, have))
            })
            .collect())
    }

    fn listed_networks(&mut self) -> Result<Vec<ListedNetwork>, String> {
        let text = self.podman(&["network", "ls", "--format=json"])?;
        let all: Option<Vec<ListedNetwork>> =
            serde_json::from_str(&text).map_err(|e| format!("podman network ls answered: {e}"))?;
        Ok(all.unwrap_or_default())
    }

    /// The range of an app's network, which podman chose.
    fn range(&mut self, app: &str) -> Result<Option<String>, String> {
        let mut all = self.listed_networks()?.into_iter();
        let own = all.find(|n| n.name == render::network(app));
        Ok(own.and_then(|n| Some(n.subnets.into_iter().next()?.subnet)))
    }

    /// Every network by name, and whether it is ours.
    fn networks(&mut self, machine: &str) -> Result<BTreeMap<String, bool>, String> {
        let all = self.listed_networks()?;
        Ok(all
            .into_iter()
            .map(|n| {
                let ours = n
                    .labels
                    .is_some_and(|l| l.get(MACHINE).is_some_and(|m| m == machine));
                (n.name, ours)
            })
            .collect())
    }

    fn rendered(
        &mut self,
        plan: &Plan,
        id: &str,
        app: &App,
        places: &Places,
    ) -> Result<Vec<(String, Rendered)>, String> {
        let secrets = self.held(id, app)?;
        let proxy = match app.asks_for_proxy() {
            true => self.range(id)?,
            false => None,
        };
        let (files, private, root) = (self.m.files(), self.m.private(), self.m.root());
        let here = Here {
            machine: &plan.machine,
            timezone: plan.timezone.as_deref(),
            files: &files,
            private: &private,
            proxy: proxy.as_deref(),
            state: &self.state,
            root: &root,
            places,
            secrets: &secrets,
        };
        in_order(app)
            .into_iter()
            .map(|(name, r)| Ok((name.clone(), render::run(id, app, name, r, &here)?)))
            .collect()
    }

    /// Why a folder kept elsewhere cannot be used now, in a person's words;
    /// true when only that person can put it right, not a disk's return.
    fn elsewhere(
        &mut self,
        app: &App,
        name: &str,
        f: &Folder,
        at: &Found,
    ) -> Option<(bool, String)> {
        let path = at.path.as_str();
        if at.disk.is_some() && self.m.disk(path) != at.disk {
            return Some((
                false,
                format!(
                    "Waiting for the disk with {path}. Connect it, and the app starts by itself."
                ),
            ));
        }
        match self.m.look(path) {
            Look::Folder => {}
            Look::Nothing if at.disk.is_some() => {
                return Some((
                    false,
                    format!(
                        "The disk is here, but the folder {path} is not on it. Put it back, and the app starts by itself."
                    ),
                ))
            }
            Look::Nothing => {
                return Some((
                    true,
                    format!("The folder {path} is not there. Put it back, and the app starts by itself."),
                ))
            }
            Look::Other(what) => return Some((true, format!("{path} {what}."))),
        }
        let mut mounts = app.runs.values().flat_map(|r| &r.mounts);
        let writes = mounts.any(|m| m.folder.as_deref() == Some(name) && !m.read_only);
        let (user, group) = render::owner(f);
        let asked = self.podman(&[
            "unshare",
            "setpriv",
            &format!("--reuid={user}"),
            &format!("--regid={group}"),
            "--clear-groups",
            "--",
            "test",
            if writes { "-w" } else { "-r" },
            path,
        ]);
        if asked.is_ok() {
            return None;
        }
        let id = match self.m.host_id(user) {
            Ok(id) => id,
            Err(e) => return Some((true, e)),
        };
        let (does, may) = if writes {
            ("change", "rwX")
        } else {
            ("open", "rX")
        };
        Some((
            true,
            format!(
                "The app may not {does} the folder {path}. {}",
                self.m.give(id, may, path)
            ),
        ))
    }

    /// An app's secrets that are here, by name.
    fn held(&mut self, id: &str, app: &App) -> Result<BTreeMap<String, String>, String> {
        let mut all = BTreeMap::new();
        for name in app.secrets.keys() {
            if let Some(text) = self.m.secret(id, name)? {
                all.insert(name.clone(), text);
            }
        }
        Ok(all)
    }

    /// A secret's value is here, and is one.
    fn holds(&mut self, app: &str, name: &str) -> Result<bool, String> {
        let text = self.m.secret(app, name)?.unwrap_or_default();
        let value = |l: &str| l.split_once('=').is_some_and(|(_, v)| !v.is_empty());
        Ok(text.lines().any(value))
    }

    /// Every secret of `plan` that is made here: made if it never was, and
    /// noted once its value is there. One that was made and is gone is left
    /// alone (`lost`).
    fn make_secrets(&mut self, plan: &Plan) -> Result<(), String> {
        for (id, app) in &plan.apps {
            for (name, s) in &app.secrets {
                let (Source::Generated, Some(variable)) = (s.source, &s.variable) else {
                    continue;
                };
                let noted = self.m.made(id, name).is_some();
                match self.holds(id, name) {
                    Ok(true) => {}
                    Ok(false) if !noted => self.m.mint(id, name, variable)?,
                    // Its app waits, and the others do not.
                    _ => continue,
                }
                // The value is there, so the app may run; the next look
                // writes what could not be written now.
                if !noted {
                    if let Err(e) = self.m.note_made(id, name) {
                        tracing::warn!(app = %id, secret = %name, error = %e, "containers: not noted that this secret was made");
                    }
                }
            }
        }
        Ok(())
    }

    /// Why an app cannot start without a secret: one that was made here is
    /// gone, or one its settings name has no value to fill in.
    fn lost(&mut self, id: &str, app: &App) -> Option<String> {
        for (name, s) in &app.secrets {
            if s.source != Source::Generated {
                continue;
            }
            match self.holds(id, name) {
                Ok(true) => continue,
                Ok(false) => {}
                Err(why) => return Some(why),
            }
            if let Some(when) = self.m.made(id, name) {
                let on = crate::time::day(&when).map_or(String::new(), |d| format!(" on {d}"));
                return Some(format!(
                    "Its secret \"{name}\" is missing. Daedalus made it{on} and will not make another, because the old one opens what the app has kept. Bring {} back from a copy, and the app starts by itself.",
                    self.m.secret_path(id, name)
                ));
            }
        }
        match self.held(id, app) {
            Ok(held) => render::unmet(app, &held, |name| self.m.secret_path(id, name)),
            Err(why) => Some(why),
        }
    }

    /// The apps of `plan` that have to wait, for a folder or a secret that
    /// is gone, and why.
    pub fn waits(&mut self, plan: &Plan) -> Result<BTreeMap<String, String>, String> {
        let (root, places) = (self.m.root(), self.m.places()?);
        let mut waiting = BTreeMap::new();
        for (id, app) in &plan.apps {
            for (name, f) in &app.folders {
                let why = match places::find(&root, &places, id, name, f) {
                    Ok(at) if at.recorded => self.elsewhere(app, name, f, &at).map(|(_, why)| why),
                    Ok(_) => None,
                    Err(why) => Some(format!("Waiting: {why}.")),
                };
                if let Some(why) = why {
                    waiting.insert(id.clone(), why);
                    break;
                }
            }
            if !waiting.contains_key(id) {
                if let Some(why) = self.lost(id, app) {
                    waiting.insert(id.clone(), why);
                }
            }
        }
        Ok(waiting)
    }

    /// Record that a folder of `app` is at `at`, on the disk that is there
    /// now, or with None that it is in the Daedalus folder again. Nothing is
    /// moved.
    pub fn place(&mut self, app: &str, folder: &str, at: Option<&str>) -> Result<(), String> {
        let mut places = self.m.places()?;
        let root = self.m.root();
        if folder.contains('/') || ![app, folder].iter().all(|n| render::path(&format!("/{n}"))) {
            return Err(format!(
                "{app} {folder} is not an app and one of its folders"
            ));
        }
        match at {
            Some(at) => {
                if !render::path(at) {
                    return Err(format!("{at} is not a whole path, from / on"));
                }
                if render::overlap(at, &root) {
                    return Err(format!("{at} is Daedalus's own folder, or around it"));
                }
                if let Some(why) = self.m.off_limits(at) {
                    return Err(why);
                }
                match self.m.look(at) {
                    Look::Folder => {}
                    Look::Nothing => return Err(format!("{at} is not there")),
                    Look::Other(what) => return Err(format!("{at} {what}")),
                }
                let place = Place {
                    at: at.into(),
                    disk: self.m.disk(at),
                };
                places
                    .entry(app.into())
                    .or_default()
                    .insert(folder.into(), place);
            }
            None => {
                let was = places.get_mut(app).and_then(|p| p.remove(folder));
                if was.is_none() {
                    return Err(format!("no place was recorded for {folder} of {app}"));
                }
                places.retain(|_, p| !p.is_empty());
            }
        }
        if let Some(plan) = self.state.current.clone() {
            let no = render::refusals(&plan, &root, &places);
            if !no.is_empty() {
                return Err(no.join("; "));
            }
        }
        self.m
            .save_places(&places)
            .map_err(|e| format!("it was not recorded: {e}"))?;
        self.keep().map_err(|e| format!("it is recorded, but {e}"))
    }

    /// Why a folder in the Daedalus folder cannot be used, if so.
    fn folder_refusal(&mut self, app: &str, path: &str) -> Option<String> {
        match (self.m.look(path), self.state.folders.get(path)) {
            (Look::Other(what), _) => Some(format!("{path} {what}")),
            (_, Some(made)) if made.app != app => Some(format!("{path} is {}'s folder", made.app)),
            (_, Some(_)) => None,
            (Look::Folder, None) => Some(format!(
                "{path} is there already, and was not made here: move it away first"
            )),
            (Look::Nothing, None) => self
                .state
                .folders
                .iter()
                .find(|(p, made)| made.app != app && render::overlap(p, path))
                .map(|(p, made)| format!("{path} overlaps {}'s folder {p}", made.app)),
        }
    }

    /// Make a folder, or give it to who the plan says now.
    fn folder(&mut self, app: &str, path: &str, f: &Folder) -> Result<(), String> {
        let owner = render::owner(f);
        if let Some(why) = self.folder_refusal(app, path) {
            return Err(why);
        }
        // Said before it is made, so an interrupted one is known as ours.
        if !self.state.folders.contains_key(path) {
            let made = Made {
                app: app.into(),
                owner: None,
            };
            self.state.folders.insert(path.into(), made);
            self.save()?;
        }
        let there = self.m.look(path) == Look::Folder;
        if there && self.state.folders[path].owner == Some(owner) {
            return Ok(());
        }
        // Nobody's while it changes hands: interrupted, it is done again.
        if let Some(made) = self.state.folders.get_mut(path) {
            made.owner = None;
        }
        self.save()?;
        if !there {
            self.podman(&["unshare", "mkdir", "-p", "--", path])?;
        }
        let ids = format!("{}:{}", owner.0, owner.1);
        self.podman(&["unshare", "chown", "-h", &ids, "--", path])?;
        if let Some(made) = self.state.folders.get_mut(path) {
            made.owner = Some(owner);
        }
        self.save()
    }

    /// The apps of `plan` that are new here, or have another image or more
    /// memory than they had, with the memory they say they need more; and what
    /// was given before and stays.
    fn added(&self, plan: &Plan) -> (Added, u64) {
        let memory = |a: &App| -> u64 {
            let limits = a.runs.values().filter_map(|r| r.limits.as_ref());
            limits.filter_map(|l| l.memory_mb).sum::<u64>() * MB
        };
        let images =
            |a: &App| -> BTreeSet<String> { a.runs.values().map(|r| r.image.clone()).collect() };
        let (mut added, mut kept) = (Added::default(), 0);
        for (id, app) in &plan.apps {
            let had = self.state.current.as_ref().and_then(|p| p.apps.get(id));
            let (now, before) = (memory(app), had.map_or(0, memory));
            kept += now.min(before);
            if had.is_none_or(|h| images(h) != images(app)) || now > before {
                added.names.push(app.name.clone());
                added.memory += now.saturating_sub(before);
            }
        }
        (added, kept)
    }

    /// Whether this computer has what the apps `plan` adds need, before
    /// anything of them is here. One that only takes apps away is not asked.
    pub fn may_add(&mut self, plan: &Plan) -> Result<(), String> {
        let (added, kept) = self.added(plan);
        if added.names.is_empty() {
            return Ok(());
        }
        for (id, app) in &plan.apps {
            let why = self.tested.no_build(id, app, self.m.architecture());
            if let Some(why) = why.filter(|_| added.names.contains(&app.name)) {
                return Err(nothing_started(&format!("{why}.")));
            }
        }
        let all = checks::adding(&self.m.here(), &added, kept);
        checks::wrong(&all).map_or(Ok(()), |why| Err(nothing_started(&why)))
    }

    /// Whether the images of `plan` that are not here yet fit.
    fn fits(&mut self, plan: &Plan, architecture: &str) -> Result<(), String> {
        let mut bring = BTreeSet::new();
        let runs = plan.apps.values().flat_map(|a| {
            let images = a.runs.values().filter_map(|r| render::image(&r.image));
            images.map(|i| (i, &a.name))
        });
        let images: BTreeMap<_, _> = runs.collect();
        for (image, name) in &images {
            if self.podman(&["image", "exists", image]).is_err() {
                let layers = self.m.layers(image, architecture).map_err(|e| {
                    let from = image.split('/').next().unwrap_or(image);
                    nothing_started(&match e == checks::NO_BUILD {
                        true => format!("{}.", tested::no_build(name, architecture)),
                        false => format!("{name} could not be downloaded from {from}: {e}."),
                    })
                })?;
                bring.extend(layers);
            }
        }
        if bring.is_empty() {
            return Ok(());
        }
        self.room_for(plan, &bring.into_iter().collect::<Vec<_>>())
    }

    fn room_for(&mut self, plan: &Plan, bring: &[Layer]) -> Result<(), String> {
        let (added, _) = self.added(plan);
        let (here, free) = (self.m.here(), self.m.room());
        let c = checks::fits(&here, &added, bring, free);
        c.wrong.map_or(Ok(()), |why| Err(nothing_started(&why)))
    }

    /// Set a port aside for every address that has none, where they have one.
    fn set_ports(&mut self, plan: &Plan) -> Result<(), String> {
        if !self.m.publishes() {
            self.state.ports.clear();
            return Ok(());
        }
        for key in render::ports(plan) {
            if self.state.ports.contains_key(&key) {
                continue;
            }
            let taken: BTreeSet<u16> = self.state.ports.values().copied().collect();
            let port = render::PORTS
                .into_iter()
                .find(|p| !taken.contains(p))
                .ok_or("no port is free")?;
            self.state.ports.insert(key, port);
        }
        Ok(())
    }

    fn pull(&mut self, reference: &str) -> Result<(), String> {
        if self.podman(&["image", "exists", reference]).is_ok() {
            return Ok(());
        }
        self.state.images.insert(reference.into());
        self.save()?;
        self.m
            .podman(&words(&["pull", "--quiet", reference]), None, PULL)
            .map(|_| ())
            .map_err(|e| format!("{reference} was not pulled: {e}"))
    }

    /// The image starts a small init process itself, which has to be the first
    /// one there: such a run gets none.
    fn own_init(&mut self, r: &Rendered) -> Result<bool, String> {
        type Words = Option<Vec<String>>;
        let text = self.podman(&[
            "image",
            "inspect",
            "--format=[{{json .Config.Entrypoint}},{{json .Config.Cmd}}]",
            &r.image,
        ])?;
        let (entry, command): (Words, Words) = serde_json::from_str(&text)
            .map_err(|e| format!("podman image inspect answered: {e}"))?;
        let entry = entry.unwrap_or_default();
        let words = [&entry, &r.arguments, &command.unwrap_or_default()];
        let first = words.into_iter().flatten().next();
        let name = first.map_or("", |w| w.rsplit('/').next().unwrap_or(w));
        Ok(OWN_INITS.lines().any(|l| l == name))
    }

    /// `podman run`, what was there under its name removed.
    fn run(&mut self, r: &Rendered) -> Result<(), String> {
        let init = !self.own_init(r)?;
        let args = |init: bool| {
            let init = init.then(|| "--init".to_string());
            let end = std::iter::once(&r.image).chain(&r.arguments);
            let all = r.args.iter().cloned().chain(init);
            all.chain(end.cloned()).collect::<Vec<_>>()
        };
        let ran = self.m.podman(&args(init), r.env.as_deref(), QUICK);
        match ran {
            // An older computer may have podman without its init program.
            Err(e) if init && (e.contains("catatonit") || e.contains("container-init")) => {
                tracing::warn!(container = %r.name, "containers: it runs without a small init process, which podman on this computer does not have (the package catatonit)");
                self.m.podman(&args(false), r.env.as_deref(), QUICK)
            }
            ran => ran,
        }
        .map(|_| ())
    }

    /// Ask a run how it is: up, and answering where the plan says it is ready.
    fn see(&mut self, plan: &Plan, id: &str, run: &str) -> Result<Seen, String> {
        let text = self.podman(&[
            "container",
            "inspect",
            "--format={{.State.Running}} {{.RestartCount}} {{.State.Pid}} {{range .NetworkSettings.Networks}}{{.IPAddress}} {{end}}",
            &render::container(id, run),
        ])?;
        let mut words = text.split_whitespace();
        let mut word = || words.next().unwrap_or_default();
        let (running, restarts, pid, address) = (word(), word(), word(), word());
        let mut not = (running != "true").then(|| "is not running".to_string());
        if let (None, Some(ready)) = (&not, &plan.apps[id].runs[run].ready) {
            let (port, path) = (ready.port.to_string(), ready.path.as_deref());
            // In its own network: nothing of it is published for this.
            let asked = self.podman(&[
                "unshare",
                "nsenter",
                &format!("--net=/proc/{pid}/ns/net"),
                "timeout",
                "5",
                "bash",
                "-c",
                ANSWERS,
                "answers",
                address,
                &port,
                path.unwrap_or_default(),
            ]);
            if asked.is_err() {
                let at = path.map_or(String::new(), |p| format!(" at {p}"));
                not = Some(format!("does not answer{at} on port {port}"));
            }
        }
        Ok(Seen {
            not,
            dies: restarts.parse().unwrap_or(0) >= RESTARTS,
        })
    }

    /// Why a run may not start yet: a part it starts after is not ready. An
    /// error when that one never will be.
    fn not_yet(
        &mut self,
        plan: &Plan,
        id: &str,
        run: &str,
        left: &[(String, String, Rendered)],
    ) -> Result<Option<String>, String> {
        for on in &plan.apps[id].runs[run].depends_on {
            let not = if left.iter().any(|(i, r, _)| i == id && r == on) {
                "has not started".into()
            } else {
                let seen = self.see(plan, id, on)?;
                let Some(not) = seen.not else { continue };
                if seen.dies {
                    let said = self.last_line(plan, id, on);
                    return Err(format!(
                        "apps.{id}.runs.{on} stops as soon as it starts{said}"
                    ));
                }
                not
            };
            return Ok(Some(format!(
                "its part \"{run}\" waits for \"{on}\", which {not}"
            )));
        }
        Ok(None)
    }

    /// Make what runs what `plan` says; answers with the runs it touched.
    /// Nothing the plan does not name is removed here (`prune`). A part that
    /// starts after another one is waited for with `wait`; without, it is left
    /// for the next look, so no app is held up by another.
    pub(super) fn up(
        &mut self,
        plan: &Plan,
        wait: bool,
    ) -> Result<BTreeSet<(String, String)>, String> {
        let mut touched = BTreeSet::new();
        let mut todo = Vec::new();
        if wait {
            // A person asks for it now.
            self.crashes.clear();
        }
        self.set_ports(plan)?;
        self.save()?;
        let have = self.containers(&plan.machine)?;
        let networks = self.networks(&plan.machine)?;
        let (root, places) = (self.m.root(), self.m.places()?);
        self.make_secrets(plan)?;
        self.waiting = self.waits(plan)?;
        // Every folder before any app: one app's may be lent to another.
        for (id, app) in &plan.apps {
            for (name, f) in app.folders.iter().filter(|(_, f)| f.owner == *id) {
                let at = |e| format!("apps.{id}.folders.{name}: {e}");
                let found = places::find(&root, &places, id, name, f).map_err(at)?;
                if !found.recorded {
                    self.folder(id, &found.path, f).map_err(at)?;
                }
            }
        }
        for (id, app) in &plan.apps {
            if self.waiting.contains_key(id) {
                for name in app.runs.keys().map(|r| render::container(id, r)) {
                    if have.get(&name).is_some_and(|c| c.ours && c.running) {
                        self.m.podman(&words(&["stop", &name]), None, STOP)?;
                    }
                }
                continue;
            }
            let net = render::network(id);
            match networks.get(&net) {
                Some(true) => {}
                Some(false) => return Err(format!("the network {net} was not made here")),
                None => {
                    let label = format!("--label={MACHINE}={}", plan.machine);
                    // No way from one app's network to another's.
                    self.podman(&["network", "create", "--opt=isolate=true", &label, &net])?;
                }
            }
            let (files, private) = (self.m.files(), self.m.private());
            for text in app.files.values().filter_map(|f| f.text.as_ref()) {
                if let Filled::Text(words) = text {
                    let path = render::file(&files, &private, id, text);
                    self.m.write_file(&path, words)?;
                }
            }
            for (name, r) in self.rendered(plan, id, app, &places)? {
                // Before any start: after a boot they are gone.
                for (path, text) in &r.files {
                    self.m.write_file(path, text)?;
                }
                let was = have.get(&r.name);
                if was.is_some_and(|c| !c.ours) {
                    return Err(format!("the container {} was not made here", r.name));
                }
                let runs = was.is_some_and(|c| c.running);
                let now = self.m.now();
                if (self.crashes.get_mut(&r.name)).is_some_and(|all| all.held(now)) {
                    let why = format!(
                        "Its part \"{name}\" keeps stopping. It is tried again every minute."
                    );
                    self.waiting.insert(id.clone(), why);
                    // A stop between two of podman's own starts would not hold.
                    if was.is_some() {
                        self.remove(&r.name)?;
                    }
                    continue;
                }
                if runs && was.is_some_and(|c| c.revision == r.revision) {
                    continue;
                }
                todo.push((id.clone(), name, r));
            }
        }
        let mut waited = Duration::ZERO;
        let mut failed = None;
        loop {
            let (mut left, mut why) = (Vec::new(), BTreeMap::new());
            for (id, name, r) in std::mem::take(&mut todo) {
                let held = match self.not_yet(plan, &id, &name, &left) {
                    // The other apps are not to suffer for this one.
                    Err(e) if !wait => Some(e),
                    held => held?,
                };
                if let Some(held) = held {
                    why.entry(id.clone()).or_insert(held);
                    left.push((id, name, r));
                    continue;
                }
                if let Err(e) = self.start(&r, have.get(&r.name)) {
                    let e = format!("apps.{id}.runs.{name} did not start: {e}");
                    // Nor for this.
                    if wait || self.m.stopping() {
                        return Err(e);
                    }
                    failed.get_or_insert(e);
                    left.push((id, name, r));
                    continue;
                }
                if have.contains_key(&r.name) {
                    // It ended, and podman did not start it.
                    let all = self.crashes.entry(r.name.clone()).or_default();
                    all.at.push(self.m.now());
                }
                touched.insert((id, name));
                waited = Duration::ZERO;
            }
            let Some((id, held)) = why.first_key_value() else {
                return failed.map_or(Ok(touched), Err);
            };
            if !wait {
                let words = |(id, held)| (id, format!("Not all of it runs yet: {held}."));
                for (id, held) in why.into_iter().map(words) {
                    self.waiting.entry(id).or_insert(held);
                }
                return failed.map_or(Ok(touched), Err);
            }
            if self.m.stopping() {
                return Err("stopped while it was starting".into());
            }
            if waited >= SETTLE {
                return Err(format!("apps.{id}: {held}, and did not in three minutes"));
            }
            self.m.sleep(LOOK);
            waited += LOOK;
            todo = left;
        }
    }

    /// The container `was`, started again, or a new one in its place.
    fn start(&mut self, r: &Rendered, was: Option<&Have>) -> Result<(), String> {
        let same = was.is_some_and(|c| c.revision == r.revision && !c.lost);
        if same && self.podman(&["start", &r.name]).is_ok() {
            return Ok(());
        }
        self.pull(&r.image)?;
        if was.is_some() {
            self.remove(&r.name)?;
        }
        self.run(r)
    }

    /// Stopped in the time it asked for, and gone.
    fn remove(&mut self, container: &str) -> Result<(), String> {
        let args = words(&["rm", "--force", "--volumes", container]);
        if let Some(all) = self.crashes.get_mut(container) {
            all.seen = Some(0);
        }
        self.m.podman(&args, None, STOP).map(|_| ())
    }

    /// Remove what was made here and no plan kept names: containers and
    /// networks beside `keep`, then files, images and ports nothing would
    /// go back to. Folders stay.
    pub(super) fn prune(&mut self, keep: &Plan) -> Result<(), String> {
        let runs: BTreeSet<String> = keep
            .apps
            .iter()
            .flat_map(|(id, a)| a.runs.keys().map(move |r| render::container(id, r)))
            .collect();
        for (name, c) in self.containers(&keep.machine)? {
            if c.ours && !runs.contains(&name) {
                self.remove(&name)?;
            }
        }
        for (name, ours) in self.networks(&keep.machine)? {
            if ours && !keep.apps.keys().any(|id| render::network(id) == name) {
                self.podman(&["network", "rm", &name])?;
            }
        }
        let plans: Vec<Plan> = [&self.state.previous, &self.state.current, &self.state.next]
            .into_iter()
            .flatten()
            .chain([keep])
            .cloned()
            .collect();
        let (dir, private) = (self.m.files(), self.m.private());
        let (mut files, mut images, mut ports) =
            (BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
        for p in &plans {
            ports.extend(render::ports(p));
            for (id, a) in &p.apps {
                images.extend(a.runs.values().filter_map(|r| render::image(&r.image)));
                let texts = a.files.values().filter_map(|f| f.text.as_ref());
                files.extend(texts.map(|t| render::file(&dir, &private, id, t)));
            }
        }
        self.m.keep_files(&files);
        for image in self.state.images.clone() {
            if !images.contains(&image) {
                // One that was never pulled whole is no image to remove.
                if self.podman(&["image", "exists", &image]).is_ok() {
                    self.podman(&["image", "rm", &image])?;
                }
                self.state.images.remove(&image);
            }
        }
        self.state.ports.retain(|k, _| ports.contains(k));
        self.save()
    }

    /// Wait until every run in `touched` is up and its addresses answer.
    fn settle(&mut self, plan: &Plan, touched: &BTreeSet<(String, String)>) -> Result<(), String> {
        let mut steady = 0;
        let mut waited = Duration::ZERO;
        loop {
            if self.m.stopping() {
                return Err("stopped while it was starting".into());
            }
            let mut waiting = None;
            for (id, run) in touched {
                let at = format!("apps.{id}.runs.{run}");
                let seen = self.see(plan, id, run)?;
                if seen.dies {
                    let said = self.last_line(plan, id, run);
                    return Err(format!("{at} stops as soon as it starts{said}"));
                }
                if let Some(not) = seen.not {
                    waiting.get_or_insert(format!("{at} {not}"));
                }
            }
            let probes = self.probes(plan);
            for (id, run, p) in probes {
                if touched.contains(&(id, run)) && !self.m.answers(&p.host, &p.path) {
                    waiting.get_or_insert(format!("{} does not answer at {}", p.name, p.path));
                }
            }
            steady = if waiting.is_none() { steady + 1 } else { 0 };
            // Twice: one that dies at once can be seen alive once.
            if steady >= 2 {
                return Ok(());
            }
            if waited >= SETTLE {
                return Err(waiting.unwrap_or_else(|| "it does not stay up".into()));
            }
            self.m.sleep(LOOK);
            waited += LOOK;
        }
    }

    /// `: ` and the last line a run wrote, unless one of its app's secrets is
    /// in it.
    fn last_line(&mut self, plan: &Plan, id: &str, run: &str) -> String {
        let wrote = self
            .m
            .wrote(&render::container(id, run))
            .unwrap_or_default();
        let Some(line) = wrote.lines().map(str::trim).rfind(|l| !l.is_empty()) else {
            return String::new();
        };
        for name in plan.apps[id].secrets.keys() {
            let held = self.m.secret(id, name).ok().flatten().unwrap_or_default();
            let mut values = held.lines().filter_map(|l| Some(l.split_once('=')?.1));
            if values.any(|v| !v.is_empty() && line.contains(v)) {
                return String::new();
            }
        }
        let line = line.chars().filter(|c| !c.is_control()).take(200);
        format!(": {}", line.collect::<String>())
    }

    /// Where a port of a run answers, for `os::containers::connect`. None: no
    /// port was set aside for it.
    pub fn at(&self, app: &str, run: &str, port: u16) -> Option<String> {
        if !self.m.publishes() {
            return Some(format!("{}:{port}", render::container(app, run)));
        }
        let port = self.state.ports.get(&render::port_key(app, run, port))?;
        Some(port.to_string())
    }

    /// Each address with something to GET, and the run behind it.
    fn probes(&self, plan: &Plan) -> Vec<(String, String, Probe)> {
        let mut all = Vec::new();
        for (id, app) in &plan.apps {
            for (name, a) in &app.addresses {
                let at = self.at(id, &a.run, a.port);
                if let (Some(host), Some(path)) = (at, &a.health) {
                    let probe = Probe {
                        name: format!("apps.{id}.addresses.{name}"),
                        host,
                        path: path.clone(),
                    };
                    all.push((id.clone(), a.run.clone(), probe));
                }
            }
        }
        all
    }

    /// Every address of the plan that runs, for `observe`.
    pub fn current_probes(&self) -> Vec<Probe> {
        let Some(plan) = &self.state.current else {
            return Vec::new();
        };
        self.probes(plan).into_iter().map(|(_, _, p)| p).collect()
    }

    /// The current plan running and nothing else, `next` forgotten.
    fn back(&mut self, wait: bool) -> Result<BTreeSet<(String, String)>, String> {
        let Some(machine) = self.machine().map(String::from) else {
            return Ok(BTreeSet::new());
        };
        let plan = self
            .state
            .current
            .clone()
            .unwrap_or_else(|| nothing(&machine));
        let touched = self.up(&plan, wait)?;
        self.state.next = None;
        self.prune(&plan)?;
        Ok(touched)
    }

    /// Finish what an interruption left: a plan half applied is taken back.
    /// True when there was one.
    pub fn recover(&mut self) -> Result<bool, String> {
        self.finish_removing()?;
        let interrupted = self.state.next.is_some();
        if interrupted {
            self.back(false)?;
        }
        Ok(interrupted)
    }

    /// The current plan, running: what died or was removed by hand is
    /// started again. After a boot that is everything.
    pub fn keep(&mut self) -> Result<(), String> {
        if self.state.current.is_some() {
            self.back(false)?;
        }
        Ok(())
    }

    /// Nothing runs and nothing is half done.
    pub fn idle(&self) -> bool {
        self.state.next.is_none()
            && self.state.removing.is_none()
            && (self.state.current.as_ref()).is_none_or(|p| p.apps.is_empty())
    }

    /// The record of everything here was removed with it.
    pub fn forget(&mut self) {
        self.state = State::default();
        self.saved = State::default();
        self.waiting.clear();
    }

    /// What runs here once `c` is carried out. The computer keeps the name
    /// its containers have, whatever the home calls it today.
    pub fn merged(&self, c: &Carry) -> Plan {
        let mut plan = c.put.clone();
        for (id, app) in &mut plan.apps {
            let now = self.state.current.as_ref().and_then(|p| p.apps.get(id));
            let had = now.map(images);
            if let Some(had) = had.or_else(|| self.state.moved.get(id).cloned()) {
                self.tested.not_back(id, app, &had);
            }
        }
        let Some(now) = self.state.current.as_ref().filter(|p| !p.apps.is_empty()) else {
            return plan;
        };
        for route in plan.apps.values_mut().filter_map(|a| a.route.as_mut()) {
            if route.door.as_ref() == Some(&plan.machine) {
                route.door = Some(now.machine.clone());
            }
        }
        plan.machine = now.machine.clone();
        plan.timezone = now.timezone.clone();
        let stays = |id: &String| !c.going.contains(id);
        for (id, app) in now.apps.iter().filter(|(id, _)| stays(id)) {
            plan.apps.entry(id.clone()).or_insert_with(|| app.clone());
        }
        for (thing, number) in now.homes.iter().filter(|(id, _)| stays(id)) {
            plan.homes.entry(thing.clone()).or_insert(*number);
        }
        plan
    }

    /// Carry out what the home ordered. Done again, it changes nothing.
    pub fn carry(&mut self, c: &Carry) -> Result<(), String> {
        let plan = self.merged(c);
        for id in &c.delete {
            let borrows = |(_, a): &(&String, &App)| a.folders.values().any(|f| f.owner == *id);
            let mut others = plan.apps.iter().filter(|(other, _)| *other != id);
            if let Some((_, a)) = others.find(borrows) {
                return Err(format!("{} uses its folders. Nothing was removed.", a.name));
            }
            if plan.apps.contains_key(id) {
                return Err(format!("{id} is to run and to go. Nothing was done."));
            }
        }
        // The power went in the middle of a first start: a database half made
        // is one no app starts on, so it is made again from nothing.
        self.recover()?;
        let runs = self.state.current.iter().flat_map(|p| p.apps.keys());
        let runs: BTreeSet<_> = runs.cloned().collect();
        for id in c.fresh.difference(&runs) {
            self.empty(id)?;
        }
        if self.state.current.is_some() || !plan.apps.is_empty() {
            let did = self.check(&plan).and_then(|_| self.apply());
            if did.is_err() && !self.m.stopping() {
                let runs = self.state.current.iter().flat_map(|p| p.apps.keys());
                let runs: BTreeSet<_> = runs.cloned().collect();
                for id in c.fresh.difference(&runs) {
                    let gone = self.empty(id).and_then(|()| self.m.forget_secrets(id));
                    if let Err(e) = gone {
                        tracing::warn!(app = %id, error = %e, "containers: a start that failed left something");
                    }
                }
            }
            did?;
        }
        c.delete.iter().try_for_each(|id| self.delete(id))
    }

    /// An app that is off, and all it kept, gone (goes.rs).
    fn delete(&mut self, app: &str) -> Result<(), String> {
        // Nothing goes back to an app whose data is gone.
        let had = self.state.previous.as_ref();
        if had.is_some_and(|p| p.apps.contains_key(app)) {
            self.state.previous = None;
            self.save()?;
            if let Some(plan) = self.state.current.clone() {
                self.prune(&plan)?;
            }
        }
        self.wipe(app)
    }

    /// The folders made here for an app that never ran, gone.
    fn empty(&mut self, app: &str) -> Result<(), String> {
        let within = format!("{}/", self.m.root());
        let made = self.state.folders.iter();
        let made = made.filter(|(path, made)| made.app == app && path.starts_with(&within));
        for path in made.map(|(path, _)| path.clone()).collect::<Vec<_>>() {
            let args = words(&["unshare", "rm", "-rf", "--one-file-system", "--", &path]);
            self.m
                .podman(&args, None, PULL)
                .map_err(|e| format!("its data is not all gone: {e}"))?;
            // What held them, once it is empty; it stays while it is not.
            let over = path.rsplit_once('/').map_or("", |(over, _)| over);
            if over.starts_with(&within) {
                let _ = self.podman(&["unshare", "rmdir", "--", over]);
            }
            self.state.folders.remove(&path);
            self.save()?;
        }
        Ok(())
    }

    /// Everything made here gone, but the folders, what is kept of them and
    /// the secrets.
    pub fn off(&mut self) -> Result<(), String> {
        self.finish_removing()?;
        let machine = match self.machine() {
            Some(m) => m.to_string(),
            // Checked and never applied: its images alone.
            None if !self.state.images.is_empty() => String::new(),
            None => return Ok(()),
        };
        let none = nothing(&machine);
        // Saved with a plan that names nothing: interrupted, it goes on.
        self.state.current = Some(none.clone());
        self.state.previous = None;
        self.state.next = None;
        self.save()?;
        if self.m.bare() {
            self.state.images.clear();
            self.state.ports.clear();
        } else {
            self.prune(&none)?;
        }
        self.state.current = None;
        self.save()
    }
}

/// What a plan may ask of a computer without NixOS.
pub fn carries(need: Need) -> bool {
    match need {
        Need::OthersFolder
        | Need::Files
        | Need::Limits
        | Need::Secret(Source::Entered | Source::Generated)
        | Need::Metrics
        | Need::OpenGet
        | Need::Open
        | Need::Dashboards
        | Need::HomeNetwork
        | Need::Models
        | Need::MayBePublic => true,
        // The front opens nothing to people who are not known (10.8), nor
        // one app to another.
        Need::Public
        | Need::OthersDoor
        | Need::Secret(Source::Database | Source::Mail)
        | Need::WaitsFor
        | Need::WaitsForSignIn
        | Need::HealthKey
        | Need::Isolated
        | Need::SignedInAs
        | Need::Clients
        | Need::OthersAddress
        | Need::Native(_) => false,
    }
}

impl<M: Machine> Runner for Containers<M> {
    fn name(&self) -> &'static str {
        "containers"
    }

    /// What a container cannot be, or this machine has nothing for. The
    /// sign-in, the public route and the drawings are the Controller's: they
    /// ask nothing here, but for telling the app who signed in, which the front
    /// does not yet.
    fn supports(&self, need: Need) -> bool {
        carries(need)
    }

    fn prepare(&mut self, plan: &Plan) -> Result<Checked, String> {
        self.checked = None;
        let refuse = |no: Vec<String>| {
            format!(
                "plan for {}: {}. Nothing was started.",
                plan.machine,
                no.join("; ")
            )
        };
        let (root, places) = (self.m.root(), self.m.places()?);
        let mut no = render::refusals(plan, &root, &places);
        let runs_for = self.state.current.as_ref().filter(|p| !p.apps.is_empty());
        if let Some(other) = runs_for.filter(|p| p.machine != plan.machine) {
            no.push(format!("this computer runs the plan of {}", other.machine));
        }
        if let Some(had) = &self.state.current {
            no.extend(plan.older_than(had));
        }
        if !no.is_empty() {
            return Err(refuse(no));
        }
        let ready = self.m.ready()?;
        self.recover()?;

        let containers = self.containers(&plan.machine)?;
        let networks = self.networks(&plan.machine)?;
        for (id, app) in &plan.apps {
            if networks.get(&render::network(id)) == Some(&false) {
                let net = render::network(id);
                no.push(format!("the network {net} is there, and was not made here"));
            }
            for (name, f) in &app.folders {
                let found = places::find(&root, &places, id, name, f)?;
                // A disk that is away is waited for, not refused.
                let why = if found.recorded {
                    let why = self.elsewhere(app, name, f, &found);
                    why.filter(|(theirs, _)| *theirs).map(|(_, why)| why)
                } else if f.owner == *id {
                    self.folder_refusal(id, &found.path)
                } else {
                    None
                };
                no.extend(why.map(|why| format!("apps.{id}.folders.{name}: {why}")));
            }
            let before = no.len();
            for (name, s) in &app.secrets {
                let at = format!("apps.{id}.secrets.{name}");
                match (s.source, &s.variable) {
                    // Made below, or waited for (`lost`).
                    (Source::Generated, Some(_)) => {}
                    (Source::Generated, None) => no.push(format!("{at}: it names no variable")),
                    _ if self.m.secret(id, name)?.is_some() => {}
                    _ => no.push(format!("{at}: its value is not on this computer")),
                }
            }
            if no.len() == before {
                let mut held = self.held(id, app)?;
                // One that is made below has a value then.
                for (name, s) in &app.secrets {
                    if let (Source::Generated, Some(v)) = (s.source, &s.variable) {
                        let soon = || format!("{v}=x");
                        held.entry(name.clone()).or_insert_with(soon);
                    }
                }
                let why = render::unmet(app, &held, |name| self.m.secret_path(id, name));
                no.extend(why.map(|why| format!("apps.{id}: {why}")));
            }
            for (name, r) in &app.runs {
                let own = render::container(id, name);
                if containers.get(&own).is_some_and(|c| !c.ours) {
                    no.push(format!(
                        "the container {own} is there, and was not made here"
                    ));
                }
                let Some(l) = &r.limits else { continue };
                let wants = [
                    (l.memory_mb.is_some(), "memoryMb", "memory"),
                    (l.swap_mb.is_some(), "swapMb", "memory"),
                    (l.cpus.is_some(), "cpus", "cpu"),
                    (l.pids.is_some(), "pids", "pids"),
                ];
                for (_, field, controller) in wants
                    .iter()
                    .filter(|(asked, _, c)| *asked && !ready.controllers.iter().any(|h| h == c))
                {
                    no.push(format!(
                        "apps.{id}.runs.{name}.limits.{field}: this computer lets no user limit {controller}"
                    ));
                }
            }
        }
        if !no.is_empty() {
            return Err(refuse(no));
        }
        self.fits(plan, &ready.architecture)?;
        self.make_secrets(plan)?;
        for (id, app) in &plan.apps {
            for (name, r) in &app.runs {
                let image = render::image(&r.image).ok_or("no digest")?;
                if let Err(e) = self.pull(&image) {
                    // The disk may have filled meanwhile, which says more.
                    self.fits(plan, &ready.architecture)?;
                    return Err(refuse(vec![e]));
                }
                let built = self.podman(&[
                    "image",
                    "inspect",
                    "--format={{.Os}}/{{.Architecture}}",
                    &image,
                ])?;
                let own = format!("linux/{}", ready.architecture);
                if built.trim() != own {
                    return Err(refuse(vec![format!(
                        "apps.{id}.runs.{name}.image is built for {}, and this computer is {own}",
                        built.trim()
                    )]));
                }
            }
        }
        self.checked = Some(plan.clone());
        Ok(Checked { at_boot: None })
    }

    fn apply(&mut self) -> Result<(), String> {
        let next = self.checked.take().ok_or("no plan was checked")?;
        if self.state.current.as_ref() == Some(&next) {
            return self.keep();
        }
        if !self.added(&next).0.names.is_empty() {
            self.room_for(&next, &[])?;
        }
        self.state.next = Some(next.clone());
        self.save()?;
        let up = self
            .up(&next, true)
            .and_then(|touched| self.settle(&next, &touched))
            // An image makes its files at its first start and may not see them
            // onto the disk: half of them after a power cut is broken for good.
            .and_then(|()| self.m.written());
        if let Err(why) = up {
            if self.m.stopping() {
                return Err(why);
            }
            let back = self.back(true).and_then(|touched| {
                let plan = self.state.current.clone();
                plan.map_or(Ok(()), |p| self.settle(&p, &touched))
            });
            return Err(match back {
                Ok(()) => format!("{why}.{AGAIN}"),
                Err(e) => {
                    format!("{why}. What ran before is not all back: {e}. It is tried again.")
                }
            });
        }
        let was = self.state.current.take();
        self.state.previous = Some(was.unwrap_or_else(|| nothing(&next.machine)));
        self.state.current = Some(next.clone());
        self.state.next = None;
        self.save()?;
        self.prune(&next)
            .map_err(|e| format!("it runs, but what it replaced is not all removed: {e}"))
    }

    fn observe(
        &mut self,
        known: &[String],
        probes: &[Probe],
        settle: bool,
    ) -> Result<Observed, String> {
        let mut waited = Duration::ZERO;
        loop {
            let mut found = Observed::default();
            // Nothing meant to run: nothing to ask podman, which may rest.
            if let Some(plan) = self.state.current.clone().filter(|p| !p.apps.is_empty()) {
                let have = self.containers(&plan.machine)?;
                for (id, app) in &plan.apps {
                    for run in app.runs.keys() {
                        let c = have.get(&render::container(id, run));
                        let name = run_name(id, run);
                        if !c.is_some_and(|c| c.running) && !known.contains(&name) {
                            found.down.push(name);
                        }
                    }
                }
            }
            for p in probes {
                if !self.m.answers(&p.host, &p.path) {
                    found.silent.push(p.name.clone());
                }
            }
            let well = found == Observed::default();
            if well || !settle || waited >= SETTLE || self.m.stopping() {
                return Ok(found);
            }
            self.m.sleep(LOOK);
            waited += LOOK;
        }
    }

    fn undo(&mut self) -> Result<(), String> {
        self.recover()?;
        let back = self
            .state
            .previous
            .take()
            .ok_or("there is nothing to go back to")?;
        // Who goes back from a version is not brought to it again by an order.
        self.state
            .moved
            .retain(|id, had| back.apps.get(id).is_none_or(|a| images(a) == *had));
        self.state.current = Some(back.clone());
        self.save()?;
        let touched = self.back(true)?;
        self.settle(&back, &touched)
    }
}
