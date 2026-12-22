//! Wave 6.4.2: the controller's own browser sign-in, alongside Pocket ID.
//!
//! **Dormant by default.** `DAEDALUS_WEB_SIGNIN` unset or `off`: nothing
//! here runs, `/access/api/*` is routed as before (a page path, handed to
//! the app) and the store's people tables are never created. `alongside`:
//! the endpoints below answer, and a valid session of ours decides the
//! operations Rust serves. Every operation Node serves still goes to Node
//! as before, which decides by its own cookies (Auth.js with Pocket ID, the
//! break-glass local login). Our cookie never reaches Node.
//!
//! Only JSON here: the pages (`/access`, `/access/sign-in`,
//! `/access/setup`) are the app's (app/src/routes/access*.tsx), which call
//! these from the browser.
//!
//! | endpoint                         | what                                               |
//! |----------------------------------|----------------------------------------------------|
//! | `GET  /access/api/session`       | who this session is; whether the site has an owner  |
//! | `POST /access/api/sign-in`       | `{username, password}` → session cookie             |
//! | `POST /access/api/setup`         | `{code, username, password}` → first owner + cookie |
//! | `POST /access/api/sign-out`      | ends this session, clears the cookie                |
//! | `GET  /access/api/people`        | owner: everyone, their role and open sessions       |
//! | `POST /access/api/people/add`    | owner: `{username, password, role}`                 |
//! | `POST /access/api/people/role`   | owner: `{username, role}`, effective at once        |
//! | `POST /access/api/people/revoke` | owner: `{username}`, ends every session of theirs   |
//! | `POST /access/api/people/disable` | owner: `{username}`, switched off: sessions, recovery key and enrollments end; never the last owner |
//! | `POST /access/api/people/enable` | owner: `{username}`, may sign in again        |
//! | `POST /access/api/password`      | anyone signed in: `{password, newPassword}`; their other sessions end |
//! | `POST /access/api/people/pocket-id` | owner: `{username, subject}`, links a Pocket ID account |
//! | `POST /access/api/people/pocket-id/unlink` | owner, or the person: `{username}` |
//!
//! The recovery key and the console code have their own endpoints beside
//! these (recovery.rs, wave 6.4.4); the setup's answer also carries the
//! first owner's recovery key, once.
//!
//! A refusal is `{error, message}`: `error` a fixed word, `message` a
//! sentence for a person. Every POST is same-origin JSON: one `Origin`
//! equal to the site's, `Sec-Fetch-Site` absent or `same-origin`,
//! `application/json` of at most 8 KiB. The cookie is `__Host-` prefixed,
//! HttpOnly, Secure and SameSite=Strict on HTTPS; on a loopback site served
//! over plain HTTP (a local controller with no domain) it is the unprefixed
//! name without Secure.
//!
//! **`only` (wave 6.4.5): the legacy panel sign-in is off.** The same
//! endpoints and sessions, and no request of any kind reaches Node: our
//! session decides every operation (none of ours is 401), the bootstrap, the
//! log viewer, the dispatch page and the deploy images, and `sole.rs` and
//! `phone/door.rs` answer what holds a token instead. Node's own doors are
//! shut: `/api/auth/*` is not served and `/login` sends the browser to
//! `/access/sign-in`. Back to `alongside` restores both legacy doors as
//! they were (nothing of theirs was deleted).
//!
//! **What never makes an owner here:** the peer's uid, a loopback Host or
//! `X-Forwarded-For`, a Pocket ID or Node cookie, `X-Controller-Required`,
//! a machine's or a phone's token. Only the setup code the host mints.
use super::{full, Body};
use anyhow::Result;
use daedalus_controller_core::operations::Access;
use daedalus_people::{permits, People, Principal, Refusal, Role, Token, TIMING};
use http_body_util::{BodyExt, Limited};
use hyper::{
    body::Incoming,
    header::{self, HeaderMap, HeaderValue},
    http::request::Parts,
    Method, Response, StatusCode,
};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::sync::{OnceCell, Semaphore};

