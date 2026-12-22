//! The off-box list and its detail pages: what GitHub Pages and Vercel host
//! right now (app/src/core/offbox/{index,github-pages,vercel}.ts), behind
//! `offbox.get` and `registry.offbox_site`.
//!
//! Every request is the host's: `gh` is `ghApp` (the installation's token
//! chosen by the host, never seen here), `vercel` is one GET as the box's
//! Vercel token, which stays with the host too. This module only decides
//! which paths to ask and what the answers mean.
//!
//! Node asks in parallel; this asks one request at a time, in Node's source
//! order. The answers are the same except where Node's order is the order its
//! requests finished: the GitHub Pages statuses of several installations
//! (each installation's own lines keep their order here: needs-permission
//! first, then its failed repos, then its `ok`).
//!
//! JSON from the platforms is read as Node reads it: a property of `null` is
//! a TypeError, which Node's `settled` turns into that platform failing.
use crate::builds::iso;
use crate::github_app::{Installation, Snapshot, Threw};
use crate::js;
use crate::sweep::{describe_gh_failure, GhAnswer};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub type Done<T> = Result<T, Threw>;

pub const PAGES: &str = "GitHub Pages";
pub const VERCEL: &str = "Vercel";
/// `PLATFORMS`, in the order their sections render.
pub const PLATFORMS: [&str; 2] = [PAGES, VERCEL];
pub const TTL_MS: i64 = 5 * 60_000;
/// An empty list with a platform that did not answer is asked again this
/// soon: after a start the controller can ask before its reader is up.
const RETRY_MS: i64 = 30_000;
pub const VERCEL_API: &str = "https://api.vercel.com";
pub const NOT_LISTED: &str = "Neither GitHub Pages nor Vercel lists a site by that id.";

