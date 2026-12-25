//! The deploy reader's client (wave 6.8.2): GitHub as the App, Vercel, the
//! registry and the apps' icons, asked of the sealed reader the host runs
//! for the controller (`DAEDALUS_DEPLOY_READER`, a socket served to this uid
//! alone; agent/edge/src/deploy.rs). The reader holds read-only grants of
//! its own, one per installation, and the Vercel token; this side holds
//! neither, and the installation facts it reads carry no token.
//!
//! With no reader configured (`fleet.daedalus.deployReader.enable` off),
//! every source answers as [`Unsourced`] does.
use crate::os::neighbours::blocking::UnixStream;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::time::{Duration, Instant};

use daedalus_deploy::create::RepoFile;
use daedalus_deploy::deployments::ImageInfo;
use daedalus_deploy::github_app::{Installation, Snapshot, TrustedAccount};
use daedalus_deploy::icons::{self, Fetched, Icon, IconHost};
use daedalus_deploy::offbox::{self, Got, OffboxHost};
use daedalus_deploy::sweep::GhAnswer;
use daedalus_queries::deploy::{Answer, Ask, REPLY};
use serde_json::Value;

use super::reads::Unsourced;

/// The reader's own four seconds a read, and slack.
const WAIT: Duration = Duration::from_secs(8);
/// `GITHUB_TOKEN_MAX_AGE_MS` (host/github-token.ts): an installation file
/// older than this reads as stale.
const MAX_AGE_MS: f64 = 70.0 * 60_000.0;
/// What stands for a token the facts say the file holds. Only its presence
/// is ever read (`publicInstallation`'s `hasToken`); no request is made with
/// it.
const WITHHELD: &str = "withheld";

/// Whether the host runs the reader for this controller.
pub(super) fn configured() -> bool {
    std::env::var_os("DAEDALUS_DEPLOY_READER").is_some_and(|v| !v.is_empty())
}

/// One ask, its answer; None when the reader is not there, is not the
/// adapter nix names, or drops the ask (one it does not allow).
pub(super) fn ask(a: &Ask) -> Option<Answer> {
    // Share seven of the listener's eight slots across platform discovery,
    // icons, registry reads and concurrent pages. Leave one spare while a
    // completed socket is closing. No new connection before admission.
    use std::sync::{Condvar, Mutex};
    static FREE: Mutex<usize> = Mutex::new(7);
    static READY: Condvar = Condvar::new();
    struct Permit;
    impl Drop for Permit {
        fn drop(&mut self) {
            *FREE.lock().unwrap_or_else(|p| p.into_inner()) += 1;
            READY.notify_one();
        }
    }
    let slots = FREE.lock().unwrap_or_else(|p| p.into_inner());
    let mut slots = READY
        .wait_while(slots, |n| *n == 0)
        .unwrap_or_else(|p| p.into_inner());
    *slots -= 1;
    drop(slots);
    let _permit = Permit;

    let socket = std::env::var_os("DAEDALUS_DEPLOY_READER").filter(|v| !v.is_empty())?;
    let uid: u32 = std::env::var("DAEDALUS_DEPLOY_READER_UID")
        .ok()?
        .parse()
        .ok()?;
    let mut s = UnixStream::connect(socket).ok()?;
    // The reader is the adapter nix names, never whoever took the path.
    if crate::os::neighbours::peer_uid(&s) != Some(uid) {
        return None;
    }
    let wait = if matches!(a, Ask::GithubOwner { retry: true, .. }) {
        Duration::from_secs(9)
    } else {
        WAIT
    };
    s.set_read_timeout(Some(wait)).ok()?;
    s.set_write_timeout(Some(WAIT)).ok()?;
    s.write_all(&a.frame()).ok()?;
    s.shutdown(std::net::Shutdown::Write).ok()?;
    let mut back = Vec::new();
    s.take(REPLY as u64 + 1).read_to_end(&mut back).ok()?;
    if back.len() > REPLY {
        return None;
    }
    serde_json::from_slice(&back).ok()
}

