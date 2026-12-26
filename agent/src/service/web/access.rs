//! Waves 6.4.2 to 6.10.1: the control plane's browser sign-in, the only one.
//! A valid session here decides every operation, the bootstrap, the log viewer
//! and the deploy images; `sole.rs` and `phone/door.rs` answer what holds a
//! token instead.
//!
//! Only JSON here: the pages (`/access`, `/access/sign-in`,
//! `/access/setup`) are the app's (ui/src/routes/access*.tsx), which call
//! these from the browser.
//!
//! | endpoint                         | what                                               |
//! |----------------------------------|----------------------------------------------------|
//! | `GET  /access/api/session`       | who this session is; whether the site has an owner  |
//! | `POST /access/api/sign-in`       | `{username, password}` or `{passkey}` → session cookie |
//! | `POST /access/api/setup`         | `{code, username, password}`, or `passkey` in its place → first owner + cookie |
//! | `POST /access/api/sign-out`      | ends this session, clears the cookie                |
//! | `GET  /access/api/people`        | owner: everyone, their role and open sessions       |
//! | `POST /access/api/people/add`    | owner: `{username, password, role}`                 |
//! | `POST /access/api/people/role`   | owner: `{username, role}`, effective at once        |
//! | `POST /access/api/people/revoke` | owner: `{username}`, ends every session of theirs   |
//! | `POST /access/api/people/disable` | owner: `{username}`, switched off: sessions, recovery key and enrollments end; never the last owner |
//! | `POST /access/api/people/enable` | owner: `{username}`, may sign in again        |
//! | `POST /access/api/password`      | anyone signed in: `{password, newPassword}`; their other sessions end |
//! | `POST /access/api/machine/approve` | owner: `{id, publicKey, password}`, lets the machine that waits with that key in (machine.rs) |
//! | `POST /access/api/people/pocket-id` | owner: `{username, subject}`, links a Pocket ID account |
//! | `POST /access/api/people/pocket-id/unlink` | owner, or the person: `{username}` |
//!
//! The passkeys (access/passkeys.rs) and the phones (access/phones.rs) have
//! theirs beside these, and so have the
//! codes a computer or a phone joins by (access/meeting.rs).
//! The recovery key and the console code have their own endpoints beside
//! these (recovery.rs, wave 6.4.4).
//!
//! A refusal is `{error, message}`: `error` a fixed word, `message` a
//! sentence for a person. Every POST is same-origin JSON: one `Origin`
//! equal to the site's, `Sec-Fetch-Site` absent or `same-origin`,
//! `application/json` of at most 8 KiB. The cookie is `__Host-` prefixed,
//! HttpOnly, Secure and SameSite=Strict on HTTPS; on a loopback site served
//! over plain HTTP (a local controller with no domain) it is the unprefixed
//! name without Secure.
//!
//! `/login` sends the browser to `/access/sign-in` and `/api/auth/*` is not
//! served, but for the sign-out the panel links to (`/api/auth/end`).
//!
//! **What never makes an owner here:** the peer's uid, a loopback Host or
//! `X-Forwarded-For`, a Pocket ID cookie,
//! a machine's or a phone's token. Only the setup code the host mints.
use super::{full, Body};
use crate::controller::admission::{admits, Caller};
use anyhow::{Context as _, Result};
use daedalus_controller_core::operations::Action;
use daedalus_people::{People, Principal, Refusal, Role, Token, TIMING};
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
/// may use, or a name under `.localhost`: a home with no domain.
pub(super) fn scheme(host: &str, requested: Option<&str>) -> Result<&'static str> {
    match requested.unwrap_or("https") {
        "https" => Ok("https"),
        "http" => {
            let name = host
                .rsplit_once(':')
                .filter(|(_, port)| port.bytes().all(|b| b.is_ascii_digit()) && !port.is_empty())
                .map_or(host, |(name, _)| name);
            anyhow::ensure!(
                matches!(name, "localhost" | "127.0.0.1" | "[::1]") || local(name).is_some(),
                "plain HTTP is for a loopback host only"
            );
            Ok("http")
        }
        other => anyhow::bail!("DAEDALUS_WEB_SCHEME: unknown scheme {other}"),
    }
}

/// `<name>` of `<name>.localhost`.
fn local(host: &str) -> Option<&str> {
    host.strip_suffix(".localhost")
        .filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
}

