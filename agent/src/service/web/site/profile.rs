//! Settings › Profile and the rail's account button (`server/profile.ts`,
//! `core/settings/profile.ts`): the signed-in person's Pocket ID account,
//! read and edited through Pocket ID's admin API.
//!
//! **Which account.** The app took it from its Auth.js session's OIDC `sub`.
//! The controller takes it from its own people store: the Pocket ID account
//! an owner linked to the signed-in person, by the account's id
//! (`daedalus_people::People::link`), never matched by a name or an email.
//! The link is optional. A person with none signs in and uses everything
//! else; here they are told plainly that no account is linked, and the
//! rail's button shows nobody. Nothing takes an account id from the page.
//!
//! **The calls.** The controller holds no Pocket ID key. The services
//! reader does (`agent/edge/src/services.rs`), and its account door sends
//! the fixed request for each operation to the account named here, on the
//! app's attempts (`daedalus_queries::services::account`). Pocket ID down is
//! a reason on this page and nothing anywhere else: no sign-in or other
//! operation asks it.
//!
//! The rest is the app's, rule for rule: the minute-long account cache and
//! the picture version a change bumps; every save re-sends `isAdmin`,
//! `disabled` and `emailVerified` exactly as just read, and refuses to write
//! when the read lacks one (a missing boolean decodes as false in Pocket ID,
//! which would take the owner's admin rights); one PUT, never replayed; an
//! LDAP-synced account refused. A read's refusal is `{ ok: false, reason }`
//! in the app's words; a write's is its empty 500, where the app threw.
use super::super::operations::{ignored, input, output, Context, OpError, Reply};
use super::Boxed;
use daedalus_queries::services::account::{self, Op};
use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// Who a request is, for this page: what the operation route found for the
/// session it carried (`access.rs` `Gate::pocket_id_of`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::service::web) enum Who {
    /// No session of the controller's (the legacy sign-in authorized it).
    Nobody,
    /// Signed in, with no Pocket ID account linked.
    Unlinked,
    /// Signed in and linked to this account id.
    Linked(String),
    /// Signed in, and the store could not say.
    Unknown,
}

tokio::task_local! {
    /// Set by the operation route around a Rust-served operation.
    pub(in crate::service::web) static WHO: Who;
}

/// The operations that read [`WHO`]: the route finds it only for these.
pub(in crate::service::web) const OPERATIONS: [&str; 5] = [
    "profile.account",
    "profile.profile",
    "profile.reset_profile_picture",
    "profile.save_profile",
    "profile.upload_profile_picture",
];

fn who() -> Who {
    WHO.try_with(Clone::clone).unwrap_or(Who::Nobody)
}

const NO_SESSION: &str =
    "You are not signed in to the controller, so no Pocket ID account is linked to this request.";
const NOT_LINKED: &str =
    "No Pocket ID account is linked to you. An owner can link one on the Access page (/access).";
const NO_ACCOUNT: &str = "No Pocket ID account matches the signed-in identity.";
const NOT_PUBLISHED: &str = "Pocket ID is not published on this box.";
const NO_KEY: &str = "No Pocket ID API key in this container. See daedalus-dashboard-keys.";
const SILENT: &str = "Pocket ID did not answer.";
const UNCERTAIN: &str =
    "Could not confirm the change. Check your Pocket ID profile before retrying.";

// ── the caches (one process, one Map each, as the app had) ─────────────────

const ACCOUNT_TTL: Duration = Duration::from_secs(60);
const PICTURE_TTL: Duration = Duration::from_secs(5 * 60);

struct Caches {
    accounts: HashMap<String, (Instant, Value)>,
    /// Each account's picture: its bytes and content type.
    pictures: HashMap<String, (Instant, Vec<u8>, String)>,
    /// When each picture last changed through here, in ms: its URL's version.
    picture_changed_at: HashMap<String, u64>,
}
fn caches() -> std::sync::MutexGuard<'static, Caches> {
    static CACHES: OnceLock<Mutex<Caches>> = OnceLock::new();
    CACHES
        .get_or_init(|| {
            Mutex::new(Caches {
                accounts: HashMap::new(),
                pictures: HashMap::new(),
                picture_changed_at: HashMap::new(),
            })
        })
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}
/// The process's start, in ms: every picture's version until it changes, so
/// a restart is also a new URL and no browser keeps an old picture.
fn boot() -> u64 {
    static BOOT: OnceLock<u64> = OnceLock::new();
    *BOOT.get_or_init(now_ms)
}
fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}
// ── Pocket ID, through the services reader ──────────────────────────────────

