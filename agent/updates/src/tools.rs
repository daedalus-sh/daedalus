//! A change to the list of tools (the site's `tools.json`, crate
//! `daedalus-tools`): what the makers say of a new version is looked up,
//! written down and committed. The other computers follow by themselves. Only
//! when the home itself runs something else after it is its system built
//! again, with Nix.
//!
//! ```text
//! validate ─▶ lock ─▶ read the list ─▶ per new version: the maker's page ─▶ (its signature)
//!                                                                              │
//!     done/no-change ◀─(same)─ the next list ◀─────────────────────────────────┘
//!                                   │
//!                            write ─▶ commit ─┬─(the home is as it was)─▶ push ─▶ done/complete
//!                                             └▶ build ─▶ reboot check ─▶ switch (twice) ─▶ look ─▶ push
//!                                                 fail: revert (and switch back) ─▶ failed
//! ```
use crate::policy::{self, Site};
use crate::{asked_by, Done, Effect, Machine, Next, Outcome, Phase, Reply};
use daedalus_tools::list::{words, Change, List, Release, HOME};
use daedalus_tools::{find, maker};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const LIST: &str = "site/tools.json";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    pub change: Change,
    pub actor: String,
}

/// What the home's own system holds after a switch.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Holds {
    pub id: String,
    pub program: String,
    pub version: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Stage {
    Lock,
    Read,
    /// The maker's page, then its signature, for the first version missing.
    Page,
    Signature(String),
    Write,
    Commit,
    Build,
    Reboot,
    Switch(u8),
    Look,
    Push,
    /// A failure before the switch: only the commit goes back.
    Revert(Outcome),
    RevertAll(Outcome),
    SwitchBack(Outcome),
    End(Outcome),
}

#[derive(Clone, Debug)]
pub struct ToolsUpdate {
    request: Request,
    site: Site,
    /// The list as it was read, and its text.
    before: List,
    text: String,
    next: List,
    /// Versions still to be looked up, and what was found.
    wanted: BTreeMap<String, String>,
    found: BTreeMap<String, Release>,
    commit: Option<String>,
    rolled_back: bool,
    stage: Stage,
}

/// The tools a change is about.
fn ids(change: &Change) -> Vec<String> {
    match change {
        Change::Update { tools } => tools.keys().cloned().collect(),
        Change::Back { tool } | Change::Add { tool, .. } | Change::Remove { tool, .. } => {
            vec![tool.clone()]
        }
    }
}

/// What can be said of a change before the list is read.
pub fn check(change: &Change) -> Result<(), String> {
    let ids = ids(change);
    if ids.is_empty() {
        return Err("no tool named".into());
    }
    if let Some(id) = ids.iter().find(|id| find(id).is_none()) {
        return Err(format!("Daedalus has no file for a tool named {id:?}"));
    }
    let versions: Vec<&String> = match change {
        Change::Update { tools } => tools.values().collect(),
        Change::Add { version, .. } => version.iter().collect(),
        _ => vec![],
    };
    if let Some(v) = versions.iter().find(|v| !daedalus_tools::version::valid(v)) {
        return Err(format!("{v:?} is not a version"));
    }
    match change {
        Change::Add { computer, .. } | Change::Remove { computer, .. }
            if !daedalus_tools::list::valid_computer(computer) =>
        {
            Err(format!("{computer:?} is not a computer"))
        }
        _ => Ok(()),
    }
}

impl ToolsUpdate {
    pub fn new(request: Request, site: Site) -> Self {
        let stage = if site.engine_override {
            Stage::End(Outcome::failed(Phase::Validating, policy::OVERRIDE))
        } else if let Err(e) = check(&request.change) {
            Stage::End(Outcome::failed(Phase::Validating, e))
        } else {
            Stage::Lock
        };
        ToolsUpdate {
            request,
            site,
            before: List::default(),
            text: String::new(),
            next: List::default(),
            wanted: BTreeMap::new(),
            found: BTreeMap::new(),
            commit: None,
            rolled_back: false,
            stage,
        }
    }

    pub fn what(&self) -> String {
        words(&self.request.change)
    }
    pub fn tools(&self) -> Vec<String> {
        ids(&self.request.change)
    }
    pub fn commit(&self) -> Option<&str> {
        self.commit.as_deref()
    }
    pub fn rolled_back(&self) -> bool {
        self.rolled_back
    }