// ── the installation files, as Node decodes them ───────────────────────────

/// `NO_INSTALLATION` (host/github-token.ts).
fn no_installation() -> Installation {
    Installation {
        version: 1,
        state: "error".into(),
        reason: Some("the token minter has not published an installation file".into()),
        installation_id: None,
        account: None,
        repository_selection: None,
        token: None,
        expires_at: None,
        missing_permissions: Vec::new(),
        minted_at: String::new(),
    }
}

/// `optional(nullable(str), null)`: absent or null is None; anything but a
/// string fails the decode.
fn opt_str(v: &Value, k: &str) -> Result<Option<String>, ()> {
    match v.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(_) => Err(()),
    }
}

fn account(v: &Value) -> Result<TrustedAccount, ()> {
    Ok(TrustedAccount {
        login: v.get("login").and_then(Value::as_str).ok_or(())?.to_owned(),
        id: v.get("id").and_then(Value::as_i64).ok_or(())?,
    })
}

/// One installation entry; `states` are the ones its decoder admits, and
/// `listed` whether it is an entry of the others' file (its id and account
/// required there, optional in the owner's).
fn installation(v: &Value, states: &[&str], listed: bool) -> Result<Installation, ()> {
    if !v.is_object() {
        return Err(());
    }
    let state = v.get("state").and_then(Value::as_str).ok_or(())?;
    if !states.contains(&state) {
        return Err(());
    }
    let installation_id = match v.get("installationId") {
        Some(Value::Number(n)) => Some(n.as_i64().ok_or(())?),
        None | Some(Value::Null) if !listed => None,
        _ => return Err(()),
    };
    let account = match v.get("account") {
        Some(a @ Value::Object(_)) => Some(account(a)?),
        None | Some(Value::Null) if !listed => None,
        _ => return Err(()),
    };
    let missing_permissions = match v.get("missingPermissions") {
        None => Vec::new(),
        Some(Value::Array(a)) => a
            .iter()
            .map(|p| p.as_str().map(str::to_owned).ok_or(()))
            .collect::<Result<_, _>>()?,
        Some(_) => return Err(()),
    };
    Ok(Installation {
        version: 1,
        state: state.to_owned(),
        reason: opt_str(v, "reason")?,
        installation_id,
        account,
        repository_selection: opt_str(v, "repositorySelection")?,
        token: (v.get("hasToken") == Some(&Value::Bool(true))).then(|| WITHHELD.to_owned()),
        expires_at: opt_str(v, "expiresAt")?,
        missing_permissions,
        minted_at: v
            .get("mintedAt")
            .and_then(Value::as_str)
            .ok_or(())?
            .to_owned(),
    })
}

/// `readGithubInstallation` over the published owner's file
/// (`{ mtimeMs, document }` or null).
fn owner_snapshot(file: Option<&Value>, now_ms: f64) -> Snapshot {
    let decoded = file.filter(|f| !f.is_null()).and_then(|f| {
        let doc = f.get("document")?;
        if doc.get("version") != Some(&Value::from(1)) {
            return None;
        }
        let data = installation(doc, &["ok", "not-installed", "error"], false).ok()?;
        Some((data, f.get("mtimeMs").and_then(Value::as_f64)))
    });
    match decoded {
        Some((data, mtime)) => Snapshot {
            available: true,
            stale: mtime.is_some_and(|m| (now_ms - m).max(0.0) > MAX_AGE_MS),
            data,
        },
        None => Snapshot {
            available: false,
            stale: false,
            data: no_installation(),
        },
    }
}

/// `readOtherInstallations(...).data` over the published others' file.
fn others(file: Option<&Value>) -> Vec<Installation> {
    file.and_then(|f| f.get("document"))
        .filter(|d| d.get("version") == Some(&Value::from(1)))
        .and_then(|d| d.get("installations")?.as_array().cloned())
        .and_then(|list| {
            list.iter()
                .map(|i| installation(i, &["ok", "error", "untrusted"], true))
                .collect::<Result<Vec<_>, _>>()
                .ok()
        })
        .unwrap_or_default()
}

