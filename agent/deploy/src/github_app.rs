//! Settings › Accounts › GitHub App and its trusted accounts: the nine
//! `settings.*` operations of card 6.8 and the `GET /settings/github/callback`
//! route (app/src/core/settings/github-app.ts, core/site/trusted-accounts.ts,
//! lib/github-app.ts, server/settings.ts).
//!
//! The box registers its own App through GitHub's manifest flow: `start`
//! keeps only the hash of a random state, bound to who started and to the
//! owner's account id, for an hour; the callback compares and consumes it,
//! exchanges GitHub's single-use code for the App's credentials, has them
//! sealed for the vault and applied beside the App's public ids in site.json.
//! A refused Apply keeps the ciphertext (never the plaintext) to retry or
//! discard. Every effect is the host's: the settings store, the committed
//! site, GitHub, the seal and the Apply.
//!
//! The private key, the two secrets and the code pass through here only on
//! their way to the seal: no answer, error or log line carries them.
//!
//! Finishing runs one at a time, as Node's in-process lock makes it: read,
//! compare and consume the creation record must not interleave between two
//! callbacks. The lock is the ledger's (`deploy_locks`, `FINISH_LOCK`), so it
//! holds across connections too. A holder gets `FINISH_LOCK_MS`; after that a
//! waiting callback takes it over, and the old holder, checking before each
//! side effect, stops with `unknown` instead of acting on what it had.
use crate::decode::{self, js_len, DecodeError};
use crate::js;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

pub const APP_NAME_MAX: usize = 34;
const CREATION_TTL_MS: i64 = 60 * 60_000;
pub const GITHUB_APP_FILE: &str = "vault/github-app.sops";
pub const VAULT_NAME: &str = "github-app";
const PEM_HEAD: &str = "-----BEGIN RSA PRIVATE KEY-----";
const PEM_FOOT: &str = "-----END RSA PRIVATE KEY-----";
const PEM_MAX: usize = 16_384;
const REASON_MAX: usize = 240;
/// Node's `FINISH_LOCK_MS`: how long a finish may hold the lock.
pub const FINISH_LOCK_MS: i64 = 120_000;
/// The ledger lock's name.
pub const FINISH_LOCK: &str = "github-app-finish";
/// A waiter looks again this often (Node wakes on the release itself).
pub const FINISH_POLL_MS: i64 = 100;

/// lib/github-app.ts `GITHUB_APP_PERMISSIONS`, in its order.
pub const PERMISSIONS: [(&str, &str); 8] = [
    ("actions", "read"),
    ("pages", "read"),
    ("contents", "read"),
    ("metadata", "read"),
    ("checks", "write"),
    ("deployments", "write"),
    ("pull_requests", "write"),
    ("administration", "write"),
];
/// `GITHUB_APP_EVENTS`.
pub const EVENTS: [&str; 3] = ["push", "repository", "workflow_job"];

/// The two settings keys (lib/repo/settings.ts `SETTING_KEYS`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Key {
    #[serde(rename = "github.app.creation")]
    Creation,
    #[serde(rename = "github.app.pendingApply")]
    PendingApply,
}

/// site.json `github.app`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SiteGithubApp {
    pub id: i64,
    pub slug: String,
    pub client_id: String,
    pub html_url: String,
    pub owner: String,
    pub owner_id: i64,
}

/// site.json `github.trustedAccounts[]`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrustedAccount {
    pub login: String,
    pub id: i64,
}

/// What these operations read of a site document.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SiteGithub {
    pub app: Option<SiteGithubApp>,
    pub trusted_accounts: Vec<TrustedAccount>,
    pub base_domain: String,
    pub control_plane: String,
}

/// The token minter's installation file (host/github-token.ts
/// `GithubInstallation`), in its order.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Installation {
    pub version: u8,
    pub state: String,
    pub reason: Option<String>,
    pub installation_id: Option<i64>,
    pub account: Option<TrustedAccount>,
    pub repository_selection: Option<String>,
    pub token: Option<String>,
    pub expires_at: Option<String>,
    pub missing_permissions: Vec<String>,
    pub minted_at: String,
}

/// A snapshot read of the installation file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    pub available: bool,
    pub stale: bool,
    pub data: Installation,
}

/// `getJsonResult`'s answer: the parsed body, or the status (None when
/// nothing answered).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum JsonReply {
    Ok(Value),
    Status(Option<u16>),
}

/// The one conversion request: its body, a refusal, a timeout or a reply
/// that could not be read.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Conversion {
    Body(Value),
    Status(u16),
    Timeout,
    Unreadable,
}

/// What is sealed for the vault.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Credentials {
    pub pem: String,
    pub webhook_secret: String,
    pub client_secret: String,
}

/// The host failed where Node would throw: the operation fails as a whole.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Threw;

pub type Done<T> = Result<T, Threw>;

