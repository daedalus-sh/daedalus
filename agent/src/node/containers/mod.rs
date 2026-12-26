//! Apps in containers on a machine that has only the agent (Daedalus 1.0
//! wave 9.1): the plan NixOS builds from (plan/src/document.rs), carried out with
//! rootless podman. On Linux in the machine itself, on a Mac in a small Linux
//! the agent brings (`os::containers`, os/macos/containers.rs).
//!
//! **Off until someone at this machine turns it on**, on its own page or with
//! `daedalus-agent containers on`: `apps` in the machine's `allow`
//! (node/permit.rs), which the file `<data>/containers/on` follows, and no word of the Controller's reaches it. It
//! is said to one Controller: pairing with another, a log-out and a
//! revocation all remove it. Off stops and removes everything that was made;
//! the folders, what they hold and the secrets stay.
//!
//! **Where.** The apps run as `daedalus-apps`, a system user of their own
//! made when the switch goes on, so an app that got out of its container
//! would find nothing of a person's. All of it is in `/var/lib/daedalus-apps`:
//! `apps/<app>/<folder>/` for what an app keeps, `cache/<app>/<folder>/` for
//! what it makes again, `files/` for the plan's files, `home/` for podman's
//! own store. A plan never says where a folder is. One that is elsewhere, on
//! another disk or a person's own, root records here with `daedalus-agent
//! containers place APP FOLDER PATH` (`<data>/containers/places.json`), and
//! the disk's ID with it: without that disk the app waits and says so
//! (`ContainerApp::waiting`). What is there is never made, handed over or
//! removed. Containers
//! are named `daedalus-<app>.<run>` on a network of the app's own, and nothing
//! of theirs listens anywhere else: who may open an app, and the way to it, is
//! the front's (node/front/).
//!
//! **Secrets.** The plan has their names. A value is the lines `NAME=value`
//! in `<data>/containers/secrets/<app>/<secret>.env`, root's alone: whoever
//! brings an entered one here writes that file before the plan is checked
//! (`put_secret`); one the machine makes is made there once, and
//! `<secret>.made` beside it says when. The value goes first, on the disk
//! before its note, and before the app starts: a cut in between leaves a
//! value nobody noted, which is used and noted at the next look. The other
//! way round it would leave a note for a value no app ever had. A note whose
//! value is gone stops the app (`Containers::waits`): another value would not
//! open what the app has kept. The two are in one folder of the app's, so
//! they are copied, brought back and removed together.
//!
//! **What was meant is on disk first** (state.rs, runner.rs): an agent killed
//! at any point goes back to the last plan that ran, at its next start. The
//! same look brings everything up after a boot, and every `KEEP` after that.
//!
//! A plan comes from the home, an order of one app at a time
//! (node/orders.rs, `Ask::Carry`), or is given whole at the machine by root:
//! `daedalus-agent containers check|apply FILE` and `undo`, each one `ask`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use daedalus_plan::document::{Plan, Runner};
use daedalus_plan::places::Places;
use serde::{Deserialize, Serialize};

use crate::core::allow::Entry;
use crate::core::shared::Shared;
use crate::node::checks;
use crate::node::{asks, front};
use crate::os::containers as os;
use crate::util::{mint_id, write_atomic, Access, LockExt, Shutdown};

#[cfg(unix)]
pub mod calls;
mod goes;
mod render;
mod runner;
mod state;
pub mod tested;

pub use render::PORTS;
pub use runner::{carries, Containers, Look, Machine, Ready};
pub use state::{ContainersLast, State};

/// The Daedalus folder, on the Linux that has the apps.
pub const BASE: &str = "/var/lib/daedalus-apps";
/// The plan's files.
pub const FILES: &str = "/var/lib/daedalus-apps/files";
/// Those that have a secret in them: memory, not a disk.
pub const PRIVATE: &str = "/run/daedalus-agent-containers/files";