/// What GitHub calls the App's owner now, from the last facts the reader gave:
/// the host picks that installation by the account's number, so a rename needs
/// no rebuild.
static OWNER: std::sync::RwLock<Option<String>> = std::sync::RwLock::new(None);

fn owner_login(facts: Option<&Value>) -> Option<String> {
    let facts = facts.filter(|f| f.get("published") == Some(&Value::Bool(true)))?;
    let login = facts.get("owner")?.get("document")?.get("account")?;
    let login = login.get("login")?.as_str()?;
    daedalus_deploy::github_app::login_ok(login).then(|| login.to_owned())
}

fn note_owner(facts: Option<&Value>) {
    if let Some(login) = owner_login(facts) {
        *OWNER.write().unwrap_or_else(|p| p.into_inner()) = Some(login);
    }
}

/// The owner's current name; the configuration's, the last one known, until
/// the reader has said.
pub(in crate::service::web) fn owner_name() -> Option<String> {
    let live = OWNER.read().unwrap_or_else(|p| p.into_inner()).clone();
    live.or_else(|| std::env::var("DAEDALUS_DEPLOY_GITHUB_OWNER").ok())
        .filter(|v| !v.is_empty())
}

// ── the host ───────────────────────────────────────────────────────────────

/// The off-box platforms through the reader; [`Unsourced`] without one. The
/// installation facts are asked once a host, as Node reads its files once a
/// page.
pub(super) struct Reader {
    icon_generation: u64,
    on: bool,
    facts: Option<Option<Value>>,
}

impl Reader {
    pub(super) fn new() -> Self {
        Reader {
            icon_generation: GENERATION.load(std::sync::atomic::Ordering::Acquire),
            on: configured(),
            facts: None,
        }
    }

    fn facts(&mut self) -> Option<&Value> {
        if self.facts.is_none() {
            let got = ask(&Ask::Installations).and_then(|a| a.json);
            if got.is_none() {
                Unsourced::note("deploy-reader");
            }
            note_owner(got.as_ref());
            self.facts = Some(got);
        }
        self.facts.as_ref().and_then(Option::as_ref)
    }

    pub(super) fn webhook_installation(&mut self) -> Option<Option<i64>> {
        self.facts()?;
        let file = self.published("owner");
        let now = self.now() as f64;
        let snapshot = owner_snapshot(file.as_ref(), now);
        let dated = file
            .as_ref()
            .and_then(|v| v["mtimeMs"].as_f64())
            .is_some_and(|t| t > 0.0 && t <= now);
        Some(snapshot.data.installation_id.filter(|id| {
            *id > 0 && dated && snapshot.available && !snapshot.stale && snapshot.data.state == "ok"
        }))
    }

    fn published(&mut self, k: &str) -> Option<Value> {
        self.facts()
            .filter(|f| f.get("published") == Some(&Value::Bool(true)))
            .and_then(|f| f.get(k).cloned())
    }
}

/// `ghFetch`'s answer from the reader's.
fn gh_of(a: Option<Answer>) -> GhAnswer {
    match a {
        None => GhAnswer {
            status: 0,
            body: None,
            error: Some("unreachable".into()),
            retry_after_ms: None,
        },
        Some(a) => GhAnswer {
            status: a.status.unwrap_or(0),
            body: a.json,
            error: a.error,
            retry_after_ms: a.retry_after_ms,
        },
    }
}

/// `getJsonResult`'s answer from the reader's: the body of a 2xx, the
/// status of any other, or why nothing usable came back.
fn got_of(a: Option<Answer>) -> Got {
    let Some(a) = a else {
        return Err(offbox::Failure {
            status: None,
            error: Some("unreachable".into()),
        });
    };
    match (a.status, a.error, a.json) {
        (Some(s), None, Some(json)) if (200..300).contains(&s) => Ok(json),
        (Some(s), None, _) if !(200..300).contains(&s) => Err(offbox::Failure {
            status: Some(s),
            error: None,
        }),
        (_, error, _) => Err(offbox::Failure {
            status: None,
            error: Some(error.unwrap_or_else(|| "malformed".into())),
        }),
    }
}

