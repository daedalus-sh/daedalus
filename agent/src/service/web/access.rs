//! Wave 6.4.2: the controller's own browser sign-in, alongside Pocket ID.
//!
//! **Dormant by default.** `DAEDALUS_WEB_SIGNIN` unset or `off`: nothing
//! here runs, `/access/*` is routed as before (a page path, served the app
//! shell) and the store's people tables are never created. `alongside`:
//! the routes below answer, a valid session of ours authorizes the
//! operations Rust serves, and every other operation still goes to Node,
//! which keeps deciding by its own cookies (Auth.js with Pocket ID, the
//! break-glass local login). Our cookie never reaches Node.
//!
//! | route                       | what                                                     |
//! |-----------------------------|----------------------------------------------------------|
//! | `GET  /access/sign-in`      | the sign-in form                                         |
//! | `POST /access/sign-in`      | username + password → session cookie, 303 to `/access/`  |
//! | `GET  /access/setup`        | the first-owner form, while the site has no owner        |
//! | `POST /access/setup`        | host-minted code + username + password → owner + session |
//! | `POST /access/sign-out`     | ends this session, clears the cookie                     |
//! | `GET  /access/session`      | who this session is, as JSON                             |
//! | `GET  /access/`             | the account page; an owner's list of people              |
//! | `POST /access/people/add`   | owner: a new person with a role and a password            |
//! | `POST /access/people/role`  | owner: a person's new role, effective at once            |
//! | `POST /access/people/revoke`| owner: end every session of a person                     |
//!
//! Every POST is a same-origin form: one `Origin` equal to the site's,
//! `Sec-Fetch-Site` absent or `same-origin`, a form body of at most 8 KiB.
//! The cookie is `__Host-` prefixed, HttpOnly, Secure and SameSite=Strict
//! on HTTPS; on a loopback site served over plain HTTP (a local controller
//! with no domain) it is the unprefixed name without Secure.
//!
//! **What never makes an owner here:** the peer's uid, a loopback Host or
//! `X-Forwarded-For`, a Pocket ID or Node cookie, `X-Controller-Required`,
//! a machine's or a phone's token. Only the setup code the host mints.
use super::{full, refuse, Body};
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
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::sync::Semaphore;

pub(super) const COOKIE_SECURE: &str = "__Host-daedalus-access";
pub(super) const COOKIE_PLAIN: &str = "daedalus-access";
const FORM_LIMIT: usize = 8 * 1024;
/// Failures for one name before each next attempt waits.
const FREE_FAILURES: u32 = 5;
const MAX_WAIT: u64 = 15 * 60;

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
    /// None: switched on, but the store would not open. Every route then
    /// answers 503 and no session is honoured.
    people: Option<Arc<People>>,
    secure: bool,
    origin: String,
    csp: String,
    /// argon2 is memory-hard on purpose: two at a time.
    hashing: Semaphore,
    failures: Mutex<HashMap<String, (u32, i64)>>,
}

/// What a request's session says about one operation.
#[derive(Debug, PartialEq)]
pub(super) enum Decision {
    /// No session of ours: the legacy authority decides, as before.
    Absent,
    /// Ours, and its person's role allows it now.
    Allowed,
    /// Ours, and its person's role does not allow it now.
    Denied,
}

