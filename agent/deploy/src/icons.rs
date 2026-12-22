//! App icons and deploy screenshots: host/app-icon.ts (the probe),
//! routes/api.app-icon.$name.ts, routes/api.deploy-shot.$name.ts,
//! routes/api.shot-run.$run.$file.ts and host/workspace-icons.ts (the
//! quarter-hour export to the session host).
//!
//! Every fetch is the host's ([`IconHost::get_all`], one call per round so
//! the host can ask in parallel, as Node does), and so is the hour-long
//! cache ([`IconHost::remembered`] / [`IconHost::remember`]); a miss is an
//! answer and is remembered too, for a minute. What is here is what Node decides: which
//! origins and paths to ask, which answer is an icon, what the routes send,
//! which workspace shows which project's icon and what the icon directory
//! holds afterwards.

use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::apps::{effective_hostname, reachable, App, Site};
use crate::builds::is_app_name;
use crate::js::is_space;

/// Paths tried after what the app's HTML declares, vector first.
pub const FALLBACK_PATHS: [&str; 6] = [
    "/icon.svg",
    "/favicon.svg",
    "/icon.png",
    "/apple-icon.png",
    "/apple-touch-icon.png",
    "/favicon.ico",
];

/// How long a resolved icon is kept.
pub const CACHE_TTL: Duration = Duration::from_secs(60 * 60);
/// How long a miss is remembered. Short: just after a restart nothing answers
/// yet, and an hour of that would hide every icon.
pub const MISS_TTL: Duration = Duration::from_secs(60);

/// How long an answer is remembered.
pub fn ttl(icon: &Option<Icon>) -> Duration {
    if icon.is_some() {
        CACHE_TTL
    } else {
        MISS_TTL
    }
}
/// Each fetch's timeout; a redirect is never followed (it is the gate).
pub const FETCH_TIMEOUT: Duration = Duration::from_secs(4);
/// The largest icon kept.
pub const MAX_PROBED_BYTES: usize = 100_000;

/// One fetched answer: what came back before any redirect was followed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fetched {
    pub status: u16,
    pub body: Vec<u8>,
}

/// A usable icon: the bytes and their sniffed type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Icon {
    pub body: Vec<u8>,
    pub content_type: &'static str,
}

/// The fetches and the cache.
pub trait IconHost {
    /// GET each URL with [`FETCH_TIMEOUT`] and no redirects followed; `None`
    /// for a request that failed or timed out. Answers in the order asked.
    fn get_all(&mut self, urls: &[String]) -> Vec<Option<Fetched>>;
    /// The cached answer under `key`, if it is younger than its [`ttl`];
    /// `Some(None)` is a remembered miss.
    fn remembered(&mut self, key: &str) -> Option<Option<Icon>>;
    fn remember(&mut self, key: &str, icon: Option<Icon>);
}

/// `sniff`: the real type of the bytes, or `None` when they are no image.
pub fn sniff(body: &[u8]) -> Option<&'static str> {
    if body.len() >= 8 {
        if body[..8] == [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a] {
            return Some("image/png");
        }
        if body[..3] == [0xff, 0xd8, 0xff] {
            return Some("image/jpeg");
        }
        if body.starts_with(b"GIF8") {
            return Some("image/gif");
        }
        if body.len() >= 12 && &body[..4] == b"RIFF" && &body[8..12] == b"WEBP" {
            return Some("image/webp");
        }
        if body[0] == 0 && body[1] == 0 && matches!(body[2], 1 | 2) && body[3] == 0 {
            return Some("image/x-icon");
        }
    }
    let head = String::from_utf8_lossy(&body[..body.len().min(512)]);
    let head = head.trim_start_matches(is_space);
    if head.starts_with("<svg") || (head.starts_with("<?xml") && find_word(head, "<svg", 0)) {
        return Some("image/svg+xml");
    }
    None
}

fn word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Case-insensitive ASCII match of `pat` at char index `i` of `s`.
fn at(s: &[char], i: usize, pat: &str) -> bool {
    let p: Vec<char> = pat.chars().collect();
    i + p.len() <= s.len()
        && s[i..i + p.len()]
            .iter()
            .zip(&p)
            .all(|(a, b)| a.eq_ignore_ascii_case(b))
}