/// Why a call is not an answer: the status, when there was one.
#[derive(Debug, Clone, PartialEq)]
struct Failure {
    status: Option<u16>,
    message: String,
}
fn failure(message: &str) -> Failure {
    Failure {
        status: None,
        message: message.into(),
    }
}

/// Pocket ID's published hostname (`publishingFacts().webApps['pocket-id']`).
async fn pocket_host(ctx: &Context) -> Option<String> {
    super::doors::web_app_hostname(ctx.export.as_deref(), "pocket-id").await
}

/// One request through the reader's account door.
async fn door(socket: &Path, request: &account::Request) -> anyhow::Result<account::Reply> {
    anyhow::ensure!(socket.is_absolute(), "missing services socket");
    let mut reader = tokio::net::UnixStream::connect(socket).await?;
    let peer = crate::service::edge::adapter_uid("SERVICES");
    anyhow::ensure!(
        peer.is_some() && Some(reader.peer_cred()?.uid()) == peer,
        "unexpected services peer"
    );
    let wire = request
        .encode()
        .ok_or_else(|| anyhow::anyhow!("not a request"))?;
    reader.write_all(&request.op.frame()).await?;
    reader.write_all(&wire).await?;
    let mut reply = Vec::new();
    reader
        .take(request.op.reply_cap() as u64 + 1)
        .read_to_end(&mut reply)
        .await?;
    account::Reply::decode_for(request.op, &reply).ok_or_else(|| anyhow::anyhow!("not a reply"))
}

/// The services reader's socket (`DAEDALUS_SERVICES_SOCKET`).
fn services_socket() -> Option<std::path::PathBuf> {
    #[cfg(test)]
    if let Ok(socket) = tests::SOCKET.try_with(Clone::clone) {
        return socket;
    }
    std::env::var_os("DAEDALUS_SERVICES_SOCKET").map(std::path::PathBuf::from)
}

/// The app's `pocket()`: an answer's body, or why there is none.
async fn pocket(ctx: &Context, request: account::Request) -> Result<Vec<u8>, Failure> {
    if pocket_host(ctx).await.is_none() {
        return Err(failure(NOT_PUBLISHED));
    }
    let reading = request.op.reading();
    let reply = match services_socket() {
        Some(socket) => door(&socket, &request).await.ok(),
        // No reader on this box: it holds no key for anyone.
        None => Some(account::Reply::NoKey),
    };
    let uncertain = |status| Failure {
        status,
        message: UNCERTAIN.into(),
    };
    match reply {
        Some(account::Reply::NoKey) => Err(failure(NO_KEY)),
        Some(account::Reply::Answered { status, .. })
            if !reading && (status == 408 || status >= 500) =>
        {
            Err(uncertain(Some(status)))
        }
        Some(account::Reply::Answered { status, body }) if (200..300).contains(&status) => Ok(body),
        Some(account::Reply::Answered { status, body }) => Err(Failure {
            status: Some(status),
            message: error_of(&body, status),
        }),
        Some(account::Reply::Silent) | None if reading => Err(failure(SILENT)),
        Some(account::Reply::Silent) | None => Err(uncertain(None)),
    }
}

/// `errorOf`: a problem document's `detail`, else the status.
fn error_of(body: &[u8], status: u16) -> String {
    match serde_json::from_str::<Value>(&String::from_utf8_lossy(body)) {
        Ok(v) => match v.get("detail").and_then(Value::as_str) {
            Some(d) if !d.is_empty() => format!("Pocket ID: {d}"),
            _ => format!("Pocket ID answered HTTP {status}."),
        },
        Err(_) => format!("Pocket ID answered HTTP {status}."),
    }
}

fn request(op: Op, id: &str) -> account::Request {
    account::Request {
        op,
        id: id.into(),
        body: Vec::new(),
        content_type: None,
    }
}

/// An account read, or why not. `Err(None)`: an answer that is no JSON,
/// where the app's `JSON.parse` threw.
type Found = Result<Value, Option<Failure>>;

