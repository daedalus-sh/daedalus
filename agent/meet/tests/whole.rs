//! The program as computers use it: rooms over HTTP, then a line through its
//! relay. Two more of its tests: the hostile server at the level of messages
//! is agent/core/src/meeting/talk/tests.rs; two real networks behind routers
//! are agent/e2e-meet.sh.

use std::io::{Read, Write};
use std::net::Shutdown;
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use daedalus_core::identity::Identity;
use daedalus_core::meeting::{
    address::Address,
    code::Code,
    pass::{For, Pass},
    room::{self, Post},
    talk::{Answer, Joined, Me, System, Whose},
};
use daedalus_core::net::line::{Held, Line, Relay, Setup, Speaks};

fn now() -> i64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    now.as_secs() as i64
}

/// The server on its own runtime, as another machine would be.
struct Program {
    url: String,
    _runtime: tokio::runtime::Runtime,
    _running: meet::Running,
}
fn program(homes: &[&Identity]) -> Program {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    // The port is part of its name, so it is chosen first.
    let port = {
        let one = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        one.local_addr().unwrap().port()
    };
    let url = format!("http://localhost:{port}");
    let config = serde_json::json!({
        "listen": format!("127.0.0.1:{port}"),
        "url": url,
        "homes": homes.iter().map(|h| h.public_key_hex()).collect::<Vec<_>>(),
        "metrics": "127.0.0.1:0",
    });
    let config = serde_json::from_value(config).unwrap();
    let running = runtime.block_on(meet::start(config)).unwrap();
    Program {
        url,
        _runtime: runtime,
        _running: running,
    }
}
impl Program {
    fn name(&self) -> String {
        self.url.split_once("://").unwrap().1.into()
    }
    fn post(&self) -> impl Post {
        let url = self.url.clone();
        move |path: &str, body: Vec<u8>| {
            let sent = ureq::post(&format!("{url}{path}"))
                .timeout(Duration::from_secs(30))
                .send_bytes(&body);
            let answer = match sent {
                Ok(r) | Err(ureq::Error::Status(_, r)) => r,
                Err(e) => return Err(e.into()),
            };
            let status = answer.status();
            let mut body = vec![];
            answer.into_reader().read_to_end(&mut body)?;
            Ok((status, body))
        }
    }
    fn room_pass(&self, home: &Identity) -> String {
        Pass::sign(home, &self.name(), For::Room, now()).unwrap()
    }
    fn line(&self, id: &Identity, home: &Identity) -> Line {
        let address_key = *Identity::generate().seed();
        let relay = |pass| Relay {
            url: self.url.clone(),
            pass,
        };
        let line = Line::start(
            id,
            Setup {
                address_key,
                port: Some(0),
                relays: vec![relay(None)],
                roots: vec![],
            },
        )
        .unwrap();
        let pass = For::Line(line.address());
        let pass = Pass::sign(home, &self.name(), pass, now()).unwrap();
        line.set_relay(&relay(Some(pass))).unwrap();
        line
    }
}

/// The callers of `line` that `known` lets speak.
fn callers(line: &Line, known: &[&Identity]) -> mpsc::Receiver<Held> {
    let keys: Vec<_> = known.iter().map(|k| k.public_key().to_bytes()).collect();
    let speaks: Speaks = Arc::new(move |key| keys.contains(key));
    let (tx, rx) = mpsc::channel();
    let tx = Mutex::new(tx);
    line.answer(speaks, move |held| drop(tx.lock().unwrap().send(held)))
        .unwrap();
    rx
}

fn me<'a>(id: &'a Identity, name: &'a str) -> Me<'a> {
    Me {
        id,
        name,
        system: System::HERE,
        address: None,
    }
}
fn mine(pass: Option<String>) -> Answer {
    let whose = Whose::Mine;
    Answer { whose, pass }
}

/// Both sides, each on a thread. `typed` turns the shown code into what the
/// joiner types.
fn meet(
    p: &Program,
    a: &Identity,
    b: &Identity,
    typed: impl Fn(&str) -> String + Send,
) -> (anyhow::Result<Joined>, anyhow::Result<Joined>) {
    let (show, shown) = mpsc::channel();
    std::thread::scope(|s| {
        let inviter = s.spawn(move || {
            room::invite(
                p.post(),
                p.room_pass(a),
                me(a, "Studio Mac"),
                Code::typed,
                |c| show.send(c.show("").to_string()).unwrap(),
            )?
            .answer(mine(Some("a pass".into())))
        });
        let joiner = (|| {
            let code = Code::read(&typed(&shown.recv()?))?;
            room::join(p.post(), code, me(b, "Ana's MacBook"))?.answer(mine(None))
        })();
        (inviter.join().unwrap(), joiner)
    })
}

