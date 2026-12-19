//! The outside feeds that are not GitHub release lists, each answering for
//! one Node collector on the same facts:
//!
//! - `postgres`: `postgresGap(reported)` (`app/src/lib/dashboard/postgres.ts`),
//!   www.postgresql.org's version index and release notes.
//! - `browsers`: `browserLatest(kinds, os, arch)`, Chrome's version history,
//!   Edge's product feed and Brave's latest GitHub release.
//! - `minecraft`: the Minecraft tab's `latestRelease`, `paperBuilds` and
//!   `loadMinecraftUpdate`: Mojang's manifest and patch notes, PaperMC's builds.
//! - `factorio`: the Factorio tab's `fetchFeed`, `chain`, `fetchChangelog`
//!   and `factorioOptions`: Wube's release API, update graph, blog and wiki.
//! - `registration`: `rdap(domain)`, the `.me` registry's RDAP record.
//! - `resolve`: `resolvePublic(name)`, one A record from 1.1.1.1 over HTTPS.
//! - `apple`: `macosReleases(osVersion, target)` and `iosReleases(os,
//!   osVersion, model)`: Apple's security table and pages, its version feed
//!   (over Apple's pinned root) and its developer release notes.
//! - `profiles`: `profileOf(uuid)` for each Minecraft roster account, Mojang's
//!   session server and crafthead (`profiles.rs`).
//!
//! Every request goes through `Live::fetch`: fixed hosts, https only, no
//! redirect, the body bounded, the provider's hourly allowance, and one
//! deadline for the whole answer. The reply is the reader's value, which
//! carries a `partial` key Node does not have where the feed module sets it.
use super::{swr::Swr, Live, STALE};
use crate::feed::catalogues;
use crate::feed::{
    apple::{self, releases},
    board, browser, games, installers, postgres, profiles,
};
use chrono::{DateTime, FixedOffset, Utc};
use daedalus_queries::release::wire::{InstallerQuery, VendorQuery, PROFILES};
use serde_json::{json, Value};
use std::time::{Duration, Instant};

/// Node caches the PostgreSQL gap and the browser feeds for six hours.
const SIX_HOURS: u64 = 6 * 60 * 60;
const PG_RETRY: u64 = 5 * 60;
/// Node reads the game feeds on every load, uncached. The reader keeps them
/// for a quarter of an hour, so a busy tab cannot spend the vendors' hosts.
const GAMES_TTL: u64 = 15 * 60;
const GAMES_RETRY: u64 = 90;
/// The RDAP record is kept as bytes and projected at each request, so its
/// ages and expiry day are those of the moment asked.
const RDAP_TTL: u64 = 60 * 60;
const RDAP_RETRY: u64 = 5 * 60;

/// Node keeps an MSI board's list for twelve hours.
const BOARD_TTL: u64 = 12 * 60 * 60;
/// A cold list: up to 108 probes six at a time, then a note per release.
const BOARD_DEADLINE: Duration = Duration::from_secs(25);

/// Node reads the installers through the release cache every changelog uses.
const INSTALLER_TTL: u64 = 15 * 60;
const INSTALLER_DEADLINE: Duration = Duration::from_secs(15);

/// A cold Apple list: the table, the feed and three pages per release, read
/// a release to a thread as Node reads them together.
const APPLE_DEADLINE: Duration = Duration::from_secs(20);
/// `macosReleases` lists six of the running line, `iosReleases` eight.
const MAC_LINE: usize = 6;
const IOS_LISTED: usize = 8;

const PG_DEADLINE: Duration = Duration::from_secs(15);
const BROWSER_DEADLINE: Duration = Duration::from_secs(10);
const GAMES_DEADLINE: Duration = Duration::from_secs(25);
const RDAP_DEADLINE: Duration = Duration::from_secs(8);
/// Node's ladder for 1.1.1.1 ends well inside this.
const DOH_DEADLINE: Duration = Duration::from_secs(5);

