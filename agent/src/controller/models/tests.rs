//! The router against stand-ins for the computers' model servers, each with
//! a connection of its own on this computer. No real model, gateway or paid
//! service, and nothing is woken.
use super::*;
use std::io::Read;
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::{channel, Receiver, Sender};

use daedalus_controller_core::models::Memory;

/// How a stand-in answers.
#[derive(Clone, Copy, PartialEq)]
enum Does {
    Whole,
    /// After it was told to.
    Waits,
    /// Its connection ends in the middle.
    Stops,
    /// The same, with no length said before: only the words tell.
    StopsUnsaid,
}

/// A stand-in's model server, and what it was asked.
struct Stand {
    at: std::net::SocketAddr,
    asked: Arc<Mutex<Vec<String>>>,
    go: Sender<()>,
    does: Arc<Mutex<Does>>,
}

fn stand(name: &'static str) -> Stand {
    let on = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = on.local_addr().unwrap();
    let asked = Arc::new(Mutex::new(vec![]));
    let does = Arc::new(Mutex::new(Does::Whole));
    let (go, went) = channel();
    let went = Arc::new(Mutex::new(went));
    let (a, d) = (asked.clone(), does.clone());
    std::thread::spawn(move || {
        for sock in on.incoming().flatten() {
            let (a, d, went) = (a.clone(), *d.lock_ok(), went.clone());
            std::thread::spawn(move || drop(served(name, sock, &a, d, &went)));
        }
    });
    Stand {
        at,
        asked,
        go,
        does,
    }
}

fn served(
    name: &str,
    sock: TcpStream,
    asked: &Mutex<Vec<String>>,
    does: Does,
    went: &Mutex<Receiver<()>>,
) -> io::Result<()> {
    let mut to = sock.try_clone()?;
    let mut from = Reader::new(Sock::Tcp(sock));
    let head = from.head(None)?.unwrap();
    let mut body = vec![];
    from.each(head.request()?, &mut |p| {
        body.extend_from_slice(p);
        Ok(())
    })?;
    let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
    asked
        .lock_ok()
        .push(format!("{} {}", head.first[1], body["model"]));
    if does == Does::Waits {
        let _ = went.lock_ok().recv_timeout(Duration::from_secs(20));
    }
    if body["stream"] != true {
        let text = json!({"by": name}).to_string();
        let part = match does {
            Does::Stops | Does::StopsUnsaid => &text[..5],
            _ => &text,
        };
        let length = match does {
            Does::StopsUnsaid => String::new(),
            _ => format!("Content-Length: {}\r\n", text.len()),
        };
        return write!(
            to,
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n{length}\r\n{part}"
        );
    }
    let coded = match does {
        Does::StopsUnsaid => "",
        _ => "Transfer-Encoding: chunked\r\n",
    };
    write!(
        to,
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n{coded}\r\n"
    )?;
    let mut say = |text: String| match does {
        Does::StopsUnsaid => to.write_all(text.as_bytes()),
        _ => chunk(text.as_bytes(), &mut to),
    };
    say(format!("data: {{\"by\":\"{name}\"}}\n\n"))?;
    if matches!(does, Does::Stops | Does::StopsUnsaid) {
        return say("data: {\"by\":\"ha".into());
    }
    say("data: [DO".into())?;
    say("NE]\n\n".into())?;
    to.write_all(b"0\r\n\r\n")
}

#[derive(Clone)]
struct One {
    c: Candidate,
    at: Option<std::net::SocketAddr>,
    still: Result<(), Not>,
}

/// The home as a test says it is.
#[derive(Default)]
struct Home {
    all: Vec<One>,
    wake: bool,
    outside: Option<String>,
    /// Calls to wake, and what a woken one becomes.
    called: Vec<String>,
    wakes: Option<Result<Memory, Not>>,
    cannot: Option<&'static str>,
    paid: Vec<String>,
}

