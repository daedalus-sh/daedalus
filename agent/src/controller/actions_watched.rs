//! `daedalus-agent actions-watched`: the repositories the Actions tabs
//! watch, as the app's `knownRepos` lists them (modules/actions/data/
//! github.ts), for the host's Actions grant minter
//! (`nix/stacks/daedalus/host/feeds-actions-grant.sh`).
//!
//! The feed reader reads Actions with a grant the host mints, and the host
//! names the repositories beside it: the reader never holds the primary
//! token or the Vercel token, so it cannot discover them itself. The list is
//! names only, nothing secret:
//!
//! - every app the box builds, `<owner>/<name>` (the registry as applied,
//!   which the unit is handed sorted, as `listAppNames` sorts it), but the
//!   control plane's own reserved name;
//! - the engine, when its account (by number) is the site's owner or one whose
//!   installation the box trusts and holds a token for;
//! - every off-box project naming a repository (`deploy::offbox::load`,
//!   the same port Settings › Projects reads), GitHub Pages and Vercel.
//!
//! `daedalus-agent actions-files` reads, for the same list, each repository's
//! workflow files (`readWorkflows`'s `contents` reads), so the feed reader,
//! whose grant carries no `contents`, can scan them for the workflows tab.
//!
//! Every request goes through `curl`, its credential on stdin as a config
//! line, never in argv. Root runs both, from the minter alone.
use anyhow::{bail, Context, Result};
use daedalus_deploy::github_app::{Installation, Snapshot, TrustedAccount};
use daedalus_deploy::offbox::{self, Failure, Got, OffboxHost};
use daedalus_deploy::sweep::GhAnswer;
use daedalus_queries::actions::tabs::{FileText, FilesDoc, RepoFiles};
use serde::Serialize;
use serde_json::Value;
use std::{
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const GITHUB_API: &str = "https://api.github.com";
const GITHUB_API_VERSION: &str = "2022-11-28";
/// ghFetch's one try.
const GITHUB_TIMEOUT: Duration = Duration::from_secs(10);
/// `ATTEMPT_MS`, getJsonResult's ladder for a dotted host.
const LADDER_MS: [u64; 4] = [400, 800, 1_500, 2_500];
/// `GITHUB_TOKEN_MAX_AGE_MS` and `TOKEN_MIN_REMAINING_MS`.
const MAX_AGE: Duration = Duration::from_secs(70 * 60);
const MIN_REMAINING_MS: i64 = 5 * 60_000;
const MAX_BODY: usize = 8 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    App,
    Engine,
    Project,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Watched {
    pub full_name: String,
    pub kind: Kind,
}

/// `/^[\w.-]+\/[\w.-]+$/`.
fn slug(s: &str) -> bool {
    let part = |p: &str| {
        !p.is_empty()
            && p.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
    };
    s.split_once('/').is_some_and(|(a, b)| part(a) && part(b))
}

/// The engine's repository under its account's current name, when the account
/// is the owner or one the box trusts. By number: the account can be renamed.
fn engine_repo(owner: Option<&TrustedAccount>, others: &[Installation]) -> Option<String> {
    let engine: i64 = daedalus_names::REPO_OWNER_ID.parse().ok()?;
    let (_, name) = daedalus_names::REPO.split_once('/')?;
    owner
        .into_iter()
        .chain(
            others
                .iter()
                .filter(|i| i.state == "ok")
                .filter_map(|i| i.account.as_ref()),
        )
        .find(|a| a.id == engine)
        .map(|a| format!("{}/{name}", a.login))
}

/// `knownRepos`, from what it reads.
pub fn known(
    owner: &str,
    engine: Option<String>,
    apps: &[String],
    projects: &[Option<String>],
) -> Vec<Watched> {
    let mut out: Vec<Watched> = Vec::new();
    let mut add = |full_name: String, kind: Kind| {
        let key = full_name.to_lowercase();
        if out.iter().any(|w| w.full_name.to_lowercase() == key) {
            return;
        }
        out.push(Watched { full_name, kind });
    };
    for name in apps {
        if name.to_lowercase() != "daedalus" {
            add(format!("{owner}/{name}"), Kind::App);
        }
    }
    if let Some(repo) = engine {
        add(repo, Kind::Engine);
    }
    for repo in projects.iter().flatten() {
        if slug(repo) {
            add(repo.clone(), Kind::Project);
        }
    }
    out
}

/// A credential this host will put in a config line: no quote, no newline.
fn token_ok(t: &str) -> bool {
    (1..=4096).contains(&t.len())
        && t.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// What one curl call answered: the status (0 when nothing did), the body,
/// and how it failed.
struct Reply {
    status: u16,
    body: Vec<u8>,
    retry_after: Option<String>,
    remaining: Option<String>,
    reset: Option<String>,
    timed_out: bool,
}

fn curl(url: &str, headers: &[&str], token: &str, timeout: Duration) -> Reply {
    let failed = |timed_out| Reply {
        status: 0,
        body: Vec::new(),
        retry_after: None,
        remaining: None,
        reset: None,
        timed_out,
    };
    let mut cmd = Command::new("curl");
    cmd.args(["--silent", "--proto", "=https", "--max-redirs", "0"])
        .args(["--max-time", &format!("{:.3}", timeout.as_secs_f64())])
        .args(["--config", "-", "--output", "-"])
        .args([
            "--write-out",
            "%{stderr}%{http_code}\n%header{retry-after}\n%header{x-ratelimit-remaining}\n%header{x-ratelimit-reset}\n",
        ]);
    for h in headers {
        cmd.args(["--header", h]);
    }
    cmd.arg(url)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let Ok(mut child) = cmd.spawn() else {
        return failed(false);
    };
    if let Some(mut stdin) = child.stdin.take() {
        // The credential, as curl's config reads it; never an argument.
        let line = format!("header = \"Authorization: Bearer {token}\"\n");
        if stdin.write_all(line.as_bytes()).is_err() {
            let _ = child.kill();
            let _ = child.wait();
            return failed(false);
        }
    }
    let Ok(out) = child.wait_with_output() else {
        return failed(false);
    };
    if !out.status.success() {
        // 28: the operation timed out.
        return failed(out.status.code() == Some(28));
    }
    let tail = String::from_utf8_lossy(&out.stderr);
    let mut lines = tail.lines();
    let status = lines
        .next()
        .and_then(|s| s.trim().parse::<u16>().ok())
        .unwrap_or(0);
    let mut field = || {
        lines
            .next()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    };
    let (retry_after, remaining, reset) = (field(), field(), field());
    if out.stdout.len() > MAX_BODY {
        return failed(false);
    }
    Reply {
        status,
        body: out.stdout,
        retry_after,
        remaining,
        reset,
        timed_out: false,
    }
}

/// `retryAfterMs` (core/github-app.ts).
fn retry_after_ms(r: &Reply, now: i64) -> Option<i64> {
    const MIN: i64 = 60_000;
    if r.status != 403 && r.status != 429 {
        return None;
    }
    if let Some(after) = r.retry_after.as_deref() {
        if let Ok(seconds) = after.parse::<f64>() {
            return Some(MIN.max((seconds * 1000.0) as i64));
        }
    }
    if r.remaining.as_deref() == Some("0") {
        let reset = r
            .reset
            .as_deref()
            .and_then(|s| s.parse::<i64>().ok())
            .map_or(0, |s| s.saturating_mul(1000) - now);
        return Some(MIN.max(reset));
    }
    (r.status == 429).then_some(MIN)
}

struct Host {
    token_dir: PathBuf,
    apps: Vec<String>,
    vercel: Option<String>,
}

fn read_json(path: &Path) -> Option<(Value, bool)> {
    let meta = std::fs::metadata(path).ok()?;
    let stale = meta
        .modified()
        .ok()
        .and_then(|m| m.elapsed().ok())
        .is_some_and(|age| age > MAX_AGE);
    let bytes = std::fs::read(path).ok()?;
    Some((serde_json::from_slice(&bytes).ok()?, stale))
}

fn no_installation() -> Installation {
    Installation {
        version: 1,
        state: "not-installed".into(),
        reason: Some("the host has not published an installation token".into()),
        installation_id: None,
        account: None,
        repository_selection: None,
        token: None,
        expires_at: None,
        missing_permissions: Vec::new(),
        minted_at: String::new(),
    }
}

/// `tokenUsable`.
fn usable(available: bool, i: &Installation, now: i64) -> Option<String> {
    if !available || i.state != "ok" {
        return None;
    }
    let token = i.token.clone().filter(|t| token_ok(t))?;
    let expires = chrono::DateTime::parse_from_rfc3339(i.expires_at.as_deref()?).ok()?;
    (expires.timestamp_millis() - now > MIN_REMAINING_MS).then_some(token)
}

impl Host {
    fn primary(&self) -> Snapshot {
        match read_json(&self.token_dir.join("installation.json"))
            .and_then(|(v, stale)| Some((serde_json::from_value::<Installation>(v).ok()?, stale)))
            .filter(|(i, _)| i.version == 1)
        {
            Some((data, stale)) => Snapshot {
                available: true,
                stale,
                data,
            },
            None => Snapshot {
                available: false,
                stale: true,
                data: no_installation(),
            },
        }
    }
    fn others(&self) -> (bool, Vec<Installation>) {
        let Some((v, _)) = read_json(&self.token_dir.join("installations.json")) else {
            return (false, Vec::new());
        };
        decode_others(v).map_or((false, Vec::new()), |l| (true, l))
    }
}

// github-token.sh versions the envelope, unlike the primary installation.
// Preserve every account's trust state and validate the entire set together.
fn decode_others(mut doc: Value) -> Option<Vec<Installation>> {
    if doc.get("version")? != 1 {
        return None;
    }
    let rows = doc.get_mut("installations")?.as_array_mut()?;
    for row in rows.iter_mut() {
        let fields = row.as_object_mut()?;
        if fields.entry("version").or_insert(Value::from(1)) != &Value::from(1) {
            return None;
        }
    }
    serde_json::from_value(Value::Array(std::mem::take(rows))).ok()
}

impl Host {
    /// One GET as the installation `as_` names (`None`: the owner's).
    fn get(&self, path: &str, as_: Option<i64>) -> GhAnswer {
        let none = |error: &str| GhAnswer {
            status: 0,
            body: None,
            error: Some(error.into()),
            retry_after_ms: None,
        };
        if !path.starts_with('/') || path.starts_with("//") {
            return none("invalid-path");
        }
        let now = now_ms();
        let token = match as_ {
            None => {
                let s = self.primary();
                usable(s.available, &s.data, now)
            }
            Some(id) => {
                let (available, list) = self.others();
                list.iter()
                    .find(|i| i.installation_id == Some(id))
                    .and_then(|i| usable(available, i, now))
            }
        };
        let Some(token) = token else {
            return none("no-token");
        };
        let version = format!("X-GitHub-Api-Version: {GITHUB_API_VERSION}");
        let r = curl(
            &format!("{GITHUB_API}{path}"),
            &[
                "Accept: application/vnd.github+json",
                &version,
                "User-Agent: daedalus",
            ],
            &token,
            GITHUB_TIMEOUT,
        );
        if r.status == 0 {
            return none(if r.timed_out {
                "timeout"
            } else {
                "unreachable"
            });
        }
        GhAnswer {
            status: r.status,
            body: serde_json::from_slice(&r.body).ok(),
            error: None,
            retry_after_ms: retry_after_ms(&r, now),
        }
    }
}

impl OffboxHost for Host {
    fn now(&mut self) -> i64 {
        now_ms()
    }
    fn owner_installation(&mut self) -> Snapshot {
        self.primary()
    }
    fn other_installations(&mut self) -> Vec<Installation> {
        self.others().1
    }
    fn gh(&mut self, path: &str, as_: Option<i64>) -> GhAnswer {
        self.get(path, as_)
    }
    fn app_names(&mut self) -> Option<Vec<String>> {
        Some(self.apps.clone())
    }
    fn vercel_configured(&mut self) -> bool {
        self.vercel.is_some()
    }
    fn vercel(&mut self, path_and_query: &str) -> Got {
        let Some(token) = self.vercel.clone() else {
            return Err(Failure {
                status: None,
                error: Some("not-configured".into()),
            });
        };
        let mut error = "unreachable";
        for ms in LADDER_MS {
            let r = curl(
                &format!("{}{path_and_query}", offbox::VERCEL_API),
                &[],
                &token,
                Duration::from_millis(ms),
            );
            if r.status == 0 {
                error = if r.timed_out {
                    "timeout"
                } else {
                    "unreachable"
                };
                continue;
            }
            if !(200..300).contains(&r.status) {
                return Err(Failure {
                    status: Some(r.status),
                    error: None,
                });
            }
            match serde_json::from_slice(&r.body) {
                Ok(v) => return Ok(v),
                Err(_) => error = "malformed",
            }
        }
        Err(Failure {
            status: None,
            error: Some(error.into()),
        })
    }
}

/// `actions-watched --token-dir DIR --owner LOGIN --apps JSON-ARRAY
/// [--vercel-token FILE]`: `{version: 1, repos: [{fullName, kind}]}` on
/// stdout.
pub fn run(args: &[String]) -> Result<()> {
    let mut token_dir = None;
    let mut owner = None;
    let mut apps = None;
    let mut vercel_file = None;
    let mut it = args.iter();
    while let Some(flag) = it.next() {
        let value = it.next().with_context(|| format!("{flag} takes a value"))?;
        match flag.as_str() {
            "--token-dir" => token_dir = Some(PathBuf::from(value)),
            "--owner" => owner = Some(value.clone()),
            "--apps" => apps = Some(serde_json::from_str::<Vec<String>>(value)?),
            "--vercel-token" => vercel_file = Some(PathBuf::from(value)),
            _ => bail!("unknown flag {flag}"),
        }
    }
    let owner = owner.context("--owner is required")?;
    let mut apps = apps.context("--apps is required")?;
    apps.sort();
    // An unreadable or empty token file is no Vercel token, as in Node.
    let vercel = vercel_file
        .and_then(|f| std::fs::read_to_string(f).ok())
        .map(|t| t.trim().to_owned())
        .filter(|t| token_ok(t));
    let mut host = Host {
        token_dir: token_dir.context("--token-dir is required")?,
        apps: apps.clone(),
        vercel,
    };
    let others = host.others().1;
    let engine = engine_repo(host.primary().data.account.as_ref(), &others);
    let list = offbox::load(&mut host);
    let projects: Vec<Option<String>> = list.sites.into_iter().map(|s| s.repo).collect();
    let repos = known(&owner, engine, &apps, &projects);
    let out = serde_json::json!({ "version": 1, "repos": repos });
    println!("{out}");
    Ok(())
}

// ── `actions-files`: the workflow files, for the workflows tab ─────────────

/// The reader's cap on the published document (`MAX_FILES` in
/// edge/src/feed/live/actions.rs), less room for the JSON around the text.
const FILES_BUDGET: usize = 4 * 1024 * 1024 - 256 * 1024;
const FILE_WORKERS: usize = 8;

/// How `ghRead` names a read of the workflow directory, as the App alone
/// (the reader is never anonymous, so neither is this).
fn dir_access(a: &GhAnswer) -> &'static str {
    match (a.status, a.error.as_deref()) {
        (_, Some("invalid-path")) => "denied",
        (_, Some("no-token")) | (403, None) => "needs-actions",
        (_, Some(_)) => "unreachable",
        // A directory that is not there is a repository with no workflows.
        (200 | 404, None) => "app",
        _ => "denied",
    }
}

/// The `.ya?ml` files among `contentsListDecoder`'s entries, as (path,
/// sha), or none when the page is not that list.
fn listing(body: &Value) -> Option<Vec<(String, String)>> {
    let mut out = Vec::new();
    for e in body.as_array()? {
        let s = |k: &str| e.get(k).and_then(Value::as_str);
        e.get("size").and_then(Value::as_f64)?;
        let (name, path, kind) = (s("name")?, s("path")?, s("type")?);
        if kind == "file" && (name.ends_with(".yml") || name.ends_with(".yaml")) {
            out.push((path.to_owned(), s("sha").unwrap_or("").to_owned()));
        }
    }
    Some(out)
}

/// `decodeContent(contentsFileDecoder(body))`, or none for a file Node
/// leaves out: one GitHub truncated, or a body that is not one file.
fn file_text(body: &Value) -> Option<String> {
    let field = |k: &str| body.get(k).filter(|v| !v.is_null());
    let content = match field("content") {
        None => "",
        Some(v) => v.as_str()?,
    };
    let encoding = match field("encoding") {
        None => "base64",
        Some(v) => v.as_str()?,
    };
    let truncated = match field("truncated") {
        None => false,
        Some(v) => v.as_bool()?,
    };
    if truncated {
        return None;
    }
    if encoding != "base64" {
        return Some(content.to_owned());
    }
    use base64::Engine as _;
    let clean: String = content
        .chars()
        .filter(|c| !c.is_ascii_whitespace())
        .collect();
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(clean)
        .ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// A repository path as one URL path: each segment percent-encoded, and
/// none that `actionsReader` refuses (`..`, `.`, `#`, `%`, `\`).
fn url_path(path: &str) -> Option<String> {
    let mut out = Vec::new();
    for seg in path.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." || seg.contains(['#', '%', '\\']) {
            return None;
        }
        let mut enc = String::new();
        for b in seg.bytes() {
            if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
                enc.push(char::from(b));
            } else {
                enc.push_str(&format!("%{b:02X}"));
            }
        }
        out.push(enc);
    }
    Some(out.join("/"))
}