impl Gate {
    /// The switch, read once at start.
    pub(super) fn configured(origin: &str, csp: &str) -> Result<Option<Arc<Self>>> {
        match std::env::var("DAEDALUS_WEB_SIGNIN").ok().as_deref() {
            None | Some("off") => Ok(None),
            Some("alongside") => {
                let people = std::env::var_os("DAEDALUS_CONTROLLER_STORE")
                    .ok_or_else(|| anyhow::anyhow!("no DAEDALUS_CONTROLLER_STORE"))
                    .and_then(|file| People::open(file.as_ref()));
                let people = match people {
                    Ok(p) => {
                        tracing::info!("browser sign-in on, alongside the legacy sign-in");
                        Some(Arc::new(p))
                    }
                    // The machines' links and the legacy door must not wait on it.
                    Err(error) => {
                        tracing::error!(%error, "browser sign-in unavailable");
                        None
                    }
                };
                Ok(Some(Arc::new(Self::new(people, origin, csp))))
            }
            Some(other) => anyhow::bail!("DAEDALUS_WEB_SIGNIN: unknown value {other}"),
        }
    }
    pub(super) fn new(people: Option<Arc<People>>, origin: &str, csp: &str) -> Self {
        Self {
            people,
            secure: origin.starts_with("https://"),
            origin: origin.into(),
            csp: csp.into(),
            hashing: Semaphore::new(2),
            failures: Mutex::default(),
        }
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

    async fn principal(&self, headers: &HeaderMap) -> Option<Principal> {
        let people = self.people.clone()?;
        let token = self.token(headers)?;
        blocking(move || people.check(&token, now()))
            .await
            .ok()
            .flatten()
    }

    /// The operation route's question, asked fresh on every request.
    pub(super) async fn decide(&self, headers: &HeaderMap, access: Access) -> Decision {
        match self.principal(headers).await {
            None => Decision::Absent,
            Some(p) if permits(p.person.role, access) => Decision::Allowed,
            Some(_) => Decision::Denied,
        }
    }

    pub(super) async fn handle(&self, parts: Parts, body: Incoming) -> Result<Response<Body>> {
        let Some(people) = self.people.clone() else {
            return Ok(refuse(StatusCode::SERVICE_UNAVAILABLE));
        };
        if parts.uri.query().is_some() {
            return Ok(refuse(StatusCode::BAD_REQUEST));
        }
        let path = parts.uri.path().to_owned();
        let get = matches!(parts.method, Method::GET | Method::HEAD);
        let post = parts.method == Method::POST;
        match (path.as_str(), get, post) {
            ("/access" | "/access/", true, _) => {
                let Some(me) = self.principal(&parts.headers).await else {
                    return Ok(see("/access/sign-in"));
                };
                self.account(&people, &me, None).await
            }
            ("/access/session", true, _) => {
                let me = self.principal(&parts.headers).await;
                let value = match me {
                    None => serde_json::json!({ "signedIn": false }),
                    Some(p) => serde_json::json!({
                        "signedIn": true,
                        "username": p.person.username,
                        "role": p.person.role.name(),
                        "expiresAt": p.expires_at,
                        "idleAt": p.idle_at,
                    }),
                };
                Ok(Response::builder()
                    .header(header::CONTENT_TYPE, "application/json")
                    .header(header::CACHE_CONTROL, "no-store")
                    .header("x-content-type-options", "nosniff")
                    .body(full(value.to_string()))?)
            }
            ("/access/sign-in", true, _) => {
                if self.principal(&parts.headers).await.is_some() {
                    return Ok(see("/access/"));
                }
                let open = !blocking({
                    let people = people.clone();
                    move || people.owner_exists()
                })
                .await?;
                self.html(StatusCode::OK, "Sign in", &sign_in_form(None, open))
            }
            ("/access/setup", true, _) => {
                let exists = blocking({
                    let people = people.clone();
                    move || people.owner_exists()
                })
                .await?;
                if exists {
                    return Ok(see("/access/sign-in"));
                }
                self.html(StatusCode::OK, "Set up", &setup_form(None))
            }
            ("/access/sign-in", _, true) => {
                let form = match self.form(&parts.headers, body).await {
                    Ok(f) => f,
                    Err(status) => return Ok(refuse(status)),
                };
                let (user, pass) = (field(&form, "username"), field(&form, "password"));
                if let Some(wait) = self.waiting(&user) {
                    let note = format!("Too many failed attempts. Try again in {wait} s.");
                    return self.html(
                        StatusCode::TOO_MANY_REQUESTS,
                        "Sign in",
                        &sign_in_form(Some(&note), false),
                    );
                }
                let Ok(_slot) =
                    tokio::time::timeout(Duration::from_secs(5), self.hashing.acquire()).await
                else {
                    return Ok(refuse(StatusCode::SERVICE_UNAVAILABLE));
                };
                let outcome = blocking({
                    let (people, user) = (people.clone(), user.clone());
                    move || people.sign_in(&user, &pass, now())
                })
                .await?;
                match outcome {
                    Ok((token, _)) => {
                        self.failures.lock().unwrap().remove(&user);
                        Ok(self.signed_in(&token))
                    }
                    Err(refusal) => {
                        self.failed(&user);
                        self.html(
                            StatusCode::UNAUTHORIZED,
                            "Sign in",
                            &sign_in_form(Some(refusal.sentence()), false),
                        )
                    }
                }
            }
            ("/access/setup", _, true) => {
                let form = match self.form(&parts.headers, body).await {
                    Ok(f) => f,
                    Err(status) => return Ok(refuse(status)),
                };
                let Ok(_slot) =
                    tokio::time::timeout(Duration::from_secs(5), self.hashing.acquire()).await
                else {
                    return Ok(refuse(StatusCode::SERVICE_UNAVAILABLE));
                };
                let outcome = blocking({
                    let people = people.clone();
                    let (code, user, pass) = (
                        field(&form, "code"),
                        field(&form, "username"),
                        field(&form, "password"),
                    );
                    move || people.setup(&code, &user, &pass, now())
                })
                .await?;
                match outcome {
                    Ok((token, _)) => Ok(self.signed_in(&token)),
                    Err(Refusal::OwnerExists) => Ok(see("/access/sign-in")),
                    Err(refusal) => self.html(
                        StatusCode::FORBIDDEN,
                        "Set up",
                        &setup_form(Some(refusal.sentence())),
                    ),
                }
            }
            ("/access/sign-out", _, true) => {
                if let Err(status) = self.form(&parts.headers, body).await {
                    return Ok(refuse(status));
                }
                if let Some(token) = self.token(&parts.headers) {
                    blocking(move || people.sign_out(&token, now())).await?;
                }
                let mut res = see("/access/sign-in");
                res.headers_mut()
                    .insert(header::SET_COOKIE, self.cookie(None)?);
                Ok(res)
            }
            ("/access/people/add" | "/access/people/role" | "/access/people/revoke", _, true) => {
                let form = match self.form(&parts.headers, body).await {
                    Ok(f) => f,
                    Err(status) => return Ok(refuse(status)),
                };
                let Some(me) = self.principal(&parts.headers).await else {
                    return Ok(refuse(StatusCode::UNAUTHORIZED));
                };
                if me.person.role != Role::Owner {
                    return Ok(refuse(StatusCode::FORBIDDEN));
                }
                let user = field(&form, "username");
                let role = Role::parse(&field(&form, "role"));
                let note = match (path.as_str(), role) {
                    ("/access/people/add", Some(role)) => {
                        let Ok(_slot) =
                            tokio::time::timeout(Duration::from_secs(5), self.hashing.acquire())
                                .await
                        else {
                            return Ok(refuse(StatusCode::SERVICE_UNAVAILABLE));
                        };
                        let pass = field(&form, "password");
                        let (people, me, u) = (people.clone(), me.clone(), user.clone());
                        match blocking(move || people.add(&me, &u, role, &pass, now())).await? {
                            Ok(()) => format!("Added {user} as {}.", role.name()),
                            Err(r) => r.sentence().into(),
                        }
                    }
                    ("/access/people/role", Some(role)) => {
                        let (people, me, u) = (people.clone(), me.clone(), user.clone());
                        match blocking(move || people.set_role(&me, &u, role, now())).await? {
                            Ok(()) => format!("{user} is now {}.", role.name()),
                            Err(r) => r.sentence().into(),
                        }
                    }
                    ("/access/people/revoke", _) => {
                        let (people, me, u) = (people.clone(), me.clone(), user.clone());
                        match blocking(move || people.revoke_sessions(&me, &u, now())).await? {
                            Ok(n) => format!("Ended {n} session(s) of {user}."),
                            Err(r) => r.sentence().into(),
                        }
                    }
                    _ => "Choose a role.".into(),
                };
                // The actor as they stand after the change (they may have
                // reduced or signed out themself).
                match self.principal(&parts.headers).await {
                    Some(me) => self.account(&people, &me, Some(&note)).await,
                    None => Ok(see("/access/sign-in")),
                }
            }
            _ => Ok(refuse(StatusCode::NOT_FOUND)),
        }
    }

    /// A same-origin form's fields, or the status that refuses it.
    async fn form(
        &self,
        headers: &HeaderMap,
        body: Incoming,
    ) -> Result<Vec<(String, String)>, StatusCode> {
        if headers.get_all(header::ORIGIN).iter().count() != 1
            || headers.get(header::ORIGIN).and_then(|h| h.to_str().ok()) != Some(&self.origin)
            || headers
                .get("sec-fetch-site")
                .is_some_and(|v| v != "same-origin")
        {
            return Err(StatusCode::FORBIDDEN);
        }
        let form_type = headers
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.split(';').next())
            .map(str::trim);
        if headers.get_all(header::CONTENT_TYPE).iter().count() != 1
            || form_type != Some("application/x-www-form-urlencoded")
            || headers.contains_key(header::CONTENT_ENCODING)
        {
            return Err(StatusCode::UNSUPPORTED_MEDIA_TYPE);
        }
        let bytes = Limited::new(body, FORM_LIMIT)
            .collect()
            .await
            .map_err(|_| StatusCode::PAYLOAD_TOO_LARGE)?
            .to_bytes();
        Ok(form_urlencoded::parse(&bytes).into_owned().collect())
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
    fn signed_in(&self, token: &Token) -> Response<Body> {
        let mut res = see("/access/");
        if let Ok(cookie) = self.cookie(Some(token)) {
            res.headers_mut().insert(header::SET_COOKIE, cookie);
        }
        res
    }

    async fn account(
        &self,
        people: &Arc<People>,
        me: &Principal,
        note: Option<&str>,
    ) -> Result<Response<Body>> {
        let listed = if me.person.role == Role::Owner {
            let (people, me) = (people.clone(), me.clone());
            blocking(move || people.list(&me, now())).await?.ok()
        } else {
            None
        };
        let mut html = String::new();
        if let Some(note) = note {
            html += &format!("<p class=note>{}</p>", esc(note));
        }
        html += &format!(
            "<p>Signed in as <b>{}</b> ({}). This session ends by {} UTC, or after {} minutes unused.</p>\
             <form method=post action=/access/sign-out><button>Sign out</button></form>",
            esc(&me.person.username),
            me.person.role.name(),
            utc(me.expires_at),
            TIMING.idle / 60,
        );
        if let Some(listed) = listed {
            html += "<h2>People</h2><table><tr><th>Name</th><th>Role</th><th>Open sessions</th><th></th></tr>";
            for (p, sessions) in listed {
                let name = esc(&p.username);
                let options: String = [Role::Owner, Role::Member, Role::Guest]
                    .iter()
                    .map(|r| {
                        let sel = if *r == p.role { " selected" } else { "" };
                        format!("<option{sel}>{}</option>", r.name())
                    })
                    .collect();
                html += &format!(
                    "<tr><td>{name}</td><td><form method=post action=/access/people/role>\
                     <input type=hidden name=username value=\"{name}\"><select name=role>{options}</select>\
                     <button>Set</button></form></td><td>{sessions}</td><td>\
                     <form method=post action=/access/people/revoke><input type=hidden name=username value=\"{name}\">\
                     <button>End sessions</button></form></td></tr>"
                );
            }
            html += "</table><h2>Add a person</h2><form method=post action=/access/people/add>\
                     <label>Username <input name=username required autocomplete=off></label>\
                     <label>Password <input name=password type=password required minlength=12 autocomplete=new-password></label>\
                     <label>Role <select name=role><option>member</option><option>guest</option><option>owner</option></select></label>\
                     <button>Add</button></form>";
        }
        self.html(StatusCode::OK, "Account", &html)
    }

    fn html(&self, status: StatusCode, title: &str, body: &str) -> Result<Response<Body>> {
        let page = format!(
            "<!doctype html><html lang=en><meta charset=utf-8>\
             <meta name=viewport content=\"width=device-width,initial-scale=1\">\
             <title>{title} · Daedalus</title><style>{STYLE}</style>\
             <main><h1>{title}</h1>{body}</main></html>"
        );
        Ok(Response::builder()
            .status(status)
            .header(header::CONTENT_TYPE, "text/html; charset=utf-8")
            .header(header::CACHE_CONTROL, "no-store")
            .header("content-security-policy", &self.csp)
            .header("x-content-type-options", "nosniff")
            .header("referrer-policy", "same-origin")
            .header("x-frame-options", "DENY")
            .header("cross-origin-opener-policy", "same-origin")
            .body(full(page))?)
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

/// Whether the path is this door's, once it is switched on.
pub(super) fn owns(path: &str) -> bool {
    path == "/access" || path.starts_with("/access/")
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    tokio::task::spawn_blocking(f).await?
}
fn see(to: &'static str) -> Response<Body> {
    Response::builder()
        .status(StatusCode::SEE_OTHER)
        .header(header::LOCATION, to)
        .header(header::CACHE_CONTROL, "no-store")
        .body(full(""))
        .unwrap()
}
fn field(form: &[(String, String)], name: &str) -> String {
    form.iter()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v.clone())
        .unwrap_or_default()
}
fn esc(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '&' => "&amp;".into(),
            '<' => "&lt;".into(),
            '>' => "&gt;".into(),
            '"' => "&quot;".into(),
            '\'' => "&#39;".into(),
            c => c.to_string(),
        })
        .collect()
}
fn utc(at: i64) -> String {
    chrono::DateTime::from_timestamp(at, 0)
        .map(|d| d.format("%Y-%m-%d %H:%M").to_string())
        .unwrap_or_default()
}
fn sign_in_form(note: Option<&str>, first: bool) -> String {
    let note = note.map_or(String::new(), |n| format!("<p class=note>{}</p>", esc(n)));
    let setup = if first {
        "<p>This site has no owner yet. <a href=/access/setup>Set up the first owner</a> with a code from the host.</p>"
    } else {
        ""
    };
    format!(
        "{note}{setup}<form method=post action=/access/sign-in>\
         <label>Username <input name=username required autocomplete=username autofocus></label>\
         <label>Password <input name=password type=password required autocomplete=current-password></label>\
         <button>Sign in</button></form>"
    )
}
fn setup_form(note: Option<&str>) -> String {
    let note = note.map_or(String::new(), |n| format!("<p class=note>{}</p>", esc(n)));
    format!(
        "{note}<p>On the host, run <code>daedalus-access-setup</code>. It prints a code that works once, for ten minutes.</p>\
         <form method=post action=/access/setup>\
         <label>Setup code <input name=code required autocomplete=off autofocus></label>\
         <label>Owner's username <input name=username required autocomplete=username></label>\
         <label>Password (12 or more characters) <input name=password type=password required minlength=12 autocomplete=new-password></label>\
         <button>Create the owner</button></form>"
    )
}
const STYLE: &str = "body{font:15px/1.5 system-ui,sans-serif;margin:0;background:#f7f7f8;color:#1d1d1f}\
main{max-width:40rem;margin:3rem auto;padding:0 1rem}h1{font-size:1.4rem}h2{font-size:1.1rem;margin-top:2rem}\
label{display:block;margin:.6rem 0}input,select{display:block;width:100%;box-sizing:border-box;padding:.45rem;font:inherit}\
td input,td select{display:inline;width:auto}button{margin-top:.6rem;padding:.45rem .9rem;font:inherit}\
table{border-collapse:collapse;width:100%}td,th{text-align:left;padding:.3rem;border-bottom:1px solid #ddd}\
.note{background:#fff3cd;padding:.5rem .7rem;border-radius:4px}\
@media(prefers-color-scheme:dark){body{background:#1c1c1e;color:#eee}td,th{border-color:#444}.note{background:#4a3f12}}";

#[cfg(test)]
mod tests;
