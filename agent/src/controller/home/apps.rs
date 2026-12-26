//! The first apps of a home without NixOS: which are offered, whether they fit,
//! and bringing the ones that were picked.
//!
//! **A pick is a line in the site**, as on a server: `modules.<id>.enabled` in
//! `site/modules.json`. It is on the disk before anything is downloaded, and
//! one thread (`keep`) brings what is picked and does not run yet. So a window
//! that closes, a line that drops, a full disk and a restart all end the same
//! way: it goes on, and nobody is asked again.
//!
//! **The plan** is the one NixOS makes, from the same manifests and by the same
//! resolver (agent/plan), and the runner of every computer carries it out
//! (node/containers/), with its own checks before a download.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use anyhow::{anyhow, Context, Result};
use daedalus_plan::document::Plan;
use daedalus_plan::resolve::{resolve, Choices, Input};
use daedalus_plan::rows;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::controller::placing::Placing;
use crate::core::allow::Entry;
use crate::core::facts::hostname;
use crate::core::shared::Shared;
use crate::node::checks::{self, Added, Arch, Here, Layer, MB};
use crate::node::containers::Ask;
use crate::util::{LockExt, Shutdown};

const STARTERS: &str = include_str!("starters.json");
/// Their own files in the catalog, whole. The chat's is beside this one: a
/// server has Open WebUI in its catalog, which asks LiteLLM.
const MANIFESTS: [&str; 4] = [
    include_str!("chat.json"),
    include_str!("../../../../nix/modules/stirling-pdf/module.json"),
    include_str!("../../../../nix/modules/metube/module.json"),
    include_str!("../../../../nix/modules/myspeed/module.json"),
];

/// After something went wrong it is tried again by itself: soon, and each time
/// later, since a try may download the app anew.
const AGAIN: Duration = Duration::from_secs(60);
const SELDOM: Duration = Duration::from_secs(15 * 60);
const LOOK: Duration = Duration::from_secs(1);
/// What a reading of the computer is good for, while a page asks every second.
const FRESH: Duration = Duration::from_secs(10);

#[derive(Deserialize)]
struct Starters {
    apps: Vec<Starter>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Starter {
    id: String,
    does: String,
    memory_mb: u64,
    download: BTreeMap<String, u64>,
    image: Image,
    /// The app of the catalog a server has for it, and offers itself.
    on_server: Option<String>,
}
impl Starter {
    fn image(&self) -> String {
        format!("{}@{}", self.image.repository, self.image.digest)
    }
}
#[derive(Deserialize)]
struct Image {
    repository: String,
    digest: String,
}

/// The home as its own page draws it.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OwnHome {
    /// This computer, by name.
    pub computer: String,
    pub mac: bool,
    /// NixOS makes it: its apps open on the computers and phones of the home.
    pub server: bool,
    /// Why no app can run here, and what to do.
    pub stops: Option<String>,
    /// What it does right now, for the apps that are coming.
    pub doing: Option<String>,
    pub apps: Vec<HomeApp>,
    /// Which models there are, by computer; none on a server, whose apps ask
    /// its own gateway.
    pub models: Option<super::models::Models>,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HomeApp {
    pub id: String,
    pub name: String,
    pub does: String,
    /// In MB, on this computer's processor.
    #[cfg_attr(test, ts(type = "number"))]
    pub download: u64,
    #[cfg_attr(test, ts(type = "number"))]
    pub memory: u64,
    pub stands: Stands,
    /// Where it opens, once it does.
    pub address: Option<String>,
    /// Before a pick, why it does not fit; after one, what went wrong.
    pub problem: Option<String>,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Stands {
    Offered,
    /// Picked, and on its way.
    Coming,
    Runs,
}

fn starters() -> &'static [(Starter, Value)] {
    static ALL: OnceLock<Vec<(Starter, Value)>> = OnceLock::new();
    ALL.get_or_init(|| {
        let all: Starters = serde_json::from_str(STARTERS).expect("starters.json");
        let mut manifests: Vec<Value> = MANIFESTS
            .iter()
            .map(|m| serde_json::from_str(m).expect("a module.json"))
            .collect();
        all.apps
            .into_iter()
            .map(|s| {
                let at = manifests.iter().position(|m| m["id"] == s.id.as_str());
                let mut m = manifests.swap_remove(at.expect("a starter of the catalog"));
                // On a computer people also work at, an app has a ceiling. It
                // is what the checks ask for as well.
                for run in m["runs"].as_object_mut().into_iter().flatten() {
                    run.1["limits"]["memoryMb"] = s.memory_mb.into();
                }
                (s, m)
            })
            .collect()
    })
}

fn known(id: &str) -> Option<&'static Starter> {
    starters().iter().map(|(s, _)| s).find(|s| s.id == id)
}