pub trait GithubAppHost {
    fn now(&mut self) -> i64;
    /// 32 random bytes, base64url.
    fn random_state(&mut self) -> String;
    /// The site the request runs under (`ctx.site`): its owner and domain.
    fn site_owner(&mut self) -> String;
    fn site_base_domain(&mut self) -> String;
    fn read(&mut self, key: Key) -> Done<Option<Value>>;
    fn write(&mut self, key: Key, value: Value) -> Done<()>;
    fn delete(&mut self, key: Key) -> Done<()>;
    /// The committed site.json, None when there is none to read.
    fn committed_site(&mut self) -> Done<Option<SiteGithub>>;
    /// The control plane's hostname as the site identity derives it.
    fn control_plane_hostname(&mut self) -> Done<Option<String>>;
    /// Why a secret Apply cannot run now, or None.
    fn secret_apply_blocker(&mut self) -> Done<Option<String>>;
    /// GET /users/<login>, anonymous, with Node's retry ladder.
    fn owner(&mut self, login: &str) -> Done<JsonReply>;
    /// POST /app-manifests/<code>/conversions, once.
    fn convert(&mut self, code: &str) -> Conversion;
    fn seal(&mut self, credentials: &Credentials) -> Done<Result<String, String>>;
    /// The secret Apply; `site` is the github section to write beside it.
    /// Err: the Apply could not be requested.
    fn secret_apply(
        &mut self,
        actor: &str,
        ciphertext: &str,
        site: Option<&SiteGithub>,
    ) -> Result<Result<String, String>, Threw>;
    fn installation(&mut self) -> Done<Snapshot>;
    fn log(&mut self, line: &str);
    /// `Ledger::take_lock(FINISH_LOCK, holder, now, FINISH_LOCK_MS)`.
    fn take_finish(&mut self, holder: &str, now: i64) -> Done<Option<i64>>;
    /// `Ledger::holds_lock(FINISH_LOCK, holder)`.
    fn holds_finish(&mut self, holder: &str) -> Done<bool>;
    /// `Ledger::release_lock(FINISH_LOCK, holder)`.
    fn release_finish(&mut self, holder: &str) -> Done<()>;
    /// Block for `ms` milliseconds.
    fn sleep(&mut self, ms: i64);
}

/// `Result<T>` as lib/result.ts writes it.
pub fn result<T: Serialize>(r: &Result<T, String>) -> Value {
    match r {
        Ok(v) => json!({ "ok": true, "value": v }),
        Err(reason) => json!({ "ok": false, "reason": reason }),
    }
}

// ── pure checks ────────────────────────────────────────────────────────────

/// Why GitHub would refuse this App name, or None.
pub fn app_name_error(name: &str) -> Option<String> {
    if name.is_empty() {
        return Some("Give the App a name.".into());
    }
    if name.chars().count() > APP_NAME_MAX {
        return Some(format!(
            "GitHub allows at most {APP_NAME_MAX} characters in an App name."
        ));
    }
    let mut chars = name.chars();
    let first = chars.next().is_some_and(|c| c.is_ascii_alphanumeric());
    if !first || !chars.all(|c| c.is_ascii_alphanumeric() || " ._-".contains(c)) {
        return Some(
            "Use letters, digits, spaces, dots, dashes and underscores, starting with a letter or digit."
                .into(),
        );
    }
    None
}

/// `daedalus-<first label of the base domain>`.
pub fn default_app_name(base_domain: &str) -> String {
    let label: String = base_domain
        .split('.')
        .next()
        .unwrap_or("")
        .to_lowercase()
        .chars()
        .filter(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == '-')
        .collect();
    let name = if label.is_empty() {
        "daedalus".to_owned()
    } else {
        format!("daedalus-{label}")
    };
    // Only [a-z0-9-] is left, so a character is a UTF-16 unit.
    let cut: String = name.chars().take(APP_NAME_MAX).collect();
    cut.trim_end_matches('-').to_owned()
}

fn pem_lines(raw: &str) -> Vec<String> {
    let lf = raw.replace("\r\n", "\n").replace('\r', "\n");
    js::trim(&lf)
        .split('\n')
        .map(|l| js::trim(l).to_owned())
        .collect()
}

/// Why this is not a GitHub App private key (PKCS#1 RSA PEM), or None.
/// Never repeats the key.
pub fn pem_error(raw: &str) -> Option<String> {
    if js::trim(raw).is_empty() {
        return Some("Paste the private key.".into());
    }
    if js_len(raw) > PEM_MAX {
        return Some("That is longer than any GitHub App private key.".into());
    }
    let lines = pem_lines(raw);
    if lines.first().map(String::as_str) != Some(PEM_HEAD)
        || lines.last().map(String::as_str) != Some(PEM_FOOT)
        || lines.len() < 2
    {
        return Some(format!(
            "Paste the whole key, from {PEM_HEAD} to {PEM_FOOT}."
        ));
    }
    let body = &lines[1..lines.len() - 1];
    let line_ok = |l: &String| {
        let data = l.trim_end_matches('=');
        l.len() - data.len() <= 2
            && !data.is_empty()
            && data
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/')
    };
    if body.is_empty() || !body.iter().all(line_ok) {
        return Some("The lines between the header and the footer are not a key.".into());
    }
    match rsa_modulus_bits(&body.concat()) {
        None => Some("That does not read as an RSA private key.".into()),
        Some(bits) if bits < 2048 => Some("That RSA key is shorter than any GitHub issues.".into()),
        Some(_) => None,
    }
}

/// The modulus length of a PKCS#1 `RSAPrivateKey` (a DER SEQUENCE of nine
/// INTEGERs, version first), or None when the bytes are not one.
fn rsa_modulus_bits(b64: &str) -> Option<usize> {
    use base64::{engine::general_purpose::STANDARD, Engine};
    let der = STANDARD.decode(b64).ok()?;
    fn item(d: &[u8], tag: u8) -> Option<(&[u8], &[u8])> {
        if d.first()? != &tag {
            return None;
        }
        let first = *d.get(1)?;
        let (len, head) = if first < 0x80 {
            (first as usize, 2)
        } else {
            let n = (first & 0x7f) as usize;
            if n == 0 || n > 4 {
                return None;
            }
            let mut len = 0usize;
            for i in 0..n {
                len = (len << 8) | *d.get(2 + i)? as usize;
            }
            (len, 2 + n)
        };
        let end = head.checked_add(len)?;
        Some((d.get(head..end)?, d.get(end..)?))
    }
    let (seq, rest) = item(&der, 0x30)?;
    if !rest.is_empty() {
        return None;
    }
    let mut ints = Vec::new();
    let mut cur = seq;
    while !cur.is_empty() {
        let (int, next) = item(cur, 0x02)?;
        if int.is_empty() {
            return None;
        }
        ints.push(int);
        cur = next;
    }
    if ints.len() != 9 || ints[0] != [0] {
        return None;
    }
    let modulus = ints[1];
    let skip = modulus.iter().take_while(|b| **b == 0).count();
    let m = &modulus[skip..];
    let first = *m.first()?;
    Some((m.len() - 1) * 8 + (8 - first.leading_zeros() as usize))
}

