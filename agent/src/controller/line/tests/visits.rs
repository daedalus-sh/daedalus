//! Visits from one computer of a home to the apps of another (card 10.4):
//! three processes, the visitor's browser being this one.

use super::*;
use crate::core::config::MovedApp;
use crate::node::front::tests::{app, in_a_home, installed, read, Got, TestApp};
use crate::node::front::{run_at, Front};
use crate::node::orders::Orders;

const HTML: &str = "Accept: text/html\r\n";

// ---- in the computers' processes -----------------------------------------

/// The home's own app, where the test gave it one.
pub fn moved() -> Vec<MovedApp> {
    if std::env::var(format!("{ROLE}_MOVED")).is_err() {
        return vec![];
    }
    let own = Box::leak(Box::new(app("music of the home")));
    vec![MovedApp {
        id: "music".into(),
        name: "Music".into(),
        at: own.at,
    }]
}

/// With a front of its own, at the port the test chose.
/// It takes `ordered`'s orders, unless it is an older one.
pub fn with_front(
    mut shared: Shared,
    dir: &Path,
    stop: &Shutdown,
    ordered: &Arc<Orders>,
) -> Arc<Shared> {
    shared.front = in_a_home(&shared.link);
    let shared = Arc::new(shared);
    let (ordered, all) = (ordered.clone(), Arc::downgrade(&shared));
    let older = std::env::var(format!("{ROLE}_OLDER")).is_ok();
    crate::node::models::answer(&shared, move |talk| {
        if let Some(shared) = all.upgrade().filter(|_| !older) {
            ordered.talk(talk, shared.link.who.holder());
        }
    });
    if let Ok(port) = std::env::var(format!("{ROLE}_FRONT")) {
        let (shared, dir, stop) = (shared.clone(), dir.to_path_buf(), stop.clone());
        std::thread::spawn(move || run_at(&shared, port.parse().unwrap(), &dir, stop));
    }
    shared
}

/// The apps of a computer, as the test says.
#[derive(Default)]
pub struct Apps(HashMap<String, TestApp>);
impl Apps {
    pub fn told(&mut self, front: &Front, what: &str, names: &str) -> bool {
        match what {
            // Those there are from now on: `photos=desk`, whose page says so.
            "apps" => {
                let mut now = vec![];
                for one in names.split_whitespace() {
                    let (id, says) = one.split_once('=').unwrap();
                    let made = || app(Box::leak(says.to_string().into_boxed_str()));
                    let there = self.0.entry(id.into()).or_insert_with(made);
                    now.push(installed(id, there));
                }
                front.here(now);
            }
            // Its container goes, and then the app itself.
            "remove" => {
                self.0.remove(names).unwrap().stop();
                front.here(vec![]);
                say("removed", names);
            }
            _ => return false,
        }
        true
    }
}

// ---- in the test's --------------------------------------------------------

/// A home, the computer with the apps, and the one a person sits at.
struct Three {
    world: World,
    home: Side,
    with: (Identity, Side),
    at: (Identity, Side),
    port: u16,
}

impl Three {
    fn new(name: &str, relay: bool, more: &[(&str, &str)]) -> Self {
        let world = World::new(name);
        let mut more = more.to_vec();
        if relay {
            more.push(("ONLY_RELAY", "1"));
        }
        let mut home = world.home_with(&more);
        let (a, b, port) = (one(), one(), free());
        home.tell(&known(&[(&a, "studio"), (&b, "laptop")]));
        let with = world.node("with", &a, &world.at());
        let at = visitor(&world, &b, port);
        let way = if relay { "relay" } else { "direct" };
        with.wait("way", way, 30);
        at.wait("way", way, 30);
        Self {
            world,
            home,
            with: (a, with),
            at: (b, at),
            port,
        }
    }

