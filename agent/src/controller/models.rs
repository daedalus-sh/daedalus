//! One model name, several computers (card 11.8): each request for a name a
//! person gave to computers comes here from the gateway, and one of them
//! answers it.
//!
//! **Which one** is `daedalus_controller_core::models`, asked for every
//! request with what is known at that moment (`World::look`). What was chosen
//! last, and why, is kept in memory for the page (`Router::last`).
//!
//! **Once a request was sent it is never sent again**, to that computer or to
//! another. One that stops half way is said in words, and the answer never
//! ends as a whole one does. Only a computer that could not be reached at all
//! is passed over for the next.
//!
//! **Waking** and **paying outside** happen for a name whose switch is on,
//! and for no other.
//!
//! What passes is not read beyond the model's name, not kept and not logged.

pub mod body;

use std::collections::BTreeMap;
use std::io::{self, Write};
use std::net::Shutdown as Half;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use daedalus_controller_core::models::{choose, nobody, Candidate, Not};
use daedalus_core::net::line::Stream;
use serde::Serialize;
use serde_json::{json, Value};

use crate::net::Sock;
use crate::node::asks::{refuse, said};
use crate::node::front;
use crate::node::front::http::{chunk, Body, Head, Reader};
use crate::node::models::{self as there, Said};
use crate::util::LockExt;

/// What a name is called at the gateway when it only asks whether it can
/// reach this server: no computer is asked.
pub const HERE: &str = "_here";
/// What apps may ask of a model: nothing that changes a computer.
const ASKS: &[&str] = &[
    "chat/completions",
    "completions",
    "responses",
    "embeddings",
    "rerank",
    "audio/transcriptions",
    "audio/translations",
    "audio/speech",
    "images/generations",
    "images/edits",
    "images/variations",
    "decisions",
    "systemone",
];
/// The largest request, and the largest answer that is held until whole.
const LARGEST: usize = 100 << 20;
/// The largest single event of a stream that is held until whole.
const EVENT: usize = 1 << 20;

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// Requests at once.
    pub at_once: usize,
    /// How long an app may take to send its request, between two parts.
    pub ask: Duration,
    /// How long a computer may say nothing.
    pub silence: Duration,
    /// How often a wait looks again.
    pub look: Duration,
    /// How long a computer has to wake up, and how often it is called.
    pub wake: Duration,
    pub call: Duration,
    /// How long one that did not wake up is left alone.
    pub rest: Duration,
    /// How long a computer that is answering may be out of touch.
    pub away: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        let secs = Duration::from_secs;
        Self {
            at_once: 128,
            ask: secs(60),
            silence: secs(900),
            look: Duration::from_millis(500),
            wake: secs(90),
            call: secs(5),
            rest: secs(180),
            away: secs(30),
        }
    }
}

/// What a person decided about a name, and what is known now of each of its
/// computers.
#[derive(Clone, Debug, Default)]
pub struct Seen {
    pub computers: Vec<Candidate>,
    pub wake: bool,
    pub outside: Option<String>,
}

/// An open way to a computer's models.
pub struct Way {
    pub sock: Sock,
    pub host: String,
    /// What stands before `/chat/completions`.
    pub path: &'static str,
}

/// What an outside service answered.
pub struct Outside {
    pub number: u16,
    pub kind: String,
    pub body: Box<dyn io::Read>,
}

/// The home around the router.
pub trait World: Send + Sync {
    /// Every name there is.
    fn names(&self) -> Vec<String>;
    /// None: no person gave this name to a computer.
    fn look(&self, name: &str) -> Option<Seen>;
    /// Whether one that is answering still may.
    fn still(&self, name: &str, c: &Candidate) -> Result<(), Not>;
    fn open(&self, c: &Candidate) -> Result<Way, Not>;
    /// Calls it once. Err: why it cannot be woken.
    fn wake(&self, machine: &str) -> Result<(), String>;
    fn outside(&self, model: &str, ask: &str, kind: &str, body: Vec<u8>)
        -> Result<Outside, String>;
}

/// How the last request for a name went.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum End {
    Answering,
    Whole,
    /// The computer stopped before the end.
    Cut,
    /// The app did not wait for the end.
    Left,
    Nobody,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Other {
    pub machine: String,
    pub name: String,
    pub why: &'static str,
}

