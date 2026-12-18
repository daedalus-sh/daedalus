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
//! - the engine, when its owner is the site's owner or an account whose
//!   installation the box trusts and holds a token for;
//! - every off-box project naming a repository (`deploy::offbox::load`,
//!   the same port Settings › Projects reads), GitHub Pages and Vercel.
//!
//! Every request goes through `curl`, its credential on stdin as a config
//! line, never in argv. Root runs this, from the minter alone.
use anyhow::{bail, Context, Result};
use daedalus_deploy::github_app::{Installation, Snapshot};
use daedalus_deploy::offbox::{self, Failure, Got, OffboxHost};
use daedalus_deploy::sweep::GhAnswer;
use serde::Serialize;
use serde_json::Value;
use std::{
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// `ENGINE_REPO` (app/src/lib/engine.ts).
pub const ENGINE_REPO: &str = "daedalus-sh/daedalus";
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

/// `knownRepos`, from what it reads.
pub fn known(
    owner: &str,
    apps: &[String],
    others: &[Installation],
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
    let engine_owner = ENGINE_REPO.split('/').next().unwrap_or("").to_lowercase();
    let owns = owner.to_lowercase() == engine_owner
        || others.iter().any(|i| {
            i.state == "ok"
                && i.account
                    .as_ref()
                    .is_some_and(|a| a.login.to_lowercase() == engine_owner)
        });
    if owns {
        add(ENGINE_REPO.into(), Kind::Engine);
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
    fn others(&self) -> (bool, Vec<Installation>) {
        let Some((v, _)) = read_json(&self.token_dir.join("installations.json")) else {
            return (false, Vec::new());
        };
        if v.get("version") != Some(&Value::from(1)) {
            return (false, Vec::new());
        }
        let list = v
            .get("installations")
            .cloned()
            .and_then(|l| serde_json::from_value::<Vec<Installation>>(l).ok());
        list.map_or((false, Vec::new()), |l| (true, l))
    }
}

impl OffboxHost for Host {
    fn now(&mut self) -> i64 {
        now_ms()
    }
    fn owner_installation(&mut self) -> Snapshot {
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
    fn other_installations(&mut self) -> Vec<Installation> {
        self.others().1
    }
    fn gh(&mut self, path: &str, as_: Option<i64>) -> GhAnswer {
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
                let s = self.owner_installation();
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
    let list = offbox::load(&mut host);
    let projects: Vec<Option<String>> = list.sites.into_iter().map(|s| s.repo).collect();
    let repos = known(&owner, &apps, &others, &projects);
    let out = serde_json::json!({ "version": 1, "repos": repos });
    println!("{out}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use daedalus_deploy::github_app::TrustedAccount;

    fn inst(login: &str, state: &str) -> Installation {
        Installation {
            state: state.into(),
            installation_id: Some(7),
            account: Some(TrustedAccount {
                login: login.into(),
                id: 1,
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
        let got = known("owner", &apps, &[inst("daedalus-sh", "ok")], &projects);
        let names: Vec<_> = got.iter().map(|w| (w.full_name.as_str(), w.kind)).collect();
        assert_eq!(
            names,
            [
                ("owner/anansi", Kind::App),
                ("owner/iris", Kind::App),
                (ENGINE_REPO, Kind::Engine),
                ("santree-ai/santree", Kind::Project),
            ]
        );
        // An untrusted installation of the engine's account does not count.
        let got = known("owner", &[], &[inst("daedalus-sh", "untrusted")], &[]);
        assert!(got.is_empty());
        // The engine's own owner always watches it.
        let got = known("Daedalus-SH", &[], &[], &[]);
        assert_eq!(got[0].full_name, ENGINE_REPO);
    }

    #[test]
    fn only_plain_tokens_go_into_a_config_line() {
        assert!(token_ok("ghs_abc.DEF-1"));
        assert!(!token_ok("a\"b"));
        assert!(!token_ok("a\nheader = x"));
        assert!(!token_ok(""));
    }
}