    fn ask(&self, name: &str, path: &str) -> std::io::Result<Got> {
        ask(self.port, name, path)
    }
    /// Until the app opens: the home has heard of it, and has said so.
    #[track_caller]
    fn opens(&self, name: &str, says: &str) {
        let started = Instant::now();
        until(&format!("open: {name}"), 30, || {
            self.ask(name, "/").is_ok_and(|got| got.body == says)
        });
        println!("{name} opens after {:?}", started.elapsed());
    }
}

fn known(all: &[(&Identity, &str)]) -> String {
    let all = all.iter();
    let all = all.map(|(id, name)| format!(" {}:{name}", id.public_key_hex()));
    format!("known{}", all.collect::<String>())
}

fn visitor(world: &World, id: &Identity, port: u16) -> Side {
    world.process(
        "node",
        "at",
        id,
        &world.at(),
        &[("FRONT", &port.to_string())],
    )
}

fn send(port: u16, name: &str, line: &str, more: &str) -> std::io::Result<TcpStream> {
    let mut to = TcpStream::connect(("127.0.0.1", port))?;
    write!(
        to,
        "{line} HTTP/1.1\r\nHost: {name}.localhost:{port}\r\n{more}\r\n"
    )?;
    Ok(to)
}
fn ask(port: u16, name: &str, path: &str) -> std::io::Result<Got> {
    send(port, name, &format!("GET {path}"), HTML).map(read)
}

/// Sends `mb` of a body of that length, or as much as goes.
fn upload(port: u16, mb: usize, started: impl Fn(usize)) -> std::io::Result<Got> {
    let size = format!("Content-Length: {}\r\n", mb << 20);
    let mut to = send(port, "photos", "POST /upload", &size)?;
    to.set_write_timeout(Some(Duration::from_secs(20)))?;
    let part = vec![7; 1 << 20];
    for n in 0..mb {
        to.write_all(&part)?;
        started(n);
    }
    let mut first = [0];
    to.set_read_timeout(Some(Duration::from_secs(30)))?;
    match to.peek(&mut first)? {
        0 => Err(std::io::ErrorKind::UnexpectedEof.into()),
        _ => Ok(read(to)),
    }
}

fn signal(side: &Side, signal: i32) {
    // SAFETY: a signal to a process this test started and has not waited for.
    assert_eq!(unsafe { libc::kill(side.child.id() as i32, signal) }, 0);
}

fn visits_and_uploads(relay: bool, mb: usize) {
    let mut t = Three::new(if relay { "far" } else { "near" }, relay, &[]);
    t.with.1.tell("apps photos=studio-photos");
    t.opens("photos", "studio-photos");
    let got = t.ask("photos", "/range").unwrap();
    assert_eq!(got.number, 206, "{got:?}");
    // The app sees the name it was opened by, and no word of the way.
    let got = t.ask("photos", "/echo").unwrap();
    assert!(
        got.body
            .contains(&format!("Host: photos.localhost:{}\n", t.port)),
        "{}",
        got.body
    );
    let got = upload(t.port, mb, |_| ()).unwrap();
    assert_eq!(got.body, (mb << 20).to_string());
    // Many at once, as a page of pictures asks.
    std::thread::scope(|s| {
        let all: Vec<_> = (0..24)
            .map(|_| s.spawn(|| t.ask("photos", "/late").unwrap().body))
            .collect();
        for one in all {
            assert_eq!(one.join().unwrap(), "late");
        }
    });
    // Another website of the same browser gets nothing over the line either.
    let evil =
        "Origin: http://evil.example\r\nSec-Fetch-Site: cross-site\r\nSec-Fetch-Mode: cors\r\n";
    let got = read(send(t.port, "photos", "GET /", evil).unwrap());
    assert_eq!(got.number, 403);
}

#[test]
fn an_app_of_another_computer_opens_straight() {
    visits_and_uploads(false, 256);
}

#[test]
fn an_app_of_another_computer_opens_through_the_relay() {
    visits_and_uploads(true, 32);
}