// ── the shapes (lib/external-apps.ts) ──────────────────────────────────────

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Deployed {
    pub at: String,
    pub sha: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalApp {
    pub id: String,
    pub name: String,
    pub host: String,
    pub platform: String,
    pub description: Option<String>,
    pub repo: Option<String>,
    pub state: String,
    pub deployed: Option<Deployed>,
    pub warnings: Vec<String>,
    pub dashboard_url: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProviderStatus {
    pub platform: String,
    pub account: Option<String>,
    pub state: String,
    pub detail: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Offbox {
    pub sites: Vec<ExternalApp>,
    pub status: Vec<ProviderStatus>,
    pub checked_at: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Source {
    pub branch: String,
    pub path: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Certificate {
    pub state: String,
    pub expires_at: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PagesDeploy {
    pub at: String,
    pub sha: Option<String>,
    pub state: String,
    pub url: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PagesDetail {
    pub build_type: Option<String>,
    pub source: Option<Source>,
    pub https_enforced: bool,
    pub certificate: Option<Certificate>,
    pub deploys: Vec<PagesDeploy>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VercelDomain {
    pub name: String,
    pub verified: bool,
    pub misconfigured: Option<bool>,
    pub redirect: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VercelDeploy {
    pub at: String,
    pub state: String,
    pub target: Option<String>,
    pub sha: Option<String>,
    pub message: Option<String>,
    pub url: Option<String>,
    pub inspector_url: Option<String>,
}

/// The counts are Vercel's own numbers, passed on as they came.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Visits {
    pub days: i64,
    pub pageviews: Value,
    pub visitors: Value,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Firewall {
    pub total: Value,
    pub blocking_ips: Value,
    pub challenging_ips: Value,
    pub by_action: serde_json::Map<String, Value>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VercelDetail {
    pub framework: Option<String>,
    pub domains: Vec<VercelDomain>,
    pub deploys: Vec<VercelDeploy>,
    pub analytics: Option<Vec<Visits>>,
    pub firewall: Option<Firewall>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "detail", rename_all = "camelCase")]
pub enum OffboxDetail {
    Pages(PagesDetail),
    Vercel(VercelDetail),
}

/// `offboxDetail`'s answer. `offbox.get` answers its `detail` alone, or null.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Found {
    pub site: ExternalApp,
    pub detail: Option<OffboxDetail>,
}

/// `getJsonResult`'s failure: the status, or why nothing answered.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Failure {
    pub status: Option<u16>,
    pub error: Option<String>,
}

pub type Got = Result<Value, Failure>;

pub trait OffboxHost {
    /// Live readers can issue the two independent discovery requests
    /// together. Recorded exchanges use their one ordered transcript.
    fn parallel_reader(&self) -> Option<Box<dyn OffboxHost + Send>> {
        None
    }
    fn now(&mut self) -> i64;
    /// `installationState`: the owner's installation file.
    fn owner_installation(&mut self) -> Snapshot;
    /// `otherInstallations(...).data`.
    fn other_installations(&mut self) -> Vec<Installation>;
    /// `ghApp(path)` as installation `as_`, the owner's when None.
    fn gh(&mut self, path: &str, as_: Option<i64>) -> GhAnswer;
    /// `listAppNames`; None when it failed.
    fn app_names(&mut self) -> Option<Vec<String>>;
    /// Whether a Vercel token is configured.
    fn vercel_configured(&mut self) -> bool;
    /// One GET of `VERCEL_API` + `path_and_query` as the token, through
    /// `getJsonResult`'s ladder.
    fn vercel(&mut self, path_and_query: &str) -> Got;
}

// ── reading JSON as Node does ──────────────────────────────────────────────

/// `v.k`: a TypeError on null or undefined, undefined on a primitive.
fn get<'a>(v: Option<&'a Value>, k: &str) -> Done<Option<&'a Value>> {
    match v {
        None | Some(Value::Null) => Err(Threw),
        Some(Value::Object(o)) => Ok(o.get(k)),
        Some(_) => Ok(None),
    }
}

/// `v?.k`.
fn oget<'a>(v: Option<&'a Value>, k: &str) -> Option<&'a Value> {
    match v {
        Some(Value::Object(o)) => o.get(k),
        _ => None,
    }
}

/// `v ?? x`'s test: null and undefined are absent.
fn present(v: Option<&Value>) -> Option<&Value> {
    v.filter(|v| !v.is_null())
}

/// `for (const x of v ?? [])`: an array's items; anything else not iterable
/// (a string would iterate its characters; no platform answers one here).
fn items(v: Option<&Value>) -> Done<Vec<&Value>> {
    match present(v) {
        None => Ok(Vec::new()),
        Some(Value::Array(a)) => Ok(a.iter().collect()),
        Some(_) => Err(Threw),
    }
}

/// `str`: a non-empty string, else null.
fn str_of(v: Option<&Value>) -> Option<String> {
    match v {
        Some(Value::String(s)) if !s.is_empty() => Some(s.clone()),
        _ => None,
    }
}

/// `num`: a finite number as it came, else 0.
fn num(v: Option<&Value>) -> Value {
    match v {
        Some(Value::Number(n)) if n.as_f64().is_some_and(f64::is_finite) => {
            Value::Number(n.clone())
        }
        _ => Value::from(0),
    }
}

/// `new Date(ms).toISOString()`: a time out of Date's range throws.
fn iso_of(ms: f64) -> Done<String> {
    if !ms.is_finite() || ms.abs() > 8.64e15 {
        return Err(Threw);
    }
    Ok(iso(ms.trunc() as i64))
}

/// The body of a GitHub answer, `null` read as none.
fn body(r: &GhAnswer) -> Option<&Value> {
    present(r.body.as_ref())
}

fn ok(r: &GhAnswer) -> bool {
    r.error.is_none() && r.status == 200
}

/// `URLSearchParams.toString()`.
fn form_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'*' | b'-' | b'.' | b'_' => {
                out.push(b as char)
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// `String.prototype.localeCompare` under ICU's root collation, for the
/// alphabet names here are spelt in: punctuation, then digits, then letters
/// without case; then lower case before upper. Other characters fall after
/// the letters by code point.
pub fn locale_compare(a: &str, b: &str) -> std::cmp::Ordering {
    const PUNCT: &str = "\t\n\u{b}\u{c}\r _-,;:!?.'\"()[]{}@*/\\&#%`^+<=>|~$";
    fn primary(c: char) -> u32 {
        if let Some(i) = PUNCT.find(c) {
            return i as u32;
        }
        if c.is_ascii_digit() {
            return 100 + c as u32 - '0' as u32;
        }
        if c.is_ascii_alphabetic() {
            return 200 + c.to_ascii_lowercase() as u32 - 'a' as u32;
        }
        1000 + c as u32
    }
    let key = |s: &str| s.chars().map(primary).collect::<Vec<_>>();
    key(a)
        .cmp(&key(b))
        .then_with(|| {
            let case = |s: &str| {
                s.chars()
                    .map(|c| c.is_ascii_uppercase())
                    .collect::<Vec<_>>()
            };
            case(a).cmp(&case(b))
        })
        .then_with(|| a.cmp(b))
}

/// `externalAppId`: `docs.example.org` → `docs-example-org`. Each run of
/// other characters is one dash, and one at either end goes.
pub fn external_app_id(host: &str) -> String {
    js::trim(host)
        .to_lowercase()
        .split(|c: char| !(c.is_ascii_lowercase() || c.is_ascii_digit()))
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join("-")
}

fn status(
    platform: &str,
    account: Option<String>,
    state: &str,
    detail: Option<&str>,
) -> ProviderStatus {
    ProviderStatus {
        platform: platform.into(),
        account,
        state: state.into(),
        detail: detail.map(str::to_owned),
    }
}

// ── GitHub Pages ───────────────────────────────────────────────────────────

/// `pagesState`.
pub fn pages_state(status: Option<&Value>) -> &'static str {
    match status.and_then(Value::as_str) {
        Some("built") => "live",
        Some("building") => "building",
        Some("errored") => "failed",
        _ => "unknown",
    }
}

const DAY_MS: f64 = 86_400_000.0;
const CERT_WARN_DAYS: f64 = 14.0;

/// `Date.parse` for the forms GitHub writes: RFC 3339, or a bare date (UTC).
fn date_parse(s: &str) -> Option<i64> {
    crate::deployments::parse_time(s).or_else(|| {
        chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d")
            .ok()
            .map(|d| {
                d.and_hms_opt(0, 0, 0)
                    .expect("midnight")
                    .and_utc()
                    .timestamp_millis()
            })
    })
}

/// `pagesWarnings`.
pub fn pages_warnings(site: &Value, now: i64) -> Vec<String> {
    let mut out = Vec::new();
    let cname = str_of(site.get("cname"));
    if cname.is_some() && site.get("https_enforced") != Some(&Value::Bool(true)) {
        out.push("HTTPS not enforced".into());
    }
    let cert = site.get("https_certificate").filter(|c| truthy(c));
    let state = str_of(oget(cert, "state"));
    if let (Some(_), Some(s)) = (cert, &state) {
        if s == "errored" || s == "bad_authz" || s == "dns_changed" {
            out.push(format!("certificate {}", s.replacen('_', " ", 1)));
        }
    }
    if let Some(expires) = str_of(oget(cert, "expires_at")).and_then(|s| date_parse(&s)) {
        let days = ((expires - now) as f64 / DAY_MS).floor();
        if days < 0.0 {
            out.push("certificate expired".into());
        } else if days < CERT_WARN_DAYS {
            out.push(format!("certificate expires in {} d", js::number(days)));
        }
    }
    out
}

/// `new URL(u).host`, for the https URLs GitHub writes.
fn url_host(u: &str) -> Option<String> {
    let (scheme, rest) = u.split_once("://")?;
    if scheme.is_empty()
        || !scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
    {
        return None;
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    if host.is_empty() {
        return None;
    }
    let host = host.to_lowercase();
    let default = match scheme.to_lowercase().as_str() {
        "https" => Some(":443"),
        "http" => Some(":80"),
        _ => None,
    };
    Some(match default {
        Some(d) if host.ends_with(d) => host[..host.len() - d.len()].to_owned(),
        _ => host,
    })
}

/// A repository as `listInstallationRepos` reads it, the fields read here.
#[derive(Clone, Debug, PartialEq)]
pub struct PagesRepo {
    pub name: String,
    pub full_name: String,
    pub description: Option<String>,
    pub archived: bool,
    pub has_pages: bool,
}

/// `pagesRow`.
pub fn pages_row(
    repo: &PagesRepo,
    site: &Value,
    deployed: Option<Deployed>,
    published: Option<&str>,
    now: i64,
) -> Option<ExternalApp> {
    let host = str_of(site.get("cname"))
        .map(|c| c.to_lowercase())
        .or_else(|| str_of(site.get("html_url")).and_then(|u| url_host(&u)))?;
    let state = match present(site.get("status")) {
        None => published.unwrap_or("unknown"),
        s => pages_state(s),
    };
    Some(ExternalApp {
        id: external_app_id(&host),
        name: repo.name.clone(),
        host,
        platform: PAGES.into(),
        description: repo.description.clone(),
        repo: Some(repo.full_name.clone()),
        state: state.into(),
        deployed,
        warnings: pages_warnings(site, now),
        dashboard_url: format!("https://github.com/{}/settings/pages", repo.full_name),
    })
}

/// `deploymentState`.
pub fn deployment_state(state: Option<&Value>) -> &'static str {
    match state.and_then(Value::as_str) {
        Some("success") => "live",
        Some("in_progress" | "queued" | "pending") => "building",
        Some("failure" | "error") => "failed",
        _ => "unknown",
    }
}

struct Inst {
    as_: Option<i64>,
    account: String,
    missing: Vec<String>,
}

fn installations(host: &mut dyn OffboxHost) -> (Vec<Inst>, Vec<ProviderStatus>) {
    let owner = host.owner_installation();
    let others = host.other_installations();
    let mut list = Vec::new();
    let mut st = Vec::new();
    let o = &owner.data;
    let login = o.account.as_ref().map(|a| a.login.clone());
    if owner.available && o.state == "ok" {
        list.push(Inst {
            as_: None,
            account: login.unwrap_or_else(|| "owner".into()),
            missing: o.missing_permissions.clone(),
        });
    } else {
        st.push(status(
            PAGES,
            login,
            if o.state == "not-installed" {
                "not-configured"
            } else {
                "error"
            },
            Some(
                o.reason
                    .as_deref()
                    .unwrap_or("the GitHub App has no usable installation token"),
            ),
        ));
    }
    for i in &others {
        let account = i
            .account
            .as_ref()
            .map(|a| a.login.clone())
            .unwrap_or_else(|| {
                i.installation_id
                    .map_or_else(|| "null".into(), |id| id.to_string())
            });
        match (i.state.as_str(), i.installation_id) {
            ("ok", Some(id)) => list.push(Inst {
                as_: Some(id),
                account,
                missing: i.missing_permissions.clone(),
            }),
            ("untrusted", _) => st.push(status(
                PAGES,
                Some(account),
                "needs-permission",
                Some("installed the App but is not trusted yet"),
            )),
            _ => st.push(status(
                PAGES,
                Some(account),
                "error",
                Some(
                    i.reason
                        .as_deref()
                        .unwrap_or("no usable token for this installation"),
                ),
            )),
        }
    }
    (list, st)
}

const REPO_PAGE: usize = 100;
const REPO_PAGES: usize = 10;

/// `listInstallationRepos(ctx, as)`: every repository, by name.
pub fn installation_repos(
    host: &mut dyn OffboxHost,
    as_: Option<i64>,
) -> Result<Vec<PagesRepo>, String> {
    let mut repos = Vec::new();
    let mut total = 0.0;
    for page in 1..=REPO_PAGES {
        let r = host.gh(
            &format!("/installation/repositories?per_page={REPO_PAGE}&page={page}"),
            as_,
        );
        let Some(b) = body(&r).filter(|_| ok(&r)) else {
            return Err(describe_gh_failure(&r));
        };
        let list: Vec<&Value> = b
            .get("repositories")
            .and_then(Value::as_array)
            .map(|a| a.iter().collect())
            .unwrap_or_default();
        if let Some(t) = b.get("total_count").and_then(Value::as_f64) {
            total = t;
        }
        for raw in &list {
            let Some(o) = raw.as_object() else { continue };
            let s = |k: &str| o.get(k).and_then(Value::as_str);
            if !o.get("id").is_some_and(Value::is_number)
                || s("name").is_none()
                || s("full_name").is_none()
                || s("default_branch").is_none()
                || s("html_url").is_none()
            {
                continue;
            }
            repos.push(PagesRepo {
                name: s("name").unwrap().to_owned(),
                full_name: s("full_name").unwrap().to_owned(),
                description: str_of(o.get("description")),
                archived: o.get("archived") == Some(&Value::Bool(true)),
                has_pages: o.get("has_pages") == Some(&Value::Bool(true)),
            });
        }
        if list.len() < REPO_PAGE || repos.len() as f64 >= total {
            break;
        }
    }
    repos.sort_by(|a, b| locale_compare(&a.name, &b.name));
    Ok(repos)
}

/// `lastPublish`: the last publish and how it went.
fn last_publish(
    host: &mut dyn OffboxHost,
    full_name: &str,
    build_type: Option<&Value>,
    as_: Option<i64>,
) -> Done<(Option<Deployed>, Option<&'static str>)> {
    if build_type.and_then(Value::as_str) == Some("workflow") {
        let r = host.gh(
            &format!("/repos/{full_name}/deployments?environment=github-pages&per_page=1"),
            as_,
        );
        let d = body(&r)
            .filter(|_| ok(&r))
            .and_then(Value::as_array)
            .and_then(|a| a.first());
        let at = str_of(oget(d, "created_at"));
        let id = oget(d, "id").and_then(Value::as_f64);
        let (Some(at), Some(id)) = (at, id) else {
            return Ok((None, None));
        };
        let s = host.gh(
            &format!(
                "/repos/{full_name}/deployments/{}/statuses?per_page=1",
                js::number(id)
            ),
            as_,
        );
        let latest = body(&s)
            .filter(|_| ok(&s))
            .and_then(Value::as_array)
            .and_then(|a| a.first());
        let state = match latest {
            None => None,
            Some(l) => Some(deployment_state(get(Some(l), "state")?)),
        };
        return Ok((
            Some(Deployed {
                at,
                sha: str_of(oget(d, "sha")),
            }),
            state,
        ));
    }
    let r = host.gh(&format!("/repos/{full_name}/pages/builds/latest"), as_);
    let b = body(&r);
    let at = if r.error.is_none() && r.status == 200 {
        str_of(oget(b, "created_at"))
    } else {
        None
    };
    Ok(match at {
        None => (None, None),
        Some(at) => (
            Some(Deployed {
                at,
                sha: str_of(oget(b, "commit")),
            }),
            Some(pages_state(oget(b, "status"))),
        ),
    })
}

/// `SLUG`: `^[\w.-]+\/[\w.-]+$`.
pub fn is_slug(s: &str) -> bool {
    let part = |p: &str| {
        !p.is_empty()
            && p.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.' || b == b'-')
    };
    s.split_once('/').is_some_and(|(a, b)| part(a) && part(b))
}

// Independent requests may finish in any order. Merge in input order so
// duplicate sites, platform status and fallbacks keep their precedence.
// The live host also caps combined access at the reader socket.
fn batch<T: Sync, R: Send>(
    host: &mut dyn OffboxHost,
    items: &[T],
    f: impl Fn(&mut dyn OffboxHost, &T) -> R + Sync,
) -> Vec<R> {
    let mut results = Vec::with_capacity(items.len());
    for group in items.chunks(4) {
        std::thread::scope(|scope| {
            let mut work = Vec::new();
            let f = &f;
            for item in group {
                if let Some(mut reader) = host.parallel_reader() {
                    work.push(scope.spawn(move || f(reader.as_mut(), item)));
                } else {
                    // Single-reader fixtures have no concurrent handles.
                    results.push(f(host, item));
                }
            }
            results.extend(
                work.into_iter()
                    .map(|worker| worker.join().expect("provider task")),
            );
        });
    }
    results
}

type Found2 = (Vec<ExternalApp>, Vec<ProviderStatus>);

/// `discoverPages`.
pub fn discover_pages(host: &mut dyn OffboxHost) -> Done<Found2> {
    let (list, mut st) = installations(host);
    let mut sites = Vec::new();
    // What Node pushes before its first await: the installations missing
    // `pages: read`, in order.
    for inst in list
        .iter()
        .filter(|i| i.missing.iter().any(|m| m == "pages"))
    {
        st.push(status(
            PAGES,
            Some(inst.account.clone()),
            "needs-permission",
            Some("Pages: read is not accepted on this installation yet"),
        ));
    }
    let now = host.now();
    let enabled: Vec<_> = list
        .iter()
        .filter(|i| !i.missing.iter().any(|m| m == "pages"))
        .collect();
    let listings = batch(host, &enabled, |reader, inst| {
        installation_repos(reader, inst.as_)
    });
    let mut tasks = Vec::new();
    let mut counts = Vec::new();
    for (inst, listing) in enabled.iter().zip(listings) {
        let before = tasks.len();
        match listing {
            Ok(repos) => {
                tasks.extend(
                    repos
                        .into_iter()
                        .filter(|r| r.has_pages && !r.archived && is_slug(&r.full_name))
                        .map(|repo| (inst.as_, repo)),
                );
                counts.push(Ok(tasks.len() - before));
            }
            Err(reason) => counts.push(Err(reason)),
        }
    }
    let mut answers = batch(host, &tasks, |host, (installation, repo)| {
        let r = host.gh(&format!("/repos/{}/pages", repo.full_name), *installation);
        let Some(site) = body(&r).filter(|_| ok(&r)).cloned() else {
            let reason = (r.error.is_some() || r.status != 404)
                .then(|| format!("{}: {}", repo.full_name, describe_gh_failure(&r)));
            return Ok((None, reason));
        };
        let (deployed, published) = last_publish(
            host,
            &repo.full_name,
            get(Some(&site), "build_type")?,
            *installation,
        )?;
        Ok((pages_row(repo, &site, deployed, published, now), None))
    })
    .into_iter();
    for (inst, result) in enabled.iter().zip(counts) {
        let count = match result {
            Ok(count) => count,
            Err(reason) => {
                st.push(status(
                    PAGES,
                    Some(inst.account.clone()),
                    "error",
                    Some(&reason),
                ));
                continue;
            }
        };
        for answer in answers.by_ref().take(count) {
            let (row, reason) = answer?;
            if let Some(reason) = reason {
                st.push(status(
                    PAGES,
                    Some(inst.account.clone()),
                    "error",
                    Some(&reason),
                ));
            }
            sites.extend(row);
        }
        st.push(status(PAGES, Some(inst.account.clone()), "ok", None));
    }
    Ok((sites, st))
}

/// The detail page's read of one Pages site (`pagesDetail`).
pub fn pages_detail(host: &mut dyn OffboxHost, full_name: &str) -> Done<Option<PagesDetail>> {
    if !is_slug(full_name) {
        return Ok(None);
    }
    let (list, _) = installations(host);
    let owner = full_name.split('/').next().unwrap_or("").to_lowercase();
    let Some(as_) = list
        .iter()
        .find(|i| i.account.to_lowercase() == owner)
        .map(|i| i.as_)
    else {
        return Ok(None);
    };
    let r = host.gh(&format!("/repos/{full_name}/pages"), as_);
    let Some(site) = body(&r).filter(|_| ok(&r)).cloned() else {
        return Ok(None);
    };
    let build_type = match get(Some(&site), "build_type")?.and_then(Value::as_str) {
        Some(t @ ("legacy" | "workflow")) => Some(t.to_owned()),
        _ => None,
    };
    let source = present(get(Some(&site), "source")?);
    let branch = str_of(oget(source, "branch"));
    let mut deploys = Vec::new();
    if build_type.as_deref() == Some("workflow") {
        let d = host.gh(
            &format!("/repos/{full_name}/deployments?environment=github-pages&per_page=8"),
            as_,
        );
        if let Some(list) = body(&d).filter(|_| ok(&d)).and_then(Value::as_array) {
            for x in list {
                let Some(at) = str_of(get(Some(x), "created_at")?) else {
                    continue;
                };
                deploys.push(PagesDeploy {
                    at,
                    sha: str_of(get(Some(x), "sha")?),
                    state: "deployed".into(),
                    url: None,
                });
            }
        }
    } else {
        let b = host.gh(&format!("/repos/{full_name}/pages/builds?per_page=8"), as_);
        if let Some(list) = body(&b).filter(|_| ok(&b)).and_then(Value::as_array) {
            for x in list {
                let Some(at) = str_of(get(Some(x), "created_at")?) else {
                    continue;
                };
                deploys.push(PagesDeploy {
                    at,
                    sha: str_of(get(Some(x), "commit")?),
                    state: str_of(get(Some(x), "status")?).unwrap_or_else(|| "unknown".into()),
                    url: None,
                });
            }
        }
    }
    let cert = get(Some(&site), "https_certificate")?.filter(|c| truthy(c));
    let certificate = str_of(oget(cert, "state")).map(|state| Certificate {
        state,
        expires_at: str_of(oget(cert, "expires_at")),
    });
    Ok(Some(PagesDetail {
        build_type,
        source: branch.map(|branch| Source {
            branch,
            path: str_of(oget(source, "path")).unwrap_or_else(|| "/".into()),
        }),
        https_enforced: get(Some(&site), "https_enforced")? == Some(&Value::Bool(true)),
        certificate,
        deploys,
    }))
}

/// JS truthiness.
fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0 && !f.is_nan()),
        Value::String(s) => !s.is_empty(),
        _ => true,
    }
}