const POLL: Duration = Duration::from_secs(1);
/// How often what should run is looked at, and what does not is started.
const KEEP: Duration = Duration::from_secs(60);
/// The same while something is not well.
const AGAIN: Duration = Duration::from_secs(5);

pub fn dir() -> PathBuf {
    crate::core::paths::data_dir().join("containers")
}

// ── the switch ────────────────────────────────────────────────────────────

fn is_on(dir: &Path) -> bool {
    dir.join("on").is_file()
}

/// Whether this machine was told, at this machine, to run apps.
pub fn switched_on() -> bool {
    is_on(&dir())
}

/// Whether an app has folders that were made for it here. One that cannot be
/// told has.
pub fn keeps(app: &str) -> bool {
    load(&dir()).is_ok_and(|s| s.folders.values().any(|made| made.app == app))
}

/// Turn it on or off; the loop does the rest.
pub fn switch(on: bool) -> std::io::Result<()> {
    set(&dir(), on)
}

fn set(dir: &Path, on: bool) -> std::io::Result<()> {
    let file = dir.join("on");
    if on {
        std::fs::create_dir_all(dir)?;
        return write_atomic(&file, b"", Access::Private);
    }
    match std::fs::remove_file(file) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// When it was last said, so that saying it again looks again.
pub fn said_on() -> Option<SystemTime> {
    let said = std::fs::metadata(dir().join("on")).and_then(|m| m.modified());
    said.ok()
}

/// It was said that what the apps kept goes too, once they are off.
fn remove_file() -> PathBuf {
    dir().join("remove")
}

/// Off, and nothing kept: written down first, so that it is finished whatever
/// happens to the agent.
pub fn remove() -> std::io::Result<()> {
    std::fs::create_dir_all(dir())?;
    write_atomic(&remove_file(), b"", Access::Private)?;
    switch(false)
}

/// The Controller it was said to is gone (pair.rs, enroll.rs).
pub fn forget() {
    crate::node::orders::forget(&dir());
    if let Err(e) = switch(false) {
        tracing::error!(error = %e, "containers: the switch was not turned off");
    }
}

// ── the files ─────────────────────────────────────────────────────────────

pub fn load(dir: &Path) -> Result<State, String> {
    match std::fs::read(dir.join("state.json")) {
        Ok(b) => serde_json::from_slice(&b).map_err(|e| {
            format!("the record of what runs here cannot be read, so nothing is touched: {e}")
        }),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(State::default()),
        Err(e) => Err(format!("the record of what runs here: {e}")),
    }
}

pub fn save(state: &State) -> Result<(), String> {
    save_at(&dir(), state)
}

fn save_at(dir: &Path, state: &State) -> Result<(), String> {
    let text = serde_json::to_vec_pretty(state).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(dir)
        .and_then(|()| write_atomic(&dir.join("state.json"), &text, Access::Private))
        .map_err(|e| e.to_string())
}

/// Where the folders that are not in the Daedalus folder are.
pub fn places() -> Result<Places, String> {
    places_at(&dir())
}

pub fn places_at(dir: &Path) -> Result<Places, String> {
    match std::fs::read(dir.join("places.json")) {
        Ok(b) => serde_json::from_slice(&b).map_err(|e| {
            format!("the record of where folders are cannot be read, so nothing is touched: {e}")
        }),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Places::default()),
        Err(e) => Err(format!("the record of where folders are: {e}")),
    }
}

pub fn save_places(places: &Places) -> Result<(), String> {
    save_places_at(&dir(), places)
}

fn save_places_at(dir: &Path, places: &Places) -> Result<(), String> {
    let text = serde_json::to_vec_pretty(places).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(dir)
        .and_then(|()| write_atomic(&dir.join("places.json"), &text, Access::Private))
        .map_err(|e| e.to_string())
}

fn secret_file(dir: &Path, app: &str, name: &str) -> PathBuf {
    dir.join("secrets").join(app).join(format!("{name}.env"))
}

