//! The live feed reader (`daedalus-edge --feed-reader`): the two Updates
//! reads the controller serves once `updates.changelog` and
//! `updates.nixos_release` are Rust-owned.
//!
//! The controller resolves what this box runs (the export, the image
//! labels, the site) and sends one typed request over a private socket. The
//! reader holds no file of the box and no credential: it resolves the row
//! against its compiled catalog, asks a fixed public host, and answers with
//! the value Node computes for the same upstream reply (`gap.rs`,
//! `nixos.rs`). Every request is anonymous. Destinations are four hosts,
//! https only, no redirects, no proxy; every reply is size-bounded and every
//! request has a deadline. Answers are cached as Node caches them, bounded
//! in keys and in staleness, and each provider has an hourly allowance that
//! a quota reply pauses.
use super::{bounded, catalog, get, Failure, Page, Release, Source};
use daedalus_queries::release::wire::{
    GapQuery, NixosQuery, NixosRelease, NotesQuery, Request, Section, UpdateNotes, VersionGap,
    MAX_REPLY, MAX_REQUEST,
};
use std::{
    collections::BTreeMap,
    io,
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

mod actions;
mod gap;
mod grant;
mod nixos;
mod player;
mod swr;
#[cfg(test)]
mod tests;
mod tools;
mod vendors;
use swr::Swr;

pub const SOCKET: &str = "/run/feeds/feed.sock";
const CAPACITY: usize = 8;
/// Longest a request may take end to end; the controller waits a little more.
const BUDGET: Duration = Duration::from_secs(30);
/// Node's budgets: six seconds a release list or comparison, eight a NixOS
/// read. A NixOS card makes at most two rounds of two reads and one more.
const RELEASES: Duration = Duration::from_secs(6);
const NIXOS_READ: Duration = Duration::from_secs(8);
const NIXOS_ALL: Duration = Duration::from_secs(25);
/// Node's clocks (`lib/dashboard/github.ts`, `core/settings/nixos.ts`), with
/// a bound Node does not have: a value older than a day is not served.
const FEED_TTL: u64 = 15 * 60;
const FEED_RETRY: u64 = 90;
const NIXOS_TTL: u64 = 60 * 60;
const NIXOS_RETRY: u64 = 5 * 60;
const STALE: u64 = 24 * 60 * 60;

/// Who the reader may ask: each provider's fixed hosts, https only, and its
/// hourly allowance. A provider is one organisation's service, so its hosts
/// share one allowance and one pause.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Provider {
    GitHub,
    Garage,
    Calendar,
    Raw,
    Postgres,
    Paper,
    Mojang,
    Wube,
    Chrome,
    Edge,
    Registry,
    Msi,
    Apple,
    Doh,
    Python,
    /// What the integrations' own datasets are read from (datasets.rs).
    Datasets,
    /// Mojang's session server: a roster account's name and skin.
    Session,
    /// crafthead: a roster account's face.
    Crafthead,
    /// Mojang's profile lookup: a roster name to its account.
    Profile,
    /// The makers of the tools (`agent/tools/files`), where they are not on
    /// GitHub, whose allowance is one.
    Tools,
}
impl Provider {
    const ALL: [Self; 20] = [
        Self::GitHub,
        Self::Garage,
        Self::Calendar,
        Self::Raw,
        Self::Postgres,
        Self::Paper,
        Self::Mojang,
        Self::Wube,
        Self::Chrome,
        Self::Edge,
        Self::Registry,
        Self::Msi,
        Self::Apple,
        Self::Doh,
        Self::Python,
        Self::Datasets,
        Self::Session,
        Self::Crafthead,
        Self::Profile,
        Self::Tools,
    ];
    fn hosts(self) -> Vec<&'static str> {
        let hosts: &[&str] = match self {
            Self::GitHub => &["api.github.com"],
            Self::Garage => &["git.deuxfleurs.fr"],
            Self::Calendar => &["endoflife.date"],
            Self::Raw => &["raw.githubusercontent.com"],
            Self::Postgres => &["www.postgresql.org"],
            Self::Paper => &["fill.papermc.io"],
            Self::Mojang => &["launchermeta.mojang.com", "launchercontent.mojang.com"],
            Self::Wube => &["factorio.com", "updater.factorio.com", "wiki.factorio.com"],
            Self::Chrome => &["versionhistory.googleapis.com"],
            Self::Edge => &["edgeupdates.microsoft.com"],
            Self::Registry => &["rdap.identitydigital.services"],
            // download.msi.com redirects every file to download-2, the one hop
            // the reader follows (`Live::msi`).
            Self::Msi => &["download.msi.com", "download-2.msi.com"],
            // gdmf is read only through `Live::pinned`, over Apple's own root.
            Self::Apple => &["support.apple.com", "developer.apple.com", "gdmf.apple.com"],
            // Cloudflare's resolver by address, as Node asks it: never this
            // box's own, which answers the base domain with the LAN address.
            Self::Doh => &["1.1.1.1"],
            // One list, every CPython release (`catalog::PYTHON`).
            Self::Python => &["www.python.org"],
            Self::Datasets => {
                let all = super::datasets::ALL.iter();
                return all.flat_map(|d| d.hosts).copied().collect();
            }
            Self::Session => &["sessionserver.mojang.com"],
            Self::Crafthead => &["crafthead.net"],
            // The profile lookup alone (`player.rs`): a name to its account.
            Self::Profile => &["api.mojang.com"],
            Self::Tools => return tools::hosts(),
        };
        hosts.to_vec()
    }
    /// Requests an hour. GitHub's anonymous limit is 60 per address; the
    /// vendors publish none, so theirs are a few cold reads of their tab:
    /// PostgreSQL's is five requests, Minecraft's up to fourteen, Factorio's
    /// up to seven.
    fn hourly(self) -> u32 {
        match self {
            Self::GitHub => 50,
            Self::Calendar | Self::Postgres | Self::Mojang | Self::Wube | Self::Python => 30,
            Self::Paper => 60,
            Self::Chrome | Self::Edge => 20,
            Self::Registry => 10,
            // A cold list is up to 108 probes and a note read per release, each
            // through the redirect: Node's own read of a long-lived board.
            Self::Msi => 400,
            // A cold list is the table, the version feed and up to three
            // pages per release listed: 26 for a phone, 23 for a Mac.
            Self::Apple => 200,
            // One question per WireGuard tab read, uncached as in Node.
            Self::Doh => 120,
            Self::Garage | Self::Raw => 60,
            Self::Datasets | Self::Tools => 30,
            // One read per roster account every six hours (`profileOf`); a
            // cold roster is one each, and the session server rations reads
            // per address.
            Self::Session | Self::Crafthead => 120,
            // One read per name an operator adds to a roster.
            Self::Profile => 60,
        }
    }
    fn of(url: &str) -> Option<Self> {
        let rest = url.strip_prefix("https://")?;
        Self::ALL.into_iter().find(|p| {
            p.hosts()
                .iter()
                .any(|host| rest.strip_prefix(host).is_some_and(|r| r.starts_with('/')))
        })
    }
}

