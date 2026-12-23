//! One verdict (7.7): how each service is, in one word and one sentence, and
//! how the home is, made from them, the alerts, the disks, the second copies,
//! the late jobs and the computers. Every page takes it from here instead of
//! summing for itself. A muted alert never counts, and is named; a part that
//! could not be read is named too, and never taken as fine.
use super::activity::{self, Happened, HappenedKind, Went};
use super::daily::inputs::services;
use super::host::{self, HostFacts};
use super::operations::{ignored, output, Context, OpError, Reply};
use super::reports::{stringify, J};
use super::runs::{self, now, stem, Owner, OwnerKind, Ownership, Run, RunKind, RunState};
use super::{feeds, infrastructure, mcp, nodes};
use daedalus_queries::{services::Read, summary::Summary};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    future::Future,
    path::PathBuf,
    pin::Pin,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::Mutex;

/// Each page asks for it, and it asks half the box.
const FRESH: Duration = Duration::from_secs(15);
/// A mirror runs every hour: this far behind, it has stopped.
const BEHIND: i64 = 26 * 3600;
/// A pool this full slows down, and soon takes no more.
const FULL: f64 = 85.0;
/// A run nobody has closed for this long is not still going.
const GOING: i64 = 2 * 3600;
/// The roles the rest of a home cannot do without.
const BASE: &[&str] = &["dns", "ingress", "database", "sign-in"];
/// Alerts that only repeat a part read here (rules.yaml): failed units, the
/// pools, the computers.
const REPEATS: &[&str] = &[
    "systemd-unit-failed-1",
    "zfs-pool-state-1",
    "machine-link-down-1",
];