/// A secret's lines; None when it is not here. `app` and `name` are IDs of a
/// plan that was checked (render.rs `refusals`).
pub fn secret(app: &str, name: &str) -> Result<Option<String>, String> {
    match std::fs::read_to_string(secret_file(&dir(), app, name)) {
        Ok(t) => Ok(Some(t)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("apps.{app}.secrets.{name}: {e}")),
    }
}

/// Keep a secret's lines, `NAME=value`.
pub fn put_secret(app: &str, name: &str, lines: &str) -> Result<(), String> {
    put_secret_at(&dir(), app, name, lines)
}

fn put_secret_at(dir: &Path, app: &str, name: &str, lines: &str) -> Result<(), String> {
    let file = secret_file(dir, app, name);
    std::fs::create_dir_all(file.parent().unwrap_or(&file))
        .and_then(|()| write_atomic(&file, lines.as_bytes(), Access::Private))
        .map_err(|e| format!("apps.{app}.secrets.{name} was not kept: {e}"))?;
    // `write_atomic` flushed the app's folder; those above it may be new too.
    for above in file.ancestors().skip(2).take(3) {
        if let Ok(d) = std::fs::File::open(above) {
            let _ = d.sync_all();
        }
    }
    Ok(())
}

/// One value that was brought here for nothing.
pub fn drop_secret(app: &str, name: &str) {
    let _ = std::fs::remove_file(secret_file(&dir(), app, name));
}

/// Where a secret's value is, for the words that ask for it back.
pub fn secret_path(app: &str, name: &str) -> String {
    secret_file(&dir(), app, name).display().to_string()
}

/// When this machine made a secret, as its note says; None only when there is
/// no note. One that cannot be read is still a note.
pub fn made(app: &str, name: &str) -> Option<String> {
    made_at(&dir(), app, name)
}

fn made_at(dir: &Path, app: &str, name: &str) -> Option<String> {
    match std::fs::read_to_string(secret_file(dir, app, name).with_extension("made")) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        note => Some(note.unwrap_or_default().trim().into()),
    }
}

/// Note that a secret's value was made here, at the time its file has.
pub fn note_made(app: &str, name: &str) -> Result<(), String> {
    note_made_at(&dir(), app, name)
}

fn note_made_at(dir: &Path, app: &str, name: &str) -> Result<(), String> {
    let file = secret_file(dir, app, name);
    let when = std::fs::metadata(&file)
        .and_then(|m| m.modified())
        .map_err(|e| e.to_string())?;
    let when = when.duration_since(SystemTime::UNIX_EPOCH);
    let when = crate::time::rfc3339_of(when.map_or(0, |d| d.as_secs()));
    let note = file.with_extension("made");
    write_atomic(&note, format!("{when}\n").as_bytes(), Access::Private).map_err(|e| e.to_string())
}

/// The apps that have secrets here.
pub fn with_secrets() -> Vec<String> {
    let all = std::fs::read_dir(dir().join("secrets"));
    let names = all.into_iter().flatten().flatten();
    names
        .filter_map(|e| e.file_name().into_string().ok())
        .collect()
}

/// All of an app's secrets and their notes gone. `app` was checked (goes.rs).
pub fn forget_secrets(app: &str) -> Result<(), String> {
    forget_secrets_at(&dir(), app)
}

fn forget_secrets_at(dir: &Path, app: &str) -> Result<(), String> {
    let all = dir.join("secrets");
    match std::fs::remove_dir_all(all.join(app)) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        gone => gone.map_err(|e| e.to_string())?,
    }
    if let Ok(d) = std::fs::File::open(all) {
        let _ = d.sync_all();
    }
    Ok(())
}

/// Make a secret's value and keep it.
pub fn mint_secret(app: &str, name: &str, variable: &str) -> Result<(), String> {
    let value: String = (0..4).map(|_| mint_id()).collect();
    put_secret(app, name, &format!("{variable}={value}\n"))
}