impl OffboxHost for Reader {
    fn parallel_reader(&self) -> Option<Box<dyn OffboxHost + Send>> {
        self.on
            .then(|| Box::new(Self::new()) as Box<dyn OffboxHost + Send>)
    }
    fn now(&mut self) -> i64 {
        chrono::Utc::now().timestamp_millis()
    }
    fn owner_installation(&mut self) -> Snapshot {
        if !self.on {
            return Unsourced.owner_installation();
        }
        let file = self.published("owner");
        owner_snapshot(file.as_ref(), self.now() as f64)
    }
    fn other_installations(&mut self) -> Vec<Installation> {
        if !self.on {
            return Unsourced.other_installations();
        }
        others(self.published("others").as_ref())
    }
    fn gh(&mut self, path: &str, as_: Option<i64>) -> GhAnswer {
        if !self.on {
            return Unsourced.gh(path, as_);
        }
        // `ghFetch`'s own refusal: a path, never a URL.
        if !path.starts_with('/') || path.starts_with("//") {
            return GhAnswer {
                status: 0,
                body: None,
                error: Some("invalid-path".into()),
                retry_after_ms: None,
            };
        }
        let a = Ask::Github {
            path: path.to_owned(),
            installation: as_,
        };
        if !a.allowed() {
            Unsourced::note("github-path-not-allowed");
            return gh_of(None);
        }
        gh_of(ask(&a))
    }
    fn app_names(&mut self) -> Option<Vec<String>> {
        Unsourced.app_names()
    }
    fn vercel_configured(&mut self) -> bool {
        if !self.on {
            return Unsourced.vercel_configured();
        }
        self.facts()
            .and_then(|f| f.get("vercel"))
            .and_then(Value::as_bool)
            .unwrap_or(false)
    }
    fn vercel(&mut self, path_and_query: &str) -> Got {
        if !self.on {
            return Unsourced.vercel(path_and_query);
        }
        let a = Ask::Vercel {
            path: path_and_query.to_owned(),
        };
        if !a.allowed() {
            Unsourced::note("vercel-path-not-allowed");
            return got_of(None);
        }
        got_of(ask(&a))
    }
}

// ── icons ───────────────────────────────────────────────────────────────────

// A fetch begun before a successful deploy must not refill the cache
// with the preceding image's icon (or a cached miss).
static GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
pub(super) fn forget_icon(app: &str) {
    let mut cache = ICONS.lock().unwrap_or_else(|p| p.into_inner());
    GENERATION.fetch_add(1, std::sync::atomic::Ordering::Release);
    cache.remove(app);
}

/// When each icon (or its absence) was resolved, by app name or site id.
type IconCache = HashMap<String, (Instant, Option<Icon>)>;

/// `appIcon`'s and `siteIcon`'s cache, shared by name and site id as Node's.
static ICONS: std::sync::LazyLock<std::sync::Mutex<IconCache>> =
    std::sync::LazyLock::new(Default::default);

/// How many icon asks run at once: under the reader's eight connections.
const ICON_WIDTH: usize = 4;

fn icon_fetch(url: &str) -> Option<Fetched> {
    fetched(icon_ask(url).and_then(|a| ask(&a)))
}

/// The ask one probe URL is: an app's container or a public origin.
fn icon_ask(url: &str) -> Option<Ask> {
    let path = |rest: &str| {
        if rest.is_empty() {
            "/".to_owned()
        } else {
            rest.to_owned()
        }
    };
    let ask = if let Some(rest) = url.strip_prefix("http://app-") {
        let (name, rest) = rest.split_once(":3000")?;
        Ask::Icon {
            app: Some(name.to_owned()),
            host: None,
            path: path(rest),
        }
    } else {
        let rest = url.strip_prefix("https://")?;
        let (host, rest) = rest.find('/').map_or((rest, ""), |i| rest.split_at(i));
        Ask::Icon {
            app: None,
            host: Some(host.to_owned()),
            path: path(rest),
        }
    };
    ask.allowed().then_some(ask)
}