// ── Vercel ─────────────────────────────────────────────────────────────────

/// A scope the token reaches: the personal account (team_id None) or a team.
#[derive(Clone, Debug, PartialEq)]
pub struct Scope {
    pub team_id: Option<String>,
    pub slug: String,
    pub name: String,
}

/// `vercel(ctx, path, scope, query)`: the query in its order, then `teamId`.
fn vercel(
    host: &mut dyn OffboxHost,
    path: &str,
    scope: Option<&Scope>,
    query: &[(&str, String)],
) -> Got {
    if !host.vercel_configured() {
        return Err(Failure {
            status: None,
            error: Some("not-configured".into()),
        });
    }
    let mut params: Vec<(String, String)> = query
        .iter()
        .map(|(k, v)| ((*k).to_owned(), v.clone()))
        .collect();
    if let Some(team) = scope
        .and_then(|s| s.team_id.as_ref())
        .filter(|t| !t.is_empty())
    {
        match params.iter_mut().find(|(k, _)| k == "teamId") {
            Some(p) => p.1 = team.clone(),
            None => params.push(("teamId".into(), team.clone())),
        }
    }
    let qs = params
        .iter()
        .map(|(k, v)| format!("{}={}", form_encode(k), form_encode(v)))
        .collect::<Vec<_>>()
        .join("&");
    host.vercel(&if qs.is_empty() {
        path.to_owned()
    } else {
        format!("{path}?{qs}")
    })
}