#[derive(Default)]
struct Allowance {
    window: u64,
    used: u32,
    paused_until: u64,
}

/// One GET. The real one is `super::get` with the body bounded.
pub(super) trait Net: Send + Sync {
    fn fetch(&self, url: &str, timeout: Duration) -> Result<Fetched, Failure>;
    /// A HEAD or a read of the first bytes, with no redirect followed. Only
    /// the MSI reader asks for one.
    fn raw(&self, method: Method, url: &str, timeout: Duration) -> Result<Raw, Failure> {
        let _ = (method, url, timeout);
        Err(Failure::Invalid)
    }
    /// A GET whose chain must end at Apple's own root, which no public
    /// store carries: only Apple's version feed asks for one.
    fn pinned(&self, url: &str, timeout: Duration) -> Result<Vec<u8>, Failure> {
        let _ = (url, timeout);
        Err(Failure::Invalid)
    }
    /// A GET to `api.github.com` with the feed grant's token (`grant.rs`).
    fn fetch_as(
        &self,
        url: &str,
        timeout: Duration,
        token: &str,
    ) -> Result<Fetched, grant::Refusal> {
        let _ = (url, timeout, token);
        Err(grant::Refusal::Failed(Failure::Invalid))
    }
    /// A GET to `api.github.com` with an Actions grant's token, its status as
    /// GitHub sent it (`actions.rs`).
    fn actions(
        &self,
        url: &str,
        timeout: Duration,
        token: &str,
    ) -> Result<actions::Answered, Failure> {
        let _ = (url, timeout, token);
        Err(Failure::Invalid)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Method {
    Head,
    /// `Range: bytes=0-(n-1)`; at most `n` bytes of the body are kept.
    Prefix(usize),
    /// A plain GET; at most `n` bytes of the body are kept (a face from
    /// crafthead, whose type is read from `content-type`).
    Get(usize),
}
pub(super) struct Raw {
    pub(super) status: u16,
    /// Lower-cased names; only those the readers use.
    pub(super) headers: BTreeMap<String, String>,
    pub(super) body: Vec<u8>,
}
/// The headers a raw reply keeps.
const KEPT: [&str; 5] = [
    "location",
    "last-modified",
    "content-length",
    "content-range",
    "content-type",
];
pub(super) struct Fetched {
    pub(super) body: Vec<u8>,
    pub(super) more: bool,
    pub(super) backoff: Option<u64>,
    /// Answered from the repository's new name (`super::moved`).
    pub(super) moved: bool,
}
struct Https;
impl Net for Https {
    fn fetch(&self, url: &str, timeout: Duration) -> Result<Fetched, Failure> {
        let (response, more, backoff) = get(url, timeout)?;
        Ok(Fetched {
            moved: super::was_moved(&response),
            body: bounded(response.into_reader())?,
            more,
            backoff,
        })
    }
    fn raw(&self, method: Method, url: &str, timeout: Duration) -> Result<Raw, Failure> {
        use std::io::Read;
        let client = ureq::AgentBuilder::new()
            .https_only(true)
            .try_proxy_from_env(false)
            .timeout(timeout)
            .redirects(0)
            .build();
        let request = match method {
            Method::Head => client.head(url),
            Method::Prefix(n) => client
                .get(url)
                .set("Range", &format!("bytes=0-{}", n.saturating_sub(1))),
            Method::Get(_) => client.get(url),
        }
        .set("User-Agent", "daedalus-release-reader");
        let response = match request.call() {
            Ok(r) | Err(ureq::Error::Status(_, r)) => r,
            Err(_) => return Err(Failure::Unavailable),
        };
        let headers = KEPT
            .iter()
            .filter_map(|k| Some(((*k).to_owned(), response.header(k)?.to_owned())))
            .collect();
        let status = response.status();
        let mut body = Vec::new();
        if let Method::Prefix(n) | Method::Get(n) = method {
            response
                .into_reader()
                .take(n as u64)
                .read_to_end(&mut body)
                .map_err(|_| Failure::Unavailable)?;
        }
        Ok(Raw {
            status,
            headers,
            body,
        })
    }
    fn pinned(&self, url: &str, timeout: Duration) -> Result<Vec<u8>, Failure> {
        if url != super::apple::PMV {
            return Err(Failure::Invalid);
        }
        super::apple::pinned(url, timeout).ok_or(Failure::Unavailable)
    }
    fn fetch_as(
        &self,
        url: &str,
        timeout: Duration,
        token: &str,
    ) -> Result<Fetched, grant::Refusal> {
        grant::get(url, timeout, token)
    }
    fn actions(
        &self,
        url: &str,
        timeout: Duration,
        token: &str,
    ) -> Result<actions::Answered, Failure> {
        actions::get(url, timeout, token)
    }
}

type Clock = Box<dyn Fn() -> u64 + Send + Sync>;
type Wall = Box<dyn Fn() -> chrono::DateTime<chrono::Utc> + Send + Sync>;

pub(super) struct Live {
    net: Box<dyn Net>,
    now: Clock,
    wall: Wall,
    inventory: BTreeMap<String, Source>,
    curated: BTreeMap<String, Source>,
    allowance: Mutex<[Allowance; Provider::ALL.len()]>,
    releases: Swr<Vec<Release>>,
    compares: Swr<gap::Comparison>,
    cycles: Swr<Vec<daedalus_queries::release::wire::NixosCycle>>,
    heads: Swr<daedalus_queries::release::wire::Head>,
    newer: Swr<u64>,
    manuals: Swr<(Vec<Section>, bool)>,
    tools: Swr<String>,
    vendors: vendors::Caches,
    grant: grant::Grants,
    actions: actions::State,
}

fn epoch() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

impl Live {
    pub(super) fn new(net: Box<dyn Net>, now: Clock, wall: Wall) -> io::Result<Self> {
        Ok(Self {
            net,
            now,
            wall,
            inventory: catalog::inventory()?,
            curated: catalog::curated()?,
            allowance: Mutex::new(Default::default()),
            releases: Swr::new(FEED_TTL, FEED_RETRY, STALE, 256),
            compares: Swr::new(FEED_TTL, FEED_RETRY, STALE, 256),
            cycles: Swr::new(NIXOS_TTL, NIXOS_RETRY, STALE, 1),
            heads: Swr::new(NIXOS_TTL, NIXOS_RETRY, STALE, 16),
            newer: Swr::new(NIXOS_TTL, NIXOS_RETRY, STALE, 64),
            manuals: Swr::new(NIXOS_TTL, NIXOS_RETRY, STALE, 16),
            tools: Swr::new(FEED_TTL, FEED_RETRY, STALE, 64),
            vendors: vendors::Caches::new(),
            grant: grant::Grants::disk(),
            actions: actions::State::disk(),
        })
    }

    /// One request to a fixed host, within the provider's allowance and
    /// before `deadline`. A quota reply pauses the provider; so does a
    /// successful one that spent the last request of GitHub's window.
    fn fetch(&self, url: &str, deadline: Instant) -> Result<Fetched, Failure> {
        if let Some(result) = self.granted(url, deadline) {
            return result;
        }
        self.fetch_anyone(url, deadline)
    }

    /// `fetch` with no token at all, whatever grant the reader holds.
    fn fetch_anyone(&self, url: &str, deadline: Instant) -> Result<Fetched, Failure> {
        let (index, now, timeout) = self.admit(url, deadline)?;
        let result = self.net.fetch(url, timeout);
        let pause = match &result {
            Err(Failure::Quota(seconds)) => Some(*seconds),
            Ok(fetched) => fetched.backoff,
            Err(_) => None,
        };
        if let Some(seconds) = pause {
            if let Ok(mut all) = self.allowance.lock() {
                let a = &mut all[index];
                a.paused_until = a.paused_until.max(now.saturating_add(seconds));
            }
        }
        result
    }

    /// A HEAD or a prefix read (`Method`) on the same terms as `fetch`: a
    /// fixed host, the provider's allowance, the deadline. Any status comes
    /// back as it is; the caller reads it as Node does.
    fn raw(&self, method: Method, url: &str, deadline: Instant) -> Result<Raw, Failure> {
        let (_, _, timeout) = self.admit(url, deadline)?;
        self.net.raw(method, url, timeout)
    }

    /// A GET over Apple's pinned root (`Net::pinned`), on the same terms.
    fn pinned(&self, url: &str, deadline: Instant) -> Result<Vec<u8>, Failure> {
        let (_, _, timeout) = self.admit(url, deadline)?;
        self.net.pinned(url, timeout)
    }

    /// Charges one request to `url`'s provider: its index, the clock read and
    /// the time left before `deadline`.
    fn admit(&self, url: &str, deadline: Instant) -> Result<(usize, u64, Duration), Failure> {
        let provider = Provider::of(url).ok_or(Failure::Invalid)?;
        let timeout = deadline
            .checked_duration_since(Instant::now())
            .filter(|d| !d.is_zero())
            .ok_or(Failure::Unavailable)?;
        let index = Provider::ALL
            .iter()
            .position(|p| *p == provider)
            .unwrap_or(0);
        let now = (self.now)();
        {
            let mut all = self.allowance.lock().map_err(|_| Failure::Unavailable)?;
            let a = &mut all[index];
            if now < a.paused_until {
                return Err(Failure::Quota(a.paused_until - now));
            }
            if now.saturating_sub(a.window) >= 3600 {
                a.window = now;
                a.used = 0;
            }
            if a.used >= provider.hourly() {
                return Err(Failure::Quota(3600 - now.saturating_sub(a.window)));
            }
            a.used += 1;
        }
        Ok((index, now, timeout))
    }

    /// The bytes of the reply for one request, or `None`: the controller
    /// answers that row's read with an error.
    pub(super) fn answer(&self, request: &[u8]) -> Option<Vec<u8>> {
        if request.len() > MAX_REQUEST {
            return None;
        }
        let reply = match serde_json::from_slice::<Request>(request).ok()? {
            Request::Notes(query) => serde_json::to_vec(&self.noted(self.notes(&query).ok()?)),
            Request::Nixos(query) => serde_json::to_vec(&self.nixos(&query).ok()?),
            Request::Vendor(query) => serde_json::to_vec(&self.vendor(&query).ok()?),
            Request::Gap(query) => serde_json::to_vec(&self.gap(&query).ok()?),
            Request::Installer(query) => serde_json::to_vec(&self.installer(&query).ok()?),
            Request::Actions => serde_json::to_vec(&self.actions().ok()?),
            Request::Runners => serde_json::to_vec(&self.runners().ok()?),
            Request::Tools => serde_json::to_vec(&self.newest_tools()),
            Request::Player(query) => serde_json::to_vec(&self.player(&query).ok()?),
        }
        .ok()?;
        (reply.len() <= MAX_REPLY).then_some(reply)
    }

    /// `loadUpdateNotes(container)` once the controller has read the box.
    pub(super) fn notes(&self, q: &NotesQuery) -> Result<UpdateNotes, ()> {
        let none = || UpdateNotes {
            container: q.container.clone(),
            gap: None,
            build: None,
            repo: None,
            anonymous: None,
        };
        // (binding, the repo the row names, branch, version, revision)
        let (source, repo, branch, version, revision) = match &q.manual {
            Some(manual) => match &manual.upstream {
                // An explicit upstream is read with no policy of its own, and
                // only when the catalog registers it as such.
                Some(upstream) => {
                    let id = catalog::manual_binding(
                        &self.inventory,
                        upstream,
                        manual.branch.as_deref(),
                    )
                    .map_err(|_| ())?;
                    // A release is compared as its number: a pin written as
                    // an image tag (`3.14.11-slim`) names release `3.14.11`.
                    let version = match manual.branch {
                        None => release_number(&manual.version),
                        Some(_) => &manual.version,
                    };
                    (
                        &self.inventory[id],
                        upstream.clone(),
                        manual.branch.clone(),
                        Some(version.to_owned()),
                        Some(manual.version.clone()),
                    )
                }
                None => match manual.containers.first().and_then(|c| self.curated.get(c)) {
                    Some(source) => (
                        source,
                        source.repo.clone(),
                        source.branch.clone(),
                        Some(manual.version.clone()),
                        q.revision.clone(),
                    ),
                    None => return Ok(none()),
                },
            },
            // An uncurated container gets no notes: the reader never takes
            // a repository from an image label.
            None => match self.curated.get(&q.container) {
                Some(source) => (
                    source,
                    source.repo.clone(),
                    source.branch.clone(),
                    q.version.clone(),
                    q.revision.clone(),
                ),
                None => return Ok(none()),
            },
        };
        if let Some(branch) = branch {
            let build = match revision.as_deref() {
                None | Some("") => gap::EMPTY_COMMITS,
                Some(sha) => {
                    let body = self.compare(source, sha, &branch);
                    gap::commit_gap(&repo, sha, body.as_deref())
                }
            };
            return Ok(UpdateNotes {
                container: q.container.clone(),
                gap: None,
                build: Some(build),
                repo: Some(repo),
                anonymous: None,
            });
        }
        let gap = if source.kind == catalog::Kind::Postgres {
            // `postgresGap(version)`: the major's minors, from postgresql.org.
            self.postgres_gap(version.as_deref())?
        } else if version.is_none() && !source.notes_when_unknown {
            gap::channel()
        } else {
            match self.release_list(source) {
                Some(list) => gap::version_gap(source, &repo, &list, version.as_deref()),
                None => gap::unanswered(source, &repo, version.as_deref()),
            }
        };
        Ok(UpdateNotes {
            container: q.container.clone(),
            gap: Some(gap),
            build: None,
            repo: Some(repo),
            anonymous: None,
        })
    }

    /// `versionGap(repo, running, opts)` of one catalog binding.
    pub(super) fn gap(&self, q: &GapQuery) -> Result<VersionGap, ()> {
        let source = self.inventory.get(&q.binding).ok_or(())?;
        if source.branch.is_some()
            || source.kind == catalog::Kind::Postgres
            || q.running.as_ref().is_some_and(|r| r.len() > 128)
        {
            return Err(());
        }
        let running = q.running.as_deref();
        Ok(match self.release_list(source) {
            Some(list) => gap::version_gap(source, &source.repo, &list, running),
            None => gap::unanswered(source, &source.repo, running),
        })
    }

    /// A registered repo's releases, drafts dropped, at most once per TTL.
    fn release_list(&self, source: &Source) -> Option<Arc<Vec<Release>>> {
        let deadline = Instant::now() + RELEASES;
        self.releases
            .get(&source.cache_key(), &self.now, || {
                let page: Result<Page, Failure> = source.window(|number| {
                    let fetched = self.fetch(&source.page_url(number), deadline)?;
                    let mut page =
                        source.decode_from(&fetched.body[..], fetched.more, fetched.moved)?;
                    page.backoff = fetched.backoff;
                    Ok(page)
                });
                Ok(page.ok().map(|p| p.releases))
            })
            .ok()
            .flatten()
    }

    /// `compare/<sha>...<branch>` of a registered repo. A revision that is
    /// not a plain path segment is never sent: it reads as no answer.
    fn compare(&self, source: &Source, sha: &str, branch: &str) -> Option<Arc<gap::Comparison>> {
        if !nixos::segment(sha) || !nixos::segment(branch) || source.repo == catalog::GARAGE {
            return None;
        }
        let deadline = Instant::now() + RELEASES;
        let url = format!(
            "https://api.github.com/repos/{}/compare/{sha}...{branch}",
            source.repo
        );
        self.compares
            .get(
                &format!("{}@{sha}...{branch}", source.repo),
                &self.now,
                || {
                    Ok(self
                        .fetch(&url, deadline)
                        .ok()
                        .and_then(|f| gap::Comparison::decode(&f.body)))
                },
            )
            .ok()
            .flatten()
    }

    /// `nixosRelease(facts)`.
    pub(super) fn nixos(&self, q: &NixosQuery) -> Result<NixosRelease, ()> {
        let reads = NixosReads {
            live: self,
            deadline: Instant::now() + NIXOS_ALL,
        };
        nixos::assemble(&q.release, q.revision.as_deref(), (self.wall)(), &reads)
    }
}

struct NixosReads<'a> {
    live: &'a Live,
    deadline: Instant,
}
impl NixosReads<'_> {
    fn read(&self, url: &str) -> Option<Vec<u8>> {
        let deadline = self.deadline.min(Instant::now() + NIXOS_READ);
        self.live.fetch(url, deadline).ok().map(|f| f.body)
    }
}
impl nixos::Upstream for NixosReads<'_> {
    fn cycles(&self) -> Result<Option<Vec<daedalus_queries::release::wire::NixosCycle>>, ()> {
        Ok(self
            .live
            .cycles
            .get("eol", &self.live.now, || match self.read(nixos::CYCLES) {
                Some(bytes) => nixos::parse_cycles(&bytes),
                None => Ok(None),
            })?
            .map(|c| (*c).clone()))
    }
    fn head(&self, branch: &str) -> Option<daedalus_queries::release::wire::Head> {
        if !nixos::segment(branch) {
            return None;
        }
        self.live
            .heads
            .get(branch, &self.live.now, || {
                Ok(self
                    .read(&nixos::branch_url(branch))
                    .and_then(|b| nixos::parse_head(&b)))
            })
            .ok()
            .flatten()
            .map(|h| (*h).clone())
    }
    fn newer(&self, base: &str, head: &str) -> Option<u64> {
        if !nixos::segment(base) || !nixos::segment(head) {
            return None;
        }
        self.live
            .newer
            .get(&format!("{base}...{head}"), &self.live.now, || {
                Ok(self
                    .read(&nixos::compare_url(base, head))
                    .and_then(|b| nixos::parse_newer(&b)))
            })
            .ok()
            .flatten()
            .map(|n| *n)
    }
    fn notes(&self, release: &str, file: &str) -> Option<(Vec<Section>, bool)> {
        self.live
            .manuals
            .get(release, &self.live.now, || {
                Ok(self
                    .read(&nixos::notes_url(release, file))
                    .and_then(|b| String::from_utf8(b).ok())
                    .map(|md| nixos::parse_notes(&md)))
            })
            .ok()
            .flatten()
            .map(|n| (*n).clone())
    }
}