// ── what was picked ───────────────────────────────────────────────────────

fn site() -> std::path::PathBuf {
    super::dir().join("site")
}

/// The site's modules, as they stand; a home that has none yet has an empty one.
fn modules(site: &Path) -> Result<Value> {
    match std::fs::read(site.join("modules.json")) {
        Ok(b) => serde_json::from_slice(&b).context("the record of your apps cannot be read"),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            Ok(json!({"managedBy": daedalus_names::HOME, "version": 1, "modules": {}}))
        }
        Err(e) => Err(e).context("the record of your apps"),
    }
}

fn picked(site: &Path) -> Result<BTreeSet<String>> {
    let modules = modules(site)?;
    let all = modules["modules"].as_object().into_iter().flatten();
    Ok(all
        .filter(|(id, m)| m["enabled"] == true && known(id).is_some())
        .map(|(id, _)| id.clone())
        .collect())
}

/// Kept on the disk when this returns. Picked twice is picked once.
fn pick(site: &Path, id: &str) -> Result<()> {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock_ok();
    anyhow::ensure!(known(id).is_some(), "there is no such app to start with");
    let mut all = modules(site)?;
    if all["modules"][id]["enabled"] == true {
        return Ok(());
    }
    all["modules"][id]["enabled"] = true.into();
    super::put(
        &site.join("modules.json"),
        &serde_json::to_vec_pretty(&all)?,
    )
}

// ── the plan ──────────────────────────────────────────────────────────────

/// The zone this computer keeps its clock in.
fn timezone() -> String {
    let link = std::fs::read_link("/etc/localtime").unwrap_or_default();
    let link = link.to_string_lossy();
    let zone = link.split_once("zoneinfo/").map(|(_, z)| z.to_owned());
    zone.filter(|z| !z.is_empty())
        .unwrap_or_else(|| "Etc/UTC".into())
}

/// What the plan calls this computer: not its own name, which a person changes.
const MACHINE: &str = "home";

fn plan(timezone: String, ids: &BTreeSet<String>) -> Result<Plan> {
    let row = || rows::Row {
        home: MACHINE.into(),
        number: 1,
    };
    let chosen = || starters().iter().filter(|(s, _)| ids.contains(&s.id));
    let home = rows::Home {
        computers: BTreeMap::from([(
            MACHINE.into(),
            rows::Computer {
                timezone,
                images: chosen()
                    .map(|(s, _)| {
                        let image = format!("{}@{}", s.image.repository, s.image.digest);
                        (s.id.clone(), image)
                    })
                    .collect(),
                front: true,
                models: true,
            },
        )]),
        domains: BTreeMap::new(),
        addresses: BTreeMap::new(),
        homes: std::iter::once("settings".to_owned())
            .chain(ids.iter().cloned())
            .map(|thing| (thing, row()))
            .collect(),
        mail: None,
    };
    resolve(&Input {
        machine: MACHINE.into(),
        home,
        modules: chosen().map(|(s, m)| (s.id.clone(), m.clone())).collect(),
        roles: BTreeMap::new(),
        apps: chosen()
            .map(|(s, _)| (s.id.clone(), Choices::default()))
            .collect(),
    })
    .map_err(|why| anyhow!(why.join(" ")))
}

// ── bringing them ─────────────────────────────────────────────────────────

/// When the next try is due.
pub struct Tries {
    next: Instant,
    wait: Duration,
}
impl Tries {
    /// Now.
    pub fn due() -> Self {
        Self {
            next: Instant::now(),
            wait: AGAIN,
        }
    }
    pub fn is_due(&self) -> bool {
        Instant::now() >= self.next
    }
    /// One was made.
    pub fn made(&mut self) {
        self.next = Instant::now() + self.wait;
        self.wait = (self.wait * 2).min(SELDOM);
    }
}