#[derive(Clone, Default)]
struct Stage(Arc<Mutex<Home>>);
impl World for Stage {
    fn names(&self) -> Vec<String> {
        vec!["chat".into()]
    }
    fn look(&self, name: &str) -> Option<Seen> {
        let home = self.0.lock_ok();
        (name == "chat").then(|| Seen {
            computers: home.all.iter().map(|o| o.c.clone()).collect(),
            wake: home.wake,
            outside: home.outside.clone(),
        })
    }
    fn still(&self, _: &str, c: &Candidate) -> Result<(), Not> {
        let home = self.0.lock_ok();
        let one = home.all.iter().find(|o| o.c.machine == c.machine);
        one.map_or(Err(Not::Left), |o| match o.c.able {
            Err(Not::Asleep) => o.still.and(Err(Not::Asleep)),
            _ => o.still,
        })
    }
    fn open(&self, c: &Candidate) -> Result<Way, Not> {
        let home = self.0.lock_ok();
        let one = home.all.iter().find(|o| o.c.machine == c.machine).unwrap();
        let sock = TcpStream::connect(one.at.ok_or(Not::Silent)?).map_err(|_| Not::Silent)?;
        Ok(Way {
            sock: Sock::Tcp(sock),
            host: "models".into(),
            path: "/api/v1",
        })
    }
    fn wake(&self, machine: &str) -> Result<(), String> {
        let mut home = self.0.lock_ok();
        home.called.push(machine.into());
        if let Some(why) = home.cannot {
            return Err(why.into());
        }
        if let Some(able) = home.wakes {
            let one = home.all.iter_mut().find(|o| o.c.machine == machine);
            one.unwrap().c.able = able;
        }
        Ok(())
    }
    fn outside(&self, model: &str, ask: &str, _: &str, body: Vec<u8>) -> Result<Outside, String> {
        let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
        let said = format!("{model} {ask} {}", body["model"]);
        self.0.lock_ok().paid.push(said);
        Ok(Outside {
            number: 200,
            kind: "application/json".into(),
            body: Box::new(&b"{\"by\":\"outside\"}"[..]),
        })
    }
}

fn computer(name: &str, able: Result<Memory, Not>, at: Option<&Stand>) -> One {
    One {
        c: Candidate {
            machine: name.to_lowercase(),
            kind: "lemonade".into(),
            model: format!("{name}-model"),
            name: name.into(),
            able,
            waiting: 0,
        },
        at: at.map(|s| s.at),
        still: Ok(()),
    }
}

struct Test {
    stage: Stage,
    router: Arc<Router>,
    at: std::net::SocketAddr,
}

fn quick() -> Limits {
    let ms = Duration::from_millis;
    Limits {
        look: ms(20),
        wake: ms(400),
        call: ms(100),
        rest: ms(1500),
        away: ms(200),
        ..Limits::default()
    }
}

fn test_with(all: Vec<One>, limits: Limits) -> Test {
    let stage = Stage::default();
    stage.0.lock_ok().all = all;
    let router = Arc::new(Router::new(Box::new(stage.clone()), "word".into(), limits));
    let at = answers(&router, Caller::Gateway);
    Test { stage, router, at }
}

fn answers(router: &Arc<Router>, caller: Caller) -> std::net::SocketAddr {
    let on = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = on.local_addr().unwrap();
    let serves = router.clone();
    std::thread::spawn(move || {
        for sock in on.incoming().flatten() {
            serves.serve(Sock::Tcp(sock), caller);
        }
    });
    at
}

fn test(all: Vec<One>) -> Test {
    test_with(all, quick())
}