/// The linked account id, or the reason there is none.
fn subject(who: &Who) -> Result<String, Option<Failure>> {
    match who {
        Who::Linked(id) => Ok(id.clone()),
        Who::Nobody => Err(Some(failure(NO_SESSION))),
        Who::Unlinked => Err(Some(failure(NOT_LINKED))),
        Who::Unknown => Err(None),
    }
}

/// `lookUp`: asked of Pocket ID now. What every write reads first.
async fn look_up(ctx: &Context, who: &Who) -> Found {
    let id = subject(who)?;
    match pocket(ctx, request(Op::Get, &id)).await {
        Ok(body) => serde_json::from_str(&String::from_utf8_lossy(&body)).map_err(|_| None),
        Err(f) if f.status == Some(404) => Err(Some(failure(NO_ACCOUNT))),
        Err(f) => Err(Some(f)),
    }
}

/// `findUser`: from the cache while it is fresh.
async fn find_user(ctx: &Context, who: &Who) -> Found {
    let id = subject(who)?;
    if let Some((at, user)) = caches().accounts.get(&id) {
        if at.elapsed() < ACCOUNT_TTL {
            return Ok(user.clone());
        }
    }
    let found = look_up(ctx, who).await;
    if let Ok(user) = &found {
        caches().accounts.insert(id, (Instant::now(), user.clone()));
    }
    found
}

// ── the shapes the page reads ───────────────────────────────────────────────

/// `Profile`, keys in the app's order.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Profile {
    #[serde(skip_serializing_if = "Option::is_none")]
    id: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    username: Option<Value>,
    first_name: Value,
    last_name: Value,
    display_name: Value,
    email: Value,
    email_verified: bool,
    is_admin: bool,
    groups: Vec<String>,
    managed_by_ldap: bool,
    account_url: String,
    picture_version: u64,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Account {
    name: Value,
    username: Option<Value>,
    email: Value,
    picture_version: u64,
    account_url: String,
}
#[derive(Serialize)]
struct Read<'a, T> {
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    value: Option<T>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<&'a str>,
}

/// `u.x ?? ''`.
fn or_blank(u: &Value, k: &str) -> Value {
    match u.get(k) {
        None | Some(Value::Null) => Value::String(String::new()),
        Some(v) => v.clone(),
    }
}
/// JavaScript truthiness, for the values an account holds.
fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
}
fn from_ldap(u: &Value) -> bool {
    u.get("ldapId")
        .and_then(Value::as_str)
        .is_some_and(|s| !s.is_empty())
}

async fn to_profile(ctx: &Context, u: &Value) -> Profile {
    let host = pocket_host(ctx).await;
    let mut groups: Vec<String> = u
        .get("userGroups")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|g| {
            [g.get("friendlyName"), g.get("name")]
                .into_iter()
                .flatten()
                .find(|v| truthy(v))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned()
        })
        .filter(|g| !g.is_empty())
        .collect();
    // `Array.prototype.sort`: by UTF-16 code units.
    groups.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
    let id = u.get("id").cloned();
    let version = id
        .as_ref()
        .and_then(Value::as_str)
        .and_then(|id| caches().picture_changed_at.get(id).copied())
        .unwrap_or_else(boot);
    Profile {
        id,
        username: u.get("username").cloned(),
        first_name: or_blank(u, "firstName"),
        last_name: or_blank(u, "lastName"),
        display_name: or_blank(u, "displayName"),
        email: or_blank(u, "email"),
        email_verified: u.get("emailVerified") == Some(&Value::Bool(true)),
        is_admin: u.get("isAdmin") == Some(&Value::Bool(true)),
        groups,
        managed_by_ldap: from_ldap(u),
        account_url: host.map_or(String::new(), |h| format!("https://{h}/settings/account")),
        picture_version: version,
    }
}

/// `nameOf`: the display name, else first and last, else the username.
fn name_of(p: &Profile) -> Value {
    let full: Vec<String> = [&p.first_name, &p.last_name]
        .into_iter()
        .filter(|v| v.as_str() != Some(""))
        .map(|v| v.as_str().map_or_else(|| v.to_string(), str::to_owned))
        .collect();
    let full = full.join(" ");
    if truthy(&p.display_name) {
        p.display_name.clone()
    } else if !full.is_empty() {
        Value::String(full)
    } else {
        p.username.clone().unwrap_or(Value::Null)
    }
}