/// Data Dragon (`core/league/catalogue.ts`): a failed read waits a minute.
const LEAGUE_RETRY: u64 = 60;
const LEAGUE_DEADLINE: Duration = Duration::from_secs(10);
/// Patch lists kept: a client moves patch every two weeks.
const LEAGUE_LISTS: usize = 8;
/// The AoE datasets (`core/aoe/catalogue.ts`): a day, or a minute when a half failed.
const AOE_KEEP: u64 = 24 * 60 * 60;
const AOE_RETRY: u64 = 60;
const AOE_DEADLINE: Duration = Duration::from_secs(25);
/// `profileOf`: six hours, a failed read not tried again for five minutes.
const PROFILE_RETRY: u64 = 5 * 60;
/// `faceOf`'s own timeout; the session read shares the answer's deadline.
const FACE_DEADLINE: Duration = Duration::from_secs(4);
const PROFILE_DEADLINE: Duration = Duration::from_secs(10);

/// What Data Dragon gave: the version list and when, each patch and
/// language's catalogue (the answer whole: version, totals, items), and when
/// a read last failed.
#[derive(Default)]
pub(super) struct League {
    versions: Option<(u64, Vec<String>)>,
    lists: Vec<(String, Value)>,
    failed: Option<u64>,
}

/// The most browser kinds a request may name: Node's list is four.
const KINDS: usize = 8;

pub(super) struct Caches {
    postgres: Swr<Value>,
    browsers: Swr<Value>,
    minecraft: Swr<Value>,
    factorio: Swr<Value>,
    rdap: Swr<Vec<u8>>,
    installers: Swr<Value>,
    boards: Swr<(Vec<Value>, Option<String>, String)>,
    apple_table: Swr<Vec<u8>>,
    apple_feed: Swr<Vec<u8>>,
    apple_notes: Swr<(String, Value)>,
    apple_security: Swr<(Option<usize>, Option<String>)>,
    profiles: Swr<Value>,
    league: std::sync::Mutex<League>,
    aoe: std::sync::Mutex<Option<(u64, bool, Value)>>,
}

impl Caches {
    pub(super) fn new() -> Self {
        Self {
            postgres: Swr::new(SIX_HOURS, PG_RETRY, STALE, 8),
            browsers: Swr::new(SIX_HOURS, PG_RETRY, STALE, 32),
            minecraft: Swr::new(GAMES_TTL, GAMES_RETRY, STALE, 8),
            factorio: Swr::new(GAMES_TTL, GAMES_RETRY, STALE, 8),
            rdap: Swr::new(RDAP_TTL, RDAP_RETRY, STALE, 4),
            installers: Swr::new(INSTALLER_TTL, GAMES_RETRY, STALE, 32),
            boards: Swr::new(BOARD_TTL, PG_RETRY, STALE, 4),
            apple_table: Swr::new(SIX_HOURS, PG_RETRY, STALE, 1),
            apple_feed: Swr::new(SIX_HOURS, PG_RETRY, STALE, 1),
            apple_notes: Swr::new(SIX_HOURS, PG_RETRY, STALE, 64),
            apple_security: Swr::new(SIX_HOURS, PG_RETRY, STALE, 128),
            profiles: Swr::new(SIX_HOURS, PROFILE_RETRY, STALE, 64),
            league: Default::default(),
            aoe: Default::default(),
        }
    }
}