/// The key as it is sealed: LF line ends, no stray indentation, one newline at the end.
pub fn sealable_pem(raw: &str) -> String {
    format!("{}\n", pem_lines(raw).join("\n"))
}

fn secret_error(label: &str, value: &str) -> Option<String> {
    if value.is_empty() {
        return Some(format!("Enter the new {label}."));
    }
    if value != js::trim(value) {
        return Some(format!("The {label} starts or ends with whitespace."));
    }
    if js_len(value) > 256 {
        return Some(format!("The {label} is longer than GitHub allows."));
    }
    None
}

fn code_shape(code: &str) -> bool {
    (1..=128).contains(&code.len())
        && code
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// Why the App GitHub registered is not the manifest's, or None: exactly its
/// permissions and events. Names permissions and events only.
pub fn grant_error(raw: &Value) -> Option<String> {
    let Some(perms) = raw.get("permissions").and_then(Value::as_object) else {
        return Some("the reply carries no permissions".into());
    };
    if !raw.is_object() {
        return Some("the reply carries no permissions".into());
    }
    let mut got: Vec<String> = perms
        .iter()
        .map(|(k, v)| format!("{k}={}", js::string_of(v)))
        .collect();
    js::sort_utf16(&mut got);
    let mut want: Vec<String> = PERMISSIONS
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect();
    js::sort_utf16(&mut want);
    let (got, want) = (got.join(","), want.join(","));
    if got != want {
        return Some(format!(
            "permissions {got} differ from the manifest's {want}"
        ));
    }
    let Some(events) = raw.get("events").and_then(Value::as_array).and_then(|a| {
        a.iter()
            .map(|e| e.as_str().map(str::to_owned))
            .collect::<Option<Vec<_>>>()
    }) else {
        return Some("the reply carries no events".into());
    };
    let mut got: Vec<String> = Vec::new();
    for e in events {
        if !got.contains(&e) {
            got.push(e);
        }
    }
    js::sort_utf16(&mut got);
    let mut want: Vec<String> = EVENTS.iter().map(|e| e.to_string()).collect();
    js::sort_utf16(&mut want);
    let (got, want) = (got.join(","), want.join(","));
    if got != want {
        return Some(format!("events {got} differ from the manifest's {want}"));
    }
    None
}

/// The manifest GitHub's App-creation form is POSTed (lib/github-app.ts
/// `buildManifest`), in its key order.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Manifest {
    pub name: String,
    pub url: String,
    pub hook_attributes: HookAttributes,
    pub redirect_url: String,
    pub setup_url: String,
    pub setup_on_update: bool,
    pub public: bool,
    pub default_permissions: Permissions,
    pub default_events: [&'static str; 3],
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct HookAttributes {
    pub url: String,
    pub active: bool,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Permissions {
    actions: &'static str,
    pages: &'static str,
    contents: &'static str,
    metadata: &'static str,
    checks: &'static str,
    deployments: &'static str,
    pull_requests: &'static str,
    administration: &'static str,
}

pub fn build_manifest(name: &str, base_domain: &str, control_plane_host: &str) -> Manifest {
    let origin = format!("https://{control_plane_host}");
    Manifest {
        name: name.to_owned(),
        url: origin.clone(),
        hook_attributes: HookAttributes {
            url: format!("https://hooks.{base_domain}/api/github/webhook"),
            active: true,
        },
        redirect_url: format!("{origin}/settings/github/callback"),
        setup_url: format!("{origin}/settings?tab=accounts"),
        setup_on_update: true,
        public: false,
        default_permissions: Permissions {
            actions: "read",
            pages: "read",
            contents: "read",
            metadata: "read",
            checks: "write",
            deployments: "write",
            pull_requests: "write",
            administration: "write",
        },
        default_events: EVENTS,
    }
}

pub fn install_url(slug: &str) -> String {
    format!(
        "https://github.com/apps/{}/installations/new",
        js::encode_uri_component(slug)
    )
}

fn sha256_hex(s: &str) -> String {
    Sha256::digest(s.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn int(v: Option<&Value>) -> Option<i64> {
    let n = v?.as_f64()?;
    (n.fract() == 0.0 && n.abs() < 9_007_199_254_740_992.0).then_some(n as i64)
}

// ── stored records ─────────────────────────────────────────────────────────

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CreationRecord {
    state_hash: String,
    actor: String,
    owner_id: i64,
    expires_at: i64,
    replace: bool,
}

fn creation_of(v: &Value) -> Option<CreationRecord> {
    let o = v.as_object()?;
    let hash = o.get("stateHash")?.as_str()?;
    if hash.len() != 64
        || !hash
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return None;
    }
    Some(CreationRecord {
        state_hash: hash.to_owned(),
        actor: o.get("actor")?.as_str()?.to_owned(),
        owner_id: int(o.get("ownerId"))?,
        expires_at: int(o.get("expiresAt"))?,
        replace: o.get("replace")?.as_bool()?,
    })
}

/// A created App whose Apply was refused: ciphertext only, and the App it
/// was created to follow.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PendingApply {
    ciphertext: String,
    github: SiteGithubApp,
    at: String,
    reason: String,
    replace: bool,
    prior_app_id: Option<i64>,
}

fn app_of(v: &Value) -> Option<SiteGithubApp> {
    let o = v.as_object()?;
    Some(SiteGithubApp {
        id: int(o.get("id"))?,
        slug: o.get("slug")?.as_str()?.to_owned(),
        client_id: o.get("clientId")?.as_str()?.to_owned(),
        html_url: o.get("htmlUrl")?.as_str()?.to_owned(),
        owner: o.get("owner")?.as_str()?.to_owned(),
        owner_id: int(o.get("ownerId"))?,
    })
}

fn pending_of(v: &Value) -> Option<PendingApply> {
    let o = v.as_object()?;
    Some(PendingApply {
        ciphertext: o.get("ciphertext")?.as_str()?.to_owned(),
        github: app_of(o.get("github")?)?,
        at: o.get("at")?.as_str()?.to_owned(),
        reason: o.get("reason")?.as_str()?.to_owned(),
        replace: o.get("replace")?.as_bool()?,
        prior_app_id: match o.get("priorAppId")? {
            Value::Null => None,
            v => Some(int(Some(v))?),
        },
    })
}

/// The settings adapter is private to the controller. Refuse extra fields
/// and raw credentials before committing an interrupted creation. Recipient
/// and plaintext checks still happen at the seal, before the Apply attempt.
pub(crate) fn valid_setting(key: Key, value: &Value) -> bool {
    match key {
        Key::Creation => {
            creation_of(value)
                .and_then(|v| serde_json::to_value(v).ok())
                .as_ref()
                == Some(value)
        }
        Key::PendingApply => {
            let Some(p) = pending_of(value) else {
                return false;
            };
            let Ok(doc) = serde_json::from_str::<Value>(&p.ciphertext) else {
                return false;
            };
            let encrypted = |v: &Value| {
                v.as_str()
                    .is_some_and(|s| s.starts_with("ENC[AES256_GCM,") && s.ends_with(']'))
            };
            doc.as_object().is_some_and(|o| o.len() == 4)
                && ["pem", "webhookSecret", "clientSecret"]
                    .iter()
                    .all(|k| encrypted(&doc[*k]))
                && encrypted(&doc["sops"]["mac"])
                && serde_json::to_value(p).ok().as_ref() == Some(value)
        }
    }
}

fn pending(host: &mut dyn GithubAppHost) -> Done<Option<PendingApply>> {
    Ok(host.read(Key::PendingApply)?.as_ref().and_then(pending_of))
}

// ── the inputs (server/settings.ts validators) ─────────────────────────────

fn str_max<'a>(v: Option<&'a Value>, path: &str, max: usize) -> Result<&'a str, DecodeError> {
    let s = decode::string(v, path)?;
    if js_len(s) > max {
        return decode::err(path, format!("expected at most {max} characters"));
    }
    Ok(s)
}

/// `{ name, replace? }`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StartInput {
    pub name: String,
    pub replace: bool,
}
pub fn start_input(v: &Value) -> Result<StartInput, DecodeError> {
    let o = decode::object(Some(v), "")?;
    let name = str_max(o.get("name"), "name", 200)?.to_owned();
    let replace = match o.get("replace") {
        None => false,
        r => decode::boolean(r, "replace")?,
    };
    Ok(StartInput { name, replace })
}