/// `readProfile`.
async fn read_profile(ctx: &Context, who: &Who) -> Reply {
    match find_user(ctx, who).await {
        Ok(u) => output(&Read::<Profile> {
            ok: true,
            value: Some(to_profile(ctx, &u).await),
            reason: None,
        }),
        Err(Some(f)) => output(&Read::<Profile> {
            ok: false,
            value: None,
            reason: Some(&f.message),
        }),
        Err(None) => Err(OpError::Failed),
    }
}

// ── the operations ──────────────────────────────────────────────────────────

/// `fetchProfile`.
pub(in crate::service::web) fn profile_entry(ctx: &Context, value: Value) -> Boxed<'_> {
    Box::pin(async move {
        ignored(value);
        read_profile(ctx, &who()).await
    })
}

/// `fetchAccount`: never fails; nobody when anything does.
pub(in crate::service::web) fn account_entry(ctx: &Context, value: Value) -> Boxed<'_> {
    Box::pin(async move {
        ignored(value);
        let Ok(u) = find_user(ctx, &who()).await else {
            return output(&Value::Null);
        };
        let p = to_profile(ctx, &u).await;
        output(&Account {
            name: name_of(&p),
            username: p.username.clone(),
            email: p.email.clone(),
            picture_version: p.picture_version,
            account_url: p.account_url.clone(),
        })
    })
}

/// `fetchOperator`: the Linux account the box runs as, from the identity
/// export (`siteIdentity`), blank where it is missing.
pub(in crate::service::web) fn operator_entry(ctx: &Context, value: Value) -> Boxed<'_> {
    Box::pin(async move {
        ignored(value);
        #[derive(Serialize)]
        struct Operator {
            user: String,
            group: String,
        }
        let read = match &ctx.export {
            Some(dir) => {
                super::super::feeds::snapshot(&dir.join("site.json"), Some(&[1.0]), |v| {
                    super::super::feeds::decode_site(v)?;
                    let op = v?.get("operator");
                    let s = |k: &str| {
                        op.and_then(|o| o.get(k))
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_owned()
                    };
                    Some((s("user"), s("group")))
                })
                .await
            }
            None => None,
        };
        let (user, group) = read.unwrap_or_default();
        output(&Operator { user, group })
    })
}

/// The fields a save may change (`PATCH_KEYS`), checked as the app checks
/// them: an object of exactly these keys, each one text.
const PATCH_KEYS: [&str; 5] = ["username", "firstName", "lastName", "displayName", "email"];

fn js_space(c: char) -> bool {
    (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}'
}
fn js_trim(s: &str) -> &str {
    s.trim_matches(js_space)
}
fn utf16_len(s: &str) -> usize {
    s.encode_utf16().count()
}

/// `checkPatch`: `usernameError`, `lengthError` and `mailAddressError`.
fn patch_fits(patch: &HashMap<String, String>) -> bool {
    let fits = |k: &str, f: &dyn Fn(&str) -> bool| patch.get(k).is_none_or(|v| f(v));
    fits("username", &|v| {
        let v = js_trim(v);
        !v.is_empty() && utf16_len(v) <= 50 && !v.chars().any(js_space)
    }) && fits("firstName", &|v| utf16_len(js_trim(v)) <= 50)
        && fits("lastName", &|v| utf16_len(js_trim(v)) <= 50)
        && fits("displayName", &|v| utf16_len(js_trim(v)) <= 100)
        && fits("email", &|v| {
            let v = js_trim(v);
            let units: Vec<u16> = v.encode_utf16().collect();
            match units.iter().position(|u| *u == u16::from(b'@')) {
                Some(at) => at >= 1 && at != units.len() - 1 && !v.chars().any(js_space),
                None => false,
            }
        })
}

/// The validator: an object (an array is one too, to JavaScript) whose every
/// own key is a profile field holding text.
fn patch_of(value: Value) -> Result<HashMap<String, String>, OpError> {
    let entries: Vec<(String, Value)> = match value {
        Value::Object(o) => o.into_iter().collect(),
        Value::Array(a) => a
            .into_iter()
            .enumerate()
            .map(|(i, v)| (i.to_string(), v))
            .collect(),
        _ => return Err(OpError::Invalid),
    };
    entries
        .into_iter()
        .map(|(k, v)| match v {
            Value::String(s) if PATCH_KEYS.contains(&k.as_str()) => Ok((k, s)),
            _ => Err(OpError::Invalid),
        })
        .collect()
}

