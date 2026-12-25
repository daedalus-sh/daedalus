//! Public release feeds. The operator-only check (`--check-feed`): no web
//! route, installation token, arbitrary destination or update decision; one
//! bounded cache cell per registered source and credential generation; run
//! on a blocking worker. The live reader the controller asks for the Updates
//! rows and the NixOS card is `live` (`--feed-reader`), on the same catalog
//! and the same client.
use daedalus_queries::release;
use serde::{Deserialize, Serialize};
use std::{
    io::{self, Read},
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const MAX_BODY: usize = 4 * 1024 * 1024;
const MAX_PAGE: usize = 60;
const FRESH: u64 = 180;
const STALE: u64 = 3600;

mod apple;
mod board;
mod browser;
mod catalog;
mod datasets;
mod games;
mod installers;
pub mod live;
mod nixos;
mod notes;
mod postgres;
mod profiles;
mod public;
mod update;
use catalog::{source, valid_repo, Kind, Source, GARAGE, PYTHON};

#[derive(Debug, Deserialize, Serialize)]
struct Release {
    tag_name: String,
    name: Option<String>,
    html_url: String,
    body: Option<String>,
    published_at: Option<String>,
    draft: bool,
    prerelease: bool,
}
#[derive(Debug, Deserialize, Serialize)]
struct Page {
    releases: Vec<Release>,
    more: bool,
    backoff: Option<u64>,
}
/// One release as python.org lists it.
#[derive(Deserialize)]
struct PythonRelease {
    name: Option<String>,
    slug: Option<String>,
    release_date: Option<String>,
    #[serde(default)]
    pre_release: bool,
    #[serde(default)]
    is_published: bool,
}
/// One tag as GitHub lists it.
#[derive(Deserialize)]
struct Tag {
    name: String,
}
/// python.org has published a few hundred releases; ten times that is not a
/// release list.
const MAX_PYTHON: usize = 4000;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
enum Failure {
    Revoked,
    Quota(u64),
    Invalid,
    Unavailable,
}
impl Source {
    fn decode(&self, reader: impl Read, more: bool) -> Result<Page, Failure> {
        self.decode_from(reader, more, false)
    }

    /// `moved`: GitHub answered from the repository's new name, so its rows
    /// carry that one. They are told under the name asked for, which GitHub
    /// forwards, and every check stays as strict as for any other answer.
    fn decode_from(&self, reader: impl Read, more: bool, moved: bool) -> Result<Page, Failure> {
        let bytes = bounded(reader)?;
        let mut rows: Vec<Release> = match self.kind {
            Kind::Python => return Self::python(&bytes),
            Kind::Tags => serde_json::from_slice::<Vec<Tag>>(&bytes)
                .map_err(|_| Failure::Invalid)?
                .into_iter()
                .map(|tag| Release {
                    html_url: format!("https://github.com/{}/releases/tag/{}", self.repo, tag.name),
                    tag_name: tag.name,
                    name: None,
                    body: None,
                    published_at: None,
                    draft: false,
                    prerelease: false,
                })
                .collect(),
            Kind::Releases => serde_json::from_slice(&bytes).map_err(|_| Failure::Invalid)?,
            Kind::Postgres => return Err(Failure::Invalid),
        };
        if moved {
            for row in &mut rows {
                let tag = row
                    .html_url
                    .strip_prefix("https://github.com/")
                    .and_then(|page| page.split_once("/releases/tag/"))
                    .filter(|(repo, _)| valid_repo(repo))
                    .map(|(_, tag)| tag.to_owned());
                if let Some(tag) = tag {
                    row.html_url = format!("https://github.com/{}/releases/tag/{tag}", self.repo);
                }
            }
        }
        self.validate(&rows, self.page_size())?;
        let more = more || rows.len() == self.page_size();
        rows.retain(|r| !r.draft);
        Ok(Page {
            releases: rows,
            more,
            backoff: None,
        })
    }

    /// python.org's list as releases, as `fromPython` in github.ts makes
    /// them: `Python 3.14.2` is tag `3.14.2`, its page python.org's own. A
    /// name that is not a release number is dropped here, where Node drops it
    /// at the version pattern; an unpublished one is a draft.
    fn python(bytes: &[u8]) -> Result<Page, Failure> {
        let rows: Vec<PythonRelease> =
            serde_json::from_slice(bytes).map_err(|_| Failure::Invalid)?;
        if rows.len() > MAX_PYTHON {
            return Err(Failure::Invalid);
        }
        let number = |s: &str| {
            s.len() <= 64
                && s.bytes().next().is_some_and(|b| b.is_ascii_digit())
                && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.')
        };
        let slug = |s: &str| {
            !s.is_empty()
                && s.len() <= 128
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
                && !matches!(s, "." | "..")
        };
        let releases = rows
            .into_iter()
            .filter(|r| r.is_published)
            .filter_map(|r| {
                let tag = r.name.as_deref()?.strip_prefix("Python ")?;
                let page = r.slug.as_deref().filter(|s| slug(s))?;
                number(tag).then(|| Release {
                    tag_name: tag.to_owned(),
                    html_url: format!("https://www.python.org/downloads/release/{page}/"),
                    name: r.name.clone(),
                    body: None,
                    published_at: r.release_date.filter(|d| d.len() <= 64),
                    draft: false,
                    prerelease: r.pre_release,
                })
            })
            .collect();
        Ok(Page {
            releases,
            more: false,
            backoff: None,
        })
    }

    fn validate(&self, rows: &[Release], limit: usize) -> Result<(), Failure> {
        let prefix = if self.repo == GARAGE {
            format!("https://{GARAGE}/releases/tag/")
        } else {
            format!("https://github.com/{}/releases/tag/", self.repo)
        };
        if rows.len() > limit
            || rows.iter().any(|r| {
                r.tag_name.trim().is_empty()
                    || r.tag_name.len() > 256
                    || r.tag_name.chars().any(char::is_control)
                    || r.html_url.len() > 2048
                    || !r.html_url.strip_prefix(&prefix).is_some_and(|tag| {
                        (tag == r.tag_name || tag == r.tag_name.replace('@', "%40"))
                            && !tag.is_empty()
                            && !r.tag_name.contains('%')
                            && !tag.chars().any(char::is_control)
                            && !tag.contains(['?', '#', '\\'])
                            && !tag.chars().any(char::is_whitespace)
                            && !tag.split('/').any(|seg| matches!(seg, "." | ".."))
                    })
            })
        {
            return Err(Failure::Invalid);
        }
        Ok(())
    }

    // One refresh has a single deadline and at most two requests. Never
    // follow a provider-supplied URL, even when Link announces another page.
    fn fetch(&self) -> Result<Page, Failure> {
        if self.branch.is_some() || self.kind == Kind::Postgres {
            return Err(Failure::Invalid);
        }
        let deadline = Instant::now() + Duration::from_secs(6);
        self.window(|number| {
            let remaining = deadline
                .checked_duration_since(Instant::now())
                .filter(|duration| !duration.is_zero())
                .ok_or(Failure::Unavailable)?;
            self.fetch_page(number, remaining)
        })
    }

    fn window(&self, mut read: impl FnMut(u8) -> Result<Page, Failure>) -> Result<Page, Failure> {
        let mut first = read(1)?;
        if self.page_size() > MAX_PAGE / 2 || !first.more || first.backoff.is_some() {
            return Ok(first);
        }
        let second = match read(2) {
            Ok(page) => page,
            Err(Failure::Quota(delay)) => {
                first.backoff = Some(delay);
                return Ok(first);
            }
            Err(error) => return Err(error),
        };
        // A publication between requests can shift the boundary. Do not
        // cache a mixed window as a successful refresh.
        if second.releases.iter().any(|next| {
            first
                .releases
                .iter()
                .any(|row| row.tag_name == next.tag_name)
        }) {
            return Err(Failure::Invalid);
        }
        first.releases.extend(second.releases);
        first.more = second.more;
        first.backoff = second.backoff;
        Ok(first)
    }

    fn page_url(&self, number: u8) -> String {
        if self.kind == Kind::Python {
            PYTHON.to_owned()
        } else if self.kind == Kind::Tags {
            format!(
                "https://api.github.com/repos/{}/tags?per_page={}&page={number}",
                self.repo,
                self.page_size()
            )
        } else if self.repo == GARAGE {
            "https://git.deuxfleurs.fr/api/v1/repos/Deuxfleurs/garage/releases?limit=50".to_owned()
        } else {
            format!(
                "https://api.github.com/repos/{}/releases?per_page={}&page={number}",
                self.repo,
                self.page_size()
            )
        }
    }

    fn fetch_page(&self, number: u8, timeout: Duration) -> Result<Page, Failure> {
        let url = self.page_url(number);
        let (response, more, backoff) = get(&url, timeout)?;
        let moved = was_moved(&response);
        let mut page = self.decode_from(response.into_reader(), more, moved)?;
        page.backoff = backoff;
        Ok(page)
    }
}

fn bounded(reader: impl Read) -> Result<Vec<u8>, Failure> {
    let mut bytes = Vec::new();
    reader
        .take(MAX_BODY as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Failure::Unavailable)?;
    if bytes.len() > MAX_BODY {
        return Err(Failure::Invalid);
    }
    Ok(bytes)
}

mod commits;

fn accept(url: &str) -> &'static str {
    if url.starts_with("https://api.github.com/") {
        "application/vnd.github+json"
    } else if url.starts_with("https://1.1.1.1/dns-query?") {
        "application/dns-json"
    } else if url.starts_with(crate::registration::REGISTRY_PATH) {
        "application/rdap+json"
    } else if url == PYTHON {
        "application/json"
    } else {
        "*/*"
    }
}

