//! An app that runs here asks the models of the home (card 11.11).
//!
//! ```text
//! the app → 127.0.0.1:7790, in its own network → this → the home, here
//!                                                     → the line → the home
//! ```
//!
//! **Where it asks** is a port in the app's own network
//! (`os::containers::Door`), so nothing is open on this computer or on its
//! network, and no other app gets there.
//!
//! **Who may** is an app whose plan says so (`App::models`), by the secret
//! that was made for it, which every request has to show. The home does not
//! know the secret: it hears from this computer which app asks, over a line
//! that proved whose it is, and looks whether that app was put here.
//!
//! What passes is not read beyond its head, not kept and not logged.

use std::collections::BTreeMap;
use std::io::{self, Read, Write};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
#[cfg(any(unix, feature = "controller"))]
use std::sync::OnceLock;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use daedalus_plan::document::MODELS;
use serde_json::json;

use super::front::http::Reader;
use super::front::{carry, Ask, Said};
use crate::core::shared::Shared;
use crate::line::talk;
use crate::net::Sock;
use crate::os::containers::Door;
use crate::util::{LockExt, Shutdown};

/// How long an app has to say what it wants.
const HEAD: Duration = Duration::from_secs(20);
/// How long the home may take to say that it hears.
const WAY: Duration = Duration::from_secs(3);
const LOOK: Duration = Duration::from_secs(1);
/// After an app did not let it in: it may not run yet.
const AGAIN: Duration = Duration::from_secs(2);
/// Requests at once, of all apps here.
const AT_ONCE: usize = 48;

/// An app that may ask, and the container that does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct App {
    pub id: String,
    pub name: String,
    pub container: String,
    /// The name of its secret.
    pub secret: String,
}

static HERE: Mutex<Vec<App>> = Mutex::new(vec![]);
/// The home this computer keeps itself: takes a request whose asker is known.
#[cfg(any(unix, feature = "controller"))]
type Home = Box<dyn Fn(Sock) + Send + Sync>;
#[cfg(any(unix, feature = "controller"))]
static HOME: OnceLock<Home> = OnceLock::new();

/// The apps here that may ask, as they are now.
pub fn here(apps: Vec<App>) {
    *HERE.lock_ok() = apps;
}

/// This computer keeps the home.
#[cfg(feature = "controller")]
pub fn home(answers: Home) {
    let _ = HOME.set(answers);
}

#[cfg(feature = "controller")]
pub fn is_home() -> bool {
    HOME.get().is_some()
}

/// Hands it to the home this computer keeps.
#[cfg(feature = "controller")]
pub fn to_home(sock: Sock) {
    if let Some(home) = HOME.get() {
        home(sock);
    }
}

/// A connection to the home this computer keeps.
#[cfg(unix)]
pub fn at_home() -> Option<io::Result<Sock>> {
    let home = HOME.get()?;
    Some(
        std::os::unix::net::UnixStream::pair().map(|(ours, theirs)| {
            home(Sock::Unix(theirs));
            Sock::Unix(ours)
        }),
    )
}
/// No such home is kept on Windows.
#[cfg(not(unix))]
pub fn at_home() -> Option<io::Result<Sock>> {
    None
}

pub fn run_loop(shared: Arc<Shared>, stop: Shutdown) {
    let mut held: BTreeMap<String, (App, Arc<AtomicBool>)> = BTreeMap::new();
    let open = Arc::new(AtomicUsize::new(0));
    while !stop.wait(LOOK) {
        let now = HERE.lock_ok().clone();
        held.retain(|_, (app, over)| {
            let stays = now.contains(app);
            over.fetch_or(!stays, Ordering::AcqRel);
            stays
        });
        for app in now {
            if held.contains_key(&app.container) {
                continue;
            }
            let over = Arc::new(AtomicBool::new(false));
            let (shared, stop, open) = (shared.clone(), stop.clone(), open.clone());
            let (own, done) = (app.clone(), over.clone());
            let thread = std::thread::Builder::new().name("asks".into());
            let spawned = thread.spawn(move || {
                let over = || done.load(Ordering::Acquire) || stop.is_stopped();
                keep(&shared, &own, &open, &over);
            });
            match spawned {
                Ok(_) => drop(held.insert(app.container.clone(), (app, over))),
                Err(e) => tracing::warn!(error = %e, "asks: no thread for an app"),
            }
        }
    }
    held.values()
        .for_each(|(_, over)| over.store(true, Ordering::Release));
}