/// `updateProfile`'s body: keys in its order, each three booleans as read.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Update {
    username: Value,
    email: Value,
    first_name: Value,
    last_name: Value,
    display_name: Value,
    locale: Value,
    is_admin: bool,
    disabled: bool,
    email_verified: bool,
}

/// `saveProfileFn`.
pub(in crate::service::web) fn save_profile_entry(ctx: &Context, value: Value) -> Boxed<'_> {
    Box::pin(async move {
        let patch = patch_of(value)?;
        if !patch_fits(&patch) {
            return Err(OpError::Failed);
        }
        let who = who();
        // Fresh, not cached: the three booleans are re-sent as read.
        let u = look_up(ctx, &who).await.map_err(|_| OpError::Failed)?;
        if from_ldap(&u) {
            return Err(OpError::Failed);
        }
        let flag = |k: &str| u.get(k).and_then(Value::as_bool);
        let (Some(is_admin), Some(disabled), Some(email_verified)) =
            (flag("isAdmin"), flag("disabled"), flag("emailVerified"))
        else {
            return Err(OpError::Failed);
        };
        let text = |k: &str| match patch.get(k) {
            Some(next) => Value::String(js_trim(next).to_owned()),
            None => or_blank(&u, k),
        };
        let body = Update {
            username: text("username"),
            email: match patch.get("email") {
                Some(next) => Value::String(js_trim(next).to_owned()),
                None => u.get("email").cloned().unwrap_or(Value::Null),
            },
            first_name: text("firstName"),
            last_name: text("lastName"),
            display_name: text("displayName"),
            locale: u.get("locale").cloned().unwrap_or(Value::Null),
            is_admin,
            disabled,
            email_verified,
        };
        let id = u
            .get("id")
            .and_then(Value::as_str)
            .filter(|id| account::valid_id(id))
            .ok_or(OpError::Failed)?
            .to_owned();
        let sent = pocket(
            ctx,
            account::Request {
                op: Op::Save,
                id: id.clone(),
                body: serde_json::to_vec(&body).map_err(|_| OpError::Failed)?,
                content_type: None,
            },
        )
        .await;
        // Dropped even on a lost acknowledgement, so the next read is fresh.
        caches().accounts.clear();
        sent.map_err(|_| OpError::Failed)?;
        read_profile(ctx, &Who::Linked(id)).await
    })
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct Picture {
    content_type: String,
    base64: String,
}

/// `BASE64`: `^[A-Za-z0-9+/]+={0,2}$`.
fn base64_shape(s: &str) -> bool {
    let body = s.trim_end_matches('=');
    s.len() - body.len() <= 2
        && !body.is_empty()
        && body
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'+' || c == b'/')
}
/// `Buffer.from(s, 'base64')`: padding optional, a dangling last character
/// dropped, trailing bits ignored.
fn base64_bytes(s: &str) -> Option<Vec<u8>> {
    use base64::engine::{general_purpose::GeneralPurpose, DecodePaddingMode};
    use base64::Engine;
    const LENIENT: GeneralPurpose = GeneralPurpose::new(
        &base64::alphabet::STANDARD,
        base64::engine::GeneralPurposeConfig::new()
            .with_decode_allow_trailing_bits(true)
            .with_decode_padding_mode(DecodePaddingMode::RequireNone),
    );
    let mut body = s.trim_end_matches('=');
    if body.len() % 4 == 1 {
        body = &body[..body.len() - 1];
    }
    LENIENT.decode(body).ok()
}