/// `describeVercelFailure`.
pub fn describe_vercel_failure(f: &Failure) -> String {
    if f.error.as_deref() == Some("not-configured") {
        return "no Vercel token is configured".into();
    }
    match f.status {
        None => "Vercel did not answer".into(),
        Some(401) => "Vercel does not recognise the token (expired or revoked?)".into(),
        Some(403) => "the token is not allowed to read this".into(),
        Some(429) => "Vercel\u{2019}s rate limit is spent; it is asked again shortly".into(),
        Some(s) => format!("Vercel answered {s}"),
    }
}

/// `vercelScopes`: who the token is and which scopes it reaches.
pub fn vercel_scopes(host: &mut dyn OffboxHost) -> Done<Result<(String, Vec<Scope>), String>> {
    let user = vercel(host, "/v2/user", None, &[]);
    let teams = vercel(host, "/v2/teams", None, &[("limit", "50".into())]);
    let mut scopes = Vec::new();
    if let Ok(t) = &teams {
        for team in items(get(Some(t), "teams")?)? {
            let id = str_of(get(Some(team), "id")?);
            let slug = str_of(get(Some(team), "slug")?);
            if let (Some(id), Some(slug)) = (id, slug) {
                let name = str_of(get(Some(team), "name")?).unwrap_or_else(|| slug.clone());
                scopes.push(Scope {
                    team_id: Some(id),
                    slug,
                    name,
                });
            }
        }
    }
    let username = match &user {
        Ok(u) => str_of(oget(get(Some(u), "user")?, "username")),
        Err(_) => None,
    };
    if let Some(u) = username {
        scopes.push(Scope {
            team_id: None,
            slug: u.clone(),
            name: u.clone(),
        });
        return Ok(Ok((u, scopes)));
    }
    if !scopes.is_empty() {
        let first = scopes[0].slug.clone();
        return Ok(Ok((first, scopes)));
    }
    if let Err(probe) = vercel(host, "/v10/projects", None, &[("limit", "1".into())]) {
        let reason = match &user {
            Ok(_) => &probe,
            Err(f) => f,
        };
        return Ok(Err(describe_vercel_failure(reason)));
    }
    Ok(Ok((
        "scoped token".into(),
        vec![Scope {
            team_id: None,
            slug: "scoped".into(),
            name: "scoped token".into(),
        }],
    )))
}