/// The way to a computer's models on its own line, where the computer asks
/// its owner's settings itself. None: its agent does not know this talk.
pub fn by_line(talk: Stream, kind: &str) -> Option<Result<Sock, Not>> {
    let limit = Some(Duration::from_secs(3));
    let mut to = Sock::Line(talk);
    to.set_write_timeout(limit).ok()?;
    to.write_all(&front::one_line(&there::Ask { kind: kind.into() }))
        .ok()?;
    let said = front::line(&mut to, 64, Duration::from_secs(3)).ok()?;
    to.set_write_timeout(None).ok()?;
    Some(match serde_json::from_str(&said).ok()? {
        Said::Go => Ok(to),
        Said::Refused => Err(Not::Refused),
        Said::Silent => Err(Not::Silent),
    })
}

/// The choice that was made last for a name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Last {
    #[serde(skip)]
    turn: u64,
    pub at: String,
    /// None: an outside service, or nobody.
    pub machine: Option<String>,
    /// Who answered, as a person calls it.
    pub by: Option<String>,
    pub model: Option<String>,
    pub why: String,
    /// The computers that could not.
    pub others: Vec<Other>,
    pub end: End,
}

/// A computer that is being woken.
struct Waking {
    since: Instant,
    called: Instant,
    /// It did not wake up in time, or cannot be.
    failed: Option<(Instant, String)>,
}

/// Who asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Caller {
    /// LiteLLM: it shows the key, and the name stands before `/v1`.
    Gateway,
    /// One that was proven before it came here: an app (node/asks.rs), or the
    /// owner (node/front/). The name is in the request, as with every service
    /// that speaks this way.
    Known,
}

pub struct Router {
    world: Box<dyn World>,
    key: String,
    limits: Limits,
    /// Requests each computer is answering, by `machine/kind`.
    busy: Mutex<BTreeMap<String, usize>>,
    waking: Mutex<BTreeMap<String, Waking>>,
    last: Mutex<BTreeMap<String, Last>>,
    turn: AtomicU64,
    open: AtomicUsize,
}

fn place(c: &Candidate) -> String {
    format!("{}/{}", c.machine, c.kind)
}

/// One request at a computer, counted while held.
struct Turn<'a>(&'a Router, String);
impl Drop for Turn<'_> {
    fn drop(&mut self) {
        let mut busy = self.0.busy.lock_ok();
        if let Some(n) = busy.get_mut(&self.1) {
            *n -= 1;
            if *n == 0 {
                busy.remove(&self.1);
            }
        }
    }
}

struct Picked<'a> {
    by: Candidate,
    why: &'static str,
    all: Vec<Candidate>,
    _turn: Turn<'a>,
}

enum Found<'a> {
    Computer(Picked<'a>, Way),
    /// Nobody, and why, in a sentence an app can show.
    Nobody(Vec<Candidate>, String, Option<String>),
    /// The app is gone.
    Left,
}

/// A request while it is under way, as the watcher sees it.
#[derive(Default)]
struct Under {
    /// The app hung up.
    left: AtomicBool,
    over: AtomicBool,
    answering: Mutex<Option<(Candidate, Sock)>>,
    /// Why the computer may not go on.
    not: Mutex<Option<Not>>,
}

struct Ask<'a> {
    name: &'a str,
    what: &'a str,
    kind: String,
    body: Vec<u8>,
    caller: Caller,
}

fn others(all: &[Candidate]) -> Vec<Other> {
    let not = |c: &Candidate| {
        Some(Other {
            machine: c.machine.clone(),
            name: c.name.clone(),
            why: c.able.err()?.words(),
        })
    };
    all.iter().filter_map(not).collect()
}

impl Router {
    pub fn new(world: Box<dyn World>, key: String, limits: Limits) -> Self {
        Self {
            world,
            key,
            limits,
            busy: Mutex::default(),
            waking: Mutex::default(),
            last: Mutex::default(),
            turn: AtomicU64::default(),
            open: AtomicUsize::default(),
        }
    }