/// `/<pat>\b/i.test(s)` for a `pat` that ends in a word character.
fn find_word(s: &str, pat: &str, from: usize) -> bool {
    let c: Vec<char> = s.chars().collect();
    let n = pat.chars().count();
    (from..c.len()).any(|i| at(&c, i, pat) && c.get(i + n).is_none_or(|&x| !word(x)))
}

/// After `name` at `i`: `\s*=\s*["']` then the maximal run of non-quotes,
/// which must end at a quote. The run's bounds, when it does.
fn attr_value(c: &[char], i: usize, name: &str) -> Option<(usize, usize)> {
    if !at(c, i, name) {
        return None;
    }
    let mut j = i + name.chars().count();
    while c.get(j).copied().is_some_and(is_space) {
        j += 1;
    }
    if c.get(j) != Some(&'=') {
        return None;
    }
    j += 1;
    while c.get(j).copied().is_some_and(is_space) {
        j += 1;
    }
    if !matches!(c.get(j), Some('"' | '\'')) {
        return None;
    }
    let start = j + 1;
    let mut end = start;
    while c.get(end).is_some_and(|x| !matches!(x, '"' | '\'')) {
        end += 1;
    }
    (end < c.len()).then_some((start, end))
}

/// `/rel\s*=\s*["'][^"']*\bicon\b[^"']*["']/i`.
fn rel_icon(tag: &[char]) -> bool {
    (0..tag.len()).any(|i| {
        attr_value(tag, i, "rel").is_some_and(|(s, e)| {
            (s..e).any(|k| {
                k + 4 <= e
                    && at(tag, k, "icon")
                    && !word(tag[k - 1])
                    && tag.get(k + 4).is_none_or(|&x| !word(x))
            })
        })
    })
}

/// `/href\s*=\s*["']([^"']+)["']/i.exec(tag)?.[1]`.
fn href(tag: &[char]) -> Option<String> {
    (0..tag.len()).find_map(|i| {
        attr_value(tag, i, "href")
            .filter(|(s, e)| e > s)
            .map(|(s, e)| tag[s..e].iter().collect())
    })
}

/// `declaredPaths`' reading of the page: every `<link>` whose `rel` names
/// `icon`, its same-origin `href`, in page order. `html` is the whole body;
/// only its first 60 000 UTF-16 units are read, as Node's `slice` does.
pub fn declared_paths(html: &str) -> Vec<String> {
    let mut units = 0;
    let c: Vec<char> = html
        .chars()
        .take_while(|ch| {
            units += ch.len_utf16();
            units <= 60_000
        })
        .collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < c.len() {
        let open = at(&c, i, "<link") && c.get(i + 5).is_none_or(|&x| !word(x));
        let close = open
            .then(|| (i + 5..c.len()).find(|&k| c[k] == '>'))
            .flatten();
        let Some(close) = close else {
            i += 1;
            continue;
        };
        let tag = &c[i..=close];
        if rel_icon(tag) {
            out.extend(href(tag).filter(|h| h.starts_with('/')));
        }
        i = close + 1;
    }
    out
}

/// `origins`: the container first, then the public host for an exposed app.
pub fn origins(name: &str, hostname: &str, exposed: bool) -> Vec<String> {
    let direct = format!("http://app-{name}:3000");
    if exposed {
        vec![direct, format!("https://{hostname}")]
    } else {
        vec![direct]
    }
}

/// `fetchIcon`'s verdict on one answer.
pub fn icon_of(answer: Option<&Fetched>) -> Option<Icon> {
    let a = answer.filter(|a| a.status == 200)?;
    let content_type = sniff(&a.body)?;
    (!a.body.is_empty() && a.body.len() <= MAX_PROBED_BYTES).then(|| Icon {
        body: a.body.clone(),
        content_type,
    })
}