/// `vercelState`.
pub fn vercel_state(ready: Option<&Value>) -> &'static str {
    match ready.and_then(Value::as_str) {
        Some("READY") => "live",
        Some("BUILDING" | "QUEUED" | "INITIALIZING") => "building",
        Some("ERROR" | "CANCELED") => "failed",
        _ => "unknown",
    }
}

/// `productionDomains`: custom ones first, `*.vercel.app` last.
pub fn production_domains(p: &Value) -> Done<Vec<String>> {
    let production = oget(present(oget(Some(p), "targets")), "production");
    let mut all: Vec<Option<String>> = match present(oget(production, "alias")) {
        Some(Value::Array(a)) => a.iter().map(|d| str_of(Some(d))).collect(),
        _ => Vec::new(),
    };
    for a in items(get(Some(p), "alias")?)? {
        let target = get(Some(a), "target")?;
        if target.and_then(Value::as_str) == Some("PRODUCTION") || target.is_none() {
            all.push(str_of(get(Some(a), "domain")?));
        }
    }
    let mut unique: Vec<String> = Vec::new();
    for d in all.into_iter().flatten().map(|d| d.to_lowercase()) {
        if !unique.contains(&d) {
            unique.push(d);
        }
    }
    let (app, custom): (Vec<String>, Vec<String>) =
        unique.into_iter().partition(|d| d.ends_with(".vercel.app"));
    Ok(custom.into_iter().chain(app).collect())
}