/// What a browser may call this home: every same-origin check asks here.
#[derive(Clone, Debug)]
pub(super) enum Names {
    /// One name, and the whole of its origin.
    One { host: String, origin: String },
    /// `<name>.localhost`, as an app of the front (node/front/): its port is
    /// the one the front got on the computer the visit came in at, and on
    /// another computer of the home it may be `<name>--<computer>`. The front
    /// checked both; every such name is this computer to a browser.
    Local(String),
    /// A server without a domain has both: a name of its own behind its proxy,
    /// which only a computer that was told of it finds, and the one that every
    /// computer and phone of the home has.
    Both(Box<Names>, String),
}
/// How a request came.
enum Way<'a> {
    /// By the one name: its whole origin.
    Named(&'a str),
    /// By the front.
    Front,
}
fn asked(headers: &HeaderMap) -> Option<&str> {
    headers.get(header::HOST).and_then(|h| h.to_str().ok())
}
/// Whether the Host `asked` is `<own>.localhost` or `<own>--<computer>.localhost`.
fn is_local(own: &str, asked: &str) -> bool {
    let (name, port) = asked.split_once(':').unwrap_or((asked, "80"));
    port.parse::<u16>().is_ok()
        && local(name).is_some_and(|name| {
            let rest = name.strip_prefix(own);
            rest.is_some_and(|r| r.is_empty() || r.starts_with("--"))
        })
}
impl Names {
    pub(super) fn new(scheme: &str, host: &str) -> Self {
        match local(host).filter(|_| scheme == "http") {
            Some(name) => Self::Local(name.into()),
            None => Self::One {
                host: host.into(),
                origin: format!("{scheme}://{host}"),
            },
        }
    }
    /// With the name that every computer of the home has for it as well.
    pub(super) fn and_local(self, own: &str) -> Self {
        Self::Both(Box::new(self), own.into())
    }
    pub(super) fn host(&self, asked: Option<&HeaderValue>) -> bool {
        let said = asked.and_then(|h| h.to_str().ok());
        said.is_some_and(|said| match self {
            Self::One { host, .. } => host == said,
            Self::Local(own) => is_local(own, said),
            Self::Both(one, own) => is_local(own, said) || one.host(asked),
        })
    }
    fn way(&self, headers: &HeaderMap) -> Way<'_> {
        match self {
            Self::One { origin, .. } => Way::Named(origin),
            Self::Local(_) => Way::Front,
            Self::Both(_, own) if asked(headers).is_some_and(|h| is_local(own, h)) => Way::Front,
            Self::Both(one, _) => one.way(headers),
        }
    }
    /// Whether the request says, once, that a page of this home sent it.
    pub(super) fn origin(&self, headers: &HeaderMap) -> bool {
        headers.get_all(header::ORIGIN).iter().count() == 1
            && headers
                .get(header::ORIGIN)
                .and_then(|h| h.to_str().ok())
                .is_some_and(|said| said == self.of(headers))
    }
    /// The origin of the page behind this request, whose Host was checked.
    pub(super) fn of(&self, headers: &HeaderMap) -> String {
        match self.way(headers) {
            Way::Named(origin) => origin.into(),
            Way::Front => format!("http://{}", asked(headers).unwrap_or_default()),
        }
    }
    /// Where a phone finds the pages, for one that joins from the page behind
    /// this request.
    pub(super) fn for_phones(&self, headers: &HeaderMap) -> String {
        match self {
            Self::Both(_, own) => format!("http://{own}.localhost"),
            _ => self.of(headers),
        }
    }
    /// Whether a phone finds the pages by their address alone.
    fn found(&self) -> bool {
        matches!(self, Self::One { origin, .. } if origin.starts_with("https://"))
    }
    fn secure(&self, headers: &HeaderMap) -> bool {
        matches!(self.way(headers), Way::Named(origin) if origin.starts_with("https://"))
    }
}
/// As a test says it: the whole origin.
#[cfg(test)]
impl From<&str> for Names {
    fn from(origin: &str) -> Self {
        let (scheme, host) = origin.split_once("://").unwrap();
        Self::new(scheme, host)
    }
}