fn fetched(a: Option<Answer>) -> Option<Fetched> {
    let a = a?;
    Some(Fetched {
        status: a.status?,
        body: a.body()?,
    })
}

impl IconHost for Reader {
    fn get_all(&mut self, urls: &[String]) -> Vec<Option<Fetched>> {
        let mut out = Vec::with_capacity(urls.len());
        for chunk in urls.chunks(ICON_WIDTH) {
            std::thread::scope(|s| {
                let asks: Vec<_> = chunk
                    .iter()
                    .map(|u| s.spawn(move || icon_fetch(u)))
                    .collect();
                out.extend(asks.into_iter().map(|h| h.join().ok().flatten()));
            });
        }
        out
    }
    fn remembered(&mut self, key: &str) -> Option<Option<Icon>> {
        let cache = ICONS.lock().unwrap_or_else(|p| p.into_inner());
        cache
            .get(key)
            .filter(|(at, icon)| at.elapsed() < icons::ttl(icon))
            .map(|(_, icon)| icon.clone())
    }
    fn remember(&mut self, key: &str, icon: Option<Icon>) {
        let mut cache = ICONS.lock().unwrap_or_else(|p| p.into_inner());
        if self.icon_generation != GENERATION.load(std::sync::atomic::Ordering::Acquire) {
            return;
        }
        cache.retain(|_, (at, icon)| at.elapsed() < icons::ttl(icon));
        cache.insert(key.to_owned(), (Instant::now(), icon));
    }
}

/// `appIcon(...) !== null`; no icon without the reader.
pub(super) fn app_has_icon(name: &str, hostname: &str, exposed: bool) -> bool {
    if !configured() {
        return super::reads::no_icon();
    }
    icons::app_icon(&mut Reader::new(), name, hostname, exposed).is_some()
}

/// `siteIcon(...) !== null`; no icon without the reader.
pub(super) fn site_has_icon(id: &str, public_host: &str) -> bool {
    if !configured() {
        return super::reads::no_icon();
    }
    icons::site_icon(&mut Reader::new(), id, public_host).is_some()
}

// ── the box's registry (host/registry.ts) ──────────────────────────────────

const REVISION: &str = "org.opencontainers.image.revision";
const SOURCE: &str = "org.opencontainers.image.source";

/// `imageInfo`'s answer: the digest the reference resolved to, and the labels.
#[derive(Default)]
pub(super) struct Image {
    pub(super) digest: Option<String>,
    pub(super) info: ImageInfo,
}

/// `ARCH`: this machine's architecture in OCI's words.
fn arch() -> &'static str {
    match std::env::consts::ARCH {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        a => a,
    }
}

fn is_digest(v: &Value) -> bool {
    v.as_str().is_some_and(|s| {
        s.strip_prefix("sha256:").is_some_and(|h| {
            h.len() == 64 && h.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        })
    })
}

/// `pull`: a 2xx answer's digest header and JSON body.
fn pull(repo: &str, path: &str) -> Option<(Option<String>, Value)> {
    let a = ask(&Ask::Registry {
        path: format!("/v2/{repo}/{path}"),
    })?;
    a.status.filter(|s| (200..300).contains(s))?;
    Some((a.digest, a.json?))
}

/// `platformEntry`: this machine's image in an index, else the first real one.
fn platform_entry(index: &Value) -> Option<&Value> {
    let images: Vec<&Value> = index["manifests"]
        .as_array()?
        .iter()
        .filter(|d| {
            is_digest(&d["digest"])
                && d["platform"]["os"].as_str() != Some("unknown")
                && d["annotations"]["vnd.docker.reference.type"].as_str()
                    != Some("attestation-manifest")
        })
        .collect();
    images
        .iter()
        .find(|d| {
            d["platform"]["os"].as_str() == Some("linux")
                && d["platform"]["architecture"].as_str() == Some(arch())
        })
        .or(images.first())
        .copied()
}