/// `projectRepo`.
pub fn project_repo(p: &Value) -> Option<String> {
    let link = present(oget(Some(p), "link"));
    if oget(link, "type").and_then(Value::as_str) != Some("github") {
        return None;
    }
    Some(format!(
        "{}/{}",
        str_of(oget(link, "org"))?,
        str_of(oget(link, "repo"))?
    ))
}

/// `vercelRow`: one project as a row; None when it is not shaped like one.
pub fn vercel_row(p: &Value, scope: &Scope, warnings: Vec<String>) -> Done<Option<ExternalApp>> {
    let Some(name) = str_of(get(Some(p), "name")?) else {
        return Ok(None);
    };
    if str_of(get(Some(p), "id")?).is_none() {
        return Ok(None);
    }
    let host = production_domains(p)?
        .into_iter()
        .next()
        .unwrap_or_else(|| format!("{name}.vercel.app"));
    let prod = present(oget(present(get(Some(p), "targets")?), "production"));
    let created = oget(prod, "createdAt").and_then(Value::as_f64);
    let paused = get(Some(p), "paused")? == Some(&Value::Bool(true));
    let deployed = match created {
        None => None,
        Some(ms) => Some(Deployed {
            at: iso_of(ms)?,
            sha: str_of(oget(present(oget(prod, "meta")), "githubCommitSha")),
        }),
    };
    Ok(Some(ExternalApp {
        id: external_app_id(&host),
        name: name.clone(),
        host,
        platform: VERCEL.into(),
        description: None,
        repo: project_repo(p),
        state: if paused {
            "unknown".into()
        } else {
            vercel_state(oget(prod, "readyState")).into()
        },
        deployed,
        warnings: if paused {
            std::iter::once("paused".to_owned())
                .chain(warnings)
                .collect()
        } else {
            warnings
        },
        dashboard_url: if scope.slug.is_empty() {
            "https://vercel.com/dashboard".into()
        } else {
            format!("https://vercel.com/{}/{name}", scope.slug)
        },
    }))
}

/// `domainWarnings`: custom production domains not verified or misconfigured.
fn domain_warnings(host: &mut dyn OffboxHost, p: &Value, scope: &Scope) -> Done<Vec<String>> {
    let Some(id) = str_of(get(Some(p), "id")?) else {
        return Ok(Vec::new());
    };
    let Ok(r) = vercel(
        host,
        &format!("/v9/projects/{id}/domains"),
        Some(scope),
        &[],
    ) else {
        return Ok(Vec::new());
    };
    let mut custom = Vec::new();
    for d in items(get(Some(&r), "domains")?)? {
        let n = str_of(get(Some(d), "name")?);
        if n.as_ref().is_some_and(|n| !n.ends_with(".vercel.app"))
            && str_of(get(Some(d), "redirect")?).is_none()
        {
            custom.push((
                n.unwrap_or_default(),
                get(Some(d), "verified")? == Some(&Value::Bool(false)),
            ));
        }
    }
    let mut out = Vec::new();
    for (n, _) in custom.iter().filter(|(_, unverified)| *unverified) {
        out.push(format!("{n} not verified"));
    }
    for (n, _) in &custom {
        let c = vercel(
            host,
            &format!("/v6/domains/{}/config", js::encode_uri_component(n)),
            Some(scope),
            &[],
        );
        if let Ok(c) = c {
            if get(Some(&c), "misconfigured")? == Some(&Value::Bool(true)) {
                out.push(format!("{n} misconfigured"));
            }
        }
    }
    js::sort_utf16(&mut out);
    Ok(out)
}

const VERCEL_PAGE: &str = "100";
const VERCEL_PAGES: usize = 5;

fn projects_in(host: &mut dyn OffboxHost, scope: &Scope) -> Done<Result<Vec<Value>, Failure>> {
    let mut out = Vec::new();
    let mut from: Option<String> = None;
    for _ in 0..VERCEL_PAGES {
        let mut q = vec![("limit", VERCEL_PAGE.to_owned())];
        if let Some(f) = &from {
            q.push(("from", f.clone()));
        }
        let v = match vercel(host, "/v10/projects", Some(scope), &q) {
            Ok(v) => v,
            Err(f) => return Ok(Err(f)),
        };
        out.extend(items(get(Some(&v), "projects")?)?.into_iter().cloned());
        let next = oget(present(get(Some(&v), "pagination")?), "next");
        match present(next) {
            None => break,
            Some(n) => from = Some(js::string_of(n)),
        }
    }
    Ok(Ok(out))
}

/// `scopedSlug`: the team behind a scoped token's projects.
fn scoped_slug(host: &mut dyn OffboxHost, p: Option<&Value>) -> Done<Scope> {
    let fallback = Scope {
        team_id: None,
        slug: String::new(),
        name: "scoped token".into(),
    };
    let Some(account) = str_of(oget(p, "accountId")) else {
        return Ok(fallback);
    };
    let Ok(r) = vercel(host, &format!("/v2/teams/{account}"), None, &[]) else {
        return Ok(fallback);
    };
    let Some(slug) = str_of(get(Some(&r), "slug")?) else {
        return Ok(fallback);
    };
    let name = str_of(get(Some(&r), "name")?).unwrap_or_else(|| slug.clone());
    Ok(Scope {
        team_id: None,
        slug,
        name,
    })
}