impl Test {
    fn send(&self, path: &str, word: &str, body: &str) -> TcpStream {
        let mut to = TcpStream::connect(self.at).unwrap();
        write!(
            to,
            "POST {path} HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer {word}\r\n\
             Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
        to
    }
    fn start(&self, stream: bool) -> TcpStream {
        let body = json!({"model": "Studio-model", "stream": stream}).to_string();
        self.send("/chat/v1/chat/completions", "word", &body)
    }
    fn ask(&self) -> String {
        read(self.start(false))
    }
    fn home<T>(&self, then: impl FnOnce(&mut Home) -> T) -> T {
        then(&mut self.stage.0.lock_ok())
    }
    fn last(&self) -> Last {
        self.router.last("chat").unwrap()
    }
    /// How it ended, which is known a moment after the app has its answer.
    fn end(&self) -> End {
        until(|| self.last().end != End::Answering);
        self.last().end
    }
}

fn read(mut from: TcpStream) -> String {
    from.set_read_timeout(Some(Duration::from_secs(20)))
        .unwrap();
    let mut all = String::new();
    from.read_to_string(&mut all).unwrap();
    all
}

fn until(what: impl Fn() -> bool) {
    let start = Instant::now();
    while !what() {
        assert!(start.elapsed() < Duration::from_secs(10), "it never came");
        std::thread::sleep(Duration::from_millis(5));
    }
}

const READY: Result<Memory, Not> = Ok(Memory::Ready);
const FREE: Result<Memory, Not> = Ok(Memory::Free);
const ASLEEP: Result<Memory, Not> = Err(Not::Asleep);

#[test]
fn one_two_and_no_computer_awake() {
    let (a, b) = (stand("a"), stand("b"));
    let t = test(vec![
        computer("Studio", READY, Some(&a)),
        computer("Attic", READY, Some(&b)),
    ]);
    // Two equal ones: always the first in the person's order.
    for _ in 0..5 {
        assert!(t.ask().contains(r#"{"by":"a"}"#));
    }
    assert!(b.asked.lock_ok().is_empty());
    let asked = a.asked.lock_ok()[0].clone();
    assert_eq!(asked, r#"/api/v1/chat/completions "Studio-model""#);
    let last = t.last();
    assert_eq!(last.by.as_deref(), Some("Studio"));
    assert_eq!(last.why, "It is the first in your order.");
    assert_eq!(t.end(), End::Whole);

    // One: the other, by its own model's name.
    t.home(|h| h.all[0].c.able = ASLEEP);
    assert!(t.ask().contains(r#"{"by":"b"}"#));
    let asked = b.asked.lock_ok()[0].clone();
    assert_eq!(asked, r#"/api/v1/chat/completions "Attic-model""#);
    let last = t.last();
    assert_eq!(last.why, "It is the only one that can answer now.");
    assert_eq!(last.others[0].why, "is asleep or away");

    // None: said, and nobody is woken or paid.
    t.home(|h| h.all[1].c.able = ASLEEP);
    let got = t.ask();
    assert!(got.starts_with("HTTP/1.1 503 "), "{got}");
    assert!(got.contains(r#"No computer that may answer for \"chat\" is awake. Studio is asleep"#));
    assert_eq!(t.last().end, End::Nobody);
    t.home(|h| assert!(h.called.is_empty() && h.paid.is_empty()));
}

/// A home without LiteLLM: the name is in the request, as every client sends it.
#[test]
fn an_app_of_a_home_without_a_gateway_asks_by_name() {
    let a = stand("a");
    let mut t = test(vec![computer("Studio", READY, Some(&a))]);
    t.at = answers(&t.router, Caller::Known);
    let ask = |what: &str, body: serde_json::Value| {
        read(t.send(&format!("/v1/{what}"), "", &body.to_string()))
    };
    let got = ask("chat/completions", json!({"model": "chat"}));
    assert!(got.contains(r#"{"by":"a"}"#), "{got}");
    let got = ask("chat/completions", json!({"model": "chat", "stream": true}));
    assert!(
        got.contains("event-stream") && got.contains(r#"{"by":"a"}"#),
        "{got}"
    );
    assert!(ask("embeddings", json!({"model": "chat"})).contains(r#"{"by":"a"}"#));
    // The computer is asked by its own model's name.
    let asked = a.asked.lock_ok()[2].clone();
    assert_eq!(asked, r#"/api/v1/embeddings "Studio-model""#);

    let got = ask("chat/completions", json!({"model": "other"}));
    assert!(got.starts_with("HTTP/1.1 404 "), "{got}");
    assert!(
        got.contains(r#"No computer answers for \"other\"."#),
        "{got}"
    );
    assert!(ask("chat/completions", json!({})).starts_with("HTTP/1.1 400 "));
    // Nothing that changes a computer.
    assert!(ask("pull", json!({"model": "chat"})).starts_with("HTTP/1.1 404 "));

    let mut list = TcpStream::connect(t.at).unwrap();
    list.write_all(b"GET /v1/models HTTP/1.1\r\nHost: x\r\n\r\n")
        .unwrap();
    let got = read(list);
    assert!(got.starts_with("HTTP/1.1 200 ") && got.contains(r#""id":"chat""#));
    assert_eq!(a.asked.lock_ok().len(), 3);
}

#[test]
fn one_that_may_not_or_has_not_is_not_asked() {
    let (a, b) = (stand("a"), stand("b"));
    let t = test(vec![
        computer("Studio", READY, Some(&a)),
        computer("Attic", FREE, Some(&b)),
    ]);
    for not in [Not::Refused, Not::Left, Not::NoModel, Not::Off, Not::Silent] {
        t.home(|h| h.all[0].c.able = Err(not));
        assert!(t.ask().contains(r#"{"by":"b"}"#));
        assert_eq!(t.last().others[0].why, not.words());
    }
    assert!(a.asked.lock_ok().is_empty());
}

#[test]
fn one_that_cannot_be_reached_is_passed_over() {
    let b = stand("b");
    let t = test(vec![
        computer("Studio", READY, None),
        computer("Attic", FREE, Some(&b)),
    ]);
    assert!(t.ask().contains(r#"{"by":"b"}"#));
    assert_eq!(t.last().others[0].why, Not::Silent.words());
    t.home(|h| h.all[1].at = None);
    let got = t.ask();
    assert!(got.starts_with("HTTP/1.1 503 "), "{got}");
}

#[test]
fn one_that_stops_half_way_is_said_and_nobody_else_is_asked() {
    let (a, b) = (stand("a"), stand("b"));
    let t = test(vec![
        computer("Studio", READY, Some(&a)),
        computer("Attic", READY, Some(&b)),
    ]);
    for does in [Does::Stops, Does::StopsUnsaid] {
        *a.does.lock_ok() = does;
        let got = t.ask();
        assert!(got.starts_with("HTTP/1.1 502 "), "{got}");
        assert!(got.contains("Studio stopped before the end of the answer"));
        assert!(got.contains("x-should-retry: false"));
        assert_eq!(t.end(), End::Cut);

        let got = read(t.start(true));
        assert!(got.contains(r#"data: {"by":"a"}"#), "{got}");
        assert!(got.contains(r#"data: {"error":"#), "{got}");
        assert!(got.contains("Studio stopped before the end"));
        // Neither half an event, nor either of the ends a whole one has.
        assert!(!got.contains("ha\n") && !got.contains("[DONE]"));
        assert!(!got.ends_with("0\r\n\r\n"));
        assert_eq!(t.end(), End::Cut);
    }
    assert!(b.asked.lock_ok().is_empty());
    assert_eq!(a.asked.lock_ok().len(), 4);

    *a.does.lock_ok() = Does::Whole;
    let got = read(t.start(true));
    assert!(got.contains("data: [DONE]\n\n") && got.ends_with("0\r\n\r\n"));
    assert_eq!(t.end(), End::Whole);
}

#[test]
fn one_taken_out_or_asleep_while_it_answers_is_cut() {
    let a = stand("a");
    let t = test(vec![computer("Studio", READY, Some(&a))]);
    *a.does.lock_ok() = Does::Waits;
    for (n, not) in [Not::Left, Not::Refused, Not::Asleep]
        .into_iter()
        .enumerate()
    {
        t.home(|h| h.all[0].still = Ok(()));
        let app = t.start(false);
        until(|| a.asked.lock_ok().len() == n + 1);
        t.home(|h| h.all[0].still = Err(not));
        let got = read(app);
        assert!(got.starts_with("HTTP/1.1 502 "), "{got}");
        assert!(got.contains(not.words()), "{got}");
        assert_eq!(t.end(), End::Cut);
        a.go.send(()).unwrap();
    }
}

#[test]
fn a_short_loss_of_touch_cuts_nothing() {
    let a = stand("a");
    let t = test(vec![computer("Studio", READY, Some(&a))]);
    *a.does.lock_ok() = Does::Waits;
    let app = t.start(false);
    until(|| a.asked.lock_ok().len() == 1);
    t.home(|h| h.all[0].still = Err(Not::Asleep));
    std::thread::sleep(Duration::from_millis(80));
    t.home(|h| h.all[0].still = Ok(()));
    std::thread::sleep(Duration::from_millis(250));
    a.go.send(()).unwrap();
    assert!(read(app).contains(r#"{"by":"a"}"#));
}

#[test]
fn an_app_that_hangs_up_frees_the_computer() {
    let a = stand("a");
    let t = test(vec![computer("Studio", READY, Some(&a))]);
    *a.does.lock_ok() = Does::Waits;
    let app = t.start(false);
    until(|| a.asked.lock_ok().len() == 1);
    assert_eq!(t.router.busy.lock_ok()["studio/lemonade"], 1);
    drop(app);
    until(|| t.router.busy.lock_ok().is_empty());
    assert_eq!(t.end(), End::Left);
}

#[test]
fn waking_only_with_its_switch() {
    let a = stand("a");
    let t = test(vec![computer("Studio", ASLEEP, Some(&a))]);
    t.home(|h| h.wakes = Some(FREE));
    assert!(t.ask().starts_with("HTTP/1.1 503 "));
    t.home(|h| assert!(h.called.is_empty()));

    t.home(|h| h.wake = true);
    // Many at once wait for one call, and all are answered.
    let apps: Vec<_> = (0..8).map(|_| t.start(false)).collect();
    for app in apps {
        assert!(read(app).contains(r#"{"by":"a"}"#));
    }
    t.home(|h| assert_eq!(h.called, ["studio"]));
    assert!(t.router.waking.lock_ok().is_empty());
    // One that looked before it woke calls nobody.
    let before = computer("Studio", ASLEEP, None).c;
    assert_eq!(t.router.wake("chat", &[before]), Ok(true));
    t.home(|h| assert_eq!(h.called.len(), 1));
}

#[test]
fn a_wake_that_does_not_succeed_in_time() {
    let t = test(vec![computer("Studio", ASLEEP, None)]);
    t.home(|h| h.wake = true);
    let start = Instant::now();
    let got = t.ask();
    assert!(got.starts_with("HTTP/1.1 503 "), "{got}");
    assert!(got.contains("Studio was called, but did not wake up within"));
    assert!(start.elapsed() >= Duration::from_millis(400));
    let called = t.home(|h| h.called.len());
    assert!(called >= 2, "called again while it sleeps: {called}");
    // The next app is told at once, and nobody calls it again for a while.
    let start = Instant::now();
    assert!(t.ask().contains("did not wake up"));
    assert!(start.elapsed() < Duration::from_millis(300));
    t.home(|h| assert_eq!(h.called.len(), called));
    assert!(t.router.waking("studio").unwrap().contains("did not wake"));

    // Awake, and its models never come up: the same limit.
    std::thread::sleep(Duration::from_millis(1500));
    t.home(|h| h.wakes = Some(Err(Not::Silent)));
    assert!(t.ask().contains("did not wake up within"));
}

#[test]
fn one_that_cannot_be_called_is_said() {
    let t = test(vec![computer("Studio", ASLEEP, None)]);
    t.home(|h| (h.wake, h.cannot) = (true, Some("cannot be woken from here")));
    assert!(t.ask().contains("Studio cannot be woken from here."));
}

#[test]
fn another_that_comes_meanwhile_answers() {
    let b = stand("b");
    let t = test(vec![
        computer("Studio", ASLEEP, None),
        computer("Attic", ASLEEP, Some(&b)),
    ]);
    t.home(|h| h.wake = true);
    let app = t.start(false);
    until(|| t.home(|h| !h.called.is_empty()));
    t.home(|h| h.all[1].c.able = FREE);
    assert!(read(app).contains(r#"{"by":"b"}"#));
}

#[test]
fn paying_outside_only_with_its_switch() {
    let a = stand("a");
    let t = test(vec![computer("Studio", ASLEEP, Some(&a))]);
    assert!(t.ask().starts_with("HTTP/1.1 503 "));
    t.home(|h| assert!(h.paid.is_empty()));

    t.home(|h| h.outside = Some("big".into()));
    assert!(t.ask().contains(r#"{"by":"outside"}"#));
    t.home(|h| assert_eq!(h.paid, [r#"big chat/completions "big""#]));
    let last = t.last();
    assert_eq!((last.by, last.model.as_deref()), (None, Some("big")));
    assert!(last.why.contains("Studio is asleep"));

    // Never for numbers two models do not share.
    let got = read(t.send("/chat/v1/embeddings", "word", "{}"));
    assert!(got.starts_with("HTTP/1.1 503 "), "{got}");
    // Nor while a computer can, nor when one stops half way.
    t.home(|h| h.all[0].c.able = READY);
    assert!(t.ask().contains(r#"{"by":"a"}"#));
    *a.does.lock_ok() = Does::Stops;
    assert!(t.ask().starts_with("HTTP/1.1 502 "));
    t.home(|h| assert_eq!(h.paid.len(), 1));

    // With both switches on, waking comes first.
    *a.does.lock_ok() = Does::Whole;
    t.home(|h| {
        h.all[0].c.able = ASLEEP;
        (h.wake, h.wakes) = (true, Some(FREE));
    });
    assert!(t.ask().contains(r#"{"by":"a"}"#));
    t.home(|h| assert_eq!(h.paid.len(), 1));
}

#[test]
fn many_at_once_spread_and_are_all_answered() {
    let (a, b) = (stand("a"), stand("b"));
    let t = test(vec![
        computer("Studio", READY, Some(&a)),
        computer("Attic", READY, Some(&b)),
    ]);
    for s in [&a, &b] {
        *s.does.lock_ok() = Does::Waits;
    }
    let apps: Vec<_> = (0..40).map(|n| t.start(n % 2 == 0)).collect();
    until(|| a.asked.lock_ok().len() + b.asked.lock_ok().len() == 40);
    assert_eq!(a.asked.lock_ok().len(), 20);
    for _ in 0..20 {
        a.go.send(()).unwrap();
        b.go.send(()).unwrap();
    }
    for app in apps {
        assert!(read(app).starts_with("HTTP/1.1 200 "));
    }
    until(|| t.router.busy.lock_ok().is_empty());
}

#[test]
fn more_than_it_takes_is_refused_in_words() {
    let a = stand("a");
    let mut limits = quick();
    limits.at_once = 1;
    let t = test_with(vec![computer("Studio", READY, Some(&a))], limits);
    *a.does.lock_ok() = Does::Waits;
    let app = t.start(false);
    until(|| a.asked.lock_ok().len() == 1);
    assert!(read(TcpStream::connect(t.at).unwrap()).contains("Too many requests at once"));
    a.go.send(()).unwrap();
    assert!(read(app).starts_with("HTTP/1.1 200 "));
}

#[test]
fn only_the_gateway_and_only_what_asks_a_model() {
    let t = test(vec![computer("Studio", READY, None)]);
    let code = |path: &str, word: &str| read(t.send(path, word, "{}"))[9..12].to_string();
    assert_eq!(code("/chat/v1/chat/completions", "other"), "401");
    assert_eq!(code("/chat/v1/pull", "word"), "404");
    assert_eq!(code("/chat/v1/../api/v1/delete", "word"), "404");
    assert_eq!(code("/nobody/v1/chat/completions", "word"), "404");
    // Whether the gateway can come here asks no computer.
    assert_eq!(code("/_here/v1/chat/completions", "word"), "200");
    assert!(t.router.last("chat").is_none());
}

#[test]
fn an_error_of_a_computer_says_whose_it_is() {
    let said = |body: &str| String::from_utf8(named_error("Studio", body.as_bytes())).unwrap();
    assert_eq!(
        said(r#"{"error":{"message":"no such model"}}"#),
        r#"{"error":{"message":"Studio says: no such model"}}"#
    );
    assert_eq!(
        said(r#"{"error":"full"}"#),
        r#"{"error":"Studio says: full"}"#
    );
    for other in ["[1]", "{}", "\"no\"", "half", r#"{"error":[1]}"#] {
        assert_eq!(said(other), other);
    }
}