/// Our page at once, whatever sleeps, and the app again when it wakes.
#[test]
fn a_computer_that_sleeps_is_said_within_a_second() {
    let mut t = Three::new("asleep", false, &[]);
    t.with.1.tell("apps photos=studio-photos");
    t.opens("photos", "studio-photos");
    let quick = |title: &str| {
        let started = Instant::now();
        let page = t.ask("photos", "/").unwrap();
        let took = started.elapsed();
        // Half a second over: a busy Mac at GitHub took 1.01.
        assert!(took < Duration::from_millis(1500), "{took:?}");
        assert_eq!(page.number, 503);
        assert!(page.body.contains(title), "{}", page.body);
        let plain = read(send(t.port, "photos", "GET /api", "").unwrap());
        assert_eq!(plain.number, 503);
        assert!(plain.body.starts_with(title), "{}", plain.body);
    };
    t.home.wait("lines", "2", 5);
    // Asleep: its connections stay, and nobody answers.
    signal(&t.with.1, libc::SIGSTOP);
    quick("studio is off or asleep");
    // Later its line is known to be gone.
    t.home.wait("lines", "1", 30);
    quick("studio is off or asleep");
    // The home starts again meanwhile, and still knows whose app it is.
    signal(&t.with.1, libc::SIGCONT);
    t.opens("photos", "studio-photos");
    // The home itself, just now and for longer.
    signal(&t.home, libc::SIGSTOP);
    quick("Your home does not answer");
    t.at.1.wait("way", "none", 30);
    quick("Your home does not answer");
    signal(&t.home, libc::SIGCONT);
    t.opens("photos", "studio-photos");
}

/// A home that starts while a computer is off has its apps from before.
#[test]
fn a_home_that_starts_again_knows_the_apps_of_a_computer_that_is_off() {
    let mut t = Three::new("again", false, &[]);
    t.with.1.tell("apps photos=studio-photos");
    t.opens("photos", "studio-photos");
    t.with.1.kill();
    t.home.kill();
    let _home = t.world.home();
    until("the computer is off", 40, || {
        let got = ask(t.port, "photos", "/").unwrap();
        got.body.contains("studio is off or asleep")
    });
    // And no word that there is no such app, a while on.
    std::thread::sleep(Duration::from_secs(2));
    let got = ask(t.port, "photos", "/").unwrap();
    assert!(got.body.contains("studio is off or asleep"), "{}", got.body);
}

/// Half an upload is never taken for a whole one, whichever front goes.
#[test]
fn a_front_that_starts_again_ends_the_upload_and_takes_the_next() {
    let mut t = Three::new("restart", false, &[]);
    t.with.1.tell("apps photos=studio-photos");
    t.opens("photos", "studio-photos");
    let cut = |port: u16, kill: Side| {
        let side = Mutex::new(Some(kill));
        let killed = Mutex::new(None);
        let got = upload(port, 1024, |n| {
            if n == 64 {
                side.lock_ok().take().unwrap().kill();
                *killed.lock_ok() = Some(Instant::now());
            }
        });
        let whole = got.is_ok_and(|got| got.number == 200);
        assert!(!whole);
        let took = killed.lock_ok().unwrap().elapsed();
        assert!(took < Duration::from_secs(20), "{took:?}");
    };
    // The one the person sits at.
    cut(t.port, t.at.1);
    let at = visitor(&t.world, &t.at.0, t.port);
    let whole = |port: u16| {
        until("opens again", 40, || {
            ask(port, "photos", "/").is_ok_and(|got| got.number == 200)
        });
        assert_eq!(upload(port, 8, |_| ()).unwrap().body, (8 << 20).to_string());
    };
    whole(t.port);
    // The one with the app.
    cut(t.port, t.with.1);
    let mut with = t.world.node("with", &t.with.0, &t.world.at());
    with.tell("apps photos=studio-photos");
    whole(t.port);
    drop(at);
}

