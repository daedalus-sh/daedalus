//! The keeper: every few seconds it looks at the tools here, tells the
//! service, and does one thing at a time of what is wanted.
//!
//! What it decides for a tool of the list (`next`):
//!
//! - the version is here: nothing;
//! - nothing of the tool is here, or an older version Daedalus put here: the
//!   version is brought and put in place (daedalus-tools `place.rs`);
//! - a copy somebody installed is here: it stays, and nothing is added beside
//!   it, until a person hands it over (`take_over`);
//! - no longer on the list: what Daedalus put here goes, and a copy that was
//!   handed over comes back.
//!
//! The wish is compared with what is on the disk each time, so nothing has to
//! be remembered: a computer that slept, lost its power or its link carries on
//! with the wish of now.

use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use daedalus_tools::file::Print;
use daedalus_tools::found::{copies, Copy, Here};
use daedalus_tools::place::{Hands, Spot, Stands, Step};
use daedalus_tools::{maker, Tool};

use super::hands::{ask, installed_by, Versions};
use super::{picked, ToolCopy, ToolOurs, ToolState, ToolUpdated, ToolsAnswer, ToolsReport};
use crate::core::state::now_rfc3339;
use crate::link::wire::{ToolUpdateParams, WantedTool};
use crate::util::{LockExt, Shutdown};

/// The service, as the keeper reaches it.
pub trait Door: Send {
    fn tell(&self, r: &ToolsReport) -> Option<ToolsAnswer>;
}

/// The makers.
pub trait Net: Send + Sync {
    fn says(&self, url: &str) -> Result<Vec<u8>, String>;
    /// The build at `url` into `to`, or nothing there: exactly `print`.
    fn download(&self, url: &str, to: &Path, print: &Print) -> Result<(), String>;
}

/// The computer the keeper stands on.
pub struct Setup {
    pub spot: Spot,
    pub here: Here,
    pub system: Option<&'static str>,
    /// Its own configuration puts the tools there: look, and touch nothing.
    pub nix: bool,
    pub net: Arc<dyn Net>,
    /// Between tries of one that failed, the last again and again.
    pub again: [Duration; 4],
}

const EVERY: Duration = Duration::from_secs(5);

impl Setup {
    /// This computer, for whoever runs this process. None for root: a tool is
    /// a person's.
    pub fn here(nix: bool) -> Option<Self> {
        if crate::os::own_uid() == Some(0) {
            return None;
        }
        let home = crate::claude::home_dir()?;
        let var = |n: &str| std::env::var_os(n).map(PathBuf::from);
        let local = var("LOCALAPPDATA").filter(|_| cfg!(windows));
        Some(Self {
            spot: Spot {
                root: super::root(),
                bin: home.join(".local").join("bin"),
                windows: cfg!(windows),
                local: local.clone().map(|d| ("LOCALAPPDATA".into(), d)),
            },
            here: Here {
                os: match std::env::consts::OS {
                    "macos" => "mac",
                    os => os,
                },
                usual: daedalus_tools::found::usual(&home),
                home,
                roaming: var("APPDATA").filter(|_| cfg!(windows)),
                local,
                path: std::env::var_os("PATH")
                    .map(|p| std::env::split_paths(&p).collect())
                    .unwrap_or_default(),
            },
            system: daedalus_tools::file::here(),
            nix: nix || Path::new("/etc/NIXOS").exists(),
            net: Arc::new(super::Web),
            again: [60, 300, 900, 3600].map(Duration::from_secs),
        })
    }
}

/// The thread; dropping it ends it at its next look.
pub struct Keeper(Shutdown);

impl Keeper {
    pub fn start(setup: Setup, door: Box<dyn Door>) -> Self {
        let stop = Shutdown::new();
        let mut keep = Keep::new(setup);
        let until = stop.clone();
        let run = move || {
            while !until.is_stopped() {
                keep.turn(&*door);
                until.wait(EVERY);
            }
        };
        if let Err(e) = std::thread::Builder::new().name("tools".into()).spawn(run) {
            tracing::error!(error = %e, "tools: no thread for them");
        }
        Self(stop)
    }
}

impl Drop for Keeper {
    fn drop(&mut self) {
        self.0.stop();
    }
}