/// The installation that reads `repo`: the owner's, or the trusted
/// installation of the repository's account (`actionAccounts`).
fn reader_of(owner: &str, others: &[Installation], repo: &str) -> Option<Option<i64>> {
    let account = repo.split('/').next()?.to_lowercase();
    if account == owner.to_lowercase() {
        return Some(None);
    }
    others
        .iter()
        .find(|i| {
            i.state == "ok"
                && i.account
                    .as_ref()
                    .is_some_and(|a| a.login.to_lowercase() == account)
        })
        .and_then(|i| i.installation_id)
        .map(Some)
}

/// One repository's workflow directory: its access and every `.ya?ml` file
/// GitHub answered in full, a file whose sha is unchanged since `previous`
/// taken from it rather than read again.
fn read_dir(
    host: &Host,
    owner: &str,
    others: &[Installation],
    repo: &str,
    previous: Option<&RepoFiles>,
) -> RepoFiles {
    let done = |access: &str, files| RepoFiles {
        full_name: repo.to_owned(),
        access: access.into(),
        files,
    };
    let Some(as_) = reader_of(owner, others, repo) else {
        return done("needs-actions", Vec::new());
    };
    let dir = host.get(&format!("/repos/{repo}/contents/.github/workflows"), as_);
    let access = dir_access(&dir);
    if dir.status != 200 || dir.error.is_some() {
        return done(access, Vec::new());
    }
    let Some(entries) = dir.body.as_ref().and_then(listing) else {
        return done("denied", Vec::new());
    };
    let mut files = Vec::new();
    for (path, sha) in entries {
        let kept = previous
            .and_then(|p| p.files.iter().find(|f| f.path == path))
            .filter(|f| !sha.is_empty() && f.sha == sha);
        if let Some(f) = kept {
            files.push(f.clone());
            continue;
        }
        let Some(url) = url_path(&path) else { continue };
        let got = host.get(&format!("/repos/{repo}/contents/{url}"), as_);
        if got.status != 200 || got.error.is_some() {
            continue;
        }
        if let Some(text) = got.body.as_ref().and_then(file_text) {
            files.push(FileText { path, sha, text });
        }
    }
    done(access, files)
}