#[test]
fn two_computers_join_by_a_typed_code() {
    let (home, b) = (Identity::generate(), Identity::generate());
    let p = program(&[&home]);
    let (at_a, at_b) = meet(&p, &home, &b, str::to_lowercase);
    let (at_a, at_b) = (at_a.unwrap(), at_b.unwrap());
    assert_eq!(at_a.card.name, "Ana's MacBook");
    assert_eq!(at_a.card.key.0, b.public_key().to_bytes());
    assert_eq!(at_b.card.key.0, home.public_key().to_bytes());
    assert_eq!(at_b.pass.as_deref(), Some("a pass"));

    // A wrong secret: both stop at once, and the code is used up.
    let code = Arc::new(Mutex::new(String::new()));
    let (at_a, at_b) = meet(&p, &home, &b, |shown| {
        *code.lock().unwrap() = shown.into();
        let last = if shown.ends_with('7') { '8' } else { '7' };
        format!("{}{last}", &shown[..shown.len() - 1])
    });
    let at_a = at_a.unwrap_err().to_string();
    assert_eq!(at_a, "the other computer does not know the code");
    let at_b = at_b.unwrap_err().to_string();
    assert_eq!(at_b, "the other computer stopped: ask for a new code");
    let again = Code::read(&code.lock().unwrap()).unwrap();
    assert!(room::join(p.post(), again, me(&b, "b")).is_err());

    // A home this server does not know opens nothing.
    let (at_a, _) = meet(&p, &b, &home, str::to_owned);
    let at_a = at_a.unwrap_err().to_string();
    assert_eq!(at_a, "the meeting server does not serve this home");
}

#[test]
fn the_line_goes_to_the_computer_that_was_met_and_no_other() {
    let ids: Vec<_> = (0..3).map(|_| Identity::generate()).collect();
    let [home, b, evil] = &ids[..] else { panic!() };
    let p = program(&[home]);
    let wait = Duration::from_secs(10);
    let (at_a, at_b, at_evil) = (p.line(home, home), p.line(b, home), p.line(evil, home));
    for line in [&at_a, &at_b, &at_evil] {
        assert!(line.online(wait), "the relay let nobody in");
    }
    // Only through the relay: what a note says of direct addresses is left
    // out, so this also proves the relay carries.
    let note = |line: &Line, id: &Identity| {
        let mut reach = line.reach();
        assert!(!reach.relays.is_empty());
        reach.direct.clear();
        let text = Address::sign(id, 1, reach).unwrap();
        Address::open(&text, &id.public_key().to_bytes()).unwrap()
    };
    let to = note(&at_a, home);
    let heard = callers(&at_a, &[b]);
    let line = at_b.dial(&to, wait).unwrap();
    assert_eq!(line.peer, home.public_key().to_bytes());
    let mut talk = line.open("hello", wait).unwrap();
    talk.write_all(b"hello").unwrap();
    talk.shutdown(Shutdown::Write).unwrap();
    let there = heard.recv_timeout(wait).unwrap();
    assert_eq!(there.peer, b.public_key().to_bytes());
    let (what, mut one) = there.talks().unwrap().recv_timeout(wait).unwrap();
    assert_eq!(what, "hello");
    let mut said = String::new();
    one.read_to_string(&mut said).unwrap();
    one.write_all(said.as_bytes()).unwrap();
    one.shutdown(Shutdown::Write).unwrap();
    let mut back = String::new();
    talk.read_to_string(&mut back).unwrap();
    assert_eq!(back, "hello");
    // A stranger with a line at the same relay.
    assert!(at_evil.dial(&to, wait).is_err());
    assert!(heard.try_recv().is_err());

    // `evil` signs a note with b's address: the caller reaches b, and b is
    // not evil.
    let mut stolen = at_b.reach();
    stolen.direct.clear();
    let text = Address::sign(evil, 1, stolen).unwrap();
    let to = Address::open(&text, &evil.public_key().to_bytes()).unwrap();
    let _b = callers(&at_b, &[home]);
    // The caller is told who it was.
    let who = at_a.dial(&to, wait).unwrap().peer;
    assert_eq!(who, b.public_key().to_bytes());
}