    /// What is known now of a name.
    pub fn look(&self, name: &str) -> Option<Seen> {
        self.world.look(name)
    }

    /// The choice made last for a name, since this program started.
    pub fn last(&self, name: &str) -> Option<Last> {
        self.last.lock_ok().get(name).cloned()
    }

    /// How a computer that is being woken stands, in words.
    pub fn waking(&self, machine: &str) -> Option<String> {
        let waking = self.waking.lock_ok();
        let w = waking.get(machine)?;
        match &w.failed {
            Some((at, why)) => (at.elapsed() < self.limits.rest).then(|| why.clone()),
            None => (w.called.elapsed() < self.limits.call * 2).then(|| "is being woken".into()),
        }
    }

    /// One connection, in a thread of its own. It carries one request.
    pub fn serve(self: &Arc<Self>, sock: Sock, caller: Caller) {
        let n = self.open.fetch_add(1, Ordering::AcqRel);
        let this = self.clone();
        let spawned = std::thread::Builder::new()
            .name("model".into())
            .spawn(move || {
                let _ = match n < this.limits.at_once {
                    true => this.request(sock, caller),
                    false => refuse(sock, 503, "busy", "Too many requests at once. Ask again."),
                };
                this.open.fetch_sub(1, Ordering::AcqRel);
            });
        if let Err(e) = spawned {
            self.open.fetch_sub(1, Ordering::AcqRel);
            tracing::warn!(error = %e, "models: no thread for a request");
        }
    }

    fn request(&self, sock: Sock, caller: Caller) -> io::Result<()> {
        sock.set_read_timeout(Some(self.limits.ask))?;
        sock.set_write_timeout(Some(self.limits.ask))?;
        let mut app = Reader::new(sock);
        let Some(head) = app.head(Some(self.limits.ask))? else {
            return Ok(());
        };
        let Ok(body) = head.request() else {
            return refuse(app.sock, 400, "bad_request", "The request cannot be read.");
        };
        let word = head.one("authorization").unwrap_or_default();
        let known = subtle::ConstantTimeEq::ct_eq(
            word.as_bytes(),
            format!("Bearer {}", self.key).as_bytes(),
        );
        if caller == Caller::Gateway && !bool::from(known) {
            return refuse(
                app.sock,
                401,
                "unauthorized",
                "Not a caller this server knows.",
            );
        }
        let path = head.first[1].split('?').next().unwrap_or_default();
        if caller == Caller::Known && head.first[0] == "GET" && path == "/v1/models" {
            return self.names(app.sock);
        }
        let asked = match caller {
            Caller::Gateway => path.strip_prefix('/').and_then(|p| p.split_once("/v1/")),
            Caller::Known => path.strip_prefix("/v1/").map(|what| ("", what)),
        };
        let asked = asked.filter(|(_, what)| head.first[0] == "POST" && ASKS.contains(what));
        let Some((name, what)) = asked else {
            return refuse(
                app.sock,
                404,
                "not_found",
                "Models do not answer this here.",
            );
        };
        let mut held = Vec::new();
        let read = app.each(body, &mut |part| match held.len() + part.len() > LARGEST {
            true => Err(io::ErrorKind::FileTooLarge.into()),
            false => {
                held.extend_from_slice(part);
                Ok(())
            }
        });
        match read {
            Err(e) if e.kind() == io::ErrorKind::FileTooLarge => {
                return refuse(app.sock, 413, "too_large", "The request is too large.");
            }
            read => read?,
        }
        if name == HERE {
            return here(app.sock);
        }
        let kind = head.one("content-type").unwrap_or_default().to_string();
        let named = match caller {
            Caller::Gateway => Some(name.to_string()),
            Caller::Known => body::model(&kind, &held),
        };
        let Some(name) = named else {
            let words = "The request does not say which model.";
            return refuse(app.sock, 400, "bad_request", words);
        };
        let ask = Ask {
            name: &name,
            what,
            kind,
            body: held,
            caller,
        };
        self.watched(app.sock, &ask)
    }