/// `fromOrigin`: what the page declares, then the fallbacks, deduplicated,
/// all asked at once, the first icon in that order kept.
pub fn from_origin(host: &mut impl IconHost, origin: &str) -> Option<Icon> {
    let page = host.get_all(&[origin.to_owned()]).pop().flatten();
    let declared = page
        .filter(|p| (200..300).contains(&p.status))
        .map(|p| declared_paths(&String::from_utf8_lossy(&p.body)))
        .unwrap_or_default();
    let mut seen = BTreeSet::new();
    let urls: Vec<String> = declared
        .iter()
        .map(String::as_str)
        .chain(FALLBACK_PATHS)
        .filter(|p| seen.insert(p.to_string()))
        .map(|p| format!("{origin}{p}"))
        .collect();
    host.get_all(&urls).iter().find_map(|a| icon_of(a.as_ref()))
}

/// `appIcon`: the app's icon, or `None`; cached under its name.
pub fn app_icon(
    host: &mut impl IconHost,
    name: &str,
    hostname: &str,
    exposed: bool,
) -> Option<Icon> {
    if let Some(known) = host.remembered(name) {
        return known;
    }
    let icon = origins(name, hostname, exposed)
        .iter()
        .find_map(|o| from_origin(host, o));
    host.remember(name, icon.clone());
    icon
}

/// `siteIcon`: an off-box site's icon, its public origin only; the cache is
/// shared with app names, under the site's id.
pub fn site_icon(host: &mut impl IconHost, id: &str, public_host: &str) -> Option<Icon> {
    if let Some(known) = host.remembered(id) {
        return known;
    }
    let icon = from_origin(host, &format!("https://{public_host}"));
    host.remember(id, icon.clone());
    icon
}

// ── the routes ─────────────────────────────────────────────────────────

/// A route's answer: 404 with no body, or 200 with the bytes and headers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Served {
    pub status: u16,
    pub headers: Vec<(&'static str, String)>,
    pub body: Vec<u8>,
}

impl Served {
    pub fn miss() -> Self {
        Served {
            status: 404,
            headers: Vec::new(),
            body: Vec::new(),
        }
    }
}

/// What the icon route needs to look a name up.
pub trait IconRouteHost: IconHost {
    /// The registry's app of this name.
    fn app(&mut self, name: &str) -> Option<App>;
    fn site(&mut self) -> Site;
    /// An off-box site of this id: its public host.
    fn external_host(&mut self, id: &str) -> Option<String>;
}

/// `GET /api/app-icon/$name`: a registry app's icon, else an off-box site's.
pub fn app_icon_route(host: &mut impl IconRouteHost, name: &str) -> Served {
    let icon = if let Some(r) = host.app(name) {
        let site = host.site();
        let hostname = effective_hostname(&site, &r.name, r.hostname.as_deref());
        app_icon(host, &r.name, &hostname, reachable(&r))
    } else if let Some(public) = host.external_host(name) {
        site_icon(host, name, &public)
    } else {
        None
    };
    let Some(icon) = icon else {
        return Served::miss();
    };
    Served {
        status: 200,
        headers: vec![
            ("content-type", icon.content_type.to_owned()),
            ("cache-control", "public, max-age=3600".to_owned()),
            (
                "content-security-policy",
                "default-src 'none'; style-src 'unsafe-inline'; sandbox".to_owned(),
            ),
            ("x-content-type-options", "nosniff".to_owned()),
        ],
        body: icon.body,
    }
}

/// `RUN_ID`: `^[0-9]{8}-[0-9]{6}-[A-Za-z0-9._-]+$`.
pub fn is_run_id(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() > 16
        && b[..8].iter().all(u8::is_ascii_digit)
        && b[8] == b'-'
        && b[9..15].iter().all(u8::is_ascii_digit)
        && b[15] == b'-'
        && b[16..].iter().all(|&c| shot_char(c))
}

fn shot_char(c: u8) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-')
}

/// `SHOT_FILE`: `^[A-Za-z0-9._-]+\.png$`.
pub fn is_shot_file(s: &str) -> bool {
    s.strip_suffix(".png")
        .is_some_and(|stem| !stem.is_empty() && stem.bytes().all(shot_char))
}