/// What an open answer still says until it ends, which it does in time.
fn ends(open: &mut impl Read, secs: u64) -> String {
    let started = Instant::now();
    let (mut rest, mut part) = (Vec::new(), [0; 4096]);
    while let Ok(n @ 1..) = open.read(&mut part) {
        assert!(started.elapsed() < Duration::from_secs(secs), "it goes on");
        rest.extend(&part[..n]);
    }
    String::from_utf8_lossy(&rest).into_owned()
}

#[test]
fn an_app_removed_while_it_is_open_ends_and_says_so() {
    let mut t = Three::new("removed", false, &[]);
    t.with.1.tell("apps photos=studio-photos");
    t.opens("photos", "studio-photos");
    let mut open = send(t.port, "photos", "GET /events", "").unwrap();
    open.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    open.read_exact(&mut [0; 200]).unwrap();
    t.with.1.tell("remove photos");
    // What was open ends; no page of ours is put in the middle of it.
    let rest = ends(&mut open, 10);
    assert!(!rest.contains("<html"), "{rest}");
    t.with.1.wait("removed", "photos", 10);
    // At once from where the app was, and once the home has heard, from here.
    let got = t.ask("photos", "/").unwrap();
    assert_eq!(got.number, 404, "{got:?}");
    assert!(got.body.contains("There is no app called photos"));
    let kept = t.world.dir.join("at/front.json");
    until("forgotten here", 30, || {
        !std::fs::read_to_string(&kept).unwrap().contains("photos")
    });
    assert_eq!(t.ask("photos", "/").map(|g| g.number).unwrap_or(404), 404);
}

#[test]
fn two_computers_with_one_app_are_told_apart() {
    let mut t = Three::new("two", false, &[]);
    let second = one();
    let all = [
        (&t.with.0, "studio"),
        (&t.at.0, "laptop"),
        (&second, "attic"),
    ];
    t.home.tell(&known(&all));
    let mut attic = t.world.node("second", &second, &t.world.at());
    t.with
        .1
        .tell("apps photos=studio-photos notes=studio-notes");
    attic.tell("apps photos=attic-photos");
    t.opens("photos--attic", "attic-photos");
    t.opens("photos--studio", "studio-photos");
    t.opens("notes", "studio-notes");
    let got = t.ask("photos", "/").unwrap();
    assert_eq!(got.number, 300);
    for name in ["studio", "attic"] {
        let link = format!("http://photos--{name}.localhost:{}", t.port);
        assert!(got.body.contains(&link), "{}", got.body);
    }
    // This computer's own has the short name, and the others keep theirs.
    t.at.1.tell("apps photos=laptop-photos");
    t.opens("photos", "laptop-photos");
    t.opens("photos--attic", "attic-photos");
}

/// A computer that is not in the home any more opens nothing, and what it had
/// open ends.
#[test]
fn a_computer_that_left_the_home_opens_nothing() {
    let mut t = Three::new("left", false, &[]);
    t.with.1.tell("apps photos=studio-photos");
    t.opens("photos", "studio-photos");
    let mut open = send(t.port, "photos", "GET /events", "").unwrap();
    open.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    open.read_exact(&mut [0; 200]).unwrap();
    t.home.tell(&known(&[(&t.with.0, "studio")]));
    ends(&mut open, 4);
    assert_ne!(t.ask("photos", "/").unwrap().number, 200);
}

/// One app of a server, moved to this front: no other of it opens.
#[test]
fn an_app_moved_to_the_homes_own_front_opens_from_its_computers() {
    let t = Three::new("moved", false, &[("MOVED", "1")]);
    t.opens("music", "music of the home");
    assert_eq!(t.ask("films", "/").unwrap().number, 404);
}