    /// The version being looked up.
    fn asked(&self) -> (&'static daedalus_tools::Tool, &str) {
        let (id, v) = self.wanted.iter().next().expect("a version to look up");
        (find(id).expect("checked"), v)
    }

    /// All looked up: what the list becomes.
    fn decide(&mut self) -> Stage {
        if !self.wanted.is_empty() {
            return Stage::Page;
        }
        match self.before.changed(&self.request.change, &self.found) {
            Err(e) => Stage::End(Outcome::failed(Phase::Resolving, e)),
            Ok(next) if next == self.before => Stage::End(Outcome::done(Done::NoChange)),
            Ok(next) => {
                self.next = next;
                Stage::Write
            }
        }
    }

    fn message(&self) -> Vec<String> {
        vec![
            format!("tools: {}", self.what()),
            format!(
                "Applied from daedalus by {}.",
                asked_by(&self.request.actor)
            ),
        ]
    }

    /// What the home must hold once it has switched.
    fn holds(&self) -> Vec<Holds> {
        let of = |w: daedalus_tools::list::Wanted| Holds {
            program: find(&w.tool).map_or_else(String::new, |t| t.command.clone()),
            version: w.release.version,
            id: w.tool,
        };
        self.next.of(HOME).into_iter().map(of).collect()
    }
}

impl Machine for ToolsUpdate {
    fn next(&self) -> Next {
        Next::Do(match &self.stage {
            Stage::End(o) => return Next::Finish(o.clone()),
            Stage::Lock => Effect::AcquireRebuildLock,
            Stage::Read => Effect::ReadToolsList,
            Stage::Page => {
                let (tool, v) = self.asked();
                Effect::FetchPage {
                    url: tool.maker.says_url(v),
                    most: maker::MAX_ANSWER,
                }
            }
            Stage::Signature(_) => {
                let (tool, v) = self.asked();
                let s = tool.maker.signature(v).expect("a signature to check");
                Effect::CheckSignature {
                    file: s.file,
                    key: s.key,
                    fingerprint: s.fingerprint,
                }
            }
            Stage::Write => Effect::PublishToolsList {
                before: self.text.clone(),
                after: String::from_utf8_lossy(&self.next.write()).into_owned(),
            },
            Stage::Commit => Effect::Commit {
                paths: vec![LIST.into()],
                message: self.message(),
            },
            Stage::Build => Effect::Build,
            Stage::Reboot => Effect::RebootCheck,
            Stage::Switch(attempt) => Effect::Switch { attempt: *attempt },
            Stage::Look => Effect::VerifyTools {
                holds: self.holds(),
            },
            Stage::Push => Effect::Push,
            Stage::Revert(_) | Stage::RevertAll(_) => Effect::Revert {
                commit: self.commit.clone().unwrap_or_default(),
            },
            Stage::SwitchBack(_) => Effect::SwitchBack,
        })
    }