pub(super) const COOKIE_SECURE: &str = "__Host-daedalus-access";
pub(super) const COOKIE_PLAIN: &str = "daedalus-access";
/// The endpoints' prefix: everything else under /access is the app's pages.
pub(super) const PREFIX: &str = "/access/api/";
const BODY_LIMIT: usize = 8 * 1024;
/// Failures for one name before each next attempt waits.
const FREE_FAILURES: u32 = 5;
/// Short: the count is per name, so anyone could hold an owner out with it.
const MAX_WAIT: u64 = 30;

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// `https` unless `DAEDALUS_WEB_SCHEME=http`, which only a loopback host
/// may use: a site with no domain, reached on the machine itself.
pub(super) fn scheme(host: &str, requested: Option<&str>) -> Result<&'static str> {
    match requested.unwrap_or("https") {
        "https" => Ok("https"),
        "http" => {
            let name = host
                .rsplit_once(':')
                .filter(|(_, port)| port.bytes().all(|b| b.is_ascii_digit()) && !port.is_empty())
                .map_or(host, |(name, _)| name);
            anyhow::ensure!(
                matches!(name, "localhost" | "127.0.0.1" | "[::1]"),
                "plain HTTP is for a loopback host only"
            );
            Ok("http")
        }
        other => anyhow::bail!("DAEDALUS_WEB_SCHEME: unknown scheme {other}"),
    }
}

pub(super) struct Gate {
    #[cfg(target_os = "linux")]
    enrollment: Option<Arc<enrollment::Enrollment>>,
    /// Empty while the store would not open: each request that needs it
    /// tries again, and answers 503 until it does.
    people: OnceCell<Arc<People>>,
    file: PathBuf,
    secure: bool,
    origin: String,
    /// argon2 is memory-hard on purpose: two at a time.
    hashing: Semaphore,
    failures: Mutex<HashMap<String, (u32, i64)>>,
    /// `only`: the legacy panel sign-in is off (6.4.5), so nothing is
    /// handed to Node to be authorized.
    sole: bool,
}

/// The people store could not answer. A 503 wherever it surfaces, never
/// "signed out": the session it was asked about may be good.
#[derive(Debug)]
pub(super) struct Down;
impl std::fmt::Display for Down {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the people store did not answer")
    }
}
impl std::error::Error for Down {}

/// What a request's session says about one Rust-served operation.
#[derive(Debug, PartialEq)]
pub(super) enum Decision {
    /// No session of ours: the legacy authority decides, as before.
    Absent,
    /// Ours, and its person's role allows it now. The actor names an owner
    /// (an admin), for a write the controller records under them; none for
    /// anyone else, whose role can never reach such a write.
    Allowed { actor: Option<String> },
    /// Ours, and its person's role does not allow it now.
    Denied,
}