/// `{ pem, webhookSecret, clientSecret }`. Errors name the field, never its value.
pub fn key_input(v: &Value) -> Result<Credentials, DecodeError> {
    let o = decode::object(Some(v), "")?;
    Ok(Credentials {
        pem: str_max(o.get("pem"), "pem", 16_384)?.to_owned(),
        webhook_secret: str_max(o.get("webhookSecret"), "webhookSecret", 1024)?.to_owned(),
        client_secret: str_max(o.get("clientSecret"), "clientSecret", 1024)?.to_owned(),
    })
}

/// `int` (lib/contract/decode.ts): a whole number below 2^53.
pub fn int_field(v: &Value, key: &str) -> Result<i64, DecodeError> {
    let o = decode::object(Some(v), "")?;
    let n = o.get(key);
    match n {
        Some(Value::Number(_)) => int(n).map(|i| if i == 0 { 0 } else { i }).map_or_else(
            || {
                decode::err(
                    key,
                    format!(
                        "expected a whole number below 2^53, got {}",
                        js::string_of(n.unwrap())
                    ),
                )
            },
            Ok,
        ),
        other => decode::err(
            key,
            format!("expected a whole number, got {}", decode::kind(other)),
        ),
    }
}

// ── start ──────────────────────────────────────────────────────────────────

/// What the page POSTs to github.com.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Start {
    pub action: String,
    pub manifest: String,
    pub state: String,
}

const WAITING: &str = "A created App is still waiting for its Apply. Retry or discard that first.";

fn control_plane_host(host: &mut dyn GithubAppHost, site: &SiteGithub) -> Done<Option<String>> {
    if !site.control_plane.is_empty() && !site.base_domain.is_empty() {
        return Ok(Some(format!("{}.{}", site.control_plane, site.base_domain)));
    }
    host.control_plane_hostname()
}