    /// The models there are, as every service says them.
    fn names(&self, mut app: Sock) -> io::Result<()> {
        let one =
            |id: String| json!({"id": id, "object": "model", "created": 0, "owned_by": "home"});
        let all: Vec<_> = self.world.names().into_iter().map(one).collect();
        let body = json!({"object": "list", "data": all}).to_string();
        let head = first(200, "application/json");
        app.write_all(format!("{head}Content-Length: {}\r\n\r\n{body}", body.len()).as_bytes())
    }

    /// Answers, while a second thread sees whether the app is still there and
    /// whether the computer still may.
    fn watched(&self, mut app: Sock, ask: &Ask) -> io::Result<()> {
        let under = Under::default();
        let from = app.try_clone()?;
        from.set_read_timeout(Some(self.limits.look))?;
        std::thread::scope(|s| {
            s.spawn(|| self.watch(from, ask.name, &under));
            let done = self.answer(&mut app, ask, &under);
            under.over.store(true, Ordering::Release);
            // Ends the watcher's read as well.
            let _ = app.shutdown(Half::Both);
            done
        })
    }

    fn watch(&self, mut app: Sock, name: &str, under: &Under) {
        let mut away: Option<Instant> = None;
        let mut looked = Instant::now();
        let mut part = [0; 512];
        while !under.over.load(Ordering::Acquire) {
            match io::Read::read(&mut app, &mut part) {
                Ok(n) if n > 0 => {}
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::WouldBlock
                            | io::ErrorKind::TimedOut
                            | io::ErrorKind::Interrupted
                    ) => {}
                _ => {
                    under.left.store(true, Ordering::Release);
                    if let Some((_, way)) = &*under.answering.lock_ok() {
                        let _ = way.shutdown(Half::Both);
                    }
                    return;
                }
            }
            if looked.elapsed() < self.limits.look {
                continue;
            }
            looked = Instant::now();
            let answering = under.answering.lock_ok();
            let Some((c, way)) = &*answering else {
                continue;
            };
            let not = match self.world.still(name, c) {
                Ok(()) => {
                    away = None;
                    continue;
                }
                // Its other connection may only have been lost.
                Err(Not::Asleep) => {
                    if away.get_or_insert_with(Instant::now).elapsed() < self.limits.away {
                        continue;
                    }
                    Not::Asleep
                }
                Err(not) => not,
            };
            under.not.lock_ok().get_or_insert(not);
            let _ = way.shutdown(Half::Both);
        }
    }

    fn answer(&self, app: &mut Sock, ask: &Ask, under: &Under) -> io::Result<()> {
        let Some(found) = self.find(ask.name, under) else {
            let app = app.try_clone()?;
            let words = format!("No computer answers for \"{}\".", ask.name);
            return refuse(app, 404, "not_found", &words);
        };
        match found {
            Found::Left => Ok(()),
            Found::Computer(picked, way) => self.pass(app, ask, under, &picked, way),
            Found::Nobody(all, words, None) => {
                self.keep(ask.name, None, None, words.clone(), &all, End::Nobody);
                refuse(app.try_clone()?, 503, "no_computer", &words)
            }
            Found::Nobody(all, words, Some(model)) => {
                self.pass_outside(app, ask, under, &all, words, &model)
            }
        }
    }

    /// The computer that answers, with a way to it that is open; None for a
    /// name nobody has.
    fn find(&self, name: &str, under: &Under) -> Option<Found<'_>> {
        let mut missed: Vec<(String, Not)> = vec![];
        loop {
            if under.left.load(Ordering::Acquire) {
                return Some(Found::Left);
            }
            let seen = self.world.look(name)?;
            let all = match self.pick(seen.computers, &missed) {
                Ok(picked) => match self.world.open(&picked.by) {
                    Ok(way) => {
                        self.waking.lock_ok().remove(&picked.by.machine);
                        return Some(Found::Computer(picked, way));
                    }
                    Err(not) => {
                        missed.push((place(&picked.by), not));
                        continue;
                    }
                },
                Err(all) => all,
            };
            let mut words = nobody(name, &all);
            if seen.wake {
                match self.wake(name, &all) {
                    Ok(true) => {
                        missed.clear();
                        std::thread::sleep(self.limits.look);
                        continue;
                    }
                    Ok(false) => {}
                    Err(why) => {
                        words.push(' ');
                        words.push_str(&why);
                    }
                }
            }
            return Some(Found::Nobody(all, words, seen.outside));
        }
    }

    /// Chooses and counts at once, so that many requests in one moment see
    /// each other. Err: all of them, and why each cannot.
    fn pick(
        &self,
        mut all: Vec<Candidate>,
        missed: &[(String, Not)],
    ) -> Result<Picked<'_>, Vec<Candidate>> {
        let mut busy = self.busy.lock_ok();
        for c in &mut all {
            let at = place(c);
            c.waiting = busy.get(&at).copied().unwrap_or(0);
            if let (Some((_, not)), true) = (missed.iter().find(|m| m.0 == at), c.able.is_ok()) {
                c.able = Err(*not);
            }
        }
        let Some(choice) = choose(&all) else {
            return Err(all);
        };
        let by = all[choice.at].clone();
        *busy.entry(place(&by)).or_default() += 1;
        drop(busy);
        Ok(Picked {
            _turn: Turn(self, place(&by)),
            by,
            why: choice.why,
            all,
        })
    }

    /// Whether waiting for a computer to wake up is worth it: the first in
    /// the person's order that sleeps is called, once for everybody who
    /// waits. Err: it was tried.
    fn wake(&self, name: &str, all: &[Candidate]) -> Result<bool, String> {
        let limits = &self.limits;
        let mut waking = self.waking.lock_ok();
        let mut tried = None;
        for c in all {
            let known = waking.get(&c.machine);
            if let Some((at, why)) = known.and_then(|w| w.failed.as_ref()) {
                if at.elapsed() < limits.rest {
                    tried.get_or_insert(format!("{} {why}.", c.name));
                    continue;
                }
            }
            // One that woke up has its models up a little later.
            let up = known.is_some_and(|w| w.failed.is_none()) && c.able == Err(Not::Silent);
            if c.able != Err(Not::Asleep) && !up {
                continue;
            }
            let now = Instant::now();
            let due = now.checked_sub(limits.call).unwrap_or(now);
            let old = known.is_some_and(|w| w.called.elapsed() > limits.call * 3);
            if up && old {
                waking.remove(&c.machine);
                continue;
            }
            let w = waking
                .entry(c.machine.clone())
                // One that everybody gave up on starts again.
                .and_modify(|w| {
                    if w.failed.is_some() || old {
                        w.since = now;
                        w.failed = None;
                        w.called = due;
                    }
                })
                .or_insert_with(|| Waking {
                    since: now,
                    called: due,
                    failed: None,
                });
            if w.since.elapsed() >= limits.wake {
                let why = format!(
                    "was called, but did not wake up within {} seconds",
                    limits.wake.as_secs()
                );
                tried.get_or_insert(format!("{} {why}.", c.name));
                w.failed = Some((now, why));
                continue;
            }
            if w.called.elapsed() >= limits.call {
                w.called = now;
                // It may have come, or gone from the list, since it was looked at.
                if up || self.world.still(name, c) != Err(Not::Asleep) {
                    return Ok(true);
                }
                if let Err(why) = self.world.wake(&c.machine) {
                    tried.get_or_insert(format!("{} {why}.", c.name));
                    w.failed = Some((now, why));
                    continue;
                }
            }
            return Ok(true);
        }
        tried.map_or(Ok(false), Err)
    }

    fn keep(
        &self,
        name: &str,
        by: Option<&Candidate>,
        outside: Option<&str>,
        why: String,
        all: &[Candidate],
        end: End,
    ) -> u64 {
        let turn = self.turn.fetch_add(1, Ordering::AcqRel);
        let model = by.map(|c| c.model.as_str()).or(outside);
        let last = Last {
            turn,
            at: chrono::Utc::now().to_rfc3339(),
            machine: by.map(|c| c.machine.clone()),
            by: by.map(|c| c.name.clone()),
            model: model.map(Into::into),
            why,
            others: others(all),
            end,
        };
        self.last.lock_ok().insert(name.into(), last);
        turn
    }

    /// How that request ended, unless another one came after it.
    fn ended(&self, name: &str, turn: u64, end: End) {
        if let Some(last) = self.last.lock_ok().get_mut(name) {
            if last.turn == turn {
                last.end = end;
            }
        }
    }

    fn pass(
        &self,
        app: &mut Sock,
        ask: &Ask,
        under: &Under,
        picked: &Picked,
        way: Way,
    ) -> io::Result<()> {
        let c = &picked.by;
        let Some(body) = body::for_model(&ask.kind, &ask.body, &c.model) else {
            return refuse(
                app.try_clone()?,
                400,
                "bad_request",
                "The request cannot be read.",
            );
        };
        let why = picked.why.to_string();
        let turn = self.keep(ask.name, Some(c), None, why, &picked.all, End::Answering);
        *under.answering.lock_ok() = Some((c.clone(), way.sock.try_clone()?));
        // The app may have hung up before there was anything to cut.
        if under.left.load(Ordering::Acquire) {
            self.ended(ask.name, turn, End::Left);
            return Ok(());
        }
        let mut to = Answering::new(app);
        // An app without a gateway shows the words as they come: whose they are.
        to.whose = (ask.caller == Caller::Known).then(|| c.name.clone());
        let read = exchange(way, ask, &body, self.limits.silence, &mut to);
        *under.answering.lock_ok() = None;
        let not = *under.not.lock_ok();
        let end = match read {
            Ok(()) => End::Whole,
            Err(_) if under.left.load(Ordering::Acquire) || to.broken => End::Left,
            Err(_) => {
                let why = not
                    .map(|n| format!(" It {}.", n.words()))
                    .unwrap_or_default();
                let words = format!(
                    "{} stopped before the end of the answer, so what came is not whole.{why} \
                     It was not asked again.",
                    c.name
                );
                let _ = to.cut(&words);
                // An app that hears of the end together with the last words
                // may drop the words.
                std::thread::sleep(self.limits.look);
                End::Cut
            }
        };
        self.ended(ask.name, turn, end);
        Ok(())
    }

    fn pass_outside(
        &self,
        app: &mut Sock,
        ask: &Ask,
        under: &Under,
        all: &[Candidate],
        words: String,
        model: &str,
    ) -> io::Result<()> {
        // Two models' numbers do not compare, so one's cannot stand in for
        // the other's.
        let asked = match ask.what {
            "embeddings" => Err("does not stand in for this kind of model".to_string()),
            _ => body::for_model(&ask.kind, &ask.body, model)
                .ok_or_else(|| "cannot read the request".to_string())
                .and_then(|b| self.world.outside(model, ask.what, &ask.kind, b)),
        };
        let mut from = match asked {
            Ok(from) => from,
            Err(why) => {
                let words = format!("{words} The outside service {why}.");
                self.keep(ask.name, None, None, words.clone(), all, End::Nobody);
                return refuse(app.try_clone()?, 503, "no_computer", &words);
            }
        };
        let turn = self.keep(ask.name, None, Some(model), words, all, End::Answering);
        let mut to = Answering::new(app);
        let read = to.head(from.number, &from.kind).and_then(|()| {
            let mut part = vec![0; 16 << 10];
            loop {
                match from.body.read(&mut part)? {
                    0 => return to.end(true),
                    n => to.part(&part[..n])?,
                }
            }
        });
        let end = match read {
            Ok(()) => End::Whole,
            Err(_) if under.left.load(Ordering::Acquire) || to.broken => End::Left,
            Err(_) => {
                let _ = to.cut(
                    "The outside service stopped before the end of the answer, so what came is \
                     not whole. It was not asked again.",
                );
                End::Cut
            }
        };
        self.ended(ask.name, turn, end);
        Ok(())
    }
}