fn plain(s: &str, most: usize) -> bool {
    !s.is_empty()
        && s.len() <= most
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

impl Live {
    /// `postgresGap(version)` for a binding of the `postgres` kind: the same
    /// answer, through the same cache, as the vendor query, less `partial`,
    /// which only the PostgreSQL tab reads.
    pub(super) fn postgres_gap(
        &self,
        version: Option<&str>,
    ) -> Result<daedalus_queries::release::wire::VersionGap, ()> {
        let mut gap = self.postgres(version).ok_or(())?;
        if let Some(fields) = gap.as_object_mut() {
            fields.remove("partial");
        }
        serde_json::from_value(gap).map_err(|_| ())
    }

    /// The body of one reply, or `None` for any failure: the feed modules
    /// read a missing body as that source not answering.
    fn body(&self, url: &str, deadline: Instant) -> Option<Vec<u8>> {
        self.fetch(url, deadline).ok().map(|f| f.body)
    }

    pub(super) fn vendor(&self, q: &VendorQuery) -> Result<Value, ()> {
        let value = match q {
            VendorQuery::Postgres { reported } => self.postgres(reported.as_deref()),
            VendorQuery::Browsers { kinds, os, arch } => self.browsers(kinds, os, arch),
            VendorQuery::Minecraft { version, build } => self.minecraft(version, build),
            VendorQuery::Factorio { installed } => self.factorio(installed),
            VendorQuery::Board {
                vendor,
                product,
                bios_version,
            } => self.board(
                vendor.as_deref(),
                product.as_deref(),
                bios_version.as_deref(),
            ),
            VendorQuery::Registration {
                domain,
                offset_minutes,
            } => self.registration(domain, *offset_minutes),
            VendorQuery::Apple {
                os,
                os_version,
                model,
            } => self.apple(os, os_version, model.as_deref()),
            VendorQuery::Resolve { name } => self.resolve(name),
            VendorQuery::League { patch, locale } => self.league(patch.as_deref(), locale),
            VendorQuery::Aoe => self.aoe(),
            VendorQuery::Lemonade { installed } => self.lemonade(installed.as_deref()),
            VendorQuery::Profiles { uuids } => self.profiles(uuids),
        };
        value.ok_or(())
    }

    /// `lemonadeNotes(installed)`: `versionGap` over Lemonade's own release
    /// list, read by calendar tag. An unreasonable version is not asked.
    fn lemonade(&self, installed: Option<&str>) -> Option<Value> {
        if installed.is_some_and(|i| i.len() > 128) {
            return None;
        }
        let source = crate::feed::catalog::lemonade();
        let gap = match self.release_list(&source) {
            Some(list) => super::gap::version_gap(&source, &source.repo, &list, installed),
            None => super::gap::unanswered(&source, &source.repo, installed),
        };
        serde_json::to_value(gap).ok()
    }

    /// `profileOf(uuid)` for each account, in order: the session server and
    /// crafthead side by side, an account to a thread, each kept six hours
    /// and a profile that neither answered not asked again for five
    /// minutes (Node's `swrCache`, which keeps no `null`).
    fn profiles(&self, uuids: &[String]) -> Option<Value> {
        let bare: Vec<String> = uuids
            .iter()
            .map(|u| profiles::bare(u))
            .collect::<Option<_>>()
            .filter(|b: &Vec<String>| b.len() <= PROFILES)?;
        let deadline = Instant::now() + PROFILE_DEADLINE;
        let found: Vec<Value> = std::thread::scope(|s| {
            let handles: Vec<_> = bare
                .iter()
                .map(|b| s.spawn(move || self.profile(b, deadline)))
                .collect();
            handles
                .into_iter()
                .map(|h| h.join().ok().flatten().unwrap_or(Value::Null))
                .collect()
        });
        Some(json!({ "profiles": found }))
    }

    /// One account's profile, through the cache.
    fn profile(&self, bare: &str, deadline: Instant) -> Option<Value> {
        let value = self.vendors.profiles.get(bare, &self.now, || {
            let face = || {
                let url = format!("{}{bare}/32", profiles::FACE);
                let until = deadline.min(Instant::now() + FACE_DEADLINE);
                match self.raw(super::Method::Get(profiles::FACE_MAX + 1), &url, until) {
                    Ok(r) => profiles::face(
                        r.status,
                        r.headers.get("content-type").map(String::as_str),
                        &r.body,
                    ),
                    Err(_) => Value::Null,
                }
            };
            let session = || {
                let url = format!("{}{bare}", profiles::SESSION);
                profiles::session(self.body(&url, deadline).as_deref())
            };
            let (head, session) = std::thread::scope(|s| {
                let head = s.spawn(face);
                let session = session();
                (head.join().unwrap_or(Value::Null), session)
            });
            Ok(profiles::profile(session, head))
        });
        value.ok().flatten().map(|v| (*v).clone())
    }

    /// `resolvePublic(name)`. A name that is not a plain hostname is not
    /// asked: no reply. Any failure is Node's `{ip: null, ttl: null}`.
    fn resolve(&self, name: &str) -> Option<Value> {
        if name.is_empty() {
            return Some(json!({"ip": null, "ttl": null}));
        }
        if !plain(name, 253) {
            return None;
        }
        let url = format!("https://1.1.1.1/dns-query?name={name}&type=A");
        let body = self.body(&url, Instant::now() + DOH_DEADLINE);
        Some(first_a(body.as_deref()))
    }

    /// `catalogue(patch, locale)` → `worthOf`: the version list kept six
    /// hours, each patch's list for as long as the reader runs, and a failed
    /// read not tried again for a minute. A list with no item in it, or a
    /// version list that is not a list, answers nothing and is not a failure.
    fn league(&self, patch: Option<&str>, locale: &str) -> Option<Value> {
        if patch.is_some_and(|p| !plain(p, 16))
            || locale.is_empty()
            || locale.len() > 8
            || !locale.bytes().all(|b| b.is_ascii_alphabetic() || b == b'_')
        {
            return None;
        }
        let mut slot = self.vendors.league.lock().ok()?;
        let now = (self.now)();
        if slot
            .failed
            .is_some_and(|at| now.saturating_sub(at) < LEAGUE_RETRY)
        {
            return None;
        }
        let deadline = Instant::now() + LEAGUE_DEADLINE;
        let fresh = slot
            .versions
            .as_ref()
            .is_some_and(|(at, _)| now.saturating_sub(*at) <= SIX_HOURS);
        if !fresh {
            let url = format!("{}/api/versions.json", catalogues::DDRAGON);
            let read = self
                .body(&url, deadline)
                .ok_or(())
                .and_then(|b| catalogues::versions(&b));
            match read {
                Err(()) => {
                    slot.failed = Some(now);
                    return None;
                }
                Ok(None) => return None,
                Ok(Some(list)) => slot.versions = Some((now, list)),
            }
        }
        let version = catalogues::version_of(&slot.versions.as_ref()?.1, patch)?;
        let key = format!("{version} {locale}");
        if let Some((_, answer)) = slot.lists.iter().find(|(k, _)| *k == key) {
            return Some(answer.clone());
        }
        let url = format!(
            "{}/cdn/{version}/data/{locale}/item.json",
            catalogues::DDRAGON
        );
        match self
            .body(&url, deadline)
            .ok_or(())
            .and_then(|b| catalogues::catalogue(&b))
        {
            Err(()) => {
                slot.failed = Some(now);
                None
            }
            Ok(None) => None,
            Ok(Some((totals, items))) => {
                if slot.lists.len() >= LEAGUE_LISTS {
                    slot.lists.remove(0);
                }
                let answer = json!({"version": version, "totals": totals, "items": items});
                slot.lists.push((key, answer.clone()));
                Some(answer)
            }
        }
    }

    /// `fetched()`: the three datasets, kept a day when the reference data
    /// and the tree both answered and a minute when not; when neither did, an
    /// earlier read's tables stay.
    fn aoe(&self) -> Option<Value> {
        let mut slot = self.vendors.aoe.lock().ok()?;
        let now = (self.now)();
        if let Some((at, whole, v)) = slot.as_ref() {
            let keep = if *whole { AOE_KEEP } else { AOE_RETRY };
            if now.saturating_sub(*at) < keep {
                return Some(v.clone());
            }
        }
        let deadline = Instant::now() + AOE_DEADLINE;
        let [reference, tree, strings] = catalogues::aoe_urls().map(|u| self.body(&u, deadline));
        let parses = |b: &Option<Vec<u8>>| {
            b.as_deref()
                .is_some_and(|b| serde_json::from_slice::<serde::de::IgnoredAny>(b).is_ok())
        };
        if parses(&reference) || parses(&tree) || slot.is_none() {
            let v =
                catalogues::aoe_names(reference.as_deref(), tree.as_deref(), strings.as_deref());
            let whole = v["whole"] == Value::Bool(true);
            *slot = Some((now, whole, v));
        } else if let Some(s) = slot.as_mut() {
            s.0 = now;
        }
        slot.as_ref().map(|(_, _, v)| v.clone())
    }

    fn postgres(&self, reported: Option<&str>) -> Option<Value> {
        // Node's EMPTY_GAP: nothing reported, nothing asked.
        let Some(reported) = reported else {
            return Some(
                json!({"installed":null,"latest":null,"behind":[],"releases":[],"note":null}),
            );
        };
        if !plain(reported, 32) {
            return None;
        }
        let deadline = Instant::now() + PG_DEADLINE;
        let value = self.vendors.postgres.get(reported, &self.now, || {
            Ok(postgres::gap(reported, |url| self.body(url, deadline)))
        });
        value.ok().flatten().map(|v| (*v).clone())
    }

    fn browsers(&self, kinds: &[String], os: &str, arch: &str) -> Option<Value> {
        if kinds.len() > KINDS || !plain(os, 16) || !plain(arch, 16) {
            return None;
        }
        if kinds.iter().any(|k| !plain(k, 16)) {
            return None;
        }
        let deadline = Instant::now() + BROWSER_DEADLINE;
        let key = format!("{os}/{arch}/{}", kinds.join(","));
        let value = self.vendors.browsers.get(&key, &self.now, || {
            Ok(Some(browser::latest(os, arch, kinds, |url| {
                self.body(url, deadline)
            })))
        });
        value.ok().flatten().map(|v| (*v).clone())
    }

    fn minecraft(&self, version: &str, build: &str) -> Option<Value> {
        if !plain(version, 32) || !plain(build, 16) {
            return None;
        }
        let deadline = Instant::now() + GAMES_DEADLINE;
        let value = self
            .vendors
            .minecraft
            .get(&format!("{version}#{build}"), &self.now, || {
                Ok(games::minecraft(version, build, |url| {
                    self.body(url, deadline)
                }))
            });
        value.ok().flatten().map(|v| (*v).clone())
    }

    fn factorio(&self, installed: &str) -> Option<Value> {
        if !plain(installed, 32) {
            return None;
        }
        let deadline = Instant::now() + GAMES_DEADLINE;
        let value = self.vendors.factorio.get(installed, &self.now, || {
            Ok(games::factorio(installed, |url| self.body(url, deadline)))
        });
        value.ok().flatten().map(|v| (*v).clone())
    }

    fn registration(&self, domain: &str, offset_minutes: i32) -> Option<Value> {
        let url = crate::registration::endpoint(domain)?;
        let offset = FixedOffset::east_opt(offset_minutes.checked_mul(60)?)?;
        let deadline = Instant::now() + RDAP_DEADLINE;
        let bytes = self
            .vendors
            .rdap
            .get(&domain.to_ascii_lowercase(), &self.now, || {
                Ok(self.body(&url, deadline))
            })
            .ok()?;
        let Some(bytes) = bytes else {
            return Some(json!({
                "registrar": null, "registrarUrl": null, "expiresIn": null,
                "expiresOn": null, "registeredAgo": null, "changedAgo": null,
                "status": [], "signed": null, "nameservers": [],
                "note": "The registry\u{2019}s RDAP service did not answer."
            }));
        };
        let now = (self.wall)();
        crate::registration::project(
            domain,
            &bytes,
            now.timestamp_millis(),
            |d: DateTime<Utc>| d.with_timezone(&offset).format("%Y-%m-%d").to_string(),
        )
    }
}

impl Live {
    /// `boardReleases(id)`. Node's `NONE` for a board it does not know, its
    /// notes for Apple and for a name without an MSI code; no answer for
    /// Gigabyte, whose page the box's browser reads into a local snapshot.
    fn board(
        &self,
        vendor: Option<&str>,
        product: Option<&str>,
        bios: Option<&str>,
    ) -> Option<Value> {
        if [vendor, product, bios]
            .iter()
            .flatten()
            .any(|s| s.len() > 256)
        {
            return None;
        }
        let none = |make: Option<&str>, source: Option<&str>, error: Option<&str>| {
            json!({"make":make,"source":source,"releases":[],"running":null,"behind":null,
                "checkedAt":null,"note":null,"error":error})
        };
        match board::make(vendor) {
            None => return Some(none(None, None, None)),
            Some("apple") => {
                return Some(none(
                    Some("apple"),
                    None,
                    Some("Apple ships this firmware inside macOS; the machine\u{2019}s own Software Update is the list, on Updates."),
                ))
            }
            Some("msi") => {}
            Some(_) => return None,
        }
        let Some(code) = board::code(product) else {
            return Some(none(
                Some("msi"),
                None,
                Some("no MS-xxxx code in the board\u{2019}s name"),
            ));
        };
        let source = format!("https://download.msi.com/bos_exe/mb/{code}v*.zip");
        let deadline = Instant::now() + BOARD_DEADLINE;
        let why = std::sync::Mutex::new(None);
        let list = self
            .vendors
            .boards
            .get(&code, &self.now, || {
                let probe = |method, url: &str| self.raw(method, url, deadline);
                Ok(match board::list(&probe, &code) {
                    Ok((releases, error)) => {
                        let at = (self.wall)().format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string();
                        Some((releases, error, at))
                    }
                    Err(e) => {
                        *why.lock().map_err(|_| ())? = Some(e);
                        None
                    }
                })
            })
            .ok()?;
        let why = why.into_inner().ok()?;
        let Some(list) = list else {
            let error = format!(
                "download.msi.com did not answer: {}",
                why.as_deref().unwrap_or("no answer")
            );
            return Some(none(Some("msi"), Some(&source), Some(&error)));
        };
        let (releases, notes, at) = &*list;
        let error = match &why {
            None => notes.clone(),
            Some(w) => Some(format!(
                "download.msi.com did not answer ({w}); this is the list as of the last read"
            )),
        };
        let running = bios.and_then(board::key).map(|k| board::version_of(&k));
        let behind = running
            .as_deref()
            .and_then(|r| releases.iter().position(|x| x["version"] == r));
        Some(
            json!({"make":"msi","source":source,"releases":releases,"running":running,
            "behind":behind,"checkedAt":at,"note":null,"error":error}),
        )
    }

    /// The installer a machine would be pinned to) (`installers::select`).
    pub(super) fn installer(&self, q: &InstallerQuery) -> Result<Value, ()> {
        let fields = [&q.os, &q.arch, &q.os_name, &q.os_version];
        if fields.iter().any(|f| f.len() > 100) {
            return Err(());
        }
        let key = serde_json::to_string(q).map_err(|_| ())?;
        let deadline = Instant::now() + INSTALLER_DEADLINE;
        let value = self.vendors.installers.get(&key, &self.now, || {
            Ok(installers::select(q, |url| {
                let f = self.fetch(url, deadline)?;
                Ok((f.body, f.more, f.backoff))
            }))
        });
        value.ok().flatten().map(|v| (*v).clone()).ok_or(())
    }
}

/// One release Apple's table lists, with what the reader adds to it.
struct Enriched {
    /// False when the security page did not answer: `macosReleases` then
    /// throws, `iosReleases` reads it as nothing counted.
    answered: bool,
    notes_url: Option<String>,
    notes: Value,
    cves: Option<usize>,
    note: Option<String>,
}

impl Live {
    /// `macosReleases` or `iosReleases`, by the system the machine runs.
    fn apple(&self, os: &str, os_version: &str, model: Option<&str>) -> Option<Value> {
        let name = match os {
            "macos" => "macOS",
            "ios" => "iOS",
            "ipados" => "iPadOS",
            "watchos" => "watchOS",
            _ => return None,
        };
        if os_version.len() > 64 || model.is_some_and(|m| m.len() > 64) {
            return None;
        }
        let deadline = Instant::now() + APPLE_DEADLINE;
        let checked = (self.wall)().format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string();
        let (version, build) = releases::split_running(os_version);
        let rows = self.apple_rows(os, name, deadline);
        if os == "macos" {
            self.macos(rows, version, build, model, checked, deadline)
        } else {
            Some(self.ios(os, rows, version, build, model, checked, deadline))
        }
    }

    /// The table's rows for one system, or why Node's read throws.
    fn apple_rows(&self, os: &str, name: &str, deadline: Instant) -> Result<Vec<Value>, String> {
        let why = std::sync::Mutex::new(None);
        let html = self
            .vendors
            .apple_table
            .get("", &self.now, || {
                Ok(match self.fetch(apple::TABLE, deadline) {
                    Ok(f) => Some(f.body),
                    Err(e) => {
                        *why.lock().map_err(|_| ())? = Some(failed(&e, "support.apple.com"));
                        None
                    }
                })
            })
            .map_err(|()| "fetch failed".to_owned())?;
        let Some(html) = html else {
            let why = why.into_inner().ok().flatten();
            return Err(why.unwrap_or_else(|| "fetch failed".to_owned()));
        };
        std::str::from_utf8(&html)
            .ok()
            .and_then(|h| releases::table(os, h))
            .ok_or_else(|| format!("the security table had no {name} rows"))
    }

    /// The version feed's set, or `None`: Node goes on without builds.
    fn apple_feed(&self, set: &str, deadline: Instant) -> Option<releases::Feed> {
        let bytes = self
            .vendors
            .apple_feed
            .get("", &self.now, || Ok(self.pinned(apple::PMV, deadline).ok()))
            .ok()??;
        releases::feed(&bytes, set)
    }

    /// The release notes of a version's minor, else its major's.
    fn apple_notes(&self, os: &str, version: &str, deadline: Instant) -> Option<(String, Value)> {
        let pages = releases::notes_pages(os, version)?;
        let key = pages.first()?.request.clone();
        let notes = self
            .vendors
            .apple_notes
            .get(&key, &self.now, || {
                Ok(pages.iter().find_map(|page| {
                    let body = self.body(&page.request, deadline)?;
                    Some((page.url.clone(), releases::notes(&body)?))
                }))
            })
            .ok()??;
        Some((*notes).clone())
    }

    /// The security page's count and line; `None` where the read failed.
    fn apple_security(
        &self,
        url: &str,
        deadline: Instant,
    ) -> Option<(Option<usize>, Option<String>)> {
        let page = self
            .vendors
            .apple_security
            .get(url, &self.now, || {
                Ok(self
                    .body(url, deadline)
                    .and_then(|b| String::from_utf8(b).ok())
                    .map(|h| releases::security_page(&h)))
            })
            .ok()??;
        Some((*page).clone())
    }

    /// Notes and security for each row, a row to a thread.
    fn enrich(&self, os: &str, rows: &[&Value], deadline: Instant) -> Vec<Enriched> {
        std::thread::scope(|s| {
            let handles: Vec<_> = rows
                .iter()
                .map(|r| {
                    s.spawn(move || {
                        let version = r["version"].as_str().unwrap_or_default();
                        let notes =
                            self.apple_notes(os, &releases::feed_version(version), deadline);
                        let security = match r["url"].as_str() {
                            Some(url) => self.apple_security(url, deadline),
                            None => Some((None, None)),
                        };
                        let answered = security.is_some();
                        let (cves, note) = security.unwrap_or((None, None));
                        let (notes_url, notes) = match notes {
                            Some((u, n)) => (Some(u), n),
                            None => (None, json!([])),
                        };
                        Enriched {
                            answered,
                            notes_url,
                            notes,
                            cves,
                            note,
                        }
                    })
                })
                .collect();
            handles
                .into_iter()
                .map(|h| {
                    h.join().unwrap_or(Enriched {
                        answered: false,
                        notes_url: None,
                        notes: json!([]),
                        cves: None,
                        note: None,
                    })
                })
                .collect()
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn macos(
        &self,
        rows: Result<Vec<Value>, String>,
        version: String,
        build: Option<String>,
        target: Option<&str>,
        checked: String,
        deadline: Instant,
    ) -> Option<Value> {
        let rows = match rows {
            Ok(rows) => rows,
            Err(why) => {
                return Some(json!({
                    "running":{"version":version,"build":build,"name":null},
                    "line":[],"next":null,"checkedAt":checked,"source":apple::TABLE,
                    "error":format!("Apple\u{2019}s release table did not answer: {why}"),
                }))
            }
        };
        let feed = self.apple_feed("macOS", deadline);
        let major = |v: &Value| releases::parts(v["version"].as_str().unwrap_or_default())[0];
        let mine = releases::parts(&version)[0];
        let name = rows
            .iter()
            .find(|r| major(r) == mine)
            .map(|r| r["name"].clone());
        let newer: Vec<&Value> = rows
            .iter()
            .filter(|r| {
                releases::compare(r["version"].as_str().unwrap_or_default(), &version).is_gt()
            })
            .collect();
        let desc = |of: i64| {
            let mut v: Vec<&Value> = newer.iter().copied().filter(|r| major(r) == of).collect();
            v.sort_by(|a, b| {
                releases::compare(
                    b["version"].as_str().unwrap_or_default(),
                    a["version"].as_str().unwrap_or_default(),
                )
            });
            v
        };
        let mut wanted: Vec<&Value> = desc(mine).into_iter().take(MAC_LINE).collect();
        let line_len = wanted.len();
        let next = desc(mine + 1).into_iter().next();
        wanted.extend(next);
        // Node's Promise.all: one security page that does not answer and
        // the whole answer throws.
        let enriched = self.enrich("macos", &wanted, deadline);
        if enriched.iter().any(|e| !e.answered) {
            return None;
        }
        let out: Vec<Value> = wanted
            .iter()
            .zip(enriched)
            .map(|(r, e)| {
                let v = r["version"].as_str().unwrap_or_default();
                let build = feed.as_ref().and_then(|f| {
                    let b: Vec<_> = releases::builds(f, v)?.iter().collect();
                    releases::build_for(&b, target)
                });
                json!({"version":v,"name":r["name"],"build":build,"date":r["date"],
                    "securityUrl":r["url"],"cves":e.cves,
                    "securityNote":e.note.map_or_else(|| r["note"].clone(), Value::from),
                    "notesUrl":e.notes_url,"notes":e.notes})
            })
            .collect();
        let (line, next) = out.split_at(line_len);
        Some(json!({
            "running":{"version":version,"build":build,"name":name},
            "line":line,"next":next.first(),"checkedAt":checked,"source":apple::TABLE,"error":null,
        }))
    }

    #[allow(clippy::too_many_arguments)]
    fn ios(
        &self,
        os: &str,
        rows: Result<Vec<Value>, String>,
        version: String,
        build: Option<String>,
        model: Option<&str>,
        checked: String,
        deadline: Instant,
    ) -> Value {
        let mut rows = match rows {
            Ok(rows) => rows,
            Err(why) => {
                return json!({
                    "os":os,"current":{"version":version,"build":build},"latest":null,
                    "behind":0,"releases":[],"checkedAt":checked,"source":apple::TABLE,
                    "error":format!("Apple\u{2019}s release table did not answer: {why}"),
                })
            }
        };
        let v = |r: &Value| r["version"].as_str().unwrap_or_default().to_owned();
        rows.sort_by(|a, b| releases::compare(&v(b), &v(a)));
        let newer: Vec<&Value> = rows
            .iter()
            .filter(|r| releases::compare(&v(r), &version).is_gt())
            .collect();
        let feed = self.apple_feed("iOS", deadline);
        let listed: Vec<&Value> = newer.iter().copied().take(IOS_LISTED).collect();
        let out: Vec<Value> = listed
            .iter()
            .zip(self.enrich(os, &listed, deadline))
            .map(|(r, e)| {
                let version = v(r);
                let build = releases::ios_build_for(
                    feed.as_ref().and_then(|f| releases::builds(f, &version)),
                    os,
                    model,
                );
                let note = e.note.or_else(|| r["note"].as_str().map(str::to_owned));
                json!({"version":version,"build":build,"date":r["date"],"notesUrl":e.notes_url,
                    "securityUrl":r["url"],"cves":e.cves,
                    "summary":releases::summary(e.cves, note),"notes":e.notes})
            })
            .collect();
        json!({
            "os":os,"current":{"version":version,"build":build},
            "latest":rows.first().map(v),"behind":newer.len(),"releases":out,
            "checkedAt":checked,"source":apple::TABLE,"error":null,
        })
    }
}

/// Why a read failed, as Node's error reads: undici's "fetch failed", or
/// the reader's own allowance.
fn failed(f: &super::Failure, host: &str) -> String {
    match f {
        super::Failure::Quota(_) => format!("the reader's allowance for {host} is spent"),
        _ => "fetch failed".to_owned(),
    }
}

#[cfg(test)]
mod tests;

/// `(body?.Answer ?? []).find((r) => r.type === 1)`, as `{ip, ttl}`.
fn first_a(body: Option<&[u8]>) -> Value {
    let answer = body
        .and_then(|b| serde_json::from_slice::<Value>(b).ok())
        .and_then(|v| {
            v.get("Answer")?
                .as_array()?
                .iter()
                .find(|r| r["type"].as_f64() == Some(1.0))
                .cloned()
        });
    match answer {
        Some(a) => json!({"ip": a.get("data"), "ttl": a.get("TTL")}),
        None => json!({"ip": null, "ttl": null}),
    }
}
