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
//!
//! Every request goes through `Live::fetch`: fixed hosts, https only, no
//! redirect, the body bounded, the provider's hourly allowance, and one
//! deadline for the whole answer. The reply is the reader's value, which
//! carries a `partial` key Node does not have where the feed module sets it.
use super::{swr::Swr, Live, STALE};
use crate::feed::{board, browser, games, installers, postgres};
use chrono::{DateTime, FixedOffset, Utc};
use daedalus_queries::release::wire::{InstallerQuery, VendorQuery};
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

const PG_DEADLINE: Duration = Duration::from_secs(15);
const BROWSER_DEADLINE: Duration = Duration::from_secs(10);
const GAMES_DEADLINE: Duration = Duration::from_secs(25);
const RDAP_DEADLINE: Duration = Duration::from_secs(8);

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
        };
        value.ok_or(())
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

#[cfg(test)]
mod tests;