/// `pick`: the first non-empty value of `key`, searching the sets in order.
fn pick(key: &str, sets: &[&Value]) -> Option<String> {
    sets.iter()
        .find_map(|s| s[key].as_str().filter(|v| !v.is_empty()).map(str::to_owned))
}

/// `imageInfo(repo, reference)`: best-effort, every failure an empty answer.
pub(super) fn image_info(repo: &str, reference: &str) -> Image {
    let Some((digest, top)) = pull(repo, &format!("manifests/{reference}")) else {
        return Image::default();
    };
    let null = Value::Null;
    let (manifest, annotations): (Option<Value>, Vec<Value>) = if top["manifests"].is_array() {
        let entry = platform_entry(&top).cloned();
        let inner = entry
            .as_ref()
            .and_then(|e| e["digest"].as_str())
            .and_then(|t| pull(repo, &format!("manifests/{t}")))
            .map(|(_, m)| m);
        let sets = vec![
            inner
                .as_ref()
                .map_or(null.clone(), |m| m["annotations"].clone()),
            entry
                .as_ref()
                .map_or(null.clone(), |e| e["annotations"].clone()),
            top["annotations"].clone(),
        ];
        (inner, sets)
    } else {
        let sets = vec![top["annotations"].clone()];
        (Some(top), sets)
    };
    let config = manifest
        .as_ref()
        .map(|m| &m["config"]["digest"])
        .filter(|d| is_digest(d))
        .and_then(|d| pull(repo, &format!("blobs/{}", d.as_str().unwrap_or_default())))
        .map(|(_, c)| c);
    let labels = config.as_ref().map_or(&null, |c| &c["config"]["Labels"]);
    let sets: Vec<&Value> = std::iter::once(labels).chain(annotations.iter()).collect();
    Image {
        digest,
        info: ImageInfo {
            revision: pick(REVISION, &sets),
            source_url: pick(SOURCE, &sets),
            created_at: config
                .as_ref()
                .and_then(|c| c["created"].as_str())
                .filter(|s| !s.is_empty())
                .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
                .map(|d| d.timestamp_millis()),
        },
    }
}

// ── GitHub contents (core/github-app.ts `repoFileExists`) ──────────────────

/// `repoFileExists(fullName, path)`.
pub(super) fn repo_file(full_name: &str, path: &str) -> RepoFile {
    let owner_name = full_name.split_once('/').filter(|(o, n)| {
        let ok = |s: &str| {
            !s.is_empty()
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
        };
        ok(o) && ok(n)
    });
    if owner_name.is_none() {
        return RepoFile::Unknown;
    }
    let encoded: Vec<String> = path.split('/').map(encode_component).collect();
    let r = Reader::new().gh(
        &format!("/repos/{full_name}/contents/{}", encoded.join("/")),
        None,
    );
    match r.status {
        200 => RepoFile::Present,
        404 => RepoFile::Absent,
        _ => RepoFile::Unknown,
    }
}