/// Sends the request to a computer, once, and its answer on.
fn exchange(
    way: Way,
    ask: &Ask,
    body: &[u8],
    silence: Duration,
    to: &mut Answering,
) -> io::Result<()> {
    let mut sock = way.sock;
    sock.set_read_timeout(Some(silence))?;
    sock.set_write_timeout(Some(silence))?;
    let head = Head {
        first: [
            "POST".into(),
            format!("{}/{}", way.path, ask.what),
            "HTTP/1.1".into(),
        ],
        headers: [
            ("Host", way.host.as_str()),
            ("Content-Type", ask.kind.as_str()),
            ("Content-Length", &body.len().to_string()),
            ("Accept-Encoding", "identity"),
            ("Connection", "close"),
        ]
        .map(|(n, v)| (n.to_string(), v.as_bytes().to_vec()))
        .into(),
    };
    head.send(&mut sock)?;
    sock.write_all(body)?;
    let mut from = Reader::new(sock);
    let (number, kind, body) = loop {
        let head = from.head(None)?.ok_or(io::ErrorKind::UnexpectedEof)?;
        let (number, body) = head.answer("POST")?;
        if number >= 200 {
            let kind = head.one("content-type").unwrap_or_default();
            break (number, kind.to_string(), body);
        }
    };
    to.head(number, &kind)?;
    from.each(body, &mut |part| to.part(part))?;
    // One that ends with its connection does not say whether it is whole.
    to.end(body != Body::ToTheEnd)
}