/// The app's way in, open for as long as it runs.
fn keep(shared: &Arc<Shared>, app: &App, open: &Arc<AtomicUsize>, over: &dyn Fn() -> bool) {
    let mut said = String::new();
    while !over() {
        let end = Door::open(&app.container, MODELS).and_then(|door| {
            said.clear();
            while !over() {
                let Some(sock) = door.next(LOOK)? else {
                    continue;
                };
                let (shared, app, open) = (shared.clone(), app.clone(), open.clone());
                let thread = std::thread::Builder::new().name("ask".into());
                thread.spawn(move || {
                    let n = open.fetch_add(1, Ordering::AcqRel);
                    let _ = asked(&shared, &app, sock, n < AT_ONCE);
                    open.fetch_sub(1, Ordering::AcqRel);
                })?;
            }
            Ok(())
        });
        if let Err(e) = end {
            let why = e.to_string();
            if why != said {
                tracing::info!(app = %app.id, error = %why, "asks: an app has no way to the models");
                said = why;
            }
            std::thread::sleep(AGAIN);
        }
    }
}

/// The value in a secret's file, `NAME=value`.
fn value(lines: &str) -> Option<&str> {
    let (_, value) = lines.trim_end().split_once('=')?;
    (!value.is_empty()).then_some(value)
}

fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0, |all, (x, y)| all | (x ^ y)) == 0
}

/// One request of an app, to its end.
fn asked(shared: &Shared, app: &App, sock: Sock, room: bool) -> io::Result<()> {
    let key = super::containers::secret(&app.id, &app.secret).map_err(io::Error::other)?;
    let key = key.as_deref().and_then(value);
    passed(sock, key, room, || way(shared, app))
}

/// `way`: to the home, or why not, in words an app shows.
fn passed(
    sock: Sock,
    key: Option<&str>,
    room: bool,
    way: impl FnOnce() -> Result<Sock, String>,
) -> io::Result<()> {
    sock.set_write_timeout(Some(HEAD))?;
    let mut from = Reader::new(sock);
    let back = from.sock.try_clone()?;
    let Some(mut head) = from.head(Some(HEAD))? else {
        return Ok(());
    };
    let Ok(body) = head.request() else {
        return refuse(back, 400, "bad_request", "The request cannot be read.");
    };
    let word = head.one("authorization").unwrap_or_default();
    let shown = word.strip_prefix("Bearer ").unwrap_or_default();
    if !key.is_some_and(|k| same(k.as_bytes(), shown.as_bytes())) {
        let words = "This is not the app that may ask the models of this home.";
        return refuse(back, 401, "unauthorized", words);
    }
    if !room {
        let words = "Too many requests at once. Ask again.";
        return refuse(back, 503, "busy", words);
    }
    // It was for this computer.
    head.drop(|n| n.eq_ignore_ascii_case("authorization"));
    let words = match way() {
        Ok(to) => match carry(from, head, body, to, None) {
            Ok(()) => return Ok(()),
            Err(_) => "Your home did not answer. Ask again.".into(),
        },
        Err(words) => words,
    };
    refuse(back, 503, "no_home", &words)
}

fn way(shared: &Shared, app: &App) -> Result<Sock, String> {
    if let Some(here) = at_home() {
        return here.map_err(|_| "Your home did not answer. Ask again.".into());
    }
    let away = || {
        "The computer that keeps your home does not answer now, and only it knows which \
         computer has the model. Is it awake?"
            .to_string()
    };
    let talk = shared.link.line.any(talk::ASK, WAY).ok_or_else(away)?;
    let mut to = Sock::Line(talk);
    let ask = Ask {
        app: app.id.clone(),
        computer: None,
    };
    match ask.say(&mut to, Instant::now() + WAY) {
        Some(Said::Go) => Ok(to),
        Some(Said::Gone) => Err(format!(
            "Your home does not know that {} may ask its models. It hears of an app within a \
             minute after it was put here.",
            app.name
        )),
        Some(Said::Full) => Err("Too many requests at once. Ask again.".into()),
        _ => Err(away()),
    }
}

/// The shape every client of these models reads an error in.
pub fn said(code: &str, words: &str) -> String {
    json!({"error": {"message": words, "type": "server_error", "code": code}}).to_string()
}