const REPOSITORIES: &str = "https://api.github.com/repositories/";
/// Whether an answer came through `moved`.
fn was_moved(response: &ureq::Response) -> bool {
    response.get_url().starts_with(REPOSITORIES)
}

/// Where GitHub's API says a repository lives now: it answers a renamed one's
/// old name with the repository's number, on the same host. The one redirect
/// these readers follow, and once.
fn moved(asked: &str, status: u16, location: Option<&str>) -> Option<String> {
    (status == 301 && asked.starts_with("https://api.github.com/repos/"))
        .then_some(location?)
        .filter(|l| l.starts_with(REPOSITORIES))
        .map(str::to_owned)
}

fn get(url: &str, timeout: Duration) -> Result<(ureq::Response, bool, Option<u64>), Failure> {
    let client = ureq::AgentBuilder::new()
        .https_only(true)
        .try_proxy_from_env(false)
        .timeout(timeout)
        .redirects(0)
        .build();
    let ask = |url: &str| {
        let request = client
            .get(url)
            .set("User-Agent", "daedalus-release-reader")
            .set("Accept", accept(url));
        match request.call() {
            Ok(r) | Err(ureq::Error::Status(_, r)) => Ok(r),
            Err(_) => Err(Failure::Unavailable),
        }
    };
    let mut response = ask(url)?;
    if let Some(moved) = moved(url, response.status(), response.header("Location")) {
        response = ask(&moved)?;
    }
    let epoch = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| Failure::Unavailable)?
        .as_secs();
    let seconds = |key: &str| response.header(key).and_then(|v| v.parse::<u64>().ok());
    classify(
        response.status(),
        seconds("Retry-After"),
        seconds("X-RateLimit-Remaining"),
        seconds("X-RateLimit-Reset"),
        epoch,
    )?;
    let more = response
        .header("Link")
        .is_some_and(|v| v.contains("rel=\"next\""));
    // The final allowed request still has a useful body. Remember the
    // budget independently so expiry cannot spend another request.
    let backoff = if seconds("X-RateLimit-Remaining") == Some(0) {
        Some(
            seconds("X-RateLimit-Reset")
                .unwrap_or(0)
                .saturating_sub(epoch)
                .max(60),
        )
    } else {
        None
    };
    Ok((response, more, backoff))
}
fn classify(
    status: u16,
    retry: Option<u64>,
    remaining: Option<u64>,
    reset: Option<u64>,
    now: u64,
) -> Result<(), Failure> {
    match status {
        200 => Ok(()),
        429 | 403 if status == 429 || retry.is_some() || remaining == Some(0) => {
            let until = reset.unwrap_or(0).saturating_sub(now);
            Err(Failure::Quota(retry.unwrap_or(0).max(until).max(60)))
        }
        401 | 403 | 404 => Err(Failure::Revoked),
        500..=599 => Err(Failure::Unavailable),
        _ => Err(Failure::Invalid),
    }
}