#[derive(Serialize, Clone, Debug)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Verdict {
    /// Seconds since 1970.
    pub checked_at: i64,
    pub home: HomeVerdict,
    pub services: Vec<ServiceVerdict>,
    pub computers: Vec<ComputerVerdict>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct HomeVerdict {
    /// Never `off`. `down` when what the rest needs is down.
    pub status: Status,
    pub says: String,
    /// Since the first of its concerns, null when none says when.
    pub since: Option<i64>,
    /// What needs somebody, the worst first: one row for each thing.
    pub concerns: Vec<Concern>,
    /// What is kept quiet on purpose, and counts for nothing above.
    pub muted: Vec<Muted>,
    /// What this answer could not read.
    pub unread: Vec<VerdictPart>,
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Down,
    Attention,
    /// Starting, or being changed now.
    Working,
    /// Stopped, or switched off.
    Off,
    Fine,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ServiceVerdict {
    pub owner: Owner,
    pub status: Status,
    pub says: String,
    pub since: Option<i64>,
    /// Its trouble is kept quiet on purpose: the home does not count it.
    pub muted: bool,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ComputerVerdict {
    pub id: String,
    pub name: String,
    pub status: Status,
    pub says: String,
    pub since: Option<i64>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Concern {
    pub kind: ConcernKind,
    pub name: String,
    /// The service, or the service that keeps what this is about.
    pub owner: Option<Owner>,
    pub status: Status,
    pub says: String,
    pub since: Option<i64>,
}
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum ConcernKind {
    Service,
    /// A unit no service owns.
    Unit,
    Alert,
    Disk,
    Backup,
    Job,
    Computer,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Muted {
    pub name: String,
    pub owner: Option<Owner>,
    pub says: String,
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum VerdictPart {
    /// Whether each address answers.
    Addresses,
    Alerts,
    Jobs,
    /// The disks and the second copies.
    Disks,
    Computers,
    /// What is being changed now.
    Changes,
}

// ── what it is made from ────────────────────────────────────────────────────

/// Everything read, before anything is decided. `None` was not read.
struct Parts {
    now: i64,
    runs: Arc<runs::RunList>,
    own: Ownership,
    /// Module -> whether its switch is on.
    switches: BTreeMap<String, bool>,
    /// Published name -> the container behind it.
    published: BTreeMap<String, Option<String>>,
    /// The providers of `BASE`.
    base: BTreeSet<String>,
    probes: Option<Vec<(String, bool)>>,
    alerts: Option<Vec<Alert>>,
    rules: Option<Vec<Rule>>,
    checks: Option<Vec<Check>>,
    /// A job's unit, whether it mails, and its check.
    jobs: Vec<Job>,
    facts: Option<HostFacts>,
    computers: Option<Vec<Computer>>,
    going: Option<Vec<Happened>>,
}

/// One alert Grafana holds now (Alertmanager's own list).
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Alert {
    #[serde(default)]
    labels: BTreeMap<String, String>,
    #[serde(default)]
    annotations: BTreeMap<String, String>,
    status: AlertStatus,
    starts_at: Option<String>,
}
#[derive(Deserialize)]
struct AlertStatus {
    state: String,
}
impl Alert {
    fn name(&self) -> &str {
        // A rule that lost its data alerts under another name.
        let at = |k: &str| self.labels.get(k).map(String::as_str);
        at("rulename").or(at("alertname")).unwrap_or("An alert")
    }
    fn since(&self) -> Option<i64> {
        seconds(self.starts_at.as_deref()?)
    }
    fn says(&self) -> String {
        match self.annotations.get("summary").filter(|s| !s.is_empty()) {
            Some(s) => sentence(s),
            None => sentence(self.name()),
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Rule {
    name: String,
    #[serde(default)]
    query: String,
    #[serde(default)]
    is_paused: bool,
}

#[derive(Deserialize)]
struct Check {
    slug: Option<String>,
    status: Option<String>,
    last_ping: Option<String>,
}
#[derive(Deserialize)]
struct Job {
    unit: String,
    #[serde(default)]
    email: bool,
    #[serde(default)]
    slug: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Computer {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) state: String,
    /// A phone: it comes and goes, and nothing waits for it.
    light: bool,
    connected: Option<bool>,
    last_seen_at: String,
    policy: ComputerPolicy,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ComputerPolicy {
    /// Off for one that sleeps or leaves the house.
    alert_link_down: Option<bool>,
}

/// A module, or the control plane, which is one too and is named for itself.
fn module(own: &Ownership, id: &str) -> Option<Owner> {
    match id {
        "daedalus" => own.named(id),
        _ => own.named(&format!("module:{id}")),
    }
}

pub(super) fn seconds(at: &str) -> Option<i64> {
    Some(chrono::DateTime::parse_from_rfc3339(at).ok()?.timestamp())
}
fn sentence(s: &str) -> String {
    let s = s.trim();
    if s.ends_with(['.', '!', '?']) {
        s.into()
    } else {
        format!("{s}.")
    }
}
/// `a`, `a and b`, `a, b and c`; past three, how many more.
fn and(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [a] => (*a).into(),
        [a, b] => format!("{a} and {b}"),
        [a, b, c] => format!("{a}, {b} and {c}"),
        [a, b, rest @ ..] => format!("{a}, {b} and {} more", rest.len()),
    }
}

/// The names the rule on dead containers leaves out: whoever wrote the rules
/// muted them there, and nothing else says so.
fn left_out(rules: &[Rule]) -> BTreeSet<String> {
    const RULE: &str = "container_up{name!";
    rules
        .iter()
        .filter_map(|r| r.query.split_once(RULE))
        .filter_map(|(_, rest)| rest.trim_start_matches(['=', '~']).strip_prefix('"'))
        .filter_map(|rest| rest.split_once('"'))
        .flat_map(|(names, _)| names.split('|'))
        .filter(|n| !n.is_empty())
        .map(str::to_owned)
        .collect()
}

// ── the decision ────────────────────────────────────────────────────────────

struct Trouble {
    status: Status,
    says: String,
    since: Option<i64>,
    quiet: bool,
}

/// How the parts that are always on are, together.
fn standing(of: &[&Run], quiet: &BTreeSet<String>) -> Vec<Trouble> {
    let always: Vec<&&Run> = of.iter().filter(|r| r.kind == RunKind::Always).collect();
    let off = |r: &Run| r.state == RunState::Off;
    let dead = |r: &Run| matches!(r.state, RunState::Failed | RunState::Restarting);
    let all = !always.is_empty() && always.iter().all(|r| dead(r) || off(r));
    let any_dead = always.iter().any(|r| dead(r));
    let row = |r: &Run, status, says| Trouble {
        status,
        says,
        since: r.changed_at,
        quiet: quiet.contains(name(r)),
    };
    let mut found: Vec<Trouble> = always
        .iter()
        .filter_map(|r| {
            let n = name(r);
            Some(match r.state {
                RunState::Failed => row(
                    r,
                    if all { Status::Down } else { Status::Attention },
                    format!("{n} stopped with an error and is not running."),
                ),
                RunState::Restarting => row(
                    r,
                    if all { Status::Down } else { Status::Attention },
                    format!("{n} keeps stopping with an error and is started again."),
                ),
                RunState::Off => row(
                    r,
                    match (all, any_dead) {
                        (true, false) => Status::Off,
                        (true, true) => Status::Down,
                        (false, _) => Status::Attention,
                    },
                    format!("{n} is stopped."),
                ),
                RunState::Working => row(r, Status::Working, format!("{n} is starting.")),
                _ => return None,
            })
        })
        .collect();
    found.extend(
        of.iter()
            .filter(|r| r.kind != RunKind::Always && dead(r))
            .map(|r| {
                row(
                    r,
                    Status::Attention,
                    match r.kind {
                        RunKind::Scheduled => format!("Its job {} failed.", name(r)),
                        _ => format!("{} failed.", name(r)),
                    },
                )
            }),
    );
    found
}
/// The name a run is known by: its container's, or its unit's.
fn name(run: &Run) -> &str {
    run.container.as_deref().unwrap_or_else(|| stem(&run.id))
}

impl Parts {
    /// Whose a published name, a container or a scrape's job is.
    fn whose(&self, name: &str) -> Option<Owner> {
        whose(&self.own, &self.published, name).or_else(|| {
            self.switches
                .contains_key(name)
                .then(|| module(&self.own, name))
                .flatten()
        })
    }

    fn decide(&self) -> Verdict {
        let mut quiet = self.rules.as_deref().map(left_out).unwrap_or_default();
        quiet.extend(
            self.jobs
                .iter()
                .filter(|j| !j.email && j.slug.is_none())
                .map(|j| j.unit.clone()),
        );
        let mut found: BTreeMap<Owner, Vec<Trouble>> = BTreeMap::new();
        let mut rest: Vec<Concern> = vec![];
        let mut muted: Vec<Muted> = vec![];

        let mut by: BTreeMap<Owner, Vec<&Run>> = BTreeMap::new();
        for run in &self.runs.runs {
            match &run.owner {
                Some(owner) => by.entry(owner.clone()).or_default().push(run),
                None if quiet.contains(name(run)) => {}
                None if matches!(run.state, RunState::Failed | RunState::Restarting) => {
                    rest.push(Concern {
                        kind: ConcernKind::Unit,
                        name: name(run).into(),
                        owner: None,
                        status: Status::Attention,
                        says: "It failed, and no service owns it.".into(),
                        since: run.changed_at,
                    })
                }
                None => {}
            }
        }
        for (owner, runs) in &by {
            found.insert(owner.clone(), standing(runs, &quiet));
        }
        let mut add = |found: &mut BTreeMap<Owner, Vec<Trouble>>,
                       owner: Option<Owner>,
                       kind: ConcernKind,
                       name: &str,
                       trouble: Trouble| match owner {
            Some(owner) => found.entry(owner).or_default().push(trouble),
            None if trouble.quiet => {}
            None => rest.push(Concern {
                kind,
                name: name.into(),
                owner: None,
                status: trouble.status,
                says: trouble.says,
                since: trouble.since,
            }),
        };

        for (probe, answers) in self.probes.iter().flatten() {
            if !answers {
                let trouble = Trouble {
                    status: Status::Down,
                    says: format!("{probe} does not answer at its address."),
                    since: None,
                    quiet: quiet.contains(probe),
                };
                let owner = self.whose(probe);
                add(&mut found, owner, ConcernKind::Service, probe, trouble);
            }
        }
        for alert in self.alerts.iter().flatten() {
            let label = |k: &str| alert.labels.get(k).map(String::as_str);
            let owner = label("name")
                .or(label("job"))
                .and_then(|name| self.whose(name));
            if alert.status.state != "active" {
                muted.push(Muted {
                    name: alert.name().into(),
                    owner,
                    says: format!("Silenced now: {}", alert.says()),
                });
            } else if !label("__alert_rule_uid__").is_some_and(|u| REPEATS.contains(&u)) {
                let trouble = Trouble {
                    status: Status::Attention,
                    says: alert.says(),
                    since: alert.since(),
                    quiet: false,
                };
                add(&mut found, owner, ConcernKind::Alert, alert.name(), trouble);
            }
        }
        for check in self.checks.iter().flatten() {
            let Some(slug) = check.slug.as_deref() else {
                continue;
            };
            let unit = self
                .jobs
                .iter()
                .find(|j| j.slug.as_deref() == Some(slug))
                .map_or(slug, |j| &j.unit);
            match check.status.as_deref() {
                Some("down") => {
                    let trouble = Trouble {
                        status: Status::Attention,
                        says: format!("Its job {unit} failed or is late."),
                        since: check.last_ping.as_deref().and_then(seconds),
                        quiet: false,
                    };
                    let owner = self.own.unit(unit);
                    add(&mut found, owner, ConcernKind::Job, unit, trouble);
                }
                Some("paused") => muted.push(Muted {
                    name: unit.into(),
                    owner: self.own.unit(unit),
                    says: "Nobody is told when this job is late: its check is paused.".into(),
                }),
                _ => {}
            }
        }

        for id in self.switches.keys() {
            if let Some(owner) = module(&self.own, id) {
                found.entry(owner).or_default();
            }
        }
        let services: Vec<ServiceVerdict> = found
            .into_iter()
            .map(|(owner, troubles)| {
                let runs = by.get(&owner).map_or(&[][..], |r| r);
                self.service(owner, troubles, runs)
            })
            .collect();

        for name in &quiet {
            let run = self.runs.runs.iter().find(|r| self::name(r) == name);
            if let Some(run) = run {
                muted.push(Muted {
                    name: name.clone(),
                    owner: run.owner.clone(),
                    says: "Nobody is told when it stops: its alerts are off.".into(),
                });
            }
        }
        for rule in self.rules.iter().flatten().filter(|r| r.is_paused) {
            muted.push(Muted {
                name: rule.name.clone(),
                owner: None,
                says: "This alert is switched off.".into(),
            });
        }
        rest.extend(self.facts.iter().flat_map(|f| storage(f, self.now)));
        let computers: Vec<ComputerVerdict> = self
            .computers
            .iter()
            .flatten()
            .filter(|c| c.state == "approved" && !c.light)
            .map(computer)
            .collect();
        rest.extend(
            computers
                .iter()
                .filter(|c| c.status == Status::Attention)
                .map(|c| Concern {
                    kind: ConcernKind::Computer,
                    name: c.name.clone(),
                    owner: None,
                    status: c.status,
                    says: c.says.clone(),
                    since: c.since,
                }),
        );
        let home = self.home(&services, rest, muted);
        Verdict {
            checked_at: self.now,
            home,
            services,
            computers,
        }
    }

    fn service(&self, owner: Owner, mut troubles: Vec<Trouble>, runs: &[&Run]) -> ServiceVerdict {
        let of = |status, says: String, since, muted| ServiceVerdict {
            owner: owner.clone(),
            status,
            says,
            since,
            muted,
        };
        if owner.kind == OwnerKind::Module && self.switches.get(&owner.id) == Some(&false) {
            return of(Status::Off, "Switched off.".into(), None, false);
        }
        // What is being changed stops and starts: that is no trouble.
        let changing = self.going.iter().flatten().find(|e| {
            e.went == Went::Going
                && matches!(e.kind, HappenedKind::Update | HappenedKind::Deploy)
                && self.now - e.at < GOING
                && e.about.iter().any(|a| a.owner.as_ref() == Some(&owner))
        });
        if let Some(event) = changing {
            return of(Status::Working, event.says.clone(), Some(event.at), false);
        }
        troubles.sort_by_key(|t| (t.quiet, t.status));
        match troubles.first() {
            Some(t) => {
                // An alert on the same thing knows when it began.
                let since = t
                    .since
                    .or_else(|| troubles.iter().filter_map(|t| t.since).min());
                of(t.status, t.says.clone(), since, t.quiet)
            }
            None => {
                let always = || runs.iter().filter(|r| r.kind == RunKind::Always);
                let says = match always().count() {
                    0 if runs.is_empty() => "On. It runs nothing of its own.",
                    0 => "Ready. It runs when it is needed.",
                    _ => "Running.",
                };
                let since = always().filter_map(|r| r.started_at).max();
                of(Status::Fine, says.into(), since, false)
            }
        }
    }

    fn unread(&self) -> Vec<VerdictPart> {
        use VerdictPart as P;
        [
            (self.probes.is_none(), P::Addresses),
            (self.alerts.is_none() || self.rules.is_none(), P::Alerts),
            (self.checks.is_none(), P::Jobs),
            (self.facts.is_none(), P::Disks),
            (
                // The controller did not say which are connected.
                self.computers
                    .as_ref()
                    .is_none_or(|all| all.iter().any(|c| !c.light && c.connected.is_none())),
                P::Computers,
            ),
            (self.going.is_none(), P::Changes),
        ]
        .into_iter()
        .filter_map(|(missed, part)| missed.then_some(part))
        .collect()
    }

    fn home(
        &self,
        services: &[ServiceVerdict],
        rest: Vec<Concern>,
        muted: Vec<Muted>,
    ) -> HomeVerdict {
        let on = |s: &ServiceVerdict| {
            s.owner.kind != OwnerKind::Module || self.switches.get(&s.owner.id) != Some(&false)
        };
        let mut concerns: Vec<Concern> = services
            .iter()
            .filter(|s| !s.muted && on(s))
            // One that is on and stopped is no accident nobody should hear of.
            .filter(|s| matches!(s.status, Status::Down | Status::Attention | Status::Off))
            .map(|s| Concern {
                kind: ConcernKind::Service,
                name: s.owner.name.clone(),
                owner: Some(s.owner.clone()),
                status: s.status,
                says: s.says.clone(),
                since: s.since,
            })
            .chain(rest)
            .collect();
        concerns.sort_by(|a, b| (a.status, &a.name).cmp(&(b.status, &b.name)));
        let names = |of: &[&Concern]| and(&of.iter().map(|c| &*c.name).collect::<Vec<_>>());
        let broken: Vec<&Concern> = concerns
            .iter()
            .filter(|c| c.status == Status::Down)
            .filter(|c| match (&c.owner, c.kind) {
                (Some(o), _) => o.kind == OwnerKind::Module && self.base.contains(&o.id),
                (None, kind) => kind == ConcernKind::Disk,
            })
            .collect();
        let working: Vec<&str> = services
            .iter()
            .filter(|s| s.status == Status::Working && !s.muted)
            .map(|s| &*s.owner.name)
            .collect();
        let unread = self.unread();
        let (status, mut says) = if !broken.is_empty() {
            let be = if broken.len() == 1 { "is" } else { "are" };
            let says = format!("{} {be} down, and the rest needs it.", names(&broken));
            (Status::Down, says)
        } else if !concerns.is_empty() {
            let all: Vec<&Concern> = concerns.iter().collect();
            let says = match all.len() {
                1 => format!("One thing needs you: {}.", names(&all)),
                n => format!("{n} things need you: {}.", names(&all)),
            };
            (Status::Attention, says)
        } else if !working.is_empty() {
            let says = format!("Starting or changing now: {}.", and(&working));
            (Status::Working, says)
        } else if unread.is_empty() {
            (Status::Fine, "Everything is fine.".into())
        } else {
            (Status::Fine, "Nothing that could be read needs you.".into())
        };
        if !unread.is_empty() {
            let parts: Vec<&str> = unread.iter().map(|p| p.says()).collect();
            says = format!("{says} Not read: {}.", and(&parts));
        }
        HomeVerdict {
            status,
            says,
            since: concerns.iter().filter_map(|c| c.since).min(),
            concerns,
            muted,
            unread,
        }
    }
}
impl VerdictPart {
    fn says(self) -> &'static str {
        match self {
            Self::Addresses => "whether each address answers",
            Self::Alerts => "the alerts",
            Self::Jobs => "the late jobs",
            Self::Disks => "the disks and second copies",
            Self::Computers => "the computers",
            Self::Changes => "what is being changed",
        }
    }
}

fn computer(c: &Computer) -> ComputerVerdict {
    let sleeps = c.policy.alert_link_down == Some(false);
    let seen = seconds(&c.last_seen_at);
    let (status, says, since) = match c.connected {
        Some(true) => (Status::Fine, "Connected.", None),
        Some(false) if sleeps => (
            Status::Fine,
            "Asleep or away, which it is allowed to be.",
            seen,
        ),
        Some(false) => (
            Status::Attention,
            "It should be connected, and is not.",
            seen,
        ),
        None => (Status::Fine, "Whether it is connected was not read.", seen),
    };
    ComputerVerdict {
        id: c.id.clone(),
        name: c.name.clone(),
        status,
        says: says.into(),
        since,
    }
}

fn storage(facts: &HostFacts, now: i64) -> Vec<Concern> {
    let of = |kind, name: &str, status, says: String, since| Concern {
        kind,
        name: name.into(),
        owner: None,
        status,
        says,
        since,
    };
    let mut rows = vec![];
    for d in &facts.disks {
        let bad = |n: Option<u64>| n.is_some_and(|n| n > 0);
        let says = if d.passed == Some(false) || bad(d.critical_warning) {
            "The disk says it is failing: replace it."
        } else if bad(d.pending) || bad(d.uncorrectable) {
            "The disk has places it cannot read."
        } else {
            continue;
        };
        let status = Status::Attention;
        rows.push(of(ConcernKind::Disk, &d.device, status, says.into(), None));
    }
    for p in &facts.pools {
        let scrub = p.scrub.as_ref();
        let (status, says, since) = if p.health != "ONLINE" {
            let gone = p.health != "DEGRADED";
            (
                if gone {
                    Status::Down
                } else {
                    Status::Attention
                },
                if gone {
                    format!("The pool cannot be used: {}.", p.health.to_lowercase())
                } else {
                    "A disk of the pool is missing or failing: it runs on the others.".into()
                },
                None,
            )
        } else if p.capacity_pct.is_some_and(|n| n >= FULL) {
            let pct = p.capacity_pct.unwrap_or_default();
            (Status::Attention, format!("The pool is {pct}% full."), None)
        } else if scrub.is_some_and(|s| s.errors.is_some_and(|n| n > 0)) {
            (
                Status::Attention,
                "Its last check found errors.".into(),
                scrub.and_then(|s| s.ended_at),
            )
        } else {
            continue;
        };
        rows.push(of(ConcernKind::Disk, &p.name, status, says, since));
    }
    for r in &facts.replication {
        let says = match r.target_at {
            None => format!("It has no second copy in {} yet.", r.target),
            Some(at) if now - at > BEHIND => format!("Its second copy in {} is behind.", r.target),
            Some(_) => continue,
        };
        rows.push(of(
            ConcernKind::Backup,
            &r.source,
            Status::Attention,
            says,
            r.target_at,
        ));
    }
    rows
}

// ── reading ─────────────────────────────────────────────────────────────────

async fn asked<T: DeserializeOwned>(read: Read, at: &str) -> Option<T> {
    let socket = PathBuf::from(std::env::var_os("DAEDALUS_SERVICES_SOCKET")?);
    let reply = services::read(&socket, read).await.ok()?;
    serde_json::from_value(reply.pointer(at)?.clone()).ok()
}
async fn rules() -> Option<Vec<Rule>> {
    #[derive(Deserialize)]
    struct Group {
        rules: Vec<Rule>,
    }
    let groups: Vec<Group> = asked(Read::Rules, "/data/groups").await?;
    Some(groups.into_iter().flat_map(|g| g.rules).collect())
}
async fn probes() -> Option<Vec<(String, bool)>> {
    let said = mcp::ops::summary(Summary::health(mcp::ops::time()?)).await?;
    let rows: Vec<_> = said
        .labelled("gatus")
        .filter(|(name, _)| !matches!(*name, "" | "?"))
        .map(|(name, v)| (name.to_owned(), v == Some(1.0)))
        .collect();
    // No series at all: the watcher itself is silent.
    (!rows.is_empty()).then_some(rows)
}
pub(super) async fn computers(ctx: &Context) -> Option<Vec<Computer>> {
    let rows = nodes::listed(ctx).await.ok()?;
    serde_json::from_str(&stringify(Some(&J::Arr(rows))))
        .inspect_err(|e| tracing::warn!(error = %e, "the computers were not understood"))
        .ok()
}
/// What each computer is called, by its id.
pub(super) async fn names(ctx: &Context) -> BTreeMap<String, String> {
    let all = computers(ctx).await.unwrap_or_default();
    all.into_iter().map(|c| (c.id, c.name)).collect()
}
async fn export<T: DeserializeOwned>(ctx: &Context, file: &str, at: &str) -> Option<T> {
    feeds::snapshot(&ctx.export.as_ref()?.join(file), Some(&[1.0]), |v| {
        serde_json::from_value(v?.pointer(at)?.clone()).ok()
    })
    .await
}

async fn read(ctx: &Context) -> Result<Verdict, OpError> {
    let runs = runs::list(ctx).await?;
    let own = Ownership::read(ctx).await.ok_or(OpError::Unavailable)?;
    let (switches, published, infra, jobs) = tokio::join!(
        export(ctx, "modules.json", ""),
        published(ctx),
        infrastructure::read(ctx),
        export(ctx, "jobs.json", "/monitoredJobs"),
    );
    let (probes, alerts, rules, checks, facts, computers, done) = tokio::join!(
        probes(),
        asked(Read::Alerts, ""),
        rules(),
        asked(Read::Checks, "/checks"),
        host::facts(),
        computers(ctx),
        activity::list(ctx, activity::ActivityAsk::default()),
    );
    // What this host has no watcher for is not missed.
    let provided = |role: &str| {
        infra.as_ref().map_or(true, |i| {
            i.roles.get(role).is_some_and(|r| r.provider.is_some())
        })
    };
    let parts = Parts {
        now: now(),
        runs,
        own,
        switches: switches.unwrap_or_default(),
        published,
        base: infra
            .iter()
            .flat_map(|i| {
                BASE.iter()
                    .filter_map(|r| i.roles.get(*r)?.provider.clone())
            })
            .collect(),
        probes: probes.or_else(|| (!provided("probes")).then(Vec::new)),
        alerts: alerts.or_else(|| (!provided("monitoring")).then(Vec::new)),
        rules: rules.or_else(|| (!provided("monitoring")).then(Vec::new)),
        checks: checks.or_else(|| (!provided("heartbeats")).then(Vec::new)),
        jobs: jobs.unwrap_or_default(),
        facts,
        computers,
        going: (![HappenedKind::Update, HappenedKind::Deploy]
            .iter()
            .any(|k| done.unread.contains(k)))
        .then_some(done.events),
    };
    Ok(parts.decide())
}

/// Published name -> the container behind it.
pub(super) type Published = BTreeMap<String, Option<String>>;
pub(super) async fn published(ctx: &Context) -> Published {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct App {
        service_name: Option<String>,
    }
    export::<BTreeMap<String, App>>(ctx, "publishing.json", "/webApps")
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|(name, app)| (name, app.service_name))
        .collect()
}
/// Whose a published name, a container or an app is.
pub(super) fn whose(own: &Ownership, published: &Published, name: &str) -> Option<Owner> {
    published
        .get(name)
        .and_then(|c| own.container(c.as_deref()?))
        .or_else(|| own.container(name))
        .or_else(|| own.container(&format!("app-{name}")))
}

type Cached = Mutex<Option<(Instant, Arc<Verdict>)>>;
pub(super) async fn verdict(ctx: &Context) -> Result<Arc<Verdict>, OpError> {
    static CACHE: Cached = Mutex::const_new(None);
    let mut cache = CACHE.lock().await;
    if let Some((at, verdict)) = &*cache {
        if at.elapsed() < FRESH {
            return Ok(verdict.clone());
        }
    }
    let verdict = Arc::new(read(ctx).await?);
    *cache = Some((Instant::now(), verdict.clone()));
    Ok(verdict)
}

pub(super) fn verdict_entry(
    ctx: &Context,
    input: Value,
) -> Pin<Box<dyn Future<Output = Reply> + Send + '_>> {
    Box::pin(async move {
        ignored(input);
        output(&*verdict(ctx).await?)
    })
}

#[cfg(test)]
mod tests;