/// What the thread knows beside what is on the disk.
#[derive(Default)]
struct Bringing {
    /// What was asked of the runner, and its number.
    asked: Option<u32>,
    /// Why the last try did not get there.
    problem: Option<String>,
    /// Do not wait for the next try.
    now: bool,
}
static BRINGING: Mutex<Bringing> = Mutex::new(Bringing {
    asked: None,
    problem: None,
    now: false,
});

/// Brings what is picked and does not run, for as long as the service does.
pub fn keep(shared: &Arc<Shared>, stop: &Shutdown) -> Result<()> {
    let (shared, stop) = (Arc::clone(shared), stop.clone());
    std::thread::Builder::new()
        .name("first-apps".into())
        .spawn(move || {
            let mut tries = Tries::due();
            while !stop.wait(LOOK) {
                let mut b = BRINGING.lock_ok();
                if std::mem::take(&mut b.now) {
                    tries = Tries::due();
                }
                match step(&shared, &mut b, tries.is_due()) {
                    Ok(true) => tries.made(),
                    Ok(false) => {}
                    Err(why) => {
                        b.problem = Some(format!("{why:#}"));
                        tries.made();
                    }
                }
            }
        })
        .context("bringing the apps")?;
    Ok(())
}

/// One look. True when something was asked of the runner.
fn step(shared: &Shared, b: &mut Bringing, due: bool) -> Result<bool> {
    let Some(report) = shared.containers.get().filter(|r| r.on) else {
        return Ok(false);
    };
    if report.doing.is_some() {
        return Ok(false);
    }
    if let Some(last) = report.last.as_ref().filter(|l| Some(l.id) == b.asked) {
        b.asked = None;
        b.problem = (!last.ok).then(|| last.said.clone());
    }
    let wanted = picked(&site())?;
    let here: BTreeSet<_> = report.apps.iter().map(|a| a.id.clone()).collect();
    if wanted.is_subset(&here) {
        b.problem = None;
        return Ok(false);
    }
    if !due {
        return Ok(false);
    }
    // Apps that somebody put here by hand are not this home's to take away.
    if let Some(other) = here.iter().find(|id| known(id).is_none()) {
        anyhow::bail!("{other} was put on this computer by hand, and it would go. Take it away first with sudo daedalus-agent containers undo");
    }
    let plan = plan(timezone(), &wanted)?;
    b.asked = Some(
        shared
            .containers
            .ask(Ask::Apply(plan))
            .map_err(|e| anyhow!(e))?,
    );
    Ok(true)
}

/// Somebody picked `id`, or presses again after something went wrong.
pub fn add(id: &str) -> Result<()> {
    pick(&site(), id)?;
    BRINGING.lock_ok().now = true;
    Ok(())
}

// ── the page ──────────────────────────────────────────────────────────────

fn this_computer() -> Here {
    static READ: Mutex<Option<(Instant, Here)>> = Mutex::new(None);
    let mut read = READ.lock_ok();
    if let Some((_, here)) = read.as_ref().filter(|(at, _)| at.elapsed() < FRESH) {
        return here.clone();
    }
    let here = crate::os::here();
    *read = Some((Instant::now(), here.clone()));
    here
}

fn architecture(here: &Here) -> &'static str {
    match here.arch {
        Some(Arch::Arm64) => "arm64",
        _ => "amd64",
    }
}

/// Why `s` does not fit here now, in the words of the checks. `kept`: what the
/// apps that are here were given. `server`: NixOS brings what apps run on, so
/// that is no question there.
fn unfit(
    s: &Starter,
    name: &str,
    here: &Here,
    (download, kept): (u64, u64),
    server: bool,
) -> Option<String> {
    let added = Added {
        names: vec![name.into()],
        memory: s.memory_mb * MB,
    };
    let mut all = checks::adding(here, &added, kept);
    all.retain(|c| !server || c.id != "system");
    let image = Layer {
        digest: s.image.digest.clone(),
        size: download * 1_000_000,
    };
    all.push(checks::fits(here, &added, &[image], here.disk));
    checks::wrong(&all)
}