/// The answer on its way to the app. One that does not come word by word is
/// held until it is whole.
struct Answering<'a> {
    app: &'a mut Sock,
    number: u16,
    kind: String,
    how: How,
    held: Vec<u8>,
    /// The computer whose errors are said by its name.
    whose: Option<String>,
    /// The app cannot be written to.
    broken: bool,
    /// A stream said its own last word.
    done: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum How {
    Nothing,
    Held,
    Events,
    Parts,
}

impl<'a> Answering<'a> {
    fn new(app: &'a mut Sock) -> Self {
        Self {
            app,
            number: 0,
            kind: String::new(),
            how: How::Nothing,
            held: vec![],
            whose: None,
            broken: false,
            done: false,
        }
    }

    fn head(&mut self, number: u16, kind: &str) -> io::Result<()> {
        // It goes into a head of ours: a plain word, or nothing.
        let plain = kind.bytes().all(|b| (b' '..=b'~').contains(&b));
        self.kind = if plain { kind.into() } else { String::new() };
        self.number = number;
        let what = self.kind.split(';').next().unwrap_or_default().trim();
        self.how = match what {
            "text/event-stream" => How::Events,
            _ if what.starts_with("audio/") || what.starts_with("image/") => How::Parts,
            _ => How::Held,
        };
        if self.how == How::Held {
            return Ok(());
        }
        let head = format!(
            "{}Transfer-Encoding: chunked\r\n\r\n",
            first(number, &self.kind)
        );
        self.send(|app| app.write_all(head.as_bytes()))
    }