pub(super) struct Gate {
    enrollment: Option<Arc<enrollment::Enrollment>>,
    /// Empty while the store would not open: each request that needs it
    /// tries again, and answers 503 until it does.
    people: OnceCell<Arc<People>>,
    file: PathBuf,
    names: Names,
    /// argon2 is memory-hard on purpose: two at a time.
    hashing: Semaphore,
    failures: Mutex<HashMap<String, (u32, i64)>>,
    /// In a test, instead of the controller's own.
    #[cfg(test)]
    registry: Option<Arc<crate::controller::link::Registry>>,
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

/// The paired device behind a request, as its grant says now.
pub(super) struct Device {
    pub caller: Caller,
    pub name: String,
    pub person: i64,
}
/// What a request's session says about one Rust-served operation.
#[derive(Debug, PartialEq)]
pub(super) enum Decision {
    /// No session.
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
        Refusal::Credentials | Refusal::Passkey => StatusCode::UNAUTHORIZED,
        Refusal::Code | Refusal::Forbidden => StatusCode::FORBIDDEN,
        Refusal::OwnerExists | Refusal::UsernameTaken | Refusal::LastOwner => StatusCode::CONFLICT,
        Refusal::InvalidUsername | Refusal::WeakPassword | Refusal::InvalidSubject => {
            StatusCode::BAD_REQUEST
        }
        Refusal::SubjectTaken | Refusal::LastWayIn => StatusCode::CONFLICT,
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
        "Sign-in is unavailable right now. Try again shortly.",
    )
}
fn too_many(wait: u64) -> Response<Body> {
    let mut res = fail(
        StatusCode::TOO_MANY_REQUESTS,
        "waiting",
        &format!("Too many failed attempts. Try again in {wait} s."),
    );
    res.headers_mut()
        .insert(header::RETRY_AFTER, HeaderValue::from(wait));
    res
}
fn signed_out() -> Response<Body> {
    fail(StatusCode::UNAUTHORIZED, "signed-out", "Sign in first.")
}