/// The home, for its page.
pub fn own(shared: &Shared) -> Result<OwnHome> {
    let wanted = picked(&site())?;
    let report = shared.containers.get().unwrap_or_default();
    let opens = shared.front.report().apps;
    let problem = BRINGING.lock_ok().problem.clone();
    let runs = report
        .apps
        .iter()
        .filter(|a| a.runs.iter().all(|r| r.running) && a.addresses.iter().all(|x| x.answers));
    let runs: BTreeSet<_> = runs.map(|a| a.id.clone()).collect();
    Ok(page(Stand {
        wanted,
        runs,
        doing: report.doing,
        problem: problem.or(report.problem),
        stops: checks::stops(Entry::Apps),
        server: false,
        address: &|id| {
            let found = opens.iter().find(|o| o.id == id && o.computer.is_none());
            found.and_then(|o| o.address.clone())
        },
    }))
}

/// How the apps of a server without a domain stand (service/web/own_home/).
pub struct Server {
    pub wanted: BTreeSet<String>,
    pub runs: BTreeSet<String>,
    pub doing: Option<String>,
    pub problem: Option<String>,
}
/// The same page, for a server that NixOS makes.
pub fn on_server(of: Server) -> OwnHome {
    page(Stand {
        wanted: of.wanted,
        runs: of.runs,
        doing: of.doing,
        problem: of.problem,
        stops: None,
        server: true,
        address: &|id| Some(format!("http://{id}.localhost")),
    })
}

/// The first apps as "run it on this computer" reads a catalog: a home without
/// NixOS has no other, and offers its other computers the same ones.
pub fn placing() -> Result<Placing> {
    let here = picked(&site())?;
    let images: BTreeMap<_, _> = starters().iter().map(|(s, _)| (&s.id, s.image())).collect();
    let app = |(s, m): &(Starter, Value)| {
        let entry = json!({
            "manifest": m, "enabled": here.contains(&s.id), "folders": [], "settings": {},
        });
        (s.id.clone(), entry)
    };
    let apps: serde_json::Map<_, _> = starters().iter().map(app).collect();
    serde_json::from_value(json!({
        "computer": hostname(), "timezone": timezone(), "images": images, "apps": apps,
        "models": true,
    }))
    .context("the apps this home offers")
}

/// Every app a server offers first, by ID.
pub fn ids() -> Vec<&'static str> {
    let all = starters().iter().map(|(s, _)| s);
    let its = all.filter(|s| s.on_server.is_none());
    its.map(|s| s.id.as_str()).collect()
}

struct Stand<'a> {
    wanted: BTreeSet<String>,
    runs: BTreeSet<String>,
    doing: Option<String>,
    problem: Option<String>,
    stops: Option<String>,
    server: bool,
    address: &'a dyn Fn(&str) -> Option<String>,
}
fn page(of: Stand<'_>) -> OwnHome {
    let here = this_computer();
    let kept = of.wanted.iter().filter_map(|id| known(id));
    let kept: u64 = kept.map(|s| s.memory_mb * MB).sum();
    let architecture = architecture(&here);
    let all = starters().iter();
    let all = all.filter(|(s, _)| !of.server || s.on_server.is_none());
    let apps = all.map(|(s, m)| {
        let name = m["name"].as_str().unwrap_or(&s.id).to_owned();
        let download = s.download.get(architecture).copied().unwrap_or_default();
        let stands = match (of.runs.contains(&s.id), of.wanted.contains(&s.id)) {
            (true, _) => Stands::Runs,
            (false, true) => Stands::Coming,
            (false, false) => Stands::Offered,
        };
        HomeApp {
            address: (of.address)(&s.id).filter(|_| stands == Stands::Runs),
            problem: match stands {
                Stands::Offered => unfit(s, &name, &here, (download, kept), of.server),
                Stands::Coming => of.problem.clone(),
                Stands::Runs => None,
            },
            id: s.id.clone(),
            name,
            does: s.does.clone(),
            download,
            memory: s.memory_mb,
            stands,
        }
    });
    OwnHome {
        apps: apps.collect(),
        doing: of.doing,
        models: super::models::page().filter(|_| !of.server),
        computer: hostname(),
        mac: cfg!(target_os = "macos"),
        server: of.server,
        stops: of.stops,
    }
}

#[cfg(test)]
mod tests;