    fn absorb(&mut self, _effect: &Effect, reply: Reply) {
        let stage = std::mem::replace(&mut self.stage, Stage::Lock);
        let fail = |phase, e: String| Stage::End(Outcome::failed(phase, e));
        self.stage = match (stage, reply) {
            (Stage::Lock, r) if r.is_ok() => Stage::Read,
            (Stage::Lock, _) => fail(
                Phase::Waiting,
                format!(
                    "another rebuild held {} for 20 minutes. Nothing was changed.",
                    self.site.lockfile
                ),
            ),
            // A home without the file has an empty list.
            (Stage::Read, Reply::Text(text)) => {
                let list = if text.is_empty() {
                    Ok(List::default())
                } else {
                    List::read(text.as_bytes())
                };
                match list {
                    Err(e) => fail(Phase::Resolving, e),
                    Ok(list) => {
                        self.wanted = list.needs(&self.request.change);
                        self.before = list;
                        self.text = text;
                        self.decide()
                    }
                }
            }
            (Stage::Read, r) => fail(Phase::Resolving, r.err_text()),
            (Stage::Page, Reply::Text(page)) => {
                let (tool, v) = self.asked();
                if tool.maker.signature(v).is_some() {
                    Stage::Signature(page)
                } else {
                    self.take(&page)
                }
            }
            (Stage::Page, r) => {
                let (tool, v) = self.asked();
                let e = format!(
                    "{}: its maker did not answer about {v} ({}). Nothing was changed.",
                    tool.name,
                    r.err_text()
                );
                fail(Phase::Resolving, e)
            }
            (Stage::Signature(page), Reply::Ok) => self.take(&page),
            (Stage::Signature(_), r) => {
                let (tool, v) = self.asked();
                let e = format!(
                    "{} {v}: {}. Nothing was changed.",
                    tool.name,
                    r.err_text()
                );
                fail(Phase::Resolving, e)
            }
            (Stage::Write, r) if r.is_ok() => Stage::Commit,
            (Stage::Write, r) => fail(Phase::Writing, r.err_text()),
            (Stage::Commit, Reply::Sha(sha)) => {
                self.commit = Some(sha);
                if self.before.home_differs(&self.next) {
                    Stage::Build
                } else {
                    Stage::Push
                }
            }
            (Stage::Commit, _) => fail(
                Phase::Committing,
                format!("git commit failed: {LIST} is written and not committed"),
            ),
            (Stage::Build, r) if r.is_ok() => Stage::Reboot,
            (Stage::Build, r) => Stage::Revert(Outcome::failed(Phase::Building, r.err_text())),
            (Stage::Reboot, Reply::Reboot(Some(reasons))) => Stage::Revert(Outcome::Done {
                phase: Done::RebootRequired,
                note: self.site.reboot_note(&reasons, "This computer is already waiting for a restart, so nothing was changed. Try again after it."),
            }),
            (Stage::Reboot, _) => Stage::Switch(1),
            (Stage::Switch(_), r) if r.is_ok() => Stage::Look,
            (Stage::Switch(1), _) => Stage::Switch(2),
            (Stage::Switch(_), r) => {
                Stage::RevertAll(Outcome::failed(Phase::Switching, r.err_text()))
            }
            (Stage::Look, Reply::List(bad)) if bad.is_empty() => Stage::Push,
            (Stage::Look, r) => {
                let what = match r {
                    Reply::List(bad) => bad.join(", "),
                    r => r.err_text(),
                };
                Stage::RevertAll(Outcome::failed(
                    Phase::Verifying,
                    format!("after the switch: {what}. Put back as it was."),
                ))
            }
            // A failed push is logged, never fatal: the list is this home's.
            (Stage::Push, _) => Stage::End(Outcome::done(Done::Complete)),
            (Stage::Revert(then), _) => {
                self.commit = None;
                self.rolled_back = true;
                Stage::End(then)
            }
            (Stage::RevertAll(then), _) => {
                self.commit = None;
                Stage::SwitchBack(then)
            }
            (Stage::SwitchBack(then), _) => {
                self.rolled_back = true;
                Stage::End(then)
            }
            (Stage::End(o), _) => Stage::End(o),
        };
    }

    fn phase(&self) -> Phase {
        match &self.stage {
            Stage::Lock => Phase::Waiting,
            Stage::Read | Stage::Page | Stage::Signature(_) => Phase::Resolving,
            Stage::Write => Phase::Writing,
            Stage::Commit => Phase::Committing,
            Stage::Build | Stage::Reboot => Phase::Building,
            Stage::Switch(_) => Phase::Switching,
            Stage::Look => Phase::Verifying,
            Stage::Push => Phase::Pushing,
            Stage::Revert(Outcome::Failed { phase, .. }) => *phase,
            Stage::Revert(_) => Phase::Building,
            Stage::RevertAll(_) | Stage::SwitchBack(_) => Phase::RollingBack,
            Stage::End(_) => Phase::Validating,
        }
    }
}

impl ToolsUpdate {
    /// What the maker said of the version asked for, kept; then the next one.
    fn take(&mut self, page: &str) -> Stage {
        let (tool, v) = self.asked();
        let (id, v) = (tool.id.clone(), v.to_string());
        match maker::builds(tool, &v, page.as_bytes()) {
            Err(e) => Stage::End(Outcome::failed(
                Phase::Resolving,
                format!("{} {v}: {e}. Nothing was changed.", tool.name),
            )),
            Ok(builds) => {
                self.wanted.remove(&id);
                self.found.insert(id, Release { version: v, builds });
                self.decide()
            }
        }
    }
}