impl Gate {
    /// The gate over the controller's store. One that will not open at start
    /// is tried again by each request that needs it ([`Self::people`]).
    pub(super) fn configured(names: Names) -> Result<Arc<Self>> {
        let file = std::env::var_os("DAEDALUS_CONTROLLER_STORE")
            .map(PathBuf::from)
            .ok_or_else(|| anyhow::anyhow!("no DAEDALUS_CONTROLLER_STORE"))?;
        let people = match crate::controller::authority::open_people(&file) {
            Ok(p) => {
                tracing::info!("browser sign-in on");
                Some(Arc::new(p))
            }
            // The machines' links must not wait on it.
            Err(error) => {
                tracing::error!(%error, "browser sign-in unavailable");
                None
            }
        };
        let gate = Self {
            file,
            ..Self::new(people, names)
        };
        let gate = Self {
            enrollment: enrollment::Enrollment::configured().unwrap_or_else(|_| {
                tracing::error!("enrollment unavailable");
                None
            }),
            ..gate
        };
        Ok(Arc::new(gate))
    }
    pub(super) fn new(people: Option<Arc<People>>, names: impl Into<Names>) -> Self {
        let names = names.into();
        Self {
            people: OnceCell::new_with(people),
            file: PathBuf::new(),
            enrollment: None,
            names,
            hashing: Semaphore::new(2),
            failures: Mutex::default(),
            #[cfg(test)]
            registry: None,
        }
    }
    fn cookie_name(&self, headers: &HeaderMap) -> &'static str {
        if self.names.secure(headers) {
            COOKIE_SECURE
        } else {
            COOKIE_PLAIN
        }
    }

    /// This request's token: exactly one cookie of our name, of our shape.
    /// Two (a cookie tossed in beside ours) is none.
    fn token(&self, headers: &HeaderMap) -> Option<Token> {
        let name = self.cookie_name(headers);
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

    /// The operation route's question, asked fresh on every request.
    pub(super) async fn decide(&self, headers: &HeaderMap, action: &Action) -> Result<Decision> {
        Ok(match self.principal(headers).await? {
            None => Decision::Absent,
            Some(p) if admits(action, Caller::Person(p.person.role)) => Decision::Allowed {
                actor: (p.person.role == Role::Owner).then(|| p.person.username.clone()),
            },
            Some(_) => Decision::Denied,
        })
    }

    /// The Pocket ID account linked to this request's person, for the
    /// Profile operations (site/profile.rs). The store is asked only for
    /// them, and never Pocket ID: a link is a row, so an IdP that is down
    /// changes nothing here.
    pub(super) async fn pocket_id_of(
        &self,
        headers: &HeaderMap,
        device: Option<i64>,
    ) -> super::site::Who {
        use super::site::Who;
        let link: Result<Who> = async {
            let person = match device {
                Some(person) => person,
                None => match self.principal(headers).await? {
                    Some(me) => me.person.id,
                    None => return Ok(Who::Nobody),
                },
            };
            let people = self.people().await?;
            let link = blocking(move || people.link_of(person)).await?;
            Ok(link.map_or(Who::Unlinked, |l| Who::Linked(l.subject)))
        }
        .await;
        link.unwrap_or(Who::Unknown)
    }

    /// This request's person and their role now.
    pub(super) async fn person(&self, headers: &HeaderMap) -> Result<Option<(String, Role)>> {
        Ok(self
            .principal(headers)
            .await?
            .map(|p| (p.person.username, p.person.role)))
    }

    /// The device a token's digest names and its owner's word for it, asked
    /// fresh; None on any doubt.
    pub(super) async fn device(&self, digest: [u8; 32]) -> Option<Device> {
        let enrollment = self.enrollment.clone()?;
        let asked = blocking(move || {
            let (device, exchange, due) = enrollment.patient(|host| {
                host.inspect(|c, at| {
                    let (person, _, exchange, caller) = c.device_caller(&digest, at)?;
                    let (name, seen) = c
                        .store
                        .device_seen(&exchange)?
                        .context("missing device record")?;
                    let device = Device {
                        caller,
                        name,
                        person,
                    };
                    Ok((device, exchange, seen.is_none_or(|t| at - t >= 60)))
                })
            })?;
            if due {
                // Shown on the owner's list; it decides nothing.
                let _ = enrollment
                    .patient(|host| host.inspect(|c, at| c.store.touch_device(&exchange, at)));
            }
            Ok(device)
        });
        asked.await.ok()
    }

    /// The owner behind this request, asked fresh, or None.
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
        if enrollment::owns(parts.uri.path()) {
            let Some(enrollment) = self.enrollment.as_ref() else {
                return Ok(super::refuse(StatusCode::NOT_FOUND));
            };
            // Without https only what came by the front, which let nobody else in.
            let headers = &parts.headers;
            let front = matches!(self.names.way(headers), Way::Front);
            if !(self.names.secure(headers) || front) || self.people().await.is_err() {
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
                let mut said = session(me.as_ref(), owner_exists().await?);
                // Whether the page that signs in offers a passkey first.
                said["passkeys"] = blocking(move || people.passkeys_any()).await?.into();
                // Its own pages are few, and no other sign-in stands beside this one.
                said["ownHome"] = super::own_home::here().into();
                Ok(reply(StatusCode::OK, &said))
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
                if let Some(answer) = form.get("passkey").cloned() {
                    let page = self.page(&parts.headers);
                    let done = blocking(move || people.sign_in_with_passkey(&answer, &page, now()))
                        .await?;
                    return match done {
                        Ok((token, me)) => self.signed_in(&parts.headers, &token, &me),
                        Err(refusal) => Ok(refused(&refusal)),
                    };
                }
                let (user, pass) = (field(&form, "username"), field(&form, "password"));
                let name = user.clone();
                let outcome = self
                    .guess(&user, |_| true, move || people.sign_in(&name, &pass, now()))
                    .await?;
                match outcome {
                    Ok(Ok((token, me))) => self.signed_in(&parts.headers, &token, &me),
                    Ok(Err(refusal)) => Ok(refused(&refusal)),
                    Err(res) => Ok(res),
                }
            }
            ("setup", _, true) => {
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
                    let page = self.page(&parts.headers);
                    let (code, user) = (field(&form, "code"), field(&form, "username"));
                    let (pass, passkey) = (field(&form, "password"), form.get("passkey").cloned());
                    move || match passkey {
                        Some(answer) => {
                            people.setup_with_passkey(&code, &user, &answer, &page, now())
                        }
                        None => people.setup(&code, &user, &pass, now()),
                    }
                })
                .await?;
                match outcome {
                    Ok((token, me)) => self.signed_in(&parts.headers, &token, &me),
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
                    .insert(header::SET_COOKIE, self.cookie(&parts.headers, None)?);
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
                let (current, next) = (field(&form, "password"), field(&form, "newPassword"));
                let user = me.person.username.clone();
                let changed = self
                    .guess(&user, recovery::wrong_password, move || {
                        people.change_password(&me, &token, &current, &next, now())
                    })
                    .await?;
                Ok(match changed {
                    Ok(Ok(())) => reply(StatusCode::OK, &json!({ "ok": true })),
                    Ok(Err(r)) => recovery::refused(&r),
                    Err(res) => res,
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
                        let belonging = self.belonging();
                        blocking(move || {
                            let done = people.set_role(&me, &user, role, now())?;
                            Belonging::settle(belonging, &people);
                            Ok(done)
                        })
                        .await?
                    }
                    ("people/disable" | "people/enable", _) => {
                        let off = path == "people/disable";
                        let belonging = self.belonging();
                        blocking(move || {
                            let done = people.set_disabled(&me, &user, off, now())?;
                            Belonging::settle(belonging, &people);
                            Ok(done)
                        })
                        .await?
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
            ("machine/approve" | "machine/refuse", _, true) => {
                self.decide_machine(&parts, body, people, path == "machine/approve")
                    .await
            }
            (p, _, _) if meeting::owns(p) => self.meeting(&parts, p, get, post, body, people).await,
            (p, _, _) if passkeys::owns(p) => {
                self.passkeys(&parts, p, get, post, body, people).await
            }
            (p, _, _) if phones::owns(p) => self.phones(&parts, p, get, post, body, people).await,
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
        if !self.names.origin(headers)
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
    fn must_wait(&self, user: &str) -> Option<Response<Body>> {
        self.waiting(user).map(too_many)
    }
    /// Every use of `user`'s password goes through here: whether they must
    /// wait is read once a hashing slot is held, so guesses sent together
    /// wait like guesses sent in turn. A refusal `wrong` says is the
    /// password's counts, and a success forgets those before it.
    async fn guess<T: Send + 'static, E: Send + 'static>(
        &self,
        user: &str,
        wrong: impl Fn(&E) -> bool,
        verify: impl FnOnce() -> Result<Result<T, E>> + Send + 'static,
    ) -> Result<Result<Result<T, E>, Response<Body>>> {
        // Cheap, and most of a flood ends here without holding a slot.
        if let Some(res) = self.must_wait(user) {
            return Ok(Err(res));
        }
        let Some(_slot) = self.hashing_slot().await else {
            return Ok(Err(unavailable()));
        };
        if let Some(res) = self.must_wait(user) {
            return Ok(Err(res));
        }
        let outcome = blocking(verify).await?;
        match &outcome {
            Ok(_) => {
                self.failures.lock().unwrap().remove(user);
            }
            Err(e) if wrong(e) => self.failed(user),
            Err(_) => {}
        }
        Ok(Ok(outcome))
    }
    /// `actor`'s own password, asked again; the response when it is not it.
    async fn password_again(
        &self,
        people: &Arc<People>,
        actor: &Principal,
        password: String,
    ) -> Result<Option<Response<Body>>> {
        let (people, me) = (people.clone(), actor.clone());
        let again = self
            .guess(
                &actor.person.username,
                |_| true,
                move || {
                    Ok(people
                        .verify_own_password(&me, &password, now())?
                        .then_some(())
                        .ok_or(daedalus_people::RecoveryRefusal::Password))
                },
            )
            .await?;
        Ok(match again {
            Ok(Ok(())) => None,
            Ok(Err(r)) => Some(recovery::refused(&r)),
            Err(res) => Some(res),
        })
    }
    fn failed(&self, user: &str) {
        let mut failures = self.failures.lock().unwrap();
        if failures.len() > 10_000 {
            failures.clear();
        }
        let entry = failures.entry(user.to_owned()).or_insert((0, 0));
        *entry = (entry.0.saturating_add(1), now());
    }

    fn cookie(&self, headers: &HeaderMap, token: Option<&Token>) -> Result<HeaderValue> {
        let (value, age) = match token {
            Some(t) => (t.as_str(), TIMING.max),
            None => ("", 0),
        };
        let secure = if self.names.secure(headers) {
            "; Secure"
        } else {
            ""
        };
        Ok(HeaderValue::from_str(&format!(
            "{}={value}; Path=/; Max-Age={age}; HttpOnly{secure}; SameSite=Strict",
            self.cookie_name(headers)
        ))?)
    }
    /// The panel's "Sign out" (its rail menu, Profile and the palette link
    /// to `GET /api/auth/end`): ends this browser's session, clears its cookie
    /// and sends it to the sign-in page. The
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
            .insert(header::SET_COOKIE, self.cookie(headers, None)?);
        Ok(res)
    }
    fn signed_in(
        &self,
        headers: &HeaderMap,
        token: &Token,
        me: &Principal,
    ) -> Result<Response<Body>> {
        let mut res = reply(StatusCode::OK, &session(Some(me), true));
        res.headers_mut()
            .insert(header::SET_COOKIE, self.cookie(headers, Some(token))?);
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

/// The doors of the sign-in there was before: `/login` sends the browser to
/// ours, and `/api/auth/*` is not served (its sign-out,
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

/// Whether the path is this door's. The pages
/// beside it (`/access`, `/access/sign-in`, …) are the app's.
pub(super) fn owns(path: &str) -> bool {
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

mod enrollment;
mod machine;
mod meeting;
mod passkeys;
mod phones;
mod recovery;
mod who;
use who::Belonging;
#[cfg(test)]
mod tests;