/// `x-should-retry`: a client does not ask again by itself. What it still sends
/// is read: closed before that, the connection would be cut and the words lost.
pub fn refuse(mut app: Sock, number: u16, code: &str, words: &str) -> io::Result<()> {
    let body = said(code, words);
    let head = format!(
        "HTTP/1.1 {number} -\r\nContent-Type: application/json\r\nConnection: close\r\n\
         x-should-retry: false\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    app.write_all(head.as_bytes())?;
    app.shutdown(std::net::Shutdown::Write)?;
    app.set_read_timeout(Some(LOOK))?;
    let until = Instant::now() + HEAD;
    let mut rest = [0; 16 * 1024];
    while Instant::now() < until && matches!(app.read(&mut rest), Ok(1..)) {}
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{TcpListener, TcpStream};

    fn pair() -> (TcpStream, Sock) {
        let on = TcpListener::bind("127.0.0.1:0").unwrap();
        let ours = TcpStream::connect(on.local_addr().unwrap()).unwrap();
        (ours, Sock::Tcp(on.accept().unwrap().0))
    }

    /// What the app hears, and what the home heard.
    fn ask(word: &str, room: bool, home: Result<(), &str>) -> (String, String) {
        let (mut app, sock) = pair();
        let request = format!(
            "POST /v1/chat/completions HTTP/1.1\r\nHost: 127.0.0.1:7790\r\n{word}\
             Content-Type: application/json\r\nContent-Length: 2\r\n\r\n{{}}"
        );
        app.write_all(request.as_bytes()).unwrap();
        let (mut theirs, to) = pair();
        let heard = std::thread::spawn(move || {
            let (mut all, mut part) = (Vec::new(), [0; 4096]);
            while !all.ends_with(b"{}") {
                match theirs.read(&mut part) {
                    Ok(n @ 1..) => all.extend(&part[..n]),
                    _ => break,
                }
            }
            let _ = theirs.write_all(b"HTTP/1.1 200 -\r\nContent-Length: 2\r\n\r\nok");
            String::from_utf8_lossy(&all).into_owned()
        });
        let way = || home.map(|()| to).map_err(Into::into);
        passed(sock, Some("abc"), room, way).unwrap();
        let mut said = String::new();
        let _ = app.read_to_string(&mut said);
        (said, heard.join().unwrap())
    }

    #[test]
    fn only_the_app_s_own_word_gets_through_and_it_stays_here() {
        let own = "Authorization: Bearer abc\r\n";
        let (said, heard) = ask(own, true, Ok(()));
        assert!(said.starts_with("HTTP/1.1 200") && said.ends_with("ok"));
        assert!(heard.starts_with("POST /v1/chat/completions"), "{heard}");
        assert!(!heard.to_lowercase().contains("authorization"), "{heard}");
        for word in [
            "",
            "Authorization: Bearer abd\r\n",
            "Authorization: Bearer \r\n",
            "Authorization: abc\r\n",
        ] {
            let (said, heard) = ask(word, true, Ok(()));
            assert!(said.starts_with("HTTP/1.1 401"), "{word}: {said}");
            assert_eq!(heard, "");
        }
        assert!(ask(own, false, Ok(())).0.contains("Too many requests"));
        let (said, _) = ask(own, true, Err("Is it awake?"));
        assert!(said.starts_with("HTTP/1.1 503") && said.contains("Is it awake?"));
    }

    /// A long conversation, and nobody to ask: the app still reads why.
    #[test]
    fn a_refused_request_is_read_to_its_end() {
        let (mut app, sock) = pair();
        let body = vec![b'x'; 8 << 20];
        let head = format!(
            "POST /v1/chat/completions HTTP/1.1\r\nHost: a\r\nContent-Length: {}\r\n\r\n",
            body.len()
        );
        let away = std::thread::spawn(move || passed(sock, Some("abc"), true, || unreachable!()));
        app.write_all(head.as_bytes()).unwrap();
        app.write_all(&body).unwrap();
        let mut said = String::new();
        app.read_to_string(&mut said).unwrap();
        assert!(
            said.starts_with("HTTP/1.1 401") && said.contains("not the app"),
            "{said}"
        );
        drop(app);
        away.join().unwrap().unwrap();
    }

    #[test]
    fn a_secret_without_a_value_lets_nobody_in() {
        assert_eq!(value("VALUE=ab=c\n"), Some("ab=c"));
        assert_eq!(value("VALUE=\n"), None);
        assert_eq!(value(""), None);
    }
}