/// `settings.start_github_app`.
pub fn start(
    host: &mut dyn GithubAppHost,
    actor: &str,
    input: &StartInput,
) -> Done<Result<Start, String>> {
    let name = js::trim(&input.name).to_owned();
    if let Some(bad) = app_name_error(&name) {
        return Ok(Err(bad));
    }
    if pending(host)?.is_some() {
        return Ok(Err(WAITING.into()));
    }
    if let Some(blocked) = host.secret_apply_blocker()? {
        return Ok(Err(blocked));
    }
    let Some(site) = host.committed_site()? else {
        return Ok(Err(
            "There is no committed site.json to record the App in. Write it from the Site tab first."
                .into(),
        ));
    };
    if let (Some(existing), false) = (&site.app, input.replace) {
        return Ok(Err(format!(
            "This home already has a GitHub App, {}.",
            existing.slug
        )));
    }
    let Some(cp_host) = control_plane_host(host, &site)? else {
        return Ok(Err(
            "The control plane\u{2019}s address is not known yet, so GitHub would have nowhere to send you back."
                .into(),
        ));
    };
    let login = host.site_owner();
    let owner = match host.owner(&login)? {
        JsonReply::Status(None) => {
            return Ok(Err("GitHub did not answer. Nothing changed.".into()))
        }
        JsonReply::Status(Some(404)) => {
            return Ok(Err(format!("GitHub has no account named {login}.")))
        }
        JsonReply::Status(Some(s)) => {
            return Ok(Err(format!(
                "GitHub answered {s} when asked about {login}. Nothing changed."
            )))
        }
        JsonReply::Ok(v) => v,
    };
    let (Some(id), Some(found), Some(kind)) = (
        owner.get("id").and_then(Value::as_f64),
        owner.get("login").and_then(Value::as_str),
        owner.get("type").and_then(Value::as_str),
    ) else {
        return Ok(Err(format!(
            "GitHub's answer about {login} was missing its account id."
        )));
    };
    if found.to_lowercase() != login.to_lowercase() {
        return Ok(Err(format!("GitHub answered for {found}, not {login}.")));
    }
    let state = host.random_state();
    let record = CreationRecord {
        state_hash: sha256_hex(&state),
        actor: actor.to_owned(),
        owner_id: id as i64,
        expires_at: host.now() + CREATION_TTL_MS,
        replace: input.replace,
    };
    host.write(
        Key::Creation,
        serde_json::to_value(&record).expect("a record"),
    )?;
    let path = if kind == "Organization" {
        format!(
            "https://github.com/organizations/{}/settings/apps/new",
            js::encode_uri_component(found)
        )
    } else {
        "https://github.com/settings/apps/new".to_owned()
    };
    let manifest = build_manifest(&name, &site.base_domain, &cp_host);
    Ok(Ok(Start {
        action: format!("{path}?state={}", js::encode_uri_component(&state)),
        manifest: serde_json::to_string(&manifest).expect("a manifest"),
        state,
    }))
}

// ── finish ─────────────────────────────────────────────────────────────────

/// Why the callback did not create an App: a code from a fixed set, which
/// the redirect carries; `reason` is for the server log only.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "camelCase")]
pub enum Finish {
    Created { id: String },
    Pending { code: String, reason: String },
    Failed { code: String, reason: String },
}

fn failed(code: &str, reason: impl Into<String>) -> Finish {
    Finish::Failed {
        code: code.into(),
        reason: reason.into(),
    }
}

struct Converted {
    app: SiteGithubApp,
    pem: String,
    webhook_secret: String,
    client_secret: String,
}

/// The conversion reply, or None; says nothing about what it found.
fn read_conversion(raw: &Value) -> Option<Converted> {
    let o = raw.as_object()?;
    let owner = o.get("owner")?.as_object()?;
    let id = o.get("id")?.as_f64()?;
    let slug = o.get("slug")?.as_str()?;
    let mut sc = slug.bytes();
    if !sc
        .next()
        .is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        || !sc.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    {
        return None;
    }
    let html_url = o.get("html_url")?.as_str()?;
    if !html_url.starts_with("https://github.com/") {
        return None;
    }
    Some(Converted {
        app: SiteGithubApp {
            id: id as i64,
            slug: slug.to_owned(),
            client_id: o.get("client_id")?.as_str()?.to_owned(),
            html_url: html_url.to_owned(),
            owner: owner.get("login")?.as_str()?.to_owned(),
            owner_id: owner.get("id")?.as_f64()? as i64,
        },
        pem: o.get("pem")?.as_str()?.to_owned(),
        webhook_secret: o.get("webhook_secret")?.as_str()?.to_owned(),
        client_secret: o.get("client_secret")?.as_str()?.to_owned(),
    })
}

fn convert(host: &mut dyn GithubAppHost, code: &str) -> Result<Converted, (&'static str, String)> {
    let raw = match host.convert(code) {
        Conversion::Status(s) => {
            return Err((
                "conversion-failed",
                format!("GitHub answered the conversion with {s}."),
            ))
        }
        Conversion::Timeout => {
            return Err((
                "conversion-timeout",
                "GitHub did not answer the conversion in 8 s.".into(),
            ))
        }
        Conversion::Unreadable => {
            return Err((
                "conversion-failed",
                "The conversion reply could not be read.".into(),
            ))
        }
        Conversion::Body(v) => v,
    };
    let Some(c) = read_conversion(&raw) else {
        return Err((
            "conversion-failed",
            "The conversion reply was missing a field.".into(),
        ));
    };
    if let Some(grant) = grant_error(&raw) {
        return Err((
            "conversion-failed",
            format!(
                "{} was not registered as the manifest asked: {grant}",
                c.app.slug
            ),
        ));
    }
    Ok(c)
}

/// Apply the sealed credentials beside the App's ids, refusing when the
/// committed site.json no longer names the App this one was made to follow.
fn apply_app(
    host: &mut dyn GithubAppHost,
    actor: &str,
    ciphertext: &str,
    app: &SiteGithubApp,
    prior: Option<i64>,
) -> Done<Result<String, String>> {
    let Some(site) = host.committed_site()? else {
        return Ok(Err(
            "There is no committed site.json to record the App in.".into()
        ));
    };
    let current = site.app.as_ref().map(|a| a.id);
    if current != prior {
        let prior = prior.map_or("null".to_owned(), |p| p.to_string());
        return Ok(Err(match current {
            None => format!(
                "site.json no longer names the App {} was created to replace (id {prior}). Discard it and start again.",
                app.slug
            ),
            Some(c) => format!(
                "site.json now names another GitHub App (id {c}). Discard {} and start again.",
                app.slug
            ),
        }));
    }
    let github = SiteGithub {
        app: Some(app.clone()),
        ..site
    };
    Ok(host
        .secret_apply(actor, ciphertext, Some(&github))
        .unwrap_or_else(|Threw| Err("The Apply could not be requested.".into())))
}

fn superseded() -> Finish {
    failed(
        "unknown",
        "held the finish lock past its time limit; a later callback took it over",
    )
}