/// A GET of `path` came back under 500, from where `os::connect` leads.
pub fn answers(at: &str, path: &str) -> bool {
    os::connect(at).is_ok_and(|app| crate::node::front::answers(app, path))
}

// ── the hub ───────────────────────────────────────────────────────────────

/// What may be asked of the runner. One at a time.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    /// Everything short of starting it.
    Check(Plan),
    Apply(Plan),
    /// What the home orders of this computer.
    Carry(Carry),
    Undo,
    /// One app on the newer version a server has proven.
    Update(String),
    /// A folder of an app is at this path, or in the Daedalus folder again.
    Place(PlaceAsk),
    /// An app leaves this computer.
    Remove(RemoveAsk),
}

/// A change of what runs here. What it does not name stays as it is, so an
/// app this computer has and the home knows nothing of is never stopped.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Carry {
    /// The apps that run from now on.
    pub put: Plan,
    /// Those that do not.
    pub going: BTreeSet<String>,
    /// Those whose folders and secrets go too.
    pub delete: BTreeSet<String>,
    /// Those that never were here: what a start that failed left of one of
    /// them is nothing anybody made, and goes.
    #[serde(default)]
    pub fresh: BTreeSet<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlaceAsk {
    pub app: String,
    pub folder: String,
    pub at: Option<String>,
}

/// `data` is a person's second word: None only says what would go, false keeps
/// what the app kept, true takes that too.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RemoveAsk {
    pub app: String,
    pub data: Option<bool>,
}