/// `uploadProfilePictureFn`: `{ contentType, base64 }`, then the account,
/// then the bytes (none, or over 5 MB, refused), then one PUT.
pub(in crate::service::web) fn upload_profile_picture_entry(
    ctx: &Context,
    value: Value,
) -> Boxed<'_> {
    Box::pin(async move {
        let picture: Picture = input(value)?;
        let content_type = account::PICTURE_TYPES
            .into_iter()
            .find(|t| *t == picture.content_type)
            .ok_or(OpError::Invalid)?;
        if !base64_shape(&picture.base64) {
            return Err(OpError::Invalid);
        }
        let u = find_user(ctx, &who()).await.map_err(|_| OpError::Failed)?;
        let bytes = base64_bytes(&picture.base64).ok_or(OpError::Failed)?;
        if bytes.is_empty() || bytes.len() > 5 * 1024 * 1024 {
            return Err(OpError::Failed);
        }
        let id = account_id(&u)?;
        let sent = pocket(
            ctx,
            account::Request {
                op: Op::PictureSave,
                id: id.clone(),
                body: bytes,
                content_type: Some(content_type),
            },
        )
        .await;
        picture_changed(&id);
        sent.map_err(|_| OpError::Failed)?;
        ok()
    })
}

/// `resetProfilePictureFn`: back to Pocket ID's generated initials.
pub(in crate::service::web) fn reset_profile_picture_entry(
    ctx: &Context,
    value: Value,
) -> Boxed<'_> {
    Box::pin(async move {
        ignored(value);
        let u = find_user(ctx, &who()).await.map_err(|_| OpError::Failed)?;
        let id = account_id(&u)?;
        let sent = pocket(ctx, request(Op::PictureReset, &id)).await;
        picture_changed(&id);
        sent.map_err(|_| OpError::Failed)?;
        ok()
    })
}

/// `profilePicture`: the linked account's picture bytes and content type,
/// or None when there is no account to show one for or Pocket ID gave none.
/// From the five-minute cache while it is fresh, as the app's was.
async fn picture_of(ctx: &Context, who: &Who) -> Option<(Vec<u8>, String)> {
    let u = find_user(ctx, who).await.ok()?;
    let id = account_id(&u).ok()?;
    if let Some((at, bytes, kind)) = caches().pictures.get(&id) {
        if at.elapsed() < PICTURE_TTL {
            return Some((bytes.clone(), kind.clone()));
        }
    }
    let body = pocket(ctx, request(Op::Picture, &id)).await.ok()?;
    // The reader puts Pocket ID's content type first (`account::Op::Picture`).
    let at = body.iter().position(|b| *b == b'\n')?;
    let kind = match String::from_utf8_lossy(&body[..at]).into_owned() {
        kind if kind.is_empty() => "image/png".to_owned(),
        kind => kind,
    };
    let bytes = body[at + 1..].to_vec();
    caches()
        .pictures
        .insert(id, (Instant::now(), bytes.clone(), kind.clone()));
    Some((bytes, kind))
}

/// `GET /api/profile-picture` (`routes/api.profile-picture.ts`): the
/// signed-in person's Pocket ID picture, for the Profile page and the rail.
/// The account is the one linked to this request's session, so the page
/// never sends an id. A plain 404 with no body when there is none, since
/// this answers an `<img>`; otherwise the bytes, kept privately for five
/// minutes (a change made here is a new `?v=` on the URL, so the cache only
/// delays an edit made in Pocket ID's own UI).
pub(in crate::service::web) async fn profile_picture(
    ctx: &Context,
    who: &Who,
) -> hyper::Response<crate::service::web::Body> {
    use crate::service::web::full;
    use hyper::{header, Response, StatusCode};
    let not_found = || {
        let mut r = Response::new(full(""));
        *r.status_mut() = StatusCode::NOT_FOUND;
        r
    };
    let Some((bytes, kind)) = picture_of(ctx, who).await else {
        return not_found();
    };
    Response::builder()
        .header(header::CONTENT_TYPE, kind)
        .header(header::CACHE_CONTROL, "private, max-age=300")
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .body(full(bytes))
        .unwrap_or_else(|_| not_found())
}

fn account_id(u: &Value) -> Result<String, OpError> {
    u.get("id")
        .and_then(Value::as_str)
        .filter(|id| account::valid_id(id))
        .map(str::to_owned)
        .ok_or(OpError::Failed)
}
fn picture_changed(id: &str) {
    let mut caches = caches();
    caches.pictures.remove(id);
    caches.picture_changed_at.insert(id.to_owned(), now_ms());
}
fn ok() -> Reply {
    super::raw_text(r#"{"ok":true}"#.into())
}

#[cfg(test)]
mod tests;