/// `/^v?(\d+(?:\.\d+)+)/` in update-rows.ts: the release number a pin's
/// version starts with, or the version as it is when it starts with none.
pub(super) fn release_number(version: &str) -> &str {
    let bare = version.strip_prefix('v').unwrap_or(version);
    let digits = |s: &str| s.bytes().take_while(u8::is_ascii_digit).count();
    let mut end = digits(bare);
    let mut segments = usize::from(end > 0);
    while end > 0 && bare[end..].starts_with('.') && digits(&bare[end + 1..]) > 0 {
        end += 1 + digits(&bare[end + 1..]);
        segments += 1;
    }
    if segments >= 2 {
        &bare[..end]
    } else {
        version
    }
}

/// `--check-feed --ask REQUEST`: one request, as the controller would send
/// it, answered by a fresh reader over the network and printed: the live
/// half of a parity check against Node.
pub(super) fn ask(args: &[String]) -> io::Result<()> {
    let [request] = args else {
        return Err(io::Error::other("expected one request"));
    };
    let live = Live::new(Box::new(Https), Box::new(epoch), Box::new(chrono::Utc::now))?;
    let reply = live
        .answer(request.as_bytes())
        .ok_or_else(|| io::Error::other("no reply"))?;
    println!("{}", String::from_utf8_lossy(&reply));
    Ok(())
}

/// `--feed-reader`: serve the socket the controller asks.
pub fn daemon() -> io::Result<()> {
    let live = Arc::new(Live::new(
        Box::new(Https),
        Box::new(epoch),
        Box::new(chrono::Utc::now),
    )?);
    crate::listener::listen(SOCKET, CAPACITY, BUDGET, move |client| {
        serve(live.clone(), client)
    })
}

async fn serve(live: Arc<Live>, mut client: tokio::net::UnixStream) -> io::Result<()> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut request = Vec::new();
    tokio::time::timeout(
        Duration::from_secs(2),
        (&mut client)
            .take(MAX_REQUEST as u64 + 1)
            .read_to_end(&mut request),
    )
    .await
    .map_err(|_| io::Error::from(io::ErrorKind::TimedOut))??;
    let reply = tokio::task::spawn_blocking(move || live.answer(&request))
        .await
        .map_err(io::Error::other)?;
    if let Some(reply) = reply {
        client.write_all(&reply).await?;
    }
    client.shutdown().await
}

/// `--check-feeds`: the health check, a connect.
pub fn check() -> io::Result<()> {
    std::os::unix::net::UnixStream::connect(SOCKET).map(drop)
}