#[derive(Default)]
struct Cell {
    page: Option<(u64, Arc<Page>)>,
    failure: Option<(u64, Failure)>,
}
#[derive(Default)]
struct Cache(Mutex<Cell>);
struct Snapshot {
    page: Arc<Page>,
    age: u64,
    failed_refresh: Option<Failure>,
}
impl Snapshot {
    fn range<'a>(
        &'a self,
        source: &Source,
        installed: &str,
    ) -> Result<release::Range<'a>, &'static str> {
        let running = source.running(installed, &self.page.releases);
        source.rule().range(
            self.page.releases.iter().filter_map(|row| {
                Some(release::Release {
                    version_tag: source.version_tag(row)?,
                    tag: &row.tag_name,
                    link: &row.html_url,
                    prerelease: row.prerelease,
                    notes: row.body.as_deref().filter(|s| !s.trim().is_empty()),
                })
            }),
            running,
            self.page.more,
            self.failed_refresh.is_some(),
        )
    }
}
impl Cache {
    // The cell lock coalesces cold and stale reads for this source only.
    // Check current authority even on hits, and again after a slow fetch.
    fn read(
        &self,
        clock: impl Fn() -> u64,
        allowed: impl Fn() -> bool,
        fetch: impl FnOnce() -> Result<Page, Failure>,
    ) -> Result<Snapshot, Failure> {
        let mut cell = self.0.lock().map_err(|_| Failure::Unavailable)?;
        if !allowed() {
            *cell = Cell::default();
            return Err(Failure::Revoked);
        }
        let now = clock();
        if let Some((at, page)) = &cell.page {
            if let Some(age) = now.checked_sub(*at).filter(|age| *age < FRESH) {
                return Ok(Snapshot {
                    page: page.clone(),
                    age,
                    failed_refresh: None,
                });
            }
        }
        let error = if let Some((until, e)) = cell.failure.filter(|(until, _)| now < *until) {
            match e {
                Failure::Quota(_) => Failure::Quota(until - now),
                _ => e,
            }
        } else {
            let result = fetch();
            let at = clock();
            if !allowed() || matches!(result, Err(Failure::Revoked)) {
                *cell = Cell::default();
                return Err(Failure::Revoked);
            }
            match result {
                Ok(value) => {
                    let page = Arc::new(value);
                    cell.page = Some((at, page.clone()));
                    cell.failure = page
                        .backoff
                        .map(|seconds| (at.saturating_add(seconds), Failure::Quota(seconds)));
                    return Ok(Snapshot {
                        page,
                        age: 0,
                        failed_refresh: None,
                    });
                }
                Err(e) => {
                    let delay = if let Failure::Quota(seconds) = e {
                        seconds
                    } else {
                        30
                    };
                    cell.failure = Some((at.saturating_add(delay), e));
                    e
                }
            }
        };
        if let Some((at, page)) = &cell.page {
            if let Some(age) = clock().checked_sub(*at).filter(|age| *age <= STALE) {
                return Ok(Snapshot {
                    page: page.clone(),
                    age,
                    failed_refresh: Some(error),
                });
            }
        }
        cell.page = None;
        Err(error)
    }
}