/// Wait for the finish lock and take it; the answer is the holder's token.
fn acquire_finish(host: &mut dyn GithubAppHost) -> Done<String> {
    let holder = host.random_state();
    loop {
        let now = host.now();
        match host.take_finish(&holder, now)? {
            None => return Ok(holder),
            // Bounded both ways, as Node's: never a spin, never past a hold.
            Some(taken_at) => host.sleep(
                (taken_at + FINISH_LOCK_MS - now)
                    .clamp(1, FINISH_LOCK_MS)
                    .min(FINISH_POLL_MS),
            ),
        }
    }
}

/// The callback's work, once the gate named the actor: under the finish
/// lock (`finishAppCreation`).
pub fn finish(host: &mut dyn GithubAppHost, actor: &str, code: &str, state: &str) -> Done<Finish> {
    let holder = acquire_finish(host)?;
    let result = finish_held(host, actor, code, state, &holder);
    let released = host.release_finish(&holder);
    let result = result?;
    released?;
    Ok(result)
}

fn finish_held(
    host: &mut dyn GithubAppHost,
    actor: &str,
    code: &str,
    state: &str,
    holder: &str,
) -> Done<Finish> {
    let Some(record) = host.read(Key::Creation)?.as_ref().and_then(creation_of) else {
        return Ok(failed(
            "state-mismatch",
            "no creation record: never started, or already used",
        ));
    };
    if state.is_empty() || js_len(state) > 256 || sha256_hex(state) != record.state_hash {
        return Ok(failed(
            "state-mismatch",
            "the state hash does not match the creation record",
        ));
    }
    if record.actor != actor {
        return Ok(failed(
            "other-actor",
            format!("started by {}, answered by {actor}", record.actor),
        ));
    }
    if host.now() >= record.expires_at {
        return Ok(failed(
            "state-expired",
            format!("expired at {}", crate::builds::iso(record.expires_at)),
        ));
    }
    // A match, and only a match, consumes it, before the code is exchanged.
    if !host.holds_finish(holder)? {
        return Ok(superseded());
    }
    host.delete(Key::Creation)?;
    if !code_shape(code) {
        return Ok(failed("conversion-failed", "GitHub sent no usable code"));
    }
    let existing = host.committed_site()?.and_then(|s| s.app);
    if let (Some(e), false) = (&existing, record.replace) {
        return Ok(failed(
            "already-created",
            format!("site.json already names {}", e.slug),
        ));
    }
    let prior = existing.map(|e| e.id);
    if !host.holds_finish(holder)? {
        return Ok(superseded());
    }
    let c = match convert(host, code) {
        Ok(c) => c,
        Err((code, reason)) => return Ok(failed(code, reason)),
    };
    if c.app.owner_id != record.owner_id {
        return Ok(failed(
            "owner-mismatch",
            format!(
                "GitHub created {} under {} ({}), expected {}",
                c.app.slug, c.app.owner, c.app.owner_id, record.owner_id
            ),
        ));
    }
    if pem_error(&c.pem).is_some() {
        return Ok(failed(
            "conversion-failed",
            format!("the reply for {} carried no usable private key", c.app.slug),
        ));
    }
    let sealed = host.seal(&Credentials {
        pem: sealable_pem(&c.pem),
        webhook_secret: c.webhook_secret,
        client_secret: c.client_secret,
    })?;
    let ciphertext = match sealed {
        Ok(s) => s,
        Err(reason) => return Ok(failed("seal-failed", format!("{}: {reason}", c.app.slug))),
    };
    if !host.holds_finish(holder)? {
        return Ok(superseded());
    }
    match apply_app(host, actor, &ciphertext, &c.app, prior)? {
        Ok(id) => {
            host.delete(Key::PendingApply)?;
            Ok(Finish::Created { id })
        }
        Err(reason) => {
            if !host.holds_finish(holder)? {
                return Ok(superseded());
            }
            let pending = PendingApply {
                ciphertext,
                github: c.app,
                at: crate::builds::iso(host.now()),
                reason: reason.clone(),
                replace: record.replace,
                prior_app_id: prior,
            };
            host.write(
                Key::PendingApply,
                serde_json::to_value(&pending).expect("a record"),
            )?;
            Ok(Finish::Pending {
                code: "apply-refused".into(),
                reason,
            })
        }
    }
}

/// One line, no control characters, short enough for a log line. A cut
/// lands on a character boundary (Node's may split a surrogate pair).
pub fn short_reason(reason: &str) -> String {
    let mut flat = String::with_capacity(reason.len());
    let mut space = false;
    for c in reason.chars() {
        if c.is_control() || js::is_space(c) {
            space = true;
        } else {
            if space && !flat.is_empty() {
                flat.push(' ');
            }
            space = false;
            flat.push(c);
        }
    }
    if js_len(&flat) <= REASON_MAX {
        return flat;
    }
    let mut out = String::new();
    let mut units = 0;
    for c in flat.chars() {
        units += c.len_utf16();
        if units > REASON_MAX - 1 {
            break;
        }
        out.push(c);
    }
    out.push('\u{2026}');
    out
}

/// Relative, from a fixed set of codes: never built from the request.
pub fn callback_location(f: &Finish) -> String {
    match f {
        Finish::Created { .. } => "/settings?tab=accounts&github=created".into(),
        Finish::Pending { code, .. } => {
            format!("/settings?tab=accounts&github=pending&reason={code}")
        }
        Finish::Failed { code, .. } => {
            format!("/settings?tab=accounts&github=failed&reason={code}")
        }
    }
}