/// A refusal: its status, a fixed word and a sentence.
fn fail(status: StatusCode, error: &str, message: &str) -> Response<Body> {
    reply(status, &json!({ "error": error, "message": message }))
}
fn refused(r: &Refusal) -> Response<Body> {
    let status = match r {
        Refusal::Credentials => StatusCode::UNAUTHORIZED,
        Refusal::Code | Refusal::Forbidden => StatusCode::FORBIDDEN,
        Refusal::OwnerExists | Refusal::UsernameTaken | Refusal::LastOwner => StatusCode::CONFLICT,
        Refusal::InvalidUsername | Refusal::WeakPassword | Refusal::InvalidSubject => {
            StatusCode::BAD_REQUEST
        }
        Refusal::SubjectTaken => StatusCode::CONFLICT,
        Refusal::NotFound => StatusCode::NOT_FOUND,
    };
    fail(status, r.code(), r.sentence())
}
fn reply(status: StatusCode, value: &Value) -> Response<Body> {
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::CACHE_CONTROL, "no-store")
        .header("x-content-type-options", "nosniff")
        .body(full(value.to_string()))
        .unwrap()
}
fn unavailable() -> Response<Body> {
    fail(
        StatusCode::SERVICE_UNAVAILABLE,
        "unavailable",
        "Sign-in is unavailable on this controller right now. Try again shortly.",
    )
}
#[cfg(test)]
thread_local! {
    /// A test's stand-in for `DAEDALUS_WEB_SIGNIN=only` on its own thread.
    pub(super) static SIGN_IN_ONLY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether this host runs with the legacy panel sign-in off
/// (`DAEDALUS_WEB_SIGNIN=only`, read as [`Gate::configured`] reads it). Only
/// then has the controller a handler for the login page's read
/// (`shell.login_shell`, controller-core `rust_sign_in`): with the legacy
/// sign-in still on it stays the app's, and a table moving it is refused.
pub(super) fn sign_in_only() -> bool {
    #[cfg(test)]
    if SIGN_IN_ONLY.get() {
        return true;
    }
    std::env::var("DAEDALUS_WEB_SIGNIN").as_deref() == Ok("only")
}

fn signed_out() -> Response<Body> {
    fail(StatusCode::UNAUTHORIZED, "signed-out", "Sign in first.")
}

impl Gate {
    /// The switch, read once at start.
    pub(super) fn configured(origin: &str) -> Result<Option<Arc<Self>>> {
        match std::env::var("DAEDALUS_WEB_SIGNIN").ok().as_deref() {
            None | Some("off") => Ok(None),
            Some(mode @ ("alongside" | "only")) => {
                let sole = mode == "only";
                let file = std::env::var_os("DAEDALUS_CONTROLLER_STORE")
                    .map(PathBuf::from)
                    .ok_or_else(|| anyhow::anyhow!("no DAEDALUS_CONTROLLER_STORE"))?;
                let people = match crate::controller::authority::open_people(&file) {
                    Ok(p) => {
                        if sole {
                            tracing::info!("browser sign-in on, the legacy sign-in off");
                        } else {
                            tracing::info!("browser sign-in on, alongside the legacy sign-in");
                        }
                        Some(Arc::new(p))
                    }
                    // The machines' links and the legacy door must not wait on it.
                    Err(error) => {
                        tracing::error!(%error, "browser sign-in unavailable");
                        None
                    }
                };
                let gate = Self {
                    file,
                    ..Self::new(people, origin)
                };
                let gate = if sole { gate.only() } else { gate };
                #[cfg(target_os = "linux")]
                let gate = Self {
                    enrollment: enrollment::Enrollment::configured().unwrap_or_else(|_| {
                        tracing::error!("enrollment unavailable");
                        None
                    }),
                    ..gate
                };
                Ok(Some(Arc::new(gate)))
            }
            Some(other) => anyhow::bail!("DAEDALUS_WEB_SIGNIN: unknown value {other}"),
        }
    }
    pub(super) fn new(people: Option<Arc<People>>, origin: &str) -> Self {
        Self {
            people: OnceCell::new_with(people),
            file: PathBuf::new(),
            #[cfg(target_os = "linux")]
            enrollment: None,
            secure: origin.starts_with("https://"),
            origin: origin.into(),
            hashing: Semaphore::new(2),
            failures: Mutex::default(),
            sole: false,
        }
    }
    /// The same gate with the legacy panel sign-in off (`only`).
    pub(super) fn only(self) -> Self {
        Self { sole: true, ..self }
    }
    /// Whether the legacy panel sign-in is off: our session is then the only
    /// browser authority, and Node is never asked.
    pub(super) fn sole(&self) -> bool {
        self.sole
    }
    fn cookie_name(&self) -> &'static str {
        if self.secure {
            COOKIE_SECURE
        } else {
            COOKIE_PLAIN
        }
    }

    /// This request's token: exactly one cookie of our name, of our shape.
    /// Two (a cookie tossed in beside ours) is none.
    fn token(&self, headers: &HeaderMap) -> Option<Token> {
        let name = self.cookie_name();
        let mut found = None;
        for value in headers.get_all(header::COOKIE) {
            for pair in value.to_str().ok()?.split(';') {
                let Some((n, v)) = pair.trim().split_once('=') else {
                    continue;
                };
                if n == name {
                    if found.is_some() {
                        return None;
                    }
                    found = Some(v.to_owned());
                }
            }
        }
        Token::parse(&found?)
    }

    async fn people(&self) -> Result<Arc<People>> {
        self.people
            .get_or_try_init(|| {
                let file = self.file.clone();
                blocking(move || Ok(Arc::new(crate::controller::authority::open_people(&file)?)))
            })
            .await
            .cloned()
    }

    /// This request's person; None for a request with no live session of
    /// ours; [`Down`] when the store could not say.
    async fn principal(&self, headers: &HeaderMap) -> Result<Option<Principal>> {
        let Some(token) = self.token(headers) else {
            return Ok(None);
        };
        let people = self.people().await?;
        blocking(move || people.check(&token, now())).await
    }

    /// The operation route's question for an operation Rust serves, asked
    /// fresh on every request. Never asked for one Node serves.
    pub(super) async fn decide(&self, headers: &HeaderMap, access: Access) -> Result<Decision> {
        Ok(match self.principal(headers).await? {
            None => Decision::Absent,
            Some(p) if permits(p.person.role, access) => Decision::Allowed {
                actor: (p.person.role == Role::Owner).then(|| p.person.username.clone()),
            },
            Some(_) => Decision::Denied,
        })
    }

    /// The Pocket ID account linked to this request's person, for the
    /// Profile operations (site/profile.rs). The store is asked only for
    /// them, and never Pocket ID: a link is a row, so an IdP that is down
    /// changes nothing here.
    pub(super) async fn pocket_id_of(&self, headers: &HeaderMap) -> super::site::Who {
        use super::site::Who;
        let link: Result<Who> = async {
            let Some(me) = self.principal(headers).await? else {
                return Ok(Who::Nobody);
            };
            let people = self.people().await?;
            let link = blocking(move || people.link_of(&me.person)).await?;
            Ok(link.map_or(Who::Unlinked, |l| Who::Linked(l.subject)))
        }
        .await;
        link.unwrap_or(Who::Unknown)
    }

    /// This request's person and their role now, for Node to hear (only
    /// once the legacy sign-in is off): see [`tell`].
    pub(super) async fn person(&self, headers: &HeaderMap) -> Result<Option<(String, Role)>> {
        Ok(self
            .principal(headers)
            .await?
            .map(|p| (p.person.username, p.person.role)))
    }

    /// The owner behind this request, asked fresh, or None: the question the
    /// log viewer, the dispatch page and the GitHub callback put to Node's
    /// bootstrap until the legacy sign-in is off.
    pub(super) async fn owner(&self, headers: &HeaderMap) -> Result<Option<String>> {
        Ok(self
            .person(headers)
            .await?
            .and_then(|(username, role)| (role == Role::Owner).then_some(username)))
    }

    pub(super) async fn handle(&self, parts: Parts, body: Incoming) -> Result<Response<Body>> {
        match self.answer(parts, body).await {
            Err(e) if e.is::<Down>() => Ok(unavailable()),
            answered => answered,
        }
    }

    async fn answer(&self, parts: Parts, body: Incoming) -> Result<Response<Body>> {
        #[cfg(target_os = "linux")]
        if enrollment::owns(parts.uri.path()) {
            let Some(enrollment) = self.enrollment.as_ref() else {
                return Ok(super::refuse(StatusCode::NOT_FOUND));
            };
            if !self.secure || self.people().await.is_err() {
                return Ok(unavailable());
            }
            return Ok(enrollment.handle(parts, body).await);
        }
        let people = self.people().await?;
        if parts.uri.query().is_some() {
            return Ok(fail(StatusCode::BAD_REQUEST, "query", "No query here."));
        }
        let path = parts.uri.path().strip_prefix(PREFIX).unwrap_or_default();
        let get = matches!(parts.method, Method::GET | Method::HEAD);
        let post = parts.method == Method::POST;
        let owner_exists = || {
            let people = people.clone();
            blocking(move || people.owner_exists())
        };
        match (path, get, post) {
            ("session", true, _) => {
                let me = self.principal(&parts.headers).await?;
                Ok(reply(
                    StatusCode::OK,
                    &session(me.as_ref(), owner_exists().await?),
                ))
            }
            ("people", true, _) => {
                let Some(me) = self.principal(&parts.headers).await? else {
                    return Ok(signed_out());
                };
                let listed = blocking(move || {
                    Ok(match people.list(&me, now())? {
                        Ok(listed) => Ok((listed, people.links(&me)?.unwrap_or_default())),
                        Err(r) => Err(r),
                    })
                })
                .await?;
                Ok(match listed {
                    Ok((listed, links)) => {
                        let people: Vec<Value> = listed
                            .into_iter()
                            .map(|(p, sessions)| {
                                let link = links.iter().find(|(u, _)| *u == p.username);
                                json!({
                                    "username": p.username,
                                    "role": p.role.name(),
                                    "disabled": p.disabled,
                                    "sessions": sessions,
                                    "pocketId": link.map(|(_, l)| json!({
                                        "subject": l.subject,
                                        "linkedAt": l.linked_at,
                                        "linkedBy": l.linked_by,
                                    })),
                                })
                            })
                            .collect();
                        reply(StatusCode::OK, &json!({ "people": people }))
                    }
                    Err(r) => refused(&r),
                })
            }
            ("sign-in", _, true) => {
                let form = match self.form(&parts.headers, body).await {
                    Ok(f) => f,
                    Err(res) => return Ok(res),
                };
                let (user, pass) = (field(&form, "username"), field(&form, "password"));
                if let Some(wait) = self.waiting(&user) {
                    let mut res = fail(
                        StatusCode::TOO_MANY_REQUESTS,
                        "waiting",
                        &format!("Too many failed attempts. Try again in {wait} s."),
                    );
                    res.headers_mut()
                        .insert(header::RETRY_AFTER, HeaderValue::from(wait));
                    return Ok(res);
                }
                let Ok(_slot) =
                    tokio::time::timeout(Duration::from_secs(5), self.hashing.acquire()).await
                else {
                    return Ok(unavailable());
                };
                let outcome = blocking({
                    let (people, user) = (people.clone(), user.clone());
                    move || people.sign_in(&user, &pass, now())
                })
                .await?;
                match outcome {
                    Ok((token, me)) => {
                        self.failures.lock().unwrap().remove(&user);
                        self.signed_in(&token, &me)
                    }
                    Err(refusal) => {
                        self.failed(&user);
                        Ok(refused(&refusal))
                    }
                }
            }
            ("setup", _, true) => {
                let keys = people.clone();
                let form = match self.form(&parts.headers, body).await {
                    Ok(f) => f,
                    Err(res) => return Ok(res),
                };
                let Ok(_slot) =
                    tokio::time::timeout(Duration::from_secs(5), self.hashing.acquire()).await
                else {
                    return Ok(unavailable());
                };
                let outcome = blocking({
                    let (code, user, pass) = (
                        field(&form, "code"),
                        field(&form, "username"),
                        field(&form, "password"),
                    );
                    move || people.setup(&code, &user, &pass, now())
                })
                .await?;
                match outcome {
                    // The first owner's recovery key rides the answer, once.
                    Ok((token, me)) => self.set_up(&token, &me, keys).await,
                    Err(refusal) => Ok(refused(&refusal)),
                }
            }
            ("sign-out", _, true) => {
                if let Err(res) = self.form(&parts.headers, body).await {
                    return Ok(res);
                }
                if let Some(token) = self.token(&parts.headers) {
                    blocking(move || people.sign_out(&token, now())).await?;
                }
                let mut res = reply(StatusCode::OK, &session(None, true));
                res.headers_mut()
                    .insert(header::SET_COOKIE, self.cookie(None)?);
                Ok(res)
            }
            ("people/pocket-id" | "people/pocket-id/unlink", _, true) => {
                let form = match self.form(&parts.headers, body).await {
                    Ok(f) => f,
                    Err(res) => return Ok(res),
                };
                let Some(me) = self.principal(&parts.headers).await? else {
                    return Ok(signed_out());
                };
                let user = field(&form, "username");
                let outcome = if path == "people/pocket-id" {
                    // Pasted from Pocket ID's admin page: the spaces around it go.
                    let subject = field(&form, "subject").trim().to_owned();
                    blocking(move || people.link(&me, &user, &subject, now())).await?
                } else {
                    blocking(move || people.unlink(&me, &user, now())).await?
                };
                Ok(match outcome {
                    Ok(()) => reply(StatusCode::OK, &json!({ "ok": true })),
                    Err(r) => refused(&r),
                })
            }
            ("password", _, true) => {
                let form = match self.form(&parts.headers, body).await {
                    Ok(f) => f,
                    Err(res) => return Ok(res),
                };
                let (Some(me), Some(token)) = (
                    self.principal(&parts.headers).await?,
                    self.token(&parts.headers),
                ) else {
                    return Ok(signed_out());
                };
                let Some(_slot) = self.hashing_slot().await else {
                    return Ok(unavailable());
                };
                let (current, next) = (field(&form, "password"), field(&form, "newPassword"));
                let changed =
                    blocking(move || people.change_password(&me, &token, &current, &next, now()))
                        .await?;
                Ok(match changed {
                    Ok(()) => reply(StatusCode::OK, &json!({ "ok": true })),
                    Err(r) => recovery::refused(&r),
                })
            }
            (
                "people/add" | "people/role" | "people/revoke" | "people/disable" | "people/enable",
                _,
                true,
            ) => {
                let form = match self.form(&parts.headers, body).await {
                    Ok(f) => f,
                    Err(res) => return Ok(res),
                };
                let Some(me) = self.principal(&parts.headers).await? else {
                    return Ok(signed_out());
                };
                if me.person.role != Role::Owner {
                    return Ok(refused(&Refusal::Forbidden));
                }
                let user = field(&form, "username");
                let role = Role::parse(&field(&form, "role"));
                let outcome = match (path, role) {
                    ("people/add", Some(role)) => {
                        let Ok(_slot) =
                            tokio::time::timeout(Duration::from_secs(5), self.hashing.acquire())
                                .await
                        else {
                            return Ok(unavailable());
                        };
                        let pass = field(&form, "password");
                        blocking(move || people.add(&me, &user, role, &pass, now())).await?
                    }
                    ("people/role", Some(role)) => {
                        blocking(move || people.set_role(&me, &user, role, now())).await?
                    }
                    ("people/disable" | "people/enable", _) => {
                        let off = path == "people/disable";
                        blocking(move || people.set_disabled(&me, &user, off, now())).await?
                    }
                    ("people/revoke", _) => {
                        blocking(move || people.revoke_sessions(&me, &user, now()))
                            .await?
                            .map(|_| ())
                    }
                    _ => {
                        return Ok(fail(
                            StatusCode::BAD_REQUEST,
                            "role",
                            "Choose a role: owner, member or guest.",
                        ))
                    }
                };
                Ok(match outcome {
                    Ok(()) => reply(StatusCode::OK, &json!({ "ok": true })),
                    Err(r) => refused(&r),
                })
            }
            // The recovery key and the console code (recovery.rs, wave 6.4.4).
            (p, _, _) if recovery::owns(p) => {
                self.recovery(&parts, p, get, post, body, people).await
            }
            _ => Ok(fail(
                StatusCode::NOT_FOUND,
                "not-found",
                "No such endpoint.",
            )),
        }
    }

    /// A same-origin JSON object of strings, or the response that refuses it.
    async fn form(
        &self,
        headers: &HeaderMap,
        body: Incoming,
    ) -> Result<HashMap<String, String>, Response<Body>> {
        if headers.get_all(header::ORIGIN).iter().count() != 1
            || headers.get(header::ORIGIN).and_then(|h| h.to_str().ok()) != Some(&self.origin)
            || headers
                .get("sec-fetch-site")
                .is_some_and(|v| v != "same-origin")
        {
            return Err(fail(
                StatusCode::FORBIDDEN,
                "origin",
                "Only this site's own pages may do that.",
            ));
        }
        let media = headers
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.split(';').next())
            .map(str::trim);
        if headers.get_all(header::CONTENT_TYPE).iter().count() != 1
            || media != Some("application/json")
            || headers.contains_key(header::CONTENT_ENCODING)
        {
            return Err(fail(
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
                "media-type",
                "Send JSON.",
            ));
        }
        let bytes = Limited::new(body, BODY_LIMIT)
            .collect()
            .await
            .map_err(|_| fail(StatusCode::PAYLOAD_TOO_LARGE, "too-large", "Too large."))?
            .to_bytes();
        if bytes.is_empty() {
            return Ok(HashMap::new());
        }
        serde_json::from_slice(&bytes).map_err(|_| {
            fail(
                StatusCode::BAD_REQUEST,
                "body",
                "Send one object of strings.",
            )
        })
    }

    /// Seconds before `user` may try again, if they must wait.
    fn waiting(&self, user: &str) -> Option<u64> {
        let failures = self.failures.lock().unwrap();
        let (n, last) = *failures.get(user)?;
        if n < FREE_FAILURES {
            return None;
        }
        let wait = (1u64 << (n - FREE_FAILURES).min(10)).min(MAX_WAIT) as i64;
        let left = last + wait - now();
        (left > 0).then_some(left as u64)
    }
    fn failed(&self, user: &str) {
        let mut failures = self.failures.lock().unwrap();
        if failures.len() > 10_000 {
            failures.clear();
        }
        let entry = failures.entry(user.to_owned()).or_insert((0, 0));
        *entry = (entry.0.saturating_add(1), now());
    }

    fn cookie(&self, token: Option<&Token>) -> Result<HeaderValue> {
        let (value, age) = match token {
            Some(t) => (t.as_str(), TIMING.max),
            None => ("", 0),
        };
        let secure = if self.secure { "; Secure" } else { "" };
        Ok(HeaderValue::from_str(&format!(
            "{}={value}; Path=/; Max-Age={age}; HttpOnly{secure}; SameSite=Strict",
            self.cookie_name()
        ))?)
    }
    /// The panel's "Sign out" (its rail menu, Profile and the palette link
    /// to `GET /api/auth/end`, the legacy sign-in's door) once that sign-in is
    /// off: ends this browser's session of ours, clears its cookie and sends it
    /// to our sign-in page, as Auth.js ended its own and went to /login. The
    /// cookie is SameSite=Strict, so a link on another site carries none and
    /// ends nothing. The box's other apps are the same site (one registrable
    /// domain): a link there does sign this browser out, and no more.
    pub(super) async fn end_session(&self, headers: &HeaderMap) -> Result<Response<Body>> {
        if let Some(token) = self.token(headers) {
            let people = self.people().await?;
            blocking(move || people.sign_out(&token, now())).await?;
        }
        let mut res = Response::builder()
            .status(StatusCode::FOUND)
            .header(header::LOCATION, "/access/sign-in")
            .header(header::CACHE_CONTROL, "no-store")
            .body(full(""))?;
        res.headers_mut()
            .insert(header::SET_COOKIE, self.cookie(None)?);
        Ok(res)
    }
    fn signed_in(&self, token: &Token, me: &Principal) -> Result<Response<Body>> {
        let mut res = reply(StatusCode::OK, &session(Some(me), true));
        res.headers_mut()
            .insert(header::SET_COOKIE, self.cookie(Some(token))?);
        Ok(res)
    }
}