/// One thing to do.
enum Job {
    Put(&'static Tool, WantedTool),
    Remove(&'static Tool),
    Update(&'static Tool, ToolUpdateParams, Copy, Option<String>),
}

enum Done {
    Kept(&'static Tool, Option<WantedTool>, Result<(), String>),
    Updated(ToolUpdated, PathBuf),
}

/// A wish that failed, and when to try again.
struct Tried {
    want: Option<WantedTool>,
    fails: usize,
    at: Instant,
    why: String,
}

/// The tool worked on, and how far it is.
type Doing = Arc<Mutex<Option<(String, String)>>>;

pub(super) struct Keep {
    at: Arc<Setup>,
    versions: Versions,
    wanted: Option<Vec<WantedTool>>,
    updates: VecDeque<ToolUpdateParams>,
    updated: Vec<ToolUpdated>,
    tried: BTreeMap<String, Tried>,
    doing: Doing,
    work: Option<JoinHandle<Done>>,
}

/// Outcomes kept for the page.
const MAX_UPDATED: usize = 8;

impl Keep {
    pub(super) fn new(setup: Setup) -> Self {
        Self {
            at: Arc::new(setup),
            versions: Versions::default(),
            wanted: None,
            updates: VecDeque::new(),
            updated: Vec::new(),
            tried: BTreeMap::new(),
            doing: Doing::default(),
            work: None,
        }
    }

    /// One look: what ended, how it stands, what is wanted, the next thing.
    pub(super) fn turn(&mut self, door: &dyn Door) {
        if self.work.as_ref().is_some_and(JoinHandle::is_finished) {
            self.collect();
        }
        let (report, found) = self.look();
        let Some(answer) = door.tell(&report) else {
            return;
        };
        self.wanted = answer.wanted;
        self.updates.extend(answer.updates);
        if self.work.is_some() {
            return;
        }
        if let Some(job) = self.next(&found) {
            self.start(job);
        }
    }

    /// The work under way, waited for (a test's).
    #[cfg(all(test, unix))]
    pub(super) fn finish(&mut self) {
        while self.work.as_ref().is_some_and(|w| !w.is_finished()) {
            std::thread::sleep(Duration::from_millis(5));
        }
        self.collect();
    }

    fn collect(&mut self) {
        let Some(work) = self.work.take() else {
            return;
        };
        *self.doing.lock_ok() = None;
        match work.join() {
            Ok(Done::Updated(u, real)) => {
                self.versions.forget(&real);
                self.updated.push(u);
                if self.updated.len() > MAX_UPDATED {
                    self.updated.remove(0);
                }
            }
            Ok(Done::Kept(tool, want, result)) => {
                if let Some(p) = want.as_ref().and_then(|w| self.program(tool, &w.version)) {
                    self.versions.forget(&p);
                }
                match result {
                    Ok(()) => {
                        tracing::info!(tool = %tool.id, version = want.map(|w| w.version), "tools: done");
                        self.tried.remove(&tool.id);
                    }
                    Err(why) => {
                        tracing::warn!(tool = %tool.id, %why, "tools: not done; tried again later");
                        let fails = match self.tried.get(&tool.id) {
                            Some(t) if t.want == want => t.fails + 1,
                            _ => 1,
                        };
                        let tried = Tried {
                            want,
                            fails,
                            at: Instant::now(),
                            why,
                        };
                        self.tried.insert(tool.id.clone(), tried);
                    }
                }
            }
            Err(_) => tracing::error!("tools: the work ended without a word"),
        }
    }

    fn program(&self, tool: &Tool, version: &str) -> Option<PathBuf> {
        self.at.spot.program(tool, self.at.system?, version)
    }

    fn wants(&self, tool: &Tool) -> Option<&WantedTool> {
        self.wanted.iter().flatten().find(|w| w.tool == tool.id)
    }

    /// How every tool stands, and the copies found of each.
    fn look(&mut self) -> (ToolsReport, BTreeMap<&'static str, Vec<Copy>>) {
        let at = Arc::clone(&self.at);
        let picks = picked(&at.spot.root);
        let doing = self.doing.lock_ok().clone();
        let mut found = BTreeMap::new();
        let mut tools = Vec::new();
        for tool in daedalus_tools::all() {
            let ours = match at.spot.stands(tool) {
                Stands::Ours { version, before } => Some(ToolOurs { version, before }),
                _ => None,
            };
            let starter = ours.as_ref().map(|_| at.spot.starter(tool));
            let pick = picks.get(&tool.id);
            let all = copies(
                tool,
                &at.here,
                pick.map(PathBuf::as_path),
                &starter.unwrap_or_default(),
            );
            let shown = all.iter().map(|c| ToolCopy {
                path: c.path.display().to_string(),
                version: self.versions.of(tool, &c.path, &c.real),
                how: c.how.name().into(),
                update: c.update().is_some(),
                picked: pick == Some(&c.path),
            });
            tools.push(ToolState {
                id: tool.id.clone(),
                name: tool.name.clone(),
                ours,
                copies: shown.collect(),
                picked_gone: pick
                    .filter(|p| !p.is_file())
                    .map(|p| p.display().to_string()),
                doing: (doing.as_ref())
                    .filter(|(id, _)| *id == tool.id)
                    .map(|(_, how)| how.clone()),
                problem: self.problem(tool),
            });
            found.insert(tool.id.as_str(), all);
        }
        let report = ToolsReport {
            system: at.system.map(Into::into),
            nix: at.nix,
            tools,
            updates: self.updated.clone(),
        };
        (report, found)
    }

    /// Why the wish of now is not met, once a try failed.
    fn problem(&self, tool: &Tool) -> Option<String> {
        let t = self.tried.get(&tool.id)?;
        (t.want.as_ref() == self.wants(tool)).then(|| t.why.clone())
    }

    /// The next thing to do (module doc).
    fn next(&mut self, found: &BTreeMap<&'static str, Vec<Copy>>) -> Option<Job> {
        while let Some(u) = self.updates.pop_front() {
            let copy = daedalus_tools::find(&u.tool).and_then(|t| {
                let all = found.get(t.id.as_str())?;
                let c = all
                    .iter()
                    .find(|c| c.path.display().to_string() == u.path)?;
                Some((t, c.clone()))
            });
            // Gone since it was asked for: the page shows that it is.
            if let Some((t, c)) = copy.filter(|(_, c)| c.update().is_some()) {
                let from = self.versions.of(t, &c.path, &c.real);
                return Some(Job::Update(t, u, c, from));
            }
        }
        if self.at.nix || self.wanted.is_none() {
            return None;
        }
        for tool in daedalus_tools::all() {
            let want = self.wants(tool).cloned();
            if let Some(t) = self.tried.get(&tool.id) {
                let wait = self.at.again[t.fails.min(self.at.again.len()) - 1];
                if t.want == want && t.at.elapsed() < wait {
                    continue;
                }
            }
            let Some(want) = want else {
                if self.at.spot.holds(tool) {
                    return Some(Job::Remove(tool));
                }
                continue;
            };
            let theirs = found.get(tool.id.as_str()).is_some_and(|c| !c.is_empty());
            let put = match self.at.spot.stands(tool) {
                Stands::Ours { version, .. } if version == want.version => {
                    let program = self.program(tool, &version);
                    let says = program.and_then(|p| self.versions.of(tool, &p, &p));
                    says.as_ref() != Some(&version)
                }
                Stands::Ours { .. } => true,
                Stands::Others(_) => want.take_over && !self.at.spot.handed_over(tool),
                Stands::Nothing => want.take_over || !theirs,
            };
            if put {
                return Some(Job::Put(tool, want));
            }
        }
        None
    }

    fn start(&mut self, job: Job) {
        let at = Arc::clone(&self.at);
        let doing = Arc::clone(&self.doing);
        let run = move || match job {
            Job::Put(tool, want) => {
                let result = put(&at, tool, &want, &doing);
                Done::Kept(tool, Some(want), result)
            }
            Job::Remove(tool) => {
                let result = alone(&at.spot.root, || {
                    at.spot.remove(tool, &crate::os::runs_from)
                });
                Done::Kept(tool, None, result)
            }
            Job::Update(tool, asked, copy, from) => {
                let words = "Its own installer is updating it".to_string();
                *doing.lock_ok() = Some((tool.id.clone(), words));
                let (ok, said) = installed_by(&copy);
                // Asked again whatever the installer said of itself.
                let to = ask(tool, &copy.path);
                tracing::info!(tool = %tool.id, ok, %said, "tools: updated by its installer");
                let done = ToolUpdated {
                    request: asked.request,
                    tool: asked.tool,
                    path: asked.path,
                    ok: ok && to.is_some(),
                    from,
                    to,
                    said,
                    at: now_rfc3339(),
                };
                Done::Updated(done, copy.real)
            }
        };
        match std::thread::Builder::new()
            .name("tools-work".into())
            .spawn(run)
        {
            Ok(h) => self.work = Some(h),
            Err(e) => tracing::error!(error = %e, "tools: no thread for the work"),
        }
    }
}

/// One process at a time changes these folders.
fn alone(root: &Path, f: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
    std::fs::create_dir_all(root).map_err(|e| format!("its folder: {e}"))?;
    let Some(_held) = crate::os::lock_exclusive(&root.join("lock")) else {
        return Err("another program of Daedalus is at work on the tools".into());
    };
    f()
}

fn put(at: &Setup, tool: &Tool, want: &WantedTool, doing: &Doing) -> Result<(), String> {
    let none = "its maker has no build for this computer";
    let system = at.system.ok_or(none)?;
    let named = want.builds.get(system).ok_or(none)?;
    let print = Print {
        sha256: named.sha256.clone(),
        size: named.size,
    };
    print.check()?;
    let v = &want.version;
    let mut fetch = |to: &Path| {
        let said = at.net.says(&tool.maker.says_url(v))?;
        if maker::builds(tool, v, &said)?.get(system) != Some(&print) {
            return Err(
                "the fingerprint your home named is not the one its maker publishes; nothing \
                 was downloaded"
                    .into(),
            );
        }
        let build = tool.builds.get(system).ok_or(none)?;
        at.net.download(&build.url(v), to, &print)
    };
    let mut step = |s: Step| {
        let words = match s {
            Step::Downloading => format!("Downloading {v}"),
            Step::Unpacking => format!("Unpacking {v}"),
            Step::Asking => format!("Trying {v}"),
            Step::Keeping | Step::Switching | Step::Clearing => format!("Putting {v} in place"),
        };
        *doing.lock_ok() = Some((tool.id.clone(), words));
    };
    alone(&at.spot.root, || {
        let mut hands = Hands {
            fetch: &mut fetch,
            ask: &|p| ask(tool, p),
            busy: &crate::os::runs_from,
            step: &mut step,
        };
        (at.spot).put(tool, system, v, want.take_over, &mut hands)
    })
}