/// The file `GET /api/deploy-shot/$name` serves, when the name is an app name.
pub fn deploy_shot_path(shotter_dir: &Path, name: &str) -> Option<PathBuf> {
    is_app_name(name).then(|| shotter_dir.join("deploys").join(format!("{name}.png")))
}

/// The file `GET /api/shot-run/$run/$file` serves, when both parts pass.
pub fn shot_run_path(shotter_dir: &Path, run: &str, file: &str) -> Option<PathBuf> {
    (is_run_id(run) && is_shot_file(file)).then(|| shotter_dir.join("runs").join(run).join(file))
}

/// Both screenshot routes: the file's bytes as a PNG, or 404 when the path
/// was refused or the file cannot be read. A deploy's shot is named by the
/// app and replaced in place (a year, immutable, as Node sends it); a run's
/// is kept a week.
pub fn serve_shot(path: Option<PathBuf>, deploy: bool) -> Served {
    let Some(body) = path.and_then(|p| fs::read(p).ok()) else {
        return Served::miss();
    };
    let cache = if deploy {
        "public, max-age=31536000, immutable"
    } else {
        "public, max-age=604800, immutable"
    };
    Served {
        status: 200,
        headers: vec![
            ("content-type", "image/png".to_owned()),
            ("cache-control", cache.to_owned()),
            ("x-content-type-options", "nosniff".to_owned()),
        ],
        body,
    }
}

// ── the workspace icon export ──────────────────────────────────────────

/// How often the export runs (half the workspace sync's 30 minutes).
pub const EXPORT_EVERY: Duration = Duration::from_secs(15 * 60);
/// The types santree renders.
pub const ICON_TYPES: [&str; 4] = ["image/png", "image/svg+xml", "image/x-icon", "image/webp"];
/// The largest icon handed to the session host.
pub const MAX_ICON_BYTES: usize = 64 * 1024;
const SUFFIX: &str = ".icon";
const TMP: &str = ".tmp";

/// One plain path component, as the session host's `workspaces.list` holds them.
pub fn plain_name(name: &str) -> bool {
    !(name.is_empty()
        || name == "."
        || name == ".."
        || name.starts_with('-')
        || name.contains('/')
        || name.contains('\0'))
}

/// `servable`: whether santree may be handed these bytes.
pub fn servable(icon: &Icon) -> bool {
    ICON_TYPES.contains(&icon.content_type)
        && !icon.body.is_empty()
        && icon.body.len() <= MAX_ICON_BYTES
}

/// One workspace as the session host's snapshot lists it.
#[derive(Debug, Clone)]
pub struct Workspace {
    pub name: String,
    pub remote: Option<String>,
}

/// A project the Apps page shows: its repo and its key (`app:<name>`,
/// `site:<id>`).
#[derive(Debug, Clone)]
pub struct Project {
    pub repo: String,
    pub key: String,
}

/// `iconPlan`: workspace name → project key, matching the remote against
/// the repos without regard to case. The last project of a repo wins, as
/// Node's `Map` built from the list does.
pub fn icon_plan(workspaces: &[Workspace], projects: &[Project]) -> Vec<(String, String)> {
    let by_repo: HashMap<String, &str> = projects
        .iter()
        .map(|p| (p.repo.to_lowercase(), p.key.as_str()))
        .collect();
    let mut out: Vec<(String, String)> = Vec::new();
    for w in workspaces {
        let Some(remote) = w.remote.as_deref() else {
            continue;
        };
        if !plain_name(&w.name) {
            continue;
        }
        if let Some(key) = by_repo.get(&remote.to_lowercase()) {
            match out.iter_mut().find(|(n, _)| *n == w.name) {
                Some(slot) => slot.1 = (*key).to_owned(),
                None => out.push((w.name.clone(), (*key).to_owned())),
            }
        }
    }
    out
}

/// What [`write_icons`] changed: names written and names removed (sorted;
/// Node's follow the directory's order).
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Written {
    pub written: Vec<String>,
    pub removed: Vec<String>,
}