    fn send(&mut self, what: impl FnOnce(&mut Sock) -> io::Result<()>) -> io::Result<()> {
        let sent = what(self.app);
        self.broken |= sent.is_err();
        sent
    }

    fn part(&mut self, part: &[u8]) -> io::Result<()> {
        if part.is_empty() {
            return Ok(());
        }
        if self.how == How::Parts {
            return self.send(|app| chunk(part, app));
        }
        self.held.extend_from_slice(part);
        if self.how == How::Held {
            return match self.held.len() > LARGEST {
                true => Err(io::ErrorKind::FileTooLarge.into()),
                false => Ok(()),
            };
        }
        // Whole events alone, so that one cut in two is never read as one.
        let from = self.held.len().saturating_sub(part.len() + 3);
        let gap = |w: &[u8]| w.ends_with(b"\n\n") || w == b"\n\r\n";
        let whole = (from..self.held.len())
            .rev()
            .find(|i| gap(&self.held[i.saturating_sub(2)..=*i]))
            .map(|i| i + 1);
        let whole = whole.or((self.held.len() > EVENT).then_some(self.held.len()));
        whole.map_or(Ok(()), |n| self.events(n))
    }

    fn events(&mut self, n: usize) -> io::Result<()> {
        let rest = self.held.split_off(n);
        let now = std::mem::replace(&mut self.held, rest);
        let says = |what: &[u8]| now.windows(what.len()).any(|w| w == what);
        self.done |= says(b"data: [DONE]") || says(b"data:[DONE]") || says(b"response.completed");
        match now.is_empty() {
            true => Ok(()),
            false => self.send(|app| chunk(&now, app)),
        }
    }