/// A phone has no front: its request goes to the home's over the link's own
/// TLS, and whoever is not in the home gets no further than a no.
#[test]
fn a_phone_opens_an_app_and_a_strangers_phone_none() {
    use daedalus_core::link::client::visit;
    use daedalus_core::link::tls::Client;
    let mut t = Three::new("phone", false, &[("MOVED", "1")]);
    t.with.1.tell("apps photos=studio-photos");
    t.opens("photos", "studio-photos");
    let phone = one();
    t.home.tell(&known(&[
        (&t.with.0, "studio"),
        (&t.at.0, "laptop"),
        (&phone, "phone"),
    ]));
    let (at, pin) = (t.world.at(), pin(&t.world.home));
    let open = |id: &Identity| {
        let client = Client::new(id).unwrap();
        visit(&Dialer::Direct, &client, &at, pin)
    };
    let get = |host: &str, path: &str, more: &str| {
        let mut to = open(&phone).unwrap();
        let ask = format!("GET {path} HTTP/1.1\r\nHost: {host}\r\n{HTML}{more}\r\n");
        to.write_all(ask.as_bytes()).unwrap();
        let mut all = String::new();
        to.read_to_string(&mut all).unwrap();
        all
    };
    until("the home knows the phone", 10, || open(&phone).is_ok());
    assert!(get("photos.localhost", "/", "").ends_with("studio-photos"));
    assert!(get("music.localhost", "/", "").ends_with("music of the home"));
    assert!(get("films.localhost", "/", "").contains("There is no app called films"));
    // The same checks as in a browser on a computer.
    assert!(get("evil.example", "/", "").starts_with("HTTP/1.1 404 "));
    let page = "Origin: http://evil.example\r\nSec-Fetch-Site: cross-site\r\n";
    assert!(get("photos.localhost", "/", page).starts_with("HTTP/1.1 403 "));
    // Large, and to the end.
    let mut to = open(&phone).unwrap();
    let size = 16usize << 20;
    let ask = format!(
        "POST /upload HTTP/1.1\r\nHost: photos.localhost\r\nContent-Length: {size}\r\n\r\n"
    );
    to.write_all(ask.as_bytes()).unwrap();
    to.write_all(&vec![1; size]).unwrap();
    let mut said = String::new();
    to.read_to_string(&mut said).unwrap();
    assert!(said.ends_with(&size.to_string()), "{said}");

    let no = open(&one()).err().unwrap();
    assert!(no.contains("not in your home"), "{no}");
    joins_alone(&mut t.home, open);
    // Lost: what it has open ends, and nothing more opens.
    let mut to = open(&phone).unwrap();
    to.write_all(b"GET /events HTTP/1.1\r\nHost: photos.localhost\r\n\r\n")
        .unwrap();
    to.read_exact(&mut [0; 200]).unwrap();
    t.home
        .tell(&known(&[(&t.with.0, "studio"), (&t.at.0, "laptop")]));
    let started = Instant::now();
    let _ = std::io::copy(&mut to, &mut std::io::sink());
    assert!(started.elapsed() < Duration::from_secs(5));
    assert!(open(&phone).is_err());
}

/// One that an owner just said yes to asks for its way in, and for no app of
/// the home. The next one, met by nobody, is as far as before.
fn joins_alone(
    home: &mut Side,
    open: impl Fn(&Identity) -> Result<daedalus_core::link::stream::Stream, String>,
) {
    let (new, other) = (one(), one());
    assert!(open(&new).is_err());
    home.tell(&format!("joins {}", new.public_key_hex()));
    until("the phone may join", 5, || open(&new).is_ok());
    for (host, path) in [
        ("photos.localhost", "/"),
        ("music.localhost", "/"),
        ("music.localhost", "/api/device/pair/claim"),
    ] {
        let mut to = open(&new).unwrap();
        let ask = format!("GET {path} HTTP/1.1\r\nHost: {host}\r\n\r\n");
        to.write_all(ask.as_bytes()).unwrap();
        let mut all = String::new();
        to.read_to_string(&mut all).unwrap();
        assert!(all.starts_with("HTTP/1.1 404 "), "{host}{path}: {all}");
    }
    assert!(open(&other).is_err());
    home.tell(&format!("no {}", new.public_key_hex()));
    until("the phone may not", 5, || open(&new).is_err());
}