/// What `/access/api/session` says, and what a sign-in answers.
fn session(me: Option<&Principal>, owner_exists: bool) -> Value {
    let limits = json!({ "maxSeconds": TIMING.max, "idleSeconds": TIMING.idle });
    match me {
        None => json!({ "signedIn": false, "ownerExists": owner_exists, "limits": limits }),
        Some(p) => json!({
            "signedIn": true,
            "ownerExists": true,
            "limits": limits,
            "username": p.person.username,
            "role": p.person.role.name(),
            "expiresAt": p.expires_at,
            "idleAt": p.idle_at,
        }),
    }
}

/// `Cookie` as Node may see it: every pair but ours. None when nothing is
/// left. Node never holds a credential of this door.
pub(super) fn without_ours(value: &HeaderValue) -> Option<HeaderValue> {
    let Ok(text) = value.to_str() else {
        return Some(value.clone());
    };
    let kept: Vec<&str> = text
        .split(';')
        .map(str::trim)
        .filter(|pair| {
            let name = pair.split_once('=').map_or(*pair, |(n, _)| n);
            !pair.is_empty() && name != COOKIE_SECURE && name != COOKIE_PLAIN
        })
        .collect();
    (!kept.is_empty())
        .then(|| HeaderValue::from_str(&kept.join("; ")).ok())
        .flatten()
}