pub fn check() -> io::Result<()> {
    let args: Vec<_> = std::env::args().skip(2).collect();
    if let Some((flag, rest)) = args.split_first() {
        match flag.as_str() {
            "--manual" => return catalog::check_manual(rest),
            "--replay-update" if rest.is_empty() => return update::replay(),
            "--batch" => return public::check(rest, false),
            "--scheduled" => return public::check(rest, true),
            "--notes" => return notes::check(rest),
            "--installer" => return installers::check(rest),
            "--nixos" => return nixos::check(rest),
            "--msi" => return board::check(rest),
            "--postgres" => return postgres::check(rest),
            "--game" => return game_check(rest),
            "--browsers" => return browser::check(rest),
            "--apple" => return apple::check(rest),
            "--ask" => return live::ask(rest),
            _ => {}
        }
    }
    let (component, args) = match args.as_slice() {
        [flag, id, rest @ ..] if flag == "--component" => (id.as_str(), rest),
        [flag] if flag == "--component" => return Err(io::Error::other("missing component")),
        rest => ("alloy", rest),
    };
    let source = source(component)?;
    if source.branch.is_some() {
        let [sha] = args else {
            return Err(io::Error::other("expected one running commit"));
        };
        return commits::check(&source, sha);
    }
    if !matches!(args.len(), 0 | 1 | 3) {
        return Err(io::Error::other(
            "usage: --check-feed [--component ID] [VERSION [PIN RUNNING]]",
        ));
    }
    if let [_, pin, live] = args {
        if component != "alloy" || !pin.starts_with("docker.io/grafana/alloy@sha256:") {
            return Err(io::Error::other("unexpected component"));
        }
        println!("artifact={:?}", release::artifact(pin, Some(live), None));
    }
    let cache = Cache::default();
    let start = Instant::now();
    let read = || {
        cache
            .read(|| start.elapsed().as_secs(), || true, || source.fetch())
            .map_err(|e| io::Error::other(format!("release check failed: {e:?}")))
    };
    let cold = read()?;
    let warm = read()?;
    if !Arc::ptr_eq(&cold.page, &warm.page) || warm.failed_refresh.is_some() {
        return Err(io::Error::other("invalid cache hit"));
    }
    if let Some(installed) = args.first() {
        // Operator-only evidence, never accepted as a URL or a source.
        let range = warm.range(&source, installed).map_err(io::Error::other)?;
        if range.stale || !range.running_known {
            return Err(io::Error::other("release comparison unavailable"));
        }
        println!(
            "range coverage={:?} latest={} newer={} installed={} notes={}",
            range.coverage,
            range.latest_seen.map_or("-", |r| r.tag),
            range.newer.len(),
            range.installed.is_some(),
            range.installed.is_some_and(|r| r.notes.is_some())
        );
    }
    if args.is_empty() && source.notes_when_unknown {
        println!("notes available without installed version, update status unknown");
    }
    let stable = warm.page.releases.iter().filter(|r| !r.prerelease).count();
    let notes = warm
        .page
        .releases
        .iter()
        .filter(|r| r.body.as_ref().is_some_and(|b| !b.trim().is_empty()))
        .count();
    println!(
        "{} {} releases={} stable={stable} notes={notes} partial={} age={}s",
        component,
        source.repo,
        warm.page.releases.len(),
        warm.page.more,
        warm.age
    );
    Ok(())
}
#[cfg(test)]
mod tests;