/// `writeIcons`: make `dir` hold exactly these icons, each written through a
/// temp file only when its bytes differ, every other `.icon` (and a crash's
/// `.icon.tmp`) removed. Icons santree may not be handed are left out. A
/// workspace in `known` with no icon this time keeps the file it has: just after
/// a restart no site answers yet, which does not mean it has none.
pub fn write_icons(dir: &Path, icons: &[(String, Icon)], known: &[String]) -> io::Result<Written> {
    use std::os::unix::fs::OpenOptionsExt;
    fs::create_dir_all(dir)?;
    let mut out = Written::default();
    let mut keep: BTreeSet<String> = known.iter().map(|n| format!("{n}{SUFFIX}")).collect();
    for (name, icon) in icons {
        if !plain_name(name) || !servable(icon) {
            continue;
        }
        let file = format!("{name}{SUFFIX}");
        let path = dir.join(&file);
        keep.insert(file);
        if fs::read(&path).ok().as_deref() == Some(icon.body.as_slice()) {
            continue;
        }
        let tmp = dir.join(format!("{name}{SUFFIX}{TMP}"));
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o644)
            .open(&tmp)?;
        io::Write::write_all(&mut f, &icon.body)?;
        drop(f);
        fs::rename(&tmp, &path)?;
        out.written.push(name.clone());
    }
    for entry in fs::read_dir(dir)? {
        let file = entry?.file_name().to_string_lossy().into_owned();
        let stale = if file.ends_with(SUFFIX) {
            !keep.contains(&file)
        } else {
            file.ends_with(&format!("{SUFFIX}{TMP}"))
        };
        if !stale {
            continue;
        }
        match fs::remove_file(dir.join(&file)) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        if let Some(name) = file.strip_suffix(SUFFIX) {
            out.removed.push(name.to_owned());
        }
    }
    out.removed.sort();
    Ok(out)
}

/// An off-box site as the export reads it.
#[derive(Debug, Clone)]
pub struct ExternalSite {
    pub id: String,
    pub host: String,
    pub repo: Option<String>,
}

/// What one export reads.
pub trait ExportHost: IconHost {
    /// The session host's snapshot; `None` when it is missing or broken,
    /// which changes nothing on disk.
    fn workspaces(&mut self) -> Option<Vec<Workspace>>;
    fn apps(&mut self) -> Vec<App>;
    fn site(&mut self) -> Site;
    fn external(&mut self) -> Vec<ExternalSite>;
}

/// `exportOnce`: the workspaces, the projects, their icons, the files.
/// `Ok(None)` when the snapshot could not be read.
pub fn export_once(host: &mut impl ExportHost, dir: &Path) -> io::Result<Option<Written>> {
    let Some(workspaces) = host.workspaces() else {
        return Ok(None);
    };
    let site = host.site();
    let apps = host.apps();
    let external = host.external();
    let mut projects = Vec::new();
    for r in &apps {
        projects.push(Project {
            repo: format!("{}/{}", site.owner, r.name),
            key: format!("app:{}", r.name),
        });
    }
    for e in &external {
        if let Some(repo) = &e.repo {
            projects.push(Project {
                repo: repo.clone(),
                key: format!("site:{}", e.id),
            });
        }
    }
    let mut resolved = Vec::new();
    for (name, key) in icon_plan(&workspaces, &projects) {
        let icon = if let Some(app) = key.strip_prefix("app:") {
            apps.iter().find(|r| r.name == app).and_then(|r| {
                let hostname = effective_hostname(&site, &r.name, r.hostname.as_deref());
                app_icon(host, &r.name, &hostname, reachable(r))
            })
        } else {
            let id = key.strip_prefix("site:").unwrap_or_default();
            external
                .iter()
                .find(|e| e.id == id)
                .and_then(|e| site_icon(host, &e.id, &e.host))
        };
        if let Some(icon) = icon {
            resolved.push((name, icon));
        }
    }
    let known: Vec<String> = workspaces.into_iter().map(|w| w.name).collect();
    write_icons(dir, &resolved, &known).map(Some)
}