#[test]
fn the_relay_serves_only_a_pass_of_a_known_home_for_that_address() {
    let (home, stranger) = (Identity::generate(), Identity::generate());
    let p = program(&[&home]);
    let good = p.line(&home, &home);
    assert!(good.online(Duration::from_secs(10)));
    let refused = |pass: &dyn Fn(&Line) -> Option<String>| {
        let setup = |relays| Setup {
            address_key: *Identity::generate().seed(),
            port: Some(0),
            relays,
            roots: vec![],
        };
        let line = Line::start(&stranger, setup(vec![])).unwrap();
        let pass = pass(&line);
        let url = p.url.clone();
        line.set_relay(&Relay { url, pass }).unwrap();
        // Without the UDP port a computer gives up on it first, about 3 s.
        !line.online(Duration::from_secs(6))
    };
    let sign = |by: &Identity, name: &str, line: String, at| {
        Some(Pass::sign(by, name, For::Line(line), at).unwrap())
    };
    let days = |n: i64| now() - n * 24 * 3600;
    // A control first: the same way in, with the right pass.
    assert!(!refused(&|l| sign(&home, &p.name(), l.address(), now())));
    // Away for a month, it gets in to ask its home for a new one.
    assert!(!refused(&|l| sign(&home, &p.name(), l.address(), days(30))));
    std::thread::scope(|s| {
        for one in [
            s.spawn(|| refused(&|_| None)),
            s.spawn(|| refused(&|l| sign(&stranger, &p.name(), l.address(), now()))),
            s.spawn(|| refused(&|_| sign(&home, &p.name(), good.address(), now()))),
            s.spawn(|| refused(&|l| sign(&home, "other.example.org", l.address(), now()))),
            s.spawn(|| refused(&|l| sign(&home, &p.name(), l.address(), days(200)))),
        ] {
            assert!(one.join().unwrap());
        }
    });
}

#[test]
fn the_figures_and_the_health_have_no_names() {
    let home = Identity::generate();
    let p = program(&[&home]);
    let (a, b) = meet(&p, &home, &Identity::generate(), str::to_owned);
    assert!(a.is_ok() && b.is_ok());
    let get = |url: String| ureq::get(&url).call().unwrap().into_string().unwrap();
    assert_eq!(get(format!("{}/healthz", p.url)), "ok");
    // One sentence for a person, and nothing else.
    assert_eq!(
        get(format!("{}/", p.url)),
        "Two computers of one home meet here by a code. There is nothing to see."
    );
    let figures = get(format!("http://{}/", p._running.metrics.unwrap()));
    assert!(figures.contains("meet_rooms_opened_total 1\n"), "{figures}");
    assert!(figures.contains("meet_rooms_joined_total 1\n"), "{figures}");
    assert!(!figures.contains(&home.public_key_hex()));
    // On the port the world reaches there are none.
    for path in ["/metrics", "/meet/v2/open"] {
        assert!(ureq::get(&format!("{}{path}", p.url)).call().is_err());
    }
}

/// Behind a proxy that proves itself and names the caller.
#[test]
fn nobody_goes_around_the_proxy() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let config = serde_json::json!({
        "listen": "127.0.0.1:0",
        "url": "https://meet.example.org",
        "homes": [],
        "address_header": "X-Real-Ip",
    });
    let mut config: meet::Config = serde_json::from_value(config).unwrap();
    config.proof = Some("the proxy's word".into());
    let running = runtime.block_on(meet::start(config)).unwrap();
    let ask = |headers: &[(&str, &str)]| {
        let url = format!("http://{}{}", running.address, room::JOIN);
        let mut request = ureq::post(&url);
        for (name, value) in headers {
            request = request.set(name, value);
        }
        let body = r#"{"seat":"0123456789ABCDEF","room":"K7QF"}"#;
        match request.send_string(body) {
            Ok(r) | Err(ureq::Error::Status(_, r)) => (r.status(), r.into_string().unwrap()),
            Err(e) => panic!("{e}"),
        }
    };
    let proof = ("X-Proxy-Proof", "the proxy's word");
    let from = ("X-Real-Ip", "192.0.2.7");
    assert_eq!(ask(&[from]).0, 403);
    assert_eq!(ask(&[from, ("X-Proxy-Proof", "a guess")]).0, 403);
    assert_eq!(ask(&[proof]), (400, r#"{"no":"unreadable"}"#.into()));
    assert_eq!(ask(&[proof, from]), (404, r#"{"no":"no_room"}"#.into()));
}
