//! The Actions tabs' collection (`collect.ts`), read with the host's Actions
//! grant: `Request::Actions` answers `actions::tabs::Collection`, and
//! `Request::Runners` each watched repository's runners page
//! (`tabs::RunnersCollection`, the Runners tab's `registered`).
//!
//! The host (`nix/stacks/daedalus/host/feeds-actions-grant.sh`) publishes
//! `/run/grant/actions.json`: the repositories the tabs watch, named by the
//! host (the reader cannot discover them: that takes the primary token and
//! the Vercel token), and one grant per account, each an installation
//! token cut to `actions: read` and `metadata: read` on that account's
//! watched repositories alone. No `contents`: the reader reads no workflow
//! file. The host reads them with the primary token and publishes their
//! text as `/run/grant/actions-files.json` (`tabs::FilesDoc`); the reader
//! scans them into each repository's `files`, and without that file the
//! workflows tab is not assembled. The reader holds the grant file to the
//! same terms and drops a grant at the first doubt:
//!
//! - a grant naming any permission but `actions` and `metadata`, any value
//!   but `read`, or no `actions`, is not used; nor one that has expired, or a
//!   repository of another account;
//! - a repository no usable grant covers answers `needs-actions` without a
//!   request, and so does one whose grant GitHub refuses. The runners list
//!   alone is asked once more with no token (`read_anyone`), as the app did;
//!   runs, jobs and workflows are never read anonymously;
//! - every request is charged to one hourly allowance (`HOURLY`) across
//!   every account, and GitHub's quota reply pauses that installation alone;
//!   a spent allowance or a paused installation answers `budget`.
//!
//! Answers are remembered per path as `ghRead` remembers them (`LIST_TTL`,
//! `REFUSED_TTL`, `DONE_TTL`), but bound to the grant that read them: an
//! entry is served only for the same account, installation, repository
//! IDs and names, and read permissions. A refreshed token can reuse those
//! pages. A collection must still finish under the exact slot it started on.
//! Jobs follow `readJobs`: every remembered one is free, then at most
//! `FRESH_JOB_READS` fresh reads, live runs first, then failed, then newest.
use super::{bounded, Failure, Live};
use daedalus_queries::actions::{
    minutes::Kind,
    tabs::{
        self, Collection, FilesDoc, Jobs, RepoAccess, RepoActions, RepoRunners, RunnersCollection,
    },
    Binding, Read,
};
use serde::Deserialize;
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    io::Read as _,
    path::Path,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