/// `discoverVercel`: every project the token can see, one status per scope.
pub fn discover_vercel(host: &mut dyn OffboxHost) -> Done<Found2> {
    if !host.vercel_configured() {
        return Ok((
            Vec::new(),
            vec![status(VERCEL, None, "not-configured", Some("no token yet"))],
        ));
    }
    let scopes = match vercel_scopes(host)? {
        Ok((_, s)) => s,
        Err(reason) => {
            return Ok((
                Vec::new(),
                vec![status(VERCEL, None, "error", Some(&reason))],
            ))
        }
    };
    let answered = batch(host, &scopes, projects_in)
        .into_iter()
        .collect::<Done<Vec<_>>>()?;
    let mut seen: Vec<String> = Vec::new();
    let mut sites = Vec::new();
    let mut st = Vec::new();
    for (s, r) in scopes.iter().zip(answered) {
        let projects = match r {
            Ok(p) => p,
            Err(f) => {
                if s.team_id.is_none() && f.status == Some(403) && scopes.len() > 1 {
                    continue;
                }
                st.push(status(
                    VERCEL,
                    Some(s.slug.clone()),
                    "error",
                    Some(&describe_vercel_failure(&f)),
                ));
                continue;
            }
        };
        let mut fresh = Vec::new();
        for p in &projects {
            let Some(id) = str_of(get(Some(p), "id")?) else {
                continue;
            };
            if seen.contains(&id) {
                continue;
            }
            seen.push(id);
            fresh.push(p);
        }
        let named = if s.slug == "scoped" {
            scoped_slug(host, fresh.first().copied())?
        } else {
            s.clone()
        };
        let checks = batch(host, &fresh, |reader, p| domain_warnings(reader, p, s));
        for (p, check) in fresh.into_iter().zip(checks) {
            let warnings = check?;
            if let Some(row) = vercel_row(p, &named, warnings)? {
                sites.push(row);
            }
        }
        st.push(status(VERCEL, Some(s.slug.clone()), "ok", None));
    }
    Ok((sites, st))
}

/// `vercelDetail`: one project's publishes, domains, traffic and firewall.
pub fn vercel_detail(
    host: &mut dyn OffboxHost,
    project: &str,
    now: i64,
) -> Done<Option<VercelDetail>> {
    let Ok((_, scopes)) = vercel_scopes(host)? else {
        return Ok(None);
    };
    let mut found = None;
    for scope in scopes {
        let path = format!("/v9/projects/{}", js::encode_uri_component(project));
        if let Ok(p) = vercel(host, &path, Some(&scope), &[]) {
            found = Some((p, scope));
            break;
        }
    }
    let Some((p, scope)) = found else {
        return Ok(None);
    };
    let id = str_of(get(Some(&p), "id")?).unwrap_or_else(|| project.to_owned());
    let web = present(get(Some(&p), "webAnalytics")?);
    let enabled = oget(web, "enabledAt");
    let analytics_on = str_of(enabled).is_some() || enabled.is_some_and(Value::is_number);
    let deps = vercel(
        host,
        "/v6/deployments",
        Some(&scope),
        &[("projectId", id.clone()), ("limit", "10".into())],
    );
    let doms = vercel(
        host,
        &format!("/v9/projects/{id}/domains"),
        Some(&scope),
        &[],
    );
    let fw = vercel(
        host,
        "/v1/security/firewall/events/summary",
        Some(&scope),
        &[
            ("projectId", id.clone()),
            ("startTimestamp", (now - 86_400_000).to_string()),
            ("endTimestamp", now.to_string()),
        ],
    );
    let mut visits = Vec::new();
    for days in [7_i64, 30] {
        visits.push(analytics_on.then(|| {
            vercel(
                host,
                "/v1/query/web-analytics/visits/count",
                Some(&scope),
                &[
                    ("projectId", id.clone()),
                    ("since", (now - days * 86_400_000).to_string()),
                    ("until", now.to_string()),
                ],
            )
        }));
    }
    let mut domains = Vec::new();
    if let Ok(d) = &doms {
        for d in items(get(Some(d), "domains")?)? {
            let Some(name) = str_of(get(Some(d), "name")?) else {
                continue;
            };
            let redirect = str_of(get(Some(d), "redirect")?);
            let mut misconfigured = None;
            if !name.ends_with(".vercel.app") && redirect.is_none() {
                let c = vercel(
                    host,
                    &format!("/v6/domains/{}/config", js::encode_uri_component(&name)),
                    Some(&scope),
                    &[],
                );
                misconfigured = match c {
                    Ok(c) => Some(get(Some(&c), "misconfigured")? == Some(&Value::Bool(true))),
                    Err(_) => None,
                };
            }
            domains.push(VercelDomain {
                name,
                verified: get(Some(d), "verified")? != Some(&Value::Bool(false)),
                misconfigured,
                redirect,
            });
        }
    }
    let mut analytics = Vec::new();
    for (days, r) in [7_i64, 30].into_iter().zip(visits) {
        if let Some(Ok(v)) = r {
            let data = present(get(Some(&v), "data")?);
            analytics.push(Visits {
                days,
                pageviews: num(oget(data, "pageviews")),
                visitors: num(oget(data, "visitors")),
            });
        }
    }
    let firewall = match &fw {
        Ok(f) => {
            let mut by_action = serde_json::Map::new();
            match present(get(Some(f), "byAction")?) {
                Some(Value::Object(o)) => {
                    for (k, v) in o {
                        by_action.insert(k.clone(), num(Some(v)));
                    }
                }
                Some(Value::Array(a)) => {
                    for (i, v) in a.iter().enumerate() {
                        by_action.insert(i.to_string(), num(Some(v)));
                    }
                }
                _ => {}
            }
            Some(Firewall {
                total: num(get(Some(f), "total")?),
                blocking_ips: num(get(Some(f), "blockingIps")?),
                challenging_ips: num(get(Some(f), "challengingIps")?),
                by_action,
            })
        }
        Err(_) => None,
    };
    let mut deploys = Vec::new();
    if let Ok(d) = &deps {
        for d in items(get(Some(d), "deployments")?)? {
            let created = num(get(Some(d), "created")?).as_f64().unwrap_or(0.0);
            let meta = present(get(Some(d), "meta")?);
            let url = str_of(get(Some(d), "url")?);
            deploys.push(VercelDeploy {
                at: iso_of(created)?,
                state: str_of(get(Some(d), "readyState")?)
                    .or(str_of(get(Some(d), "state")?))
                    .unwrap_or_else(|| "UNKNOWN".into()),
                target: str_of(get(Some(d), "target")?),
                sha: str_of(oget(meta, "githubCommitSha")),
                message: str_of(oget(meta, "githubCommitMessage")),
                url: url.map(|u| format!("https://{u}")),
                inspector_url: str_of(get(Some(d), "inspectorUrl")?),
            });
        }
    }
    Ok(Some(VercelDetail {
        framework: str_of(get(Some(&p), "framework")?),
        domains,
        deploys,
        analytics: (!analytics.is_empty()).then_some(analytics),
        firewall,
    }))
}