fn game_check(args: &[String]) -> io::Result<()> {
    let deadline = Instant::now() + Duration::from_secs(15);
    let fetch = |url: &str| {
        let left = deadline.checked_duration_since(Instant::now())?;
        if left.is_zero() {
            return None;
        }
        bounded(
            get(url, left.min(Duration::from_secs(6)))
                .ok()?
                .0
                .into_reader(),
        )
        .ok()
    };
    let result = match args {
        [kind, pin, build] if kind == "minecraft" => games::minecraft(pin, build, fetch),
        [kind, pin] if kind == "factorio" => games::factorio(pin, fetch),
        _ => return Err(io::Error::other("expected game and installed version")),
    }
    .ok_or_else(|| io::Error::other("game release unavailable"))?;
    println!("{result}");
    Ok(())
}
// Decode once, for text nodes only.
fn entities(s: &str) -> String {
    let mut parts = s.split('&');
    let mut out = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let (ch, tail) = match part.split_once(';') {
            Some(("amp", tail)) => ('&', tail),
            Some(("lt", tail)) => ('<', tail),
            Some(("gt", tail)) => ('>', tail),
            Some(("quot", tail)) => ('"', tail),
            Some(("#39", tail)) => ('\'', tail),
            Some(("nbsp", tail)) => (' ', tail),
            Some(("#8212", tail)) => ('—', tail),
            _ => ('&', part),
        };
        out.push(ch);
        out.push_str(tail);
    }
    out
}