/// `GET /settings/github/callback?code&state`: the 302's location, and the
/// one log line (the code and the state scrubbed from it). `actor` is the
/// gate's identity, None when the request carried none.
pub fn callback(host: &mut dyn GithubAppHost, actor: Option<&str>, query: &str) -> String {
    let code = js::query_get(query, "code").unwrap_or_default();
    let state = js::query_get(query, "state").unwrap_or_default();
    let scrub = |text: &str| {
        [&code, &state]
            .iter()
            .filter(|s| js_len(s) >= 8)
            .fold(short_reason(text), |acc, s| {
                acc.replace(s.as_str(), "[redacted]")
            })
    };
    let result = match actor {
        None => failed("other-actor", "the callback carried no identity header"),
        Some(a) => finish(host, a, &code, &state)
            .unwrap_or_else(|Threw| failed("unknown", "Error: the host failed")),
    };
    let who = actor.unwrap_or("(no identity)");
    let line = match &result {
        Finish::Created { id } => {
            format!("[github-app] callback created; apply {id} requested by {who}")
        }
        Finish::Pending { code: c, reason } => format!(
            "[github-app] callback pending ({c}) for {who}: {}",
            scrub(reason)
        ),
        Finish::Failed { code: c, reason } => format!(
            "[github-app] callback failed ({c}) for {who}: {}",
            scrub(reason)
        ),
    };
    host.log(&line);
    callback_location(&result)
}

// ── retry, discard, paste ──────────────────────────────────────────────────

const NONE_WAITING: &str = "No created App is waiting for an Apply.";

/// `settings.retry_github_apply`.
pub fn retry(host: &mut dyn GithubAppHost, actor: &str) -> Done<Result<String, String>> {
    let Some(p) = pending(host)? else {
        return Ok(Err(NONE_WAITING.into()));
    };
    let applied = apply_app(host, actor, &p.ciphertext, &p.github, p.prior_app_id)?;
    match &applied {
        Ok(_) => host.delete(Key::PendingApply)?,
        Err(reason) => {
            let again = PendingApply {
                reason: reason.clone(),
                ..p
            };
            host.write(
                Key::PendingApply,
                serde_json::to_value(&again).expect("a record"),
            )?
        }
    }
    Ok(applied)
}

/// What a discard forgot.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Discarded {
    pub slug: String,
    pub html_url: String,
}

/// `settings.discard_github_pending_apply`.
pub fn discard(host: &mut dyn GithubAppHost, actor: &str) -> Done<Result<Discarded, String>> {
    let Some(p) = pending(host)? else {
        return Ok(Err(NONE_WAITING.into()));
    };
    host.delete(Key::PendingApply)?;
    host.log(&format!(
        "[github-app] {actor} discarded the pending Apply for {} (App {})",
        p.github.slug, p.github.id
    ));
    Ok(Ok(Discarded {
        slug: p.github.slug,
        html_url: p.github.html_url,
    }))
}

/// `settings.paste_app_key`: a new key for the App site.json names, with a
/// new webhook and client secret (the vault holds all three, and none can
/// be read back).
pub fn paste_key(
    host: &mut dyn GithubAppHost,
    actor: &str,
    input: &Credentials,
) -> Done<Result<String, String>> {
    if host.committed_site()?.and_then(|s| s.app).is_none() {
        return Ok(Err(
            "There is no GitHub App in site.json to give a key to.".into()
        ));
    }
    if pending(host)?.is_some() {
        return Ok(Err(WAITING.into()));
    }
    if let Some(problem) = pem_error(&input.pem)
        .or_else(|| secret_error("webhook secret", &input.webhook_secret))
        .or_else(|| secret_error("client secret", &input.client_secret))
    {
        return Ok(Err(problem));
    }
    let sealed = host.seal(&Credentials {
        pem: sealable_pem(&input.pem),
        webhook_secret: input.webhook_secret.clone(),
        client_secret: input.client_secret.clone(),
    })?;
    let ciphertext = match sealed {
        Ok(c) => c,
        Err(reason) => return Ok(Err(reason)),
    };
    Ok(host
        .secret_apply(actor, &ciphertext, None)
        .unwrap_or_else(|Threw| Err("The Apply could not be requested.".into())))
}

// ── status ─────────────────────────────────────────────────────────────────

/// The installation as the page may see it: the token's presence, never
/// the token (host/github-token.ts `publicInstallation`, then `stale`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicInstallation {
    pub version: u8,
    pub state: String,
    pub reason: Option<String>,
    pub installation_id: Option<i64>,
    pub account: Option<TrustedAccount>,
    pub repository_selection: Option<String>,
    pub expires_at: Option<String>,
    pub missing_permissions: Vec<String>,
    pub minted_at: String,
    pub has_token: bool,
    pub stale: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingNotice {
    pub slug: String,
    pub html_url: String,
    pub at: String,
    pub reason: String,
}

/// `GithubAppStatus`, in Node's key order.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub state: &'static str,
    pub owner: String,
    pub default_name: String,
    pub name_max: usize,
    pub apps_url: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub identity: Option<SiteGithubApp>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub install_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub settings_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub installation: Option<PublicInstallation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pending: Option<PendingNotice>,
}

/// The snapshot as a page may see it, or `None` when there is none.
pub fn public_installation(snapshot: &Snapshot) -> Option<PublicInstallation> {
    snapshot.available.then(|| {
        let d = snapshot.data.clone();
        PublicInstallation {
            version: d.version,
            state: d.state,
            reason: d.reason,
            installation_id: d.installation_id,
            account: d.account,
            repository_selection: d.repository_selection,
            expires_at: d.expires_at,
            missing_permissions: d.missing_permissions,
            minted_at: d.minted_at,
            has_token: d.token.as_deref().is_some_and(|t| !t.is_empty()),
            stale: snapshot.stale,
        }
    })
}