/// The legacy panel sign-in's own doors, once it is off: `/login` sends the
/// browser to ours, and Auth.js's `/api/auth/*` is not served (its sign-out,
/// `GET /api/auth/end`, is [`Gate::end_session`], asked first). None for any
/// other path.
pub(super) fn retired(path: &str) -> Option<Response<Body>> {
    if path == "/login" {
        return Some(
            Response::builder()
                .status(StatusCode::FOUND)
                .header(header::LOCATION, "/access/sign-in")
                .header(header::CACHE_CONTROL, "no-store")
                .body(full(""))
                .unwrap(),
        );
    }
    (path == "/api/auth" || path.starts_with("/api/auth/"))
        .then(|| super::refuse(StatusCode::NOT_FOUND))
}

/// Whether the path is this door's, once it is switched on. The pages
/// beside it (`/access`, `/access/sign-in`, …) are the app's.
pub(super) fn owns(path: &str) -> bool {
    #[cfg(target_os = "linux")]
    if enrollment::owns(path) {
        return true;
    }
    path.starts_with(PREFIX)
}

/// One question to the store, off the reactor. Whatever goes wrong is
/// logged here and is [`Down`] to the caller.
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    let asked = tokio::task::spawn_blocking(f).await;
    asked.map_err(Into::into).flatten().map_err(|error| {
        tracing::error!(%error, "browser sign-in: the people store did not answer");
        Down.into()
    })
}
fn field(form: &HashMap<String, String>, name: &str) -> String {
    form.get(name).cloned().unwrap_or_default()
}

#[cfg(target_os = "linux")]
mod enrollment;
mod recovery;
#[cfg(test)]
mod tests;