/// `actions-files --token-dir DIR --owner LOGIN --watched FILE
/// [--previous FILE] [--fresh-for SECONDS]`: `tabs::FilesDoc` on stdout,
/// every watched repository's workflow files as `readWorkflows` reads them
/// (`modules/actions/data/collect.ts`), with the primary minter's tokens.
/// A previous document younger than `--fresh-for` that names the same
/// repositories is answered again unread, so GitHub is asked at most as
/// often as Node's ten-minute cache would.
pub fn files_run(args: &[String]) -> Result<()> {
    let (mut token_dir, mut owner, mut watched, mut previous, mut fresh_for) =
        (None, None, None, None, 0_u64);
    let mut it = args.iter();
    while let Some(flag) = it.next() {
        let value = it.next().with_context(|| format!("{flag} takes a value"))?;
        match flag.as_str() {
            "--token-dir" => token_dir = Some(PathBuf::from(value)),
            "--owner" => owner = Some(value.clone()),
            "--watched" => watched = Some(PathBuf::from(value)),
            "--previous" => previous = Some(PathBuf::from(value)),
            "--fresh-for" => fresh_for = value.parse().context("--fresh-for takes seconds")?,
            _ => bail!("unknown flag {flag}"),
        }
    }
    let owner = owner.context("--owner is required")?;
    let watched: Value =
        serde_json::from_slice(&std::fs::read(watched.context("--watched is required")?)?)?;
    let repos: Vec<String> = watched["repos"]
        .as_array()
        .context("no watched repositories")?
        .iter()
        .map(|r| {
            r["fullName"]
                .as_str()
                .filter(|s| slug(s))
                .map(str::to_owned)
        })
        .collect::<Option<_>>()
        .context("a watched name that is not a repository")?;
    let prev: Option<(FilesDoc, bool)> = previous.and_then(|p| {
        let young = std::fs::metadata(&p)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|m| m.elapsed().ok())
            .is_some_and(|age| age.as_secs() < fresh_for);
        let doc = serde_json::from_slice::<FilesDoc>(&std::fs::read(&p).ok()?).ok()?;
        (doc.version == 1).then_some((doc, young))
    });
    if let Some((doc, true)) = &prev {
        let same = doc.repos.len() == repos.len()
            && doc
                .repos
                .iter()
                .zip(&repos)
                .all(|(d, r)| d.full_name.eq_ignore_ascii_case(r));
        if same {
            println!("{}", serde_json::to_string(doc)?);
            return Ok(());
        }
    }
    let host = Host {
        token_dir: token_dir.context("--token-dir is required")?,
        apps: Vec::new(),
        vercel: None,
    };
    let others = host.others().1;
    let before = |repo: &str| {
        prev.as_ref().and_then(|(d, _)| {
            d.repos
                .iter()
                .find(|r| r.full_name.eq_ignore_ascii_case(repo))
        })
    };
    let mut read: Vec<RepoFiles> = Vec::with_capacity(repos.len());
    for chunk in repos.chunks(FILE_WORKERS) {
        let got: Vec<RepoFiles> = std::thread::scope(|s| {
            let handles: Vec<_> = chunk
                .iter()
                .map(|repo| {
                    let (host, owner, others) = (&host, owner.as_str(), others.as_slice());
                    let previous = before(repo);
                    s.spawn(move || read_dir(host, owner, others, repo, previous))
                })
                .collect();
            handles
                .into_iter()
                .zip(chunk)
                .map(|(h, repo)| {
                    h.join().unwrap_or_else(|_| RepoFiles {
                        full_name: repo.clone(),
                        access: "unreachable".into(),
                        files: Vec::new(),
                    })
                })
                .collect()
        });
        read.extend(got);
    }
    // Within the reader's cap: past it, a file is left out, in order.
    let mut used = 0_usize;
    for r in &mut read {
        r.files.retain(|f| {
            used += f.text.len() + f.path.len() + f.sha.len();
            used <= FILES_BUDGET
        });
    }
    let doc = FilesDoc {
        version: 1,
        repos: read,
    };
    println!("{}", serde_json::to_string(&doc)?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installation_version_belongs_to_the_envelope() {
        let mut row = serde_json::to_value(inst("example", "ok")).unwrap();
        row.as_object_mut().unwrap().remove("version");
        let mut doc = serde_json::json!({"version":1,"installations":[row]});
        let entries = decode_others(doc.clone()).unwrap();
        assert_eq!(entries, vec![inst("example", "ok")]);
        doc["version"] = Value::from(2);
        assert!(decode_others(doc.clone()).is_none());
        doc["version"] = Value::from(1);
        doc["installations"][0]["version"] = Value::from(2);
        assert!(decode_others(doc).is_none());
    }

    fn inst(login: &str, state: &str) -> Installation {
        account(login, 1, state)
    }

    fn account(login: &str, id: i64, state: &str) -> Installation {
        Installation {
            state: state.into(),
            installation_id: Some(7),
            account: Some(TrustedAccount {
                login: login.into(),
                id,
            }),
            ..no_installation()
        }
    }

    #[test]
    fn known_lists_apps_engine_and_projects_as_node_does() {
        let apps = vec!["anansi".into(), "daedalus".into(), "iris".into()];
        let projects = vec![
            Some("Owner/Iris".into()),
            None,
            Some("santree-ai/santree".into()),
            Some("bad slug/x".into()),
            Some("santree-ai/santree".into()),
        ];
        let got = known("owner", Some("new-name/engine".into()), &apps, &projects);
        let names: Vec<_> = got.iter().map(|w| (w.full_name.as_str(), w.kind)).collect();
        assert_eq!(
            names,
            [
                ("owner/anansi", Kind::App),
                ("owner/iris", Kind::App),
                ("new-name/engine", Kind::Engine),
                ("santree-ai/santree", Kind::Project),
            ]
        );
    }

    #[test]
    fn the_engine_is_found_by_its_accounts_number() {
        let engine: i64 = daedalus_names::REPO_OWNER_ID.parse().unwrap();
        let (login, name) = daedalus_names::REPO.split_once('/').unwrap();
        let renamed = Some(format!("new-name/{name}"));
        assert_eq!(
            engine_repo(None, &[account("new-name", engine, "ok")]),
            renamed
        );
        let owner = TrustedAccount {
            login: "new-name".into(),
            id: engine,
        };
        assert_eq!(engine_repo(Some(&owner), &[]), renamed);
        // Somebody else under the old name, and an account nobody trusts.
        assert_eq!(engine_repo(None, &[account(login, engine + 1, "ok")]), None);
        assert_eq!(
            engine_repo(None, &[account(login, engine, "untrusted")]),
            None
        );
    }

    #[test]
    fn only_plain_tokens_go_into_a_config_line() {
        assert!(token_ok("ghs_abc.DEF-1"));
        assert!(!token_ok("a\"b"));
        assert!(!token_ok("a\nheader = x"));
        assert!(!token_ok(""));
    }

    fn answer(status: u16, error: Option<&str>) -> GhAnswer {
        GhAnswer {
            status,
            body: None,
            error: error.map(Into::into),
            retry_after_ms: None,
        }
    }

    #[test]
    fn the_workflow_directory_reads_as_ghread_names_it() {
        assert_eq!(dir_access(&answer(200, None)), "app");
        // No directory: a repository with no workflows, not a refusal.
        assert_eq!(dir_access(&answer(404, None)), "app");
        assert_eq!(dir_access(&answer(403, None)), "needs-actions");
        assert_eq!(dir_access(&answer(0, Some("no-token"))), "needs-actions");
        assert_eq!(dir_access(&answer(0, Some("timeout"))), "unreachable");
        assert_eq!(dir_access(&answer(0, Some("invalid-path"))), "denied");
        assert_eq!(dir_access(&answer(500, None)), "denied");
    }

    #[test]
    fn only_yaml_files_of_a_well_formed_listing_are_read() {
        let page = serde_json::json!([
            {"name": "ci.yml", "path": ".github/workflows/ci.yml", "type": "file", "size": 10, "sha": "a"},
            {"name": "x.yaml", "path": ".github/workflows/x.yaml", "type": "file", "size": 10, "sha": "b"},
            {"name": "README.md", "path": ".github/workflows/README.md", "type": "file", "size": 1, "sha": "c"},
            {"name": "sub.yml", "path": ".github/workflows/sub.yml", "type": "dir", "size": 0, "sha": "d"}
        ]);
        let got = listing(&page).unwrap();
        assert_eq!(
            got.iter().map(|(p, _)| p.as_str()).collect::<Vec<_>>(),
            [".github/workflows/ci.yml", ".github/workflows/x.yaml"]
        );
        // An entry without a size, or a file where a directory was asked.
        assert!(
            listing(&serde_json::json!([{"name": "a.yml", "path": "a", "type": "file"}])).is_none()
        );
        assert!(listing(&serde_json::json!({"type": "file"})).is_none());
    }

    #[test]
    fn a_file_decodes_as_decode_content_does() {
        // "on: push\n" in base64, split over lines as GitHub sends it.
        let b = serde_json::json!({"content": "b246IHB1\nc2gK\n", "encoding": "base64"});
        assert_eq!(file_text(&b).as_deref(), Some("on: push\n"));
        let raw = serde_json::json!({"content": "as is", "encoding": "none"});
        assert_eq!(file_text(&raw).as_deref(), Some("as is"));
        assert_eq!(file_text(&serde_json::json!({})).as_deref(), Some(""));
        assert!(file_text(&serde_json::json!({"content": "eA==", "truncated": true})).is_none());
        assert!(file_text(&serde_json::json!({"content": 1})).is_none());
    }

    #[test]
    fn a_path_is_encoded_and_never_escapes_the_repository() {
        assert_eq!(
            url_path(".github/workflows/a b.yml").as_deref(),
            Some(".github/workflows/a%20b.yml")
        );
        assert!(url_path(".github/../x").is_none());
        assert!(url_path(".github/workflows/a#b.yml").is_none());
        assert!(url_path(".github//x").is_none());
    }

    #[test]
    fn each_repository_is_read_as_its_own_account() {
        let others = [inst("org2", "ok"), inst("org3", "untrusted")];
        assert_eq!(reader_of("Owner", &others, "owner/app"), Some(None));
        assert_eq!(reader_of("owner", &others, "ORG2/site"), Some(Some(7)));
        assert_eq!(reader_of("owner", &others, "org3/x"), None);
        assert_eq!(reader_of("owner", &others, "nobody/x"), None);
    }
}