const SLOT: &str = "/run/grant/actions.json";
const MAX_FILE: usize = 256 * 1024;
/// The workflow files the host read, as text.
const FILES_SLOT: &str = "/run/grant/actions-files.json";
const MAX_FILES: usize = 4 * 1024 * 1024;
const API: &str = "https://api.github.com";
/// The permissions an Actions grant may carry, each `read`.
const ALLOWED: [&str; 2] = ["actions", "metadata"];
/// A grant with less left than this is treated as expired.
const MARGIN: u64 = 60;
/// Requests an hour through every Actions grant together. A collection is
/// at most two lists a repository and sixteen fresh jobs; a cold one of
/// twenty repositories is 56, and lists are remembered three minutes.
pub(super) const HOURLY: u32 = 1500;
/// `TIMEOUT_MS` (core/github-app.ts).
const TIMEOUT: Duration = Duration::from_secs(10);
/// The collection's own deadline, inside the reader's `BUDGET`.
const DEADLINE: Duration = Duration::from_secs(25);
const FRESH_JOB_READS: usize = 16;
const WINDOW_DAYS: i64 = daedalus_queries::actions::tabs::WINDOW_DAYS;
const MINUTE: u64 = 60;
const LIST_TTL: u64 = 3 * MINUTE;
const REFUSED_TTL: u64 = 30 * MINUTE;
/// An answer anyone could have read is kept longer: its budget is small.
const PUBLIC_TTL: u64 = 20 * MINUTE;
const DONE_TTL: u64 = 24 * 60 * MINUTE;
const RUNNING_TTL: u64 = MINUTE;
const CACHE_KEYS: usize = 2048;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct File {
    version: u32,
    generation: u64,
    watched: Vec<Watched>,
    #[serde(default)]
    grants: Vec<GrantRow>,
}
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(super) struct Watched {
    pub(super) full_name: String,
    pub(super) kind: Kind,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GrantRow {
    account: String,
    #[serde(default)]
    account_id: u64,
    installation: u64,
    repositories: Vec<RepoRow>,
    permissions: BTreeMap<String, String>,
    token: String,
    expires_at: u64,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RepoRow {
    id: u64,
    full_name: String,
}

/// Only validated scope enters the page cache. Share it across paths
/// without retaining a credential in any of the remembered answers.
#[derive(PartialEq, Eq)]
struct Scope {
    account: String,
    account_id: u64,
    installation: u64,
    repositories: BTreeMap<String, u64>,
    permissions: BTreeMap<String, String>,
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Grant {
    scope: Arc<Scope>,
    token: String,
    expires_at: u64,
}

impl Grant {
    fn covers(&self, repo: &str) -> bool {
        self.scope
            .repositories
            .contains_key(&repo.to_ascii_lowercase())
    }
}

/// The slot, read at one instant. Never format a credential for diagnostics.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Slot {
    pub(super) generation: u64,
    pub(super) watched: Vec<Watched>,
    pub(super) grants: Vec<Grant>,
}

fn token_ok(token: &str) -> bool {
    (1..=4096).contains(&token.len())
        && token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

fn slug(s: &str) -> bool {
    let part = |p: &str| {
        !matches!(p, "" | "." | "..")
            && p.len() <= 100
            && p.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    };
    s.split_once('/').is_some_and(|(a, b)| part(a) && part(b))
}

/// The slot's bytes, judged at `now` (epoch seconds). `None`: no list to
/// answer with. A grant that fails a term is dropped, the rest kept.
pub(super) fn parse(bytes: &[u8], now: u64) -> Option<Slot> {
    if bytes.len() > MAX_FILE {
        return None;
    }
    let file = serde_json::from_slice::<File>(bytes).ok()?;
    if file.version != 1 || file.generation == 0 || !file.watched.iter().all(|w| slug(&w.full_name))
    {
        return None;
    }
    let grants = file
        .grants
        .into_iter()
        .filter(|g| {
            g.permissions.contains_key("actions")
                && g.permissions
                    .iter()
                    .all(|(k, v)| ALLOWED.contains(&k.as_str()) && v == "read")
                && token_ok(&g.token)
                && g.expires_at > now.saturating_add(MARGIN)
                && g.account_id > 0
                && g.installation > 0
                && !g.repositories.is_empty()
                && g.repositories.iter().all(|r| {
                    r.id > 0
                        && slug(&r.full_name)
                        && r.full_name
                            .split_once('/')
                            .is_some_and(|(o, _)| o.eq_ignore_ascii_case(&g.account))
                })
        })
        .filter_map(|g| {
            let mut repositories = BTreeMap::new();
            let mut ids = BTreeSet::new();
            for r in g.repositories {
                if !ids.insert(r.id)
                    || repositories
                        .insert(r.full_name.to_ascii_lowercase(), r.id)
                        .is_some()
                {
                    return None;
                }
            }
            Some(Grant {
                scope: Arc::new(Scope {
                    account: g.account.to_ascii_lowercase(),
                    account_id: g.account_id,
                    installation: g.installation,
                    repositories,
                    permissions: g.permissions,
                }),
                token: g.token,
                expires_at: g.expires_at,
            })
        })
        .collect();
    Some(Slot {
        generation: file.generation,
        watched: file.watched,
        grants,
    })
}

fn read_capped(path: &str, cap: usize) -> Option<Vec<u8>> {
    if !Path::new(path).is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(cap as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    Some(bytes)
}
fn disk(_now: u64) -> Option<Vec<u8>> {
    read_capped(SLOT, MAX_FILE)
}
fn disk_files(_now: u64) -> Option<Vec<u8>> {
    read_capped(FILES_SLOT, MAX_FILES)
}

/// The published workflow files, or none when the bytes are too many or
/// not the document.
pub(super) fn parse_files(bytes: &[u8]) -> Option<FilesDoc> {
    if bytes.len() > MAX_FILES {
        return None;
    }
    serde_json::from_slice::<FilesDoc>(bytes)
        .ok()
        .filter(|d| d.version == 1)
}

type Source = Box<dyn Fn(u64) -> Option<Vec<u8>> + Send + Sync>;

/// One remembered answer (`ghRead`'s slot).
#[derive(Clone)]
struct Remembered {
    grant: Arc<Scope>,
    at: u64,
    ttl: u64,
    access: &'static str,
    value: Option<Value>,
}

#[derive(Default)]
struct Allowance {
    window: u64,
    used: u32,
}

/// The reader's hold on Actions: where the slot is read from, what it
/// remembers, the hourly allowance, and each installation's quota pause.
pub(super) struct State {
    source: Source,
    files: Source,
    memory: Mutex<(HashMap<String, Remembered>, Vec<String>)>,
    allowance: Mutex<Allowance>,
    paused: Mutex<HashMap<u64, u64>>,
}
impl State {
    pub(super) fn new(source: Source, files: Source) -> Self {
        Self {
            source,
            files,
            memory: Mutex::new((HashMap::new(), Vec::new())),
            allowance: Mutex::new(Allowance::default()),
            paused: Mutex::new(HashMap::new()),
        }
    }
    pub(super) fn disk() -> Self {
        Self::new(Box::new(disk), Box::new(disk_files))
    }
}

/// What GitHub answered one granted request.
pub(in crate::feed) struct Answered {
    pub(in crate::feed) status: u16,
    pub(in crate::feed) body: Vec<u8>,
    /// Seconds to leave the installation alone: a quota reply, or a
    /// success that spent the window's last request.
    pub(in crate::feed) pause: Option<u64>,
}

/// One GET to `api.github.com` with an Actions grant, on the anonymous
/// client's terms (https only, no redirect but `moved`, no proxy, a deadline, a bounded
/// body). Unlike `grant::get`, the status comes back as it is: 403 and 404
/// mean different things to a tab.
pub(super) fn get(url: &str, timeout: Duration, token: &str) -> Result<Answered, Failure> {
    if !url.starts_with(API) || !url[API.len()..].starts_with('/') || !token_ok(token) {
        return Err(Failure::Invalid);
    }
    let client = ureq::AgentBuilder::new()
        .https_only(true)
        .try_proxy_from_env(false)
        .timeout(timeout)
        .redirects(0)
        .build();
    let ask = |url: &str| {
        let request = client
            .get(url)
            .set("User-Agent", "daedalus-actions-reader")
            .set("Accept", "application/vnd.github+json")
            .set("X-GitHub-Api-Version", "2022-11-28")
            .set("Authorization", &format!("Bearer {token}"));
        match request.call() {
            Ok(r) | Err(ureq::Error::Status(_, r)) => Ok(r),
            Err(_) => Err(Failure::Unavailable),
        }
    };
    let mut response = ask(url)?;
    if let Some(moved) = super::super::moved(url, response.status(), response.header("Location")) {
        response = ask(&moved)?;
    }
    let epoch = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|_| Failure::Unavailable)?
        .as_secs();
    let seconds = |key: &str| response.header(key).and_then(|v| v.parse::<u64>().ok());
    let status = response.status();
    let remaining = seconds("X-RateLimit-Remaining");
    let until_reset = seconds("X-RateLimit-Reset")
        .unwrap_or(0)
        .saturating_sub(epoch);
    let pause = match status {
        403 | 429 if status == 429 || seconds("Retry-After").is_some() || remaining == Some(0) => {
            Some(seconds("Retry-After").unwrap_or(0).max(until_reset).max(60))
        }
        200 if remaining == Some(0) => Some(until_reset.max(60)),
        _ => None,
    };
    Ok(Answered {
        status,
        body: bounded(response.into_reader())?,
        pause,
    })
}

/// One read's outcome for a tab: its access and the projected page.
#[derive(Clone, Debug, PartialEq)]
struct Answer {
    access: &'static str,
    value: Option<Value>,
}
impl Answer {
    fn of(access: &'static str) -> Self {
        Self {
            access,
            value: None,
        }
    }
}

/// The `[y, m, d]` of `now - WINDOW_DAYS`, `isoDay`'s day.
fn since(now: chrono::DateTime<chrono::Utc>) -> [u16; 3] {
    use chrono::Datelike;
    let d = now - chrono::Duration::days(WINDOW_DAYS);
    [
        u16::try_from(d.year()).unwrap_or(0),
        u16::try_from(d.month()).unwrap_or(0),
        u16::try_from(d.day()).unwrap_or(0),
    ]
}

/// `jobPriority`.
fn priority(run: &Value) -> u8 {
    if run["status"] != "completed" {
        0
    } else if matches!(run["conclusion"].as_str(), Some("failure" | "timed_out")) {
        1
    } else {
        2
    }
}

fn created_ms(run: &Value) -> i64 {
    run["createdAt"]
        .as_str()
        .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
        .map_or(i64::MIN, |d| d.timestamp_millis())
}

impl Live {
    fn remembered(&self, grant: &Grant, path: &str, now: u64) -> Option<Answer> {
        let memory = self.actions.memory.lock().ok()?;
        let hit = memory.0.get(path)?;
        (hit.grant == grant.scope && now >= hit.at && now - hit.at < hit.ttl).then(|| Answer {
            access: hit.access,
            value: hit.value.clone(),
        })
    }

    fn keep(&self, grant: &Grant, path: &str, now: u64, ttl: u64, answer: &Answer) {
        let Ok(mut memory) = self.actions.memory.lock() else {
            return;
        };
        let (map, order) = &mut *memory;
        if !map.contains_key(path) {
            if map.len() >= CACHE_KEYS && !order.is_empty() {
                let oldest = order.remove(0);
                map.remove(&oldest);
            }
            order.push(path.to_owned());
        }
        map.insert(
            path.to_owned(),
            Remembered {
                grant: grant.scope.clone(),
                at: now,
                ttl,
                access: answer.access,
                value: answer.value.clone(),
            },
        );
    }

    /// Charges one request to the allowance, unless the installation is
    /// paused or the hour's requests are spent.
    fn admit_actions(&self, installation: u64, now: u64) -> bool {
        if self
            .actions
            .paused
            .lock()
            .ok()
            .and_then(|p| p.get(&installation).copied())
            .is_some_and(|until| now < until)
        {
            return false;
        }
        let Ok(mut a) = self.actions.allowance.lock() else {
            return false;
        };
        if now.saturating_sub(a.window) >= 3600 {
            a.window = now;
            a.used = 0;
        }
        if a.used >= HOURLY {
            return false;
        }
        a.used += 1;
        true
    }

    /// `ghRead` through the grant: remembered, or read and remembered.
    fn read_actions(
        &self,
        grant: &Grant,
        binding: Binding<'_>,
        read: Read,
        ttl: u64,
        deadline: Instant,
    ) -> Answer {
        let Some(request) = binding.request(read) else {
            return Answer::of("denied");
        };
        let path = request.path();
        let now = (self.now)();
        if let Some(hit) = self.remembered(grant, &path, now) {
            return hit;
        }
        let Some(timeout) = deadline
            .checked_duration_since(Instant::now())
            .filter(|d| !d.is_zero())
            .map(|d| d.min(TIMEOUT))
        else {
            return Answer::of("unreachable");
        };
        if !self.admit_actions(grant.scope.installation, now) {
            return Answer::of("budget");
        }
        let answered = match self
            .net
            .actions(&format!("{API}{path}"), timeout, &grant.token)
        {
            Ok(a) => a,
            Err(_) => return Answer::of("unreachable"),
        };
        if let Some(seconds) = answered.pause {
            if let Ok(mut paused) = self.actions.paused.lock() {
                let until = paused.entry(grant.scope.installation).or_default();
                *until = (*until).max(now.saturating_add(seconds));
            }
        }
        let (answer, keep_for) = match answered.status {
            200 => match request.project(Some(binding), &answered.body) {
                Some(page) => (
                    Answer {
                        access: "app",
                        value: Some(page),
                    },
                    ttl,
                ),
                None => (Answer::of("denied"), LIST_TTL),
            },
            403 | 429 if answered.pause.is_some() => return Answer::of("budget"),
            404 => (Answer::of("denied"), ttl),
            403 => (Answer::of("needs-actions"), REFUSED_TTL),
            _ => (Answer::of("denied"), LIST_TTL),
        };
        self.keep(grant, &path, now, keep_for, &answer);
        answer
    }

    /// `ghRead`'s second try, for the runners list alone: the same path with
    /// no token, on the reader's anonymous GitHub allowance. A public
    /// repository's answer is `public`; a refusal means the App needs the
    /// permission; a spent hour is `budget`, and nothing is sent.
    fn read_anyone(&self, repo: &str, deadline: Instant) -> Answer {
        // No installation reads it: the binding only shapes the path and
        // holds the reply to its form, and the memory's scope is nobody's.
        let anyone = Grant {
            scope: Arc::new(Scope {
                account: String::new(),
                account_id: 0,
                installation: 0,
                repositories: BTreeMap::new(),
                permissions: BTreeMap::new(),
            }),
            token: String::new(),
            expires_at: 0,
        };
        let binding = Binding {
            repo,
            installation: 1,
            generation: 1,
        };
        let Some(request) = binding.request(Read::Runners) else {
            return Answer::of("denied");
        };
        let path = request.path();
        let key = format!("anyone {path}");
        let now = (self.now)();
        if let Some(hit) = self.remembered(&anyone, &key, now) {
            return hit;
        }
        let deadline = deadline.min(Instant::now() + TIMEOUT);
        let (answer, keep_for) = match self.fetch_anyone(&format!("{API}{path}"), deadline) {
            Ok(fetched) => match request.project(Some(binding), &fetched.body) {
                Some(page) => (
                    Answer {
                        access: "public",
                        value: Some(page),
                    },
                    PUBLIC_TTL,
                ),
                None => (Answer::of("denied"), LIST_TTL),
            },
            Err(Failure::Quota(_)) => return Answer::of("budget"),
            Err(Failure::Unavailable) => return Answer::of("unreachable"),
            Err(Failure::Revoked) => (Answer::of("needs-actions"), REFUSED_TTL),
            Err(Failure::Invalid) => (Answer::of("denied"), LIST_TTL),
        };
        self.keep(&anyone, &key, now, keep_for, &answer);
        answer
    }

    fn slot(&self) -> Option<Slot> {
        let now = (self.now)();
        parse(&(self.actions.source)(now)?, now)
    }

    /// `collect`: every watched repository's runs and workflows, then the
    /// jobs behind its runs.
    pub(super) fn actions(&self) -> Result<Collection, ()> {
        let slot = self.slot().ok_or(())?;
        let deadline = Instant::now() + DEADLINE;
        let since = since((self.wall)());
        let grant_of = |repo: &str| slot.grants.iter().find(|g| g.covers(repo));
        let lists: Vec<(Answer, Answer)> = std::thread::scope(|s| {
            let handles: Vec<_> = slot
                .watched
                .iter()
                .map(|w| {
                    let grant = grant_of(&w.full_name);
                    s.spawn(move || {
                        let Some(grant) = grant else {
                            return (Answer::of("needs-actions"), Answer::of("needs-actions"));
                        };
                        let binding = Binding {
                            repo: &w.full_name,
                            installation: grant.scope.installation,
                            generation: slot.generation,
                        };
                        let runs = self.read_actions(
                            grant,
                            binding,
                            Read::Runs { since },
                            LIST_TTL,
                            deadline,
                        );
                        let workflows =
                            self.read_actions(grant, binding, Read::Workflows, LIST_TTL, deadline);
                        (runs, workflows)
                    })
                })
                .collect();
            handles
                .into_iter()
                .map(|h| {
                    h.join()
                        .unwrap_or((Answer::of("unreachable"), Answer::of("unreachable")))
                })
                .collect()
        });

        // `readJobs`: (repository index, run) for every run read as the App.
        let now = (self.now)();
        let mut free = Vec::new();
        let mut fresh = Vec::new();
        for (i, (w, (runs, _))) in slot.watched.iter().zip(&lists).enumerate() {
            let Some(grant) = grant_of(&w.full_name) else {
                continue;
            };
            let binding = Binding {
                repo: &w.full_name,
                installation: grant.scope.installation,
                generation: slot.generation,
            };
            let rows = runs
                .value
                .as_ref()
                .and_then(|p| p["workflow_runs"].as_array())
                .cloned()
                .unwrap_or_default();
            for run in rows {
                let (Some(id), Some(attempt)) = (
                    run["id"].as_u64(),
                    run["attempt"].as_u64().and_then(|a| u32::try_from(a).ok()),
                ) else {
                    continue;
                };
                let Some(request) = binding.request(Read::Jobs { run: id, attempt }) else {
                    continue;
                };
                if self.remembered(grant, &request.path(), now).is_some() {
                    free.push((i, run));
                } else if runs.access == "app" {
                    fresh.push((i, run));
                }
            }
        }
        fresh.sort_by(|(_, a), (_, b)| {
            priority(a)
                .cmp(&priority(b))
                .then_with(|| created_ms(b).cmp(&created_ms(a)))
        });
        fresh.truncate(FRESH_JOB_READS);
        let wanted: Vec<(usize, Value)> = free.into_iter().chain(fresh).collect();
        let jobs: Vec<(usize, Jobs)> = std::thread::scope(|s| {
            let handles: Vec<_> = wanted
                .iter()
                .map(|(i, run)| {
                    let w = &slot.watched[*i];
                    let grant = grant_of(&w.full_name);
                    s.spawn(move || {
                        let grant = grant?;
                        let id = run["id"].as_u64()?;
                        let attempt = u32::try_from(run["attempt"].as_u64()?).ok()?;
                        let binding = Binding {
                            repo: &w.full_name,
                            installation: grant.scope.installation,
                            generation: slot.generation,
                        };
                        let ttl = if run["status"] == "completed" {
                            DONE_TTL
                        } else {
                            RUNNING_TTL
                        };
                        let page = self
                            .read_actions(
                                grant,
                                binding,
                                Read::Jobs { run: id, attempt },
                                ttl,
                                deadline,
                            )
                            .value?;
                        Some((
                            *i,
                            Jobs {
                                run: id,
                                attempt,
                                page,
                            },
                        ))
                    })
                })
                .collect();
            handles
                .into_iter()
                .filter_map(|h| h.join().ok().flatten())
                .collect()
        });

        let mut repos: Vec<RepoActions> = slot
            .watched
            .iter()
            .zip(lists)
            .map(|(w, (runs, workflows))| RepoActions {
                full_name: w.full_name.clone(),
                kind: w.kind,
                access: RepoAccess {
                    runs: runs.access.into(),
                    workflows: workflows.access.into(),
                    files: None,
                },
                runs: runs.value,
                workflows: workflows.value,
                jobs: Vec::new(),
                files: None,
            })
            .collect();
        for (i, j) in jobs {
            repos[i].jobs.push(j);
        }
        for r in &mut repos {
            r.jobs.sort_by_key(|j| j.run);
        }
        if let Some(doc) = (self.actions.files)(now).as_deref().and_then(parse_files) {
            tabs::with_files(&mut repos, &doc);
        }
        // As with reader.check(), re-read after the last input. Recheck
        // expiry at the current time, and reject even a scope-equivalent
        // rotation mid-collection. A later collection may reuse pages.
        if self.slot().as_ref() != Some(&slot) {
            return Err(());
        }
        Ok(Collection { repos })
    }

    /// `registered` (runners.ts): each watched repository's runners page,
    /// read as `ghRead` reads the list: through the repository's grant, and
    /// with no token where no grant covers it or GitHub refuses the grant.
    pub(super) fn runners(&self) -> Result<RunnersCollection, ()> {
        let slot = self.slot().ok_or(())?;
        let deadline = Instant::now() + DEADLINE;
        let answers: Vec<Answer> = std::thread::scope(|s| {
            let handles: Vec<_> = slot
                .watched
                .iter()
                .map(|w| {
                    let grant = slot.grants.iter().find(|g| g.covers(&w.full_name));
                    let generation = slot.generation;
                    s.spawn(move || {
                        let as_app = grant.map(|grant| {
                            let binding = Binding {
                                repo: &w.full_name,
                                installation: grant.scope.installation,
                                generation,
                            };
                            self.read_actions(grant, binding, Read::Runners, LIST_TTL, deadline)
                        });
                        match as_app {
                            Some(answer) if answer.access != "needs-actions" => answer,
                            _ => self.read_anyone(&w.full_name, deadline),
                        }
                    })
                })
                .collect();
            handles
                .into_iter()
                .map(|h| h.join().unwrap_or(Answer::of("unreachable")))
                .collect()
        });
        if self.slot().as_ref() != Some(&slot) {
            return Err(());
        }
        Ok(RunnersCollection {
            repos: slot
                .watched
                .iter()
                .zip(answers)
                .map(|(w, a)| RepoRunners {
                    full_name: w.full_name.clone(),
                    kind: w.kind,
                    access: a.access.into(),
                    runners: a.value,
                })
                .collect(),
        })
    }
}

#[cfg(test)]
mod tests;