/// `encodeURIComponent`.
fn encode_component(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_owners_name_is_the_one_github_says_now() {
        let said = |v| owner_login(Some(&v));
        let doc = json!({"account":{"login":"new-name","id":12}});
        assert_eq!(
            said(json!({"published":true,"owner":{"document":doc}})).as_deref(),
            Some("new-name")
        );
        assert_eq!(
            said(json!({"published":false,"owner":{"document":doc}})),
            None
        );
        assert_eq!(said(json!({"published":true,"owner":null})), None);
        let odd = json!({"account":{"login":"a/b","id":12}});
        assert_eq!(
            said(json!({"published":true,"owner":{"document":odd}})),
            None
        );
    }

    #[test]
    fn webhook_uses_only_positive_ids_from_fresh_owner_metadata() {
        let now = chrono::Utc::now().timestamp_millis();
        let mut reader = Reader::new();
        reader.on = true;
        let doc = json!({"version":1,"state":"ok","installationId":9001,"mintedAt":"m"});
        let file = json!({"mtimeMs":now,"document":doc});
        reader.facts = Some(None);
        assert_eq!(reader.webhook_installation(), None);
        reader.facts = Some(Some(json!({"published":true,"owner":file})));
        assert_eq!(reader.webhook_installation(), Some(Some(9001)));
        for bad in [
            json!({"published":false,"owner":file}),
            json!({"published":true,"owner":null}),
            json!({"published":true,"owner":{"mtimeMs":0,"document":doc}}),
            json!({"published":true,"owner":{"document":doc}}),
        ] {
            reader.facts = Some(Some(bad));
            assert_eq!(reader.webhook_installation(), Some(None));
        }
        for (key, value) in [
            ("state", json!("not-installed")),
            ("state", json!("error")),
            ("installationId", json!(0)),
            ("installationId", json!(-2)),
            ("installationId", json!("bad")),
        ] {
            let mut bad = file.clone();
            bad["document"][key] = value;
            reader.facts = Some(Some(json!({"published":true,"owner":bad})));
            assert_eq!(reader.webhook_installation(), Some(None));
        }
    }

    #[test]
    fn the_owner_s_file_decodes_as_node_s_and_its_age_is_its_staleness() {
        let doc = json!({"version": 1, "state": "ok", "installationId": 9,
            "account": {"login": "o", "id": 1}, "repositorySelection": "all",
            "hasToken": true, "expiresAt": "2030-01-01T00:00:00Z", "mintedAt": "m"});
        let now = 10.0 * MAX_AGE_MS;
        let fresh = owner_snapshot(
            Some(&json!({"mtimeMs": now - 1000.0, "document": doc})),
            now,
        );
        assert!(fresh.available && !fresh.stale);
        assert_eq!(fresh.data.token.as_deref(), Some(WITHHELD));
        assert_eq!(fresh.data.missing_permissions, Vec::<String>::new());
        assert_eq!(fresh.data.reason, None);
        let old = owner_snapshot(Some(&json!({"mtimeMs": 0.0, "document": doc})), now);
        assert!(old.available && old.stale);

        for bad in [
            json!({"mtimeMs": 1, "document": {"version": 2, "state": "ok", "mintedAt": "m"}}),
            json!({"mtimeMs": 1, "document": {"version": 1, "state": "untrusted", "mintedAt": "m"}}),
            json!({"mtimeMs": 1, "document": {"version": 1, "state": "ok"}}),
            json!({"mtimeMs": 1, "document": {"version": 1, "state": "ok", "mintedAt": "m", "reason": 3}}),
            Value::Null,
        ] {
            let s = owner_snapshot(Some(&bad), now);
            assert!(!s.available && !s.stale, "{bad}");
            assert_eq!(s.data, no_installation());
        }
        assert!(!owner_snapshot(None, now).available);
    }

    #[test]
    fn the_others_file_is_all_or_nothing() {
        let entry = |state: &str| {
            json!({"state": state, "installationId": 4, "account": {"login": "x", "id": 2},
                   "hasToken": false, "mintedAt": "m"})
        };
        let file = |list: Vec<Value>| json!({"mtimeMs": 1, "document": {"version": 1, "installations": list}});
        let got = others(Some(&file(vec![entry("ok"), entry("untrusted")])));
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].token, None);
        assert_eq!(got[1].state, "untrusted");
        assert!(others(Some(&file(vec![entry("ok"), entry("not-installed")]))).is_empty());
        assert!(others(None).is_empty());
    }

    #[test]
    fn answers_map_as_node_s_fetches() {
        let answer = |status: Option<u16>, error: Option<&str>, json: Option<Value>| Answer {
            status,
            error: error.map(str::to_owned),
            retry_after_ms: None,
            digest: None,
            json,
            bytes: None,
        };
        assert_eq!(
            got_of(Some(answer(Some(200), None, Some(json!([]))))),
            Ok(json!([]))
        );
        assert_eq!(
            got_of(Some(answer(Some(404), None, Some(json!({}))))),
            Err(offbox::Failure {
                status: Some(404),
                error: None
            })
        );
        assert_eq!(
            got_of(Some(answer(Some(200), Some("malformed"), None))),
            Err(offbox::Failure {
                status: None,
                error: Some("malformed".into())
            })
        );
        assert_eq!(
            got_of(Some(answer(None, Some("timeout"), None))),
            Err(offbox::Failure {
                status: None,
                error: Some("timeout".into())
            })
        );
        assert_eq!(
            got_of(None),
            Err(offbox::Failure {
                status: None,
                error: Some("unreachable".into())
            })
        );
        let gh = gh_of(Some(answer(None, Some("no-token"), None)));
        assert_eq!((gh.status, gh.error.as_deref()), (0, Some("no-token")));
        let gh = gh_of(Some(answer(Some(401), None, None)));
        assert_eq!((gh.status, gh.error, gh.body), (401, None, None));
    }

    #[test]
    fn a_probe_url_is_one_allowed_icon_ask() {
        let app = |a: &str, p: &str| Ask::Icon {
            app: Some(a.into()),
            host: None,
            path: p.into(),
        };
        let site = |h: &str, p: &str| Ask::Icon {
            app: None,
            host: Some(h.into()),
            path: p.into(),
        };
        assert_eq!(icon_ask("http://app-iris:3000"), Some(app("iris", "/")));
        assert_eq!(
            icon_ask("http://app-iris:3000/icon.svg"),
            Some(app("iris", "/icon.svg"))
        );
        assert_eq!(
            icon_ask("https://iris.example.org"),
            Some(site("iris.example.org", "/"))
        );
        assert_eq!(
            icon_ask("https://iris.example.org/a/b.png"),
            Some(site("iris.example.org", "/a/b.png"))
        );
        for no in [
            "http://app-Iris:3000/",
            "http://other:3000/",
            "https://localhost/x",
            "ftp://a.b/",
        ] {
            assert_eq!(icon_ask(no), None, "{no}");
        }
    }

    #[test]
    fn an_index_picks_this_machine_s_image_and_never_an_attestation() {
        let d = |c: char| format!("sha256:{}", c.to_string().repeat(64));
        let index = json!({"manifests": [
            {"digest": d('a'), "platform": {"os": "unknown", "architecture": "unknown"}},
            {"digest": d('b'), "platform": {"os": "linux", "architecture": "nope"},
             "annotations": {"vnd.docker.reference.type": "attestation-manifest"}},
            {"digest": d('c'), "platform": {"os": "linux", "architecture": "nope"}},
            {"digest": d('d'), "platform": {"os": "linux", "architecture": arch()}},
        ]});
        assert_eq!(platform_entry(&index).unwrap()["digest"], json!(d('d')));
        let other = json!({"manifests": [
            {"digest": "sha256:short", "platform": {"os": "linux", "architecture": arch()}},
            {"digest": d('c'), "platform": {"os": "linux", "architecture": "nope"}},
        ]});
        assert_eq!(platform_entry(&other).unwrap()["digest"], json!(d('c')));
        assert!(platform_entry(&json!({"manifests": []})).is_none());
    }

    #[test]
    fn labels_win_over_annotations_and_empty_values_are_skipped() {
        let labels = json!({(REVISION): "", (SOURCE): "https://github.com/o/r"});
        let inner = json!({(REVISION): "abc"});
        let sets = [&labels, &Value::Null, &inner];
        assert_eq!(pick(REVISION, &sets).as_deref(), Some("abc"));
        assert_eq!(
            pick(SOURCE, &sets).as_deref(),
            Some("https://github.com/o/r")
        );
        assert_eq!(pick("missing", &sets), None);
    }

    #[test]
    fn a_path_segment_is_encoded_as_encode_uri_component() {
        assert_eq!(encode_component("railpack.json"), "railpack.json");
        assert_eq!(encode_component("a b+c%"), "a%20b%2Bc%25");
        assert_eq!(repo_file("not a repo", "x"), RepoFile::Unknown);
    }
}