/// `settings.github_app_status`.
pub fn status(host: &mut dyn GithubAppHost) -> Done<Status> {
    let site = host.committed_site()?;
    // An unreadable store costs the pending banner, not the tab.
    let pending = pending(host).unwrap_or(None);
    let snapshot = host.installation()?;
    let identity = site.as_ref().and_then(|s| s.app.clone());
    let installation = public_installation(&snapshot);
    let state = if pending.is_some() {
        "pending-apply"
    } else if let Some(id) = &identity {
        let account = installation
            .as_ref()
            .filter(|i| i.state == "ok")
            .and_then(|i| i.account.as_ref());
        match account {
            None => "created",
            Some(a) if a.id == id.owner_id => "installed",
            Some(_) => "installed-elsewhere",
        }
    } else {
        "none"
    };
    let base = match &site {
        Some(s) => s.base_domain.clone(),
        None => host.site_base_domain(),
    };
    Ok(Status {
        state,
        owner: host.site_owner(),
        default_name: default_app_name(&base),
        name_max: APP_NAME_MAX,
        apps_url: "https://github.com/settings/apps",
        install_url: identity.as_ref().map(|i| install_url(&i.slug)),
        settings_url: identity.as_ref().map(|i| {
            format!(
                "https://github.com/settings/apps/{}",
                js::encode_uri_component(&i.slug)
            )
        }),
        identity,
        installation,
        pending: pending.map(|p| PendingNotice {
            slug: p.github.slug,
            html_url: p.github.html_url,
            at: p.at,
            reason: p.reason,
        }),
    })
}

// ── trusted accounts (core/site/trusted-accounts.ts) ───────────────────────

/// Site edits and reads the trusted-account operations need.
pub trait TrustHost {
    /// The other installations the minter reported.
    fn other_installations(&mut self) -> Done<Vec<Installation>>;
    /// The draft (`siteEdit(ctx).desired`): its trusted accounts and App.
    fn desired(&mut self) -> Done<(Vec<TrustedAccount>, Option<SiteGithubApp>)>;
    /// `saveSiteEdit` of `github.trustedAccounts`.
    fn save_trusted(&mut self, list: &[TrustedAccount]) -> Done<()>;
    /// GitHub's public `/users/<login>`: its status and body.
    fn user(&mut self, login: &str) -> Done<(u16, Option<Value>)>;
}

/// A GitHub login: letters, digits and hyphens, at most 39.
pub fn login_ok(l: &str) -> bool {
    let b = l.as_bytes();
    !b.is_empty()
        && b.len() <= 39
        && b[0].is_ascii_alphanumeric()
        && b[1..]
            .iter()
            .all(|c| c.is_ascii_alphanumeric() || *c == b'-')
}

/// Why a list may not be saved, or None.
pub fn trusted_accounts_error(
    list: &[TrustedAccount],
    app: Option<&SiteGithubApp>,
) -> Option<String> {
    let mut ids = Vec::new();
    for a in list {
        if !login_ok(&a.login) {
            return Some("not a GitHub login".into());
        }
        if a.id <= 0 || a.id > 9_007_199_254_740_991 {
            return Some("a GitHub account id is a positive whole number".into());
        }
        if app.is_some_and(|p| p.owner_id == a.id) {
            return Some(format!("{} owns the App; it is trusted already", a.login));
        }
        if ids.contains(&a.id) {
            return Some(format!("{} is listed twice", a.login));
        }
        ids.push(a.id);
    }
    None
}

/// `{ ok: true }` or `{ ok: false, reason }`.
pub fn outcome(r: &Result<(), String>) -> Value {
    match r {
        Ok(()) => json!({ "ok": true }),
        Err(reason) => json!({ "ok": false, "reason": reason }),
    }
}

/// `settings.trust_installation`.
pub fn trust_installation(
    host: &mut dyn TrustHost,
    installation_id: i64,
) -> Done<Result<(), String>> {
    let found = host
        .other_installations()?
        .into_iter()
        .find(|i| i.installation_id == Some(installation_id))
        .and_then(|i| i.account);
    let Some(account) = found else {
        return Ok(Err(
            "GitHub has not reported that installation; it may have been removed".into(),
        ));
    };
    let (mut list, _) = host.desired()?;
    if list.iter().any(|a| a.id == account.id) {
        return Ok(Err(format!("{} is trusted already", account.login)));
    }
    list.push(account);
    host.save_trusted(&list)?;
    Ok(Ok(()))
}

/// `settings.untrust_account`.
pub fn untrust_account(host: &mut dyn TrustHost, id: i64) -> Done<Result<(), String>> {
    let (list, _) = host.desired()?;
    if !list.iter().any(|a| a.id == id) {
        return Ok(Err("not trusted".into()));
    }
    let kept: Vec<_> = list.into_iter().filter(|a| a.id != id).collect();
    host.save_trusted(&kept)?;
    Ok(Ok(()))
}

/// `settings.trust_account`: by name, looked up on GitHub's public API and
/// kept by the numeric id the answer carries.
pub fn trust_account(host: &mut dyn TrustHost, raw: &str) -> Done<Result<(), String>> {
    let trimmed = js::trim(raw);
    let login = trimmed.strip_prefix('@').unwrap_or(trimmed);
    if !login_ok(login) {
        return Ok(Err("not a GitHub account name".into()));
    }
    let (status, body) = host.user(login)?;
    if status == 404 {
        return Ok(Err(format!("GitHub has no account named {login}")));
    }
    let Some(body) = body.filter(|_| status == 200) else {
        return Ok(Err("GitHub did not answer".into()));
    };
    let (Some(id), Some(name)) = (
        body.get("id").and_then(Value::as_f64),
        body.get("login").and_then(Value::as_str),
    ) else {
        return Ok(Err(
            "GitHub answered with something that is not an account".into()
        ));
    };
    let (mut list, app) = host.desired()?;
    let id = id as i64;
    if list.iter().any(|a| a.id == id) {
        return Ok(Err(format!("{name} is trusted already")));
    }
    list.push(TrustedAccount {
        login: name.to_owned(),
        id,
    });
    if let Some(problem) = trusted_accounts_error(&list, app.as_ref()) {
        return Ok(Err(problem));
    }
    host.save_trusted(&list)?;
    Ok(Ok(()))
}

/// `settings.github_install_landed`: ask the minter to look now; the
/// query's installation id is never read.
pub fn install_landed(request_refresh: &mut dyn FnMut()) -> Value {
    request_refresh();
    json!({ "ok": true, "value": null })
}