// ── the merged list ────────────────────────────────────────────────────────

/// `settled`: a platform that threw reads as that platform failing.
fn settled(platform: &str, r: Done<Found2>) -> Found2 {
    r.unwrap_or_else(|Threw| {
        (
            Vec::new(),
            vec![status(
                platform,
                None,
                "error",
                Some("the check failed; it is asked again within five minutes"),
            )],
        )
    })
}

fn order(platform: &str) -> usize {
    PLATFORMS
        .iter()
        .position(|p| *p == platform)
        .unwrap_or(usize::MAX)
}

/// `load`: both platforms asked, merged, described and sorted.
pub fn load(host: &mut dyn OffboxHost) -> Offbox {
    let (pages, vercel) = if let Some(mut other) = host.parallel_reader() {
        std::thread::scope(|scope| {
            let vercel = scope.spawn(move || discover_vercel(other.as_mut()));
            (discover_pages(host), vercel.join().unwrap_or(Err(Threw)))
        })
    } else {
        (discover_pages(host), discover_vercel(host))
    };
    let pages = settled(PAGES, pages);
    let vercel = settled(VERCEL, vercel);
    let taken = host.app_names().unwrap_or_default();
    let known: Vec<(String, Option<String>)> = pages
        .0
        .iter()
        .map(|s| {
            (
                s.repo.as_deref().unwrap_or("").to_lowercase(),
                s.description.clone(),
            )
        })
        .collect();
    let mut seen: Vec<String> = Vec::new();
    let mut sites = Vec::new();
    for s in pages.0.into_iter().chain(vercel.0) {
        if taken.contains(&s.id) || seen.contains(&s.id) {
            continue;
        }
        seen.push(s.id.clone());
        sites.push(s);
    }
    let requests: Vec<_> = sites
        .iter_mut()
        .enumerate()
        .filter_map(|(i, site)| {
            if site.description.is_some() {
                return None;
            }
            let repo = site.repo.as_ref()?;
            let key = repo.to_lowercase();
            if let Some((_, d)) = known.iter().rev().find(|(k, _)| *k == key) {
                site.description = d.clone();
                return None;
            }
            Some((i, repo.clone()))
        })
        .collect();
    for (i, description) in batch(host, &requests, |reader, (i, repo)| {
        let r = reader.gh(&format!("/repos/{repo}"), None);
        let description = if r.error.is_none() && r.status == 200 {
            oget(body(&r), "description")
                .and_then(Value::as_str)
                .map(str::to_owned)
        } else {
            None
        };
        (*i, description.filter(|d| !d.is_empty()))
    }) {
        sites[i].description = description;
    }
    sites.sort_by(|a, b| {
        order(&a.platform)
            .cmp(&order(&b.platform))
            .then_with(|| locale_compare(&a.name, &b.name))
    });
    let mut status = pages.1;
    status.extend(vercel.1);
    Offbox {
        sites,
        status,
        checked_at: iso(host.now()),
    }
}

/// Node's process cache, served stale while a refresh runs. Synchronous
/// here: `read` answers from the cache and says whether it is stale, and the
/// controller runs `refresh` after answering (one at a time, as Node's
/// `running` makes it). Only the first read after a start waits.
#[derive(Clone, Debug, Default)]
pub struct Cache {
    value: Option<Offbox>,
    at: i64,
}

impl Cache {
    /// The list, loaded now when there is none yet; `true` when it is older
    /// than [`TTL_MS`], or [`RETRY_MS`] when it is empty and a platform
    /// failed, and a refresh is owed.
    pub fn read(&mut self, host: &mut dyn OffboxHost) -> (Offbox, bool) {
        match &self.value {
            None => (self.refresh(host), false),
            Some(v) => {
                let failed = v.sites.is_empty() && v.status.iter().any(|s| s.state == "error");
                let keep = if failed { RETRY_MS } else { TTL_MS };
                (v.clone(), host.now() - self.at > keep)
            }
        }
    }

    pub fn refresh(&mut self, host: &mut dyn OffboxHost) -> Offbox {
        let v = load(host);
        self.value = Some(v.clone());
        self.at = host.now();
        v
    }
}

/// `findExternalApp`.
pub fn find(cache: &mut Cache, host: &mut dyn OffboxHost, id: &str) -> (Option<ExternalApp>, bool) {
    let (list, stale) = cache.read(host);
    (list.sites.into_iter().find(|s| s.id == id), stale)
}

/// `offboxDetail`: one site and its platform asked afresh.
pub fn detail(
    cache: &mut Cache,
    host: &mut dyn OffboxHost,
    id: &str,
) -> Done<(Option<Found>, bool)> {
    let (site, stale) = find(cache, host, id);
    Ok((detail_for(host, site)?, stale))
}

/// Read provider details after releasing the shared list lock.
pub fn detail_for(host: &mut dyn OffboxHost, site: Option<ExternalApp>) -> Done<Option<Found>> {
    let Some(site) = site else {
        return Ok(None);
    };
    let detail = if site.platform == PAGES {
        match &site.repo {
            None => None,
            Some(repo) => pages_detail(host, repo)?.map(OffboxDetail::Pages),
        }
    } else {
        let now = host.now();
        vercel_detail(host, &site.name, now)?.map(OffboxDetail::Vercel)
    };
    Ok(Some(Found { site, detail }))
}

/// `registry.offbox_site`: the row and whether it has an icon (the list's
/// probe, under the same cache).
pub fn site_with_icon(
    site: Option<ExternalApp>,
    has_icon: impl FnOnce(&ExternalApp) -> bool,
) -> Value {
    match site {
        None => Value::Null,
        Some(s) => {
            let icon = has_icon(&s);
            let mut v = serde_json::to_value(&s).expect("a row");
            v.as_object_mut()
                .expect("an object")
                .insert("hasIcon".into(), Value::Bool(icon));
            v
        }
    }
}