/// Apps on this machine, as its page and `containers status` show them.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ContainersReport {
    pub on: bool,
    /// The home may order apps here (node/orders.rs); an older agent says
    /// nothing of it.
    #[serde(default)]
    pub takes_orders: bool,
    /// Why it cannot run them now, and what fixes it.
    pub problem: Option<String>,
    /// What it does right now.
    pub doing: Option<String>,
    /// What to know of apps on this computer, a sentence each.
    #[serde(default)]
    pub notes: Vec<String>,
    pub apps: Vec<ContainerApp>,
    /// Apps that are gone, and whose data is still here.
    #[serde(default)]
    pub kept: Vec<String>,
    /// Apps the home put here that a person took off here, each with the last
    /// order this computer had then (node/orders.rs).
    #[serde(default)]
    pub left: BTreeMap<String, u64>,
    pub can_undo: bool,
    pub last: Option<ContainersLast>,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ContainerApp {
    pub id: String,
    pub name: String,
    /// The version it runs, as its maker calls it; null when its image does not say.
    #[serde(default)]
    pub version: Option<String>,
    /// A newer one that is tested and has a build for this processor.
    #[serde(default)]
    pub newer: Option<ContainerNewer>,
    /// What it waits for before it starts, in a person's words.
    pub waiting: Option<String>,
    /// What it runs without here, one sentence for each.
    #[serde(default)]
    pub without: Vec<String>,
    pub runs: Vec<ContainerRun>,
    pub addresses: Vec<ContainerAddress>,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ContainerNewer {
    pub version: String,
    /// It may change what the app keeps, so that the version before cannot
    /// read it any more.
    pub changes_data: bool,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ContainerRun {
    pub name: String,
    pub image: String,
    pub running: bool,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ContainerAddress {
    pub name: String,
    pub answers: bool,
}

#[derive(Default)]
struct Hub {
    report: Option<ContainersReport>,
    ask: Option<(u32, Ask)>,
    asked: u32,
    /// The record of what runs here cannot be read: nothing is done.
    lost: bool,
}

#[derive(Default)]
pub struct ContainersHub(Mutex<Hub>);

impl ContainersHub {
    /// None where the agent runs no apps, and before the loop's first look.
    pub fn get(&self) -> Option<ContainersReport> {
        self.0.lock_ok().report.clone()
    }

    /// Take one thing to do; its answer is the report's `last` of that ID.
    pub fn ask(&self, ask: Ask) -> Result<u32, String> {
        let mut h = self.0.lock_ok();
        let Some(r) = h.report.as_ref().filter(|r| r.on) else {
            return Err(
                "running apps here is off: turn it on with sudo daedalus-agent containers on"
                    .into(),
            );
        };
        if let Some(why) = r.problem.clone().filter(|_| h.lost) {
            return Err(why);
        }
        if h.ask.is_some() || r.doing.is_some() {
            return Err("this computer is busy with what was asked before".into());
        }
        h.asked = h.asked.wrapping_add(1);
        let id = h.asked;
        h.ask = Some((id, ask));
        Ok(id)
    }

    /// Apps are on, and nothing is being done or waits to be.
    pub fn free(&self) -> bool {
        let h = self.0.lock_ok();
        h.ask.is_none() && h.report.as_ref().is_some_and(|r| r.on && r.doing.is_none())
    }

    fn take(&self) -> Option<(u32, Ask)> {
        self.0.lock_ok().ask.take()
    }

    /// It was switched on, now or again: whoever asked waits for the look.
    pub fn switched(&self) {
        self.doing(Some("Getting ready"));
    }

    fn doing(&self, what: Option<&str>) {
        if let Some(r) = self.0.lock_ok().report.as_mut() {
            r.doing = what.map(String::from);
        }
    }

    /// What it turns to, before anything is known of how it went.
    fn begin(&self, on: bool, doing: &str) {
        self.publish(ContainersReport {
            on,
            doing: Some(doing.into()),
            ..Default::default()
        });
    }

    fn publish(&self, report: ContainersReport) {
        self.0.lock_ok().report = Some(ContainersReport {
            takes_orders: true,
            left: crate::node::orders::left_here(),
            ..report
        });
    }
}

impl ContainersReport {
    fn well(&self) -> bool {
        let up = |a: &ContainerApp| {
            a.waiting.is_none()
                && a.runs.iter().all(|r| r.running)
                && a.addresses.iter().all(|x| x.answers)
        };
        self.problem.is_none() && self.apps.iter().all(up)
    }
}

/// Which disk is full, if one is: said in place of what podman makes of it.
/// With no app here there is nothing to go on.
fn full<M: Machine>(r: &mut Containers<M>) -> Option<String> {
    if r.idle() {
        return None;
    }
    let (here, apps, base) = (r.m.here(), r.m.room(), r.m.root());
    let picked = r.m.places().unwrap_or_default();
    let picked = picked.values().flat_map(|f| f.values());
    let others: Vec<_> = picked.map(|p| (p.at.clone(), r.m.free_at(&p.at))).collect();
    let system = r.m.free_at(&dir().display().to_string());
    checks::full(&here, system, (&base, apps), &others)
}

/// What the runner holds, and how it is.
fn report<M: Machine>(r: &mut Containers<M>, problem: Option<String>) -> ContainersReport {
    let mut out = ContainersReport {
        on: true,
        problem,
        notes: os::notes(),
        can_undo: r.state.previous.is_some(),
        kept: r.kept(),
        last: r.state.last.clone(),
        ..Default::default()
    };
    if let Some(why) = full(r) {
        out.problem = Some(why);
    }
    let probes = r.current_probes();
    let seen = match r.observe(&[], &probes, false) {
        Ok(seen) => seen,
        Err(e) => {
            out.problem.get_or_insert(e);
            return out;
        }
    };
    for (id, a) in r.state.current.iter().flat_map(|p| &p.apps) {
        out.apps.push(ContainerApp {
            id: id.clone(),
            name: a.name.clone(),
            version: r.tested.version(id, a),
            newer: r.tested.newer(id, a, r.m.architecture()),
            waiting: r.waiting.get(id).cloned(),
            without: a.goes_without(),
            runs: a
                .runs
                .iter()
                .map(|(run, x)| ContainerRun {
                    name: run.clone(),
                    image: x.image.clone(),
                    running: !seen.down.contains(&format!("{id}/{run}")),
                })
                .collect(),
            addresses: a
                .addresses
                .iter()
                .map(|(name, x)| {
                    let probe = format!("apps.{id}.addresses.{name}");
                    ContainerAddress {
                        name: name.clone(),
                        answers: !seen.silent.contains(&probe)
                            && !seen.down.contains(&format!("{id}/{}", x.run)),
                    }
                })
                .collect(),
        });
    }
    out
}

/// The apps with a way in, for the front. One that is not to be opened now has
/// the reason with it.
fn opens<M: Machine>(r: &Containers<M>, now: Option<&ContainersReport>) -> Vec<front::App> {
    let apps = r.state.current.iter().flat_map(|p| &p.apps);
    let app = |(id, a): (&String, &daedalus_plan::document::App)| {
        let route = a.route.as_ref()?;
        let x = a.addresses.get(&route.address)?;
        let not = match now {
            None => Some("It is being started.".into()),
            Some(now) => match now.apps.iter().find(|a| a.id == *id) {
                None => now.problem.clone(),
                Some(a) if a.waiting.is_some() => a.waiting.clone(),
                Some(a) => {
                    let up = a.runs.iter().any(|r| r.name == x.run && r.running);
                    (!up).then(|| "It stopped, and is started again within a minute.".into())
                }
            },
        };
        Some(front::App {
            id: id.clone(),
            name: a.name.clone(),
            who: route.who,
            network: route.home_network,
            at: r.at(id, &x.run, x.port)?,
            not,
        })
    };
    apps.filter_map(app).collect()
}

/// What runs here, to the two that lead to it and from it.
fn show<M: Machine>(shared: &Shared, r: &Containers<M>, now: Option<&ContainersReport>) {
    shared.front.here(opens(r, now));
    let apps = r.state.current.iter().flat_map(|p| &p.apps);
    let each = apps.filter_map(|(id, a)| Some((id, a, a.asks_models()?)));
    let asks = each.flat_map(|(id, a, (secret, runs))| {
        runs.into_iter().map(|run| asks::App {
            id: id.clone(),
            name: a.name.clone(),
            container: render::container(id, run),
            secret: secret.into(),
        })
    });
    asks::here(asks.collect());
}

// ── the loop ──────────────────────────────────────────────────────────────

pub fn run_loop(shared: Arc<Shared>, stop: Shutdown) {
    let hub = &shared.containers;
    let state = match load(&dir()) {
        Ok(s) => s,
        Err(e) => {
            tracing::error!(error = %e, "containers");
            hub.publish(ContainersReport {
                on: switched_on(),
                problem: Some(e),
                ..Default::default()
            });
            hub.0.lock_ok().lost = true;
            return;
        }
    };
    hub.0.lock_ok().asked = state.last.as_ref().map_or(0, |l| l.id);
    let mut r = Containers::new(os::Podman::new(stop.clone()), state);
    // None: nothing is known yet, so either way something is to be done.
    let mut was_on = None;
    let mut due = Instant::now();
    let mut looked = due;
    let mut said = None;
    loop {
        let since = said_on();
        let on = since.is_some();
        let mut problem = None;
        if on && r.m.restarted() {
            due = Instant::now();
        }
        // Not at every turn of one that keeps crashing.
        if on && looked.elapsed() >= AGAIN && r.ended() {
            due = Instant::now();
        }
        if was_on != Some(since) || Instant::now() >= due || remove_file().exists() {
            due = Instant::now() + KEEP;
            if on {
                if was_on != Some(since) {
                    hub.begin(on, "Getting ready");
                    show(&shared, &r, None);
                }
                problem = up(&mut r).err();
                was_on = Some(since);
                let now = report(&mut r, problem.clone());
                show(&shared, &r, Some(&now));
                if !now.well() {
                    due = Instant::now() + AGAIN;
                }
                hub.publish(now);
                looked = Instant::now();
            } else if was_on != Some(None) || remove_file().exists() {
                hub.begin(on, "Removing the apps");
                shared.front.here(vec![]);
                asks::here(vec![]);
                problem = leave(&mut r).err();
                // Not all gone: tried again.
                if problem.is_none() {
                    was_on = Some(None);
                }
                hub.publish(ContainersReport {
                    on,
                    problem: problem.clone(),
                    ..Default::default()
                });
            }
            if problem != said {
                if let Some(e) = &problem {
                    tracing::warn!(error = %e, "containers");
                }
                said = problem;
            }
        }
        if on {
            if let Some((id, ask)) = hub.take() {
                let settled = answer(&shared, &mut r, id, ask);
                due = Instant::now() + if settled { KEEP } else { Duration::ZERO };
            }
        }
        if stop.wait(POLL) {
            return;
        }
    }
}

/// The machine able, an interrupted plan taken back, the current one up.
fn up(r: &mut Containers<os::Podman>) -> Result<(), String> {
    let here = r.m.here();
    if r.idle() {
        let rests = r.m.resting()?;
        // Said while nothing runs yet, so before the first app is brought.
        if let Some(why) = checks::wrong(&checks::look(Entry::Apps, &here)) {
            return Err(why);
        }
        if rests {
            return Ok(());
        }
    } else if let Some(why) = checks::stops_what_runs(&here) {
        return Err(why);
    }
    able(r)?;
    r.keep()
}

fn able(r: &mut Containers<os::Podman>) -> Result<(), String> {
    r.m.setup()?;
    r.m.ready()?;
    if r.recover()? {
        tracing::warn!("containers: a plan was interrupted; what ran before runs again");
        let was = r.state.last.take();
        let said = "It was interrupted. What ran before runs again.".into();
        remember(
            r,
            ContainersLast {
                id: was.as_ref().map_or(0, |l| l.id),
                ok: false,
                said,
                app: was.and_then(|l| l.app),
            },
        );
    }
    Ok(())
}

/// Everything that was made here gone, but folders and secrets, unless those
/// were said to go too.
fn leave(r: &mut Containers<os::Podman>) -> Result<(), String> {
    r.m.leave();
    if remove_file().exists() {
        r.m.remove()?;
        r.forget();
        forget_all(&dir()).map_err(|e| format!("not all was removed: {e}"))?;
        tracing::info!("containers: everything of the apps was removed");
        return Ok(());
    }
    r.off()?;
    r.m.rest()
}

/// The secrets, the places and the record; the word that they go, last.
fn forget_all(dir: &Path) -> std::io::Result<()> {
    for e in std::fs::read_dir(dir)? {
        let e = e?;
        match e.file_name().to_str() {
            Some("remove") => {}
            _ if e.file_type()?.is_dir() => std::fs::remove_dir_all(e.path())?,
            _ => std::fs::remove_file(e.path())?,
        }
    }
    std::fs::remove_dir_all(dir)
}

fn remember<M: Machine>(r: &mut Containers<M>, last: ContainersLast) {
    r.state.last = Some(last);
    if let Err(e) = r.m.save(&r.state) {
        tracing::warn!(error = %e, "containers: the answer was not kept");
    }
}

/// Do what was asked. False when the loop should look at once: something is
/// not up (a check may have brought another Linux), or nothing is to run now.
fn answer(shared: &Shared, r: &mut Containers<os::Podman>, id: u32, ask: Ask) -> bool {
    let hub = &shared.containers;
    let updating = match &ask {
        Ask::Update(id) => format!("Updating {}", r.called(id)),
        _ => String::new(),
    };
    let (doing, done) = match &ask {
        Ask::Check(_) => ("Checking", "This computer can run it."),
        Ask::Apply(_) => ("Starting", "It runs."),
        Ask::Carry(c) if c.put.apps.is_empty() => ("Taking it off", "It is off this computer."),
        Ask::Carry(_) => ("Starting", "It runs."),
        Ask::Undo => ("Going back", "What ran before runs again."),
        Ask::Update(_) => (updating.as_str(), "It runs the newer version."),
        Ask::Place(_) => ("Looking at the folder", "Recorded. Nothing was moved."),
        Ask::Remove(a) if a.data.is_none() => ("Looking at the app", ""),
        Ask::Remove(_) => ("Removing the app", ""),
    };
    hub.doing(Some(doing));
    let app = match &ask {
        Ask::Update(app) => Some(app.clone()),
        _ => None,
    };
    // What is found of it when it does not get to the end.
    let cut = "It was interrupted before it was done.".into();
    remember(
        r,
        ContainersLast {
            id,
            ok: false,
            said: cut,
            app: app.clone(),
        },
    );
    // Before a Mac brings its Linux for it.
    let may = match &ask {
        Ask::Check(p) | Ask::Apply(p) => r.may_add(p),
        Ask::Carry(c) => {
            let plan = r.merged(c);
            r.may_add(&plan)
        }
        Ask::Undo | Ask::Place(_) | Ask::Remove(_) => Ok(()),
        Ask::Update(app) => r.updated(app).and_then(|p| r.may_add(&p)),
    };
    // What to say in place of `done`.
    let mut own = None;
    let did = may.and_then(|()| able(r)).and_then(|()| match ask {
        Ask::Check(p) => r.check(&p).and_then(|_| r.waits(&p)),
        Ask::Apply(p) => r
            .check(&p)
            .and_then(|_| r.apply())
            .map(|()| r.waiting.clone()),
        Ask::Carry(c) => r.carry(&c).map(|()| {
            let of = |(app, _): &(&String, &String)| c.put.apps.contains_key(*app);
            let waiting = r.waiting.iter().filter(of);
            waiting.map(|(a, w)| (a.clone(), w.clone())).collect()
        }),
        Ask::Undo => r.undo().map(|()| r.waiting.clone()),
        Ask::Update(app) => r.update(&app).map(|()| r.waiting.clone()),
        Ask::Place(p) => r
            .place(&p.app, &p.folder, p.at.as_deref())
            .map(|()| r.waiting.clone()),
        Ask::Remove(a) => match a.data {
            None => r.goes(&a.app),
            Some(data) => r.remove_app(&a.app, data),
        }
        .map(|said| {
            own = Some(said);
            BTreeMap::new()
        }),
    });
    tracing::info!(doing, error = did.as_ref().err(), "containers");
    let last = ContainersLast {
        id,
        ok: did.is_ok(),
        said: match did {
            Err(why) => why,
            Ok(waiting) => (waiting.into_iter())
                .fold(own.unwrap_or(done.into()), |said, (app, why)| {
                    format!("{said} {app}: {why}")
                }),
        },
        app,
    };
    remember(r, last);
    if !switched_on() {
        return false;
    }
    let now = report(r, None);
    let settled = now.well() && !r.idle();
    show(shared, r, Some(&now));
    hub.publish(now);
    settled
}

/// Daedalus leaves this machine (remove/), its service stopped. The apps are
/// asked to end first, and ended if podman or the record is broken. The
/// folders they had are not touched here.
pub fn depart(keep: bool) -> Result<(), String> {
    switch(false).map_err(|e| e.to_string())?;
    let mut m = os::Podman::new(Shutdown::new());
    m.leave();
    if m.answers() {
        match load(&dir()) {
            Ok(state) => {
                let mut r = Containers::new(m, state);
                if let Err(e) = r.off() {
                    tracing::warn!(error = %e, "containers: the apps are ended without podman");
                }
                m = r.m;
            }
            Err(e) => tracing::warn!(error = %e, "containers: the apps are ended without it"),
        }
    }
    m.depart(keep)?;
    if keep {
        // What ran is gone, with podman or without it.
        if let Ok(mut state) = load(&dir()) {
            (state.current, state.previous, state.next) = (None, None, None);
            state.images.clear();
            state.ports.clear();
            save(&state)?;
        }
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests;