    /// The end as it came. `sure`: how it was sent says that it is whole.
    fn end(&mut self, sure: bool) -> io::Result<()> {
        match self.how {
            How::Events => {
                self.events(self.held.len())?;
                if !sure && !self.done {
                    return Err(io::ErrorKind::UnexpectedEof.into());
                }
            }
            How::Held => {
                let json = self.kind.starts_with("application/json");
                if !sure
                    && json
                    && serde_json::from_slice::<&serde_json::value::RawValue>(&self.held).is_err()
                {
                    return Err(io::ErrorKind::UnexpectedEof.into());
                }
                let mut held = std::mem::take(&mut self.held);
                if let (Some(name), true) = (&self.whose, json && self.number >= 400) {
                    held = named_error(name, &held);
                }
                let head = first(self.number, &self.kind);
                let head = format!("{head}Content-Length: {}\r\n\r\n", held.len());
                return self.send(|app| {
                    app.write_all(head.as_bytes())?;
                    app.write_all(&held)
                });
            }
            How::Nothing | How::Parts => {}
        }
        self.send(|app| app.write_all(b"0\r\n\r\n"))
    }

    /// It stopped half way: said where words can be read, and the answer
    /// never gets the end a whole one has.
    fn cut(&mut self, words: &str) -> io::Result<()> {
        match self.how {
            How::Nothing | How::Held => {
                refuse(self.app.try_clone()?, 502, "stopped_half_way", words)
            }
            How::Events => {
                let event = format!("data: {}\n\n", said("stopped_half_way", words));
                self.send(|app| chunk(event.as_bytes(), app))
            }
            How::Parts => Ok(()),
        }
    }
}

/// An error of a computer's model server, with the computer's name in front.
fn named_error(name: &str, body: &[u8]) -> Vec<u8> {
    let mut all: Value = serde_json::from_slice(body).unwrap_or_default();
    let at = match all["error"].is_string() {
        true => "/error",
        false => "/error/message",
    };
    let Some((words, said)) = all.pointer_mut(at).and_then(|w| {
        let said = w.as_str()?.to_string();
        Some((w, said))
    }) else {
        return body.to_vec();
    };
    *words = format!("{name} says: {said}").into();
    all.to_string().into_bytes()
}

fn first(number: u16, kind: &str) -> String {
    let kind = match kind {
        "" => String::new(),
        kind => format!("Content-Type: {kind}\r\n"),
    };
    format!("HTTP/1.1 {number} -\r\n{kind}Connection: close\r\n")
}

/// The gateway asks whether this server answers it.
fn here(mut app: Sock) -> io::Result<()> {
    let body = json!({"id": "here", "object": "chat.completion", "created": 0, "model": "here",
        "choices": [{"index": 0, "finish_reason": "stop",
            "message": {"role": "assistant", "content": "yes"}}],
        "usage": {"prompt_tokens": 0, "completion_tokens": 0, "total_tokens": 0}})
    .to_string();
    let head = first(200, "application/json");
    app.write_all(format!("{head}Content-Length: {}\r\n\r\n{body}", body.len()).as_bytes())
}

/// Answers the gateway's own way in (`daedalus-models`) at `path`, and only
/// the user it runs as.
#[cfg(unix)]
pub fn listen(router: Arc<Router>, path: &std::path::Path, peer: u32) -> anyhow::Result<()> {
    use crate::os::{self, neighbours};
    let listener = neighbours::bind_private(path, os::own_uid() != Some(peer))?;
    listener.set_nonblocking(false)?;
    std::thread::Builder::new()
        .name("models".into())
        .spawn(move || loop {
            match listener.accept() {
                Ok((sock, _)) if neighbours::peer_uid(&sock) == Some(peer) => {
                    router.serve(Sock::Unix(sock), Caller::Gateway);
                }
                Ok(_) => tracing::warn!("models: another program's call was refused"),
                Err(_) => std::thread::sleep(Duration::from_millis(100)),
            }
        })?;
    Ok(())
}

/// The gateway comes in by a private socket, which only a unix server has.
#[cfg(not(unix))]
pub fn listen(_: Arc<Router>, _: &std::path::Path, _: u32) -> anyhow::Result<()> {
    anyhow::bail!("this system has no way in for the gateway")
}

#[cfg(test)]
mod tests;
