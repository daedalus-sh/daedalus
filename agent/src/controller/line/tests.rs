//! A home and its computers as processes of their own (this test program
//! again, `as_a_process`), over loopback, with the real meeting server's
//! relay here and a proxy before it that can misbehave. Real networks behind
//! routers are agent/e2e-meet.sh.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};

use super::*;
use crate::api::wire::DesiredState;
use crate::controller::link::{listen_with, DesiredEntry, Limits};
use crate::controller::who as belongs;
use crate::core::config::Config;
use crate::core::shared::Shared;
use crate::identity::{digest, format_fingerprint};
use crate::link::Way;

mod models;
mod orders;
mod visits;
mod who;

const ROLE: &str = "DAEDALUS_LINE_TEST";
/// A closed port: the way of before leads nowhere.
const NOWHERE: &str = "127.0.0.1:1";

/// A port of this test alone. The system hands out higher ones by itself, so
/// nobody else gets it while who has it starts again.
fn free() -> u16 {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let from = std::process::id() * 512;
    loop {
        let n = from.wrapping_add(NEXT.fetch_add(1, Ordering::Relaxed));
        let at = ("127.0.0.1", 12_000 + (n % 20_000) as u16);
        if TcpListener::bind(at).is_ok() && std::net::UdpSocket::bind(at).is_ok() {
            return at.1;
        }
    }
}
fn pin(id: &Identity) -> [u8; 32] {
    digest(id.public_key().as_bytes())
}

// ---- the processes -------------------------------------------------------

/// Not a test: one side, when a test starts it.
#[test]
#[ignore = "started by the other tests"]
fn as_a_process() {
    let var = |name: &str| std::env::var(format!("{ROLE}_{name}")).ok();
    let Ok(role) = std::env::var(ROLE) else {
        return;
    };
    let dir = PathBuf::from(var("DIR").unwrap());
    let seed = hex::decode(var("SEED").unwrap()).unwrap();
    let id = Identity::from_seed(seed.try_into().unwrap());
    let at = var("AT").unwrap();
    match role.as_str() {
        "home" => home(
            &dir,
            id,
            &at,
            var("RELAY").unwrap(),
            var("ONLY_RELAY").is_some(),
        ),
        "cut" => who::keeps_until_cut(&dir, &id),
        "node" => node(&dir, id, &at, var("PIN").unwrap()),
        _ => unreachable!(),
    }
}

fn say(key: &str, value: &str) {
    println!("\n@{key} {value}");
}

fn home(dir: &Path, id: Identity, at: &str, relay: String, only_relay: bool) {
    let file = dir.join(crate::identity::FILE);
    if !file.exists() {
        let sealed = crate::os::seal(&*id.seed()).unwrap();
        crate::util::write_atomic(&file, &sealed, crate::util::Access::Private).unwrap();
    }
    let keys = Arc::new(Keys::load(dir).unwrap());
    let registry = Registry::new(Arc::default(), Limits::default());
    let registry = registry.with_who(Arc::new(belongs::Home::open(dir, keys.clone())));
    let placed = crate::controller::placed::Places::open(dir);
    let registry = Arc::new(registry.with_placed(placed.clone()));
    // An older home knows no such talk.
    if std::env::var(format!("{ROLE}_OLDER")).is_err() {
        placed.start(Arc::downgrade(&registry), keys.clone(), Shutdown::new());
    }
    let allow = |keys: &str| {
        let known = keys.split_whitespace().map(|key| {
            let (key, name) = key.split_once(':').unwrap_or((key, ""));
            let key: [u8; 32] = hex::decode(key).unwrap().try_into().unwrap();
            DesiredEntry {
                id: node_id_of(&key),
                public_key: key,
                state: DesiredState::Approved,
                policy: crate::link::wire::Policy {
                    santree: true,
                    providers: models::at(),
                    ..Default::default()
                },
                kind: crate::link::wire::NodeKind::Agent,
                name: Some(name.to_string()).filter(|name| !name.is_empty()),
                offer_lemonade: false,
                alert_link: true,
            }
        });
        registry.set_desired(known.collect());
    };
    let known = dir.join("known");
    allow(&std::fs::read_to_string(&known).unwrap_or_default());
    let address: SocketAddr = at.parse().unwrap();
    let _listener = listen_with(address, keys.clone(), registry.clone()).unwrap();
    let open = HomeLine::open(Place {
        keys: keys.clone(),
        registry: Arc::downgrade(&registry),
        server: Server::at(&relay),
        dir: dir.into(),
        port: (!only_relay).then_some(address.port()),
        visits: Arc::new(Visits::new(
            dir,
            crate::controller::visits::moved(visits::moved()),
        )),
    });
    let open = open.unwrap();
    std::thread::scope(|s| {
        s.spawn(|| loop {
            let up = registry.list().iter().filter(|n| n.connected).count();
            say("linked", &up.to_string());
            let held = open
                .0
                .now
                .lock_ok()
                .held
                .values()
                .cloned()
                .collect::<Vec<_>>();
            let held = held.iter().filter(|h| !h.ended()).count();
            say("lines", &held.to_string());
            let on = open.0.now.lock_ok().on.is_some();
            say("answers", if on { "yes" } else { "no" });
            let _ = registry.refresh_who();
            who::say_home(registry.who().unwrap());
            orders::say_home(&placed, &registry);
            std::thread::sleep(Duration::from_millis(100));
        });
        for line in std::io::stdin().lines() {
            let line = line.unwrap();
            match line.split_once(' ').unwrap_or((&line, "")) {
                ("known", keys) => {
                    std::fs::write(&known, keys).unwrap();
                    allow(keys);
                }
                ("joins", key) => {
                    let key = hex::decode(key).unwrap().try_into().unwrap();
                    registry.expect_phone(key, true);
                }
                ("no", key) => {
                    let key = hex::decode(key).unwrap().try_into().unwrap();
                    registry.expect_phone(key, false);
                }
                ("sessions", at) => registry.set_session_host(crate::link::wire::SessionHost {
                    address: at.into(),
                    public_key: "00".repeat(32),
                }),
                ("model", with) => {
                    let (key, talk) = with.split_once(' ').unwrap();
                    let key = hex::decode(key).unwrap().try_into().unwrap();
                    models::ask(open.0.held(&key), talk);
                }
                (what, with) if orders::told(what, with, &placed, &registry, &keys) => {}
                (what, with) => who::told(what, with, &keys, &registry),
            }
        }
        std::process::exit(0);
    });
}

fn node(dir: &Path, id: Identity, at: &str, pin: String) {
    let cfg = Config {
        settings_address: Some(at.into()),
        settings_key: Some(pin.clone()),
        ..Config::default()
    };
    let stop = Shutdown::new();
    let shared = Shared::new(
        crate::core::role::Role::plain(),
        Default::default(),
        Default::default(),
        Default::default(),
        stop.clone(),
    );
    let (alone, ordered) = orders::with_apps(dir, &id, &stop);
    let shared = visits::with_front(shared, dir, &stop, &ordered);
    let mut apps = visits::Apps::default();
    let pin = crate::identity::parse_fingerprint(&pin).unwrap();
    let facts = crate::core::facts::Facts {
        os: "linux".into(),
        arch: "x86_64".into(),
        os_name: "Test OS".into(),
        ..Default::default()
    };
    let (looping, config) = (shared.clone(), dir.join("config.toml"));
    std::thread::spawn(move || {
        crate::node::link::run_loop_at(cfg, id, facts, looping, stop, &config)
    });
    let talk = |what: u8| {
        let mut talk = shared.link.line.talk(&pin, talk::SESSIONS)?;
        talk.set_read_timeout(Some(Duration::from_secs(60)))
            .unwrap();
        talk.set_write_timeout(Some(Duration::from_secs(60)))
            .unwrap();
        talk.write_all(&[what]).ok().map(|()| talk)
    };
    // The digest of what the other end got, or why there is none.
    let push = |mb: usize| -> std::io::Result<String> {
        let mut talk = talk(b'P').ok_or(std::io::ErrorKind::NotConnected)?;
        for n in 0..mb * 16 {
            talk.write_all(&part(n))?;
        }
        talk.shutdown(Half::Write)?;
        let mut got = String::new();
        talk.read_to_string(&mut got)?;
        Ok(got)
    };
    let quiet = |secs: u64| -> std::io::Result<String> {
        let mut talk = talk(b'E').ok_or(std::io::ErrorKind::NotConnected)?;
        let mut back = [0];
        for wait in [secs, 0] {
            talk.write_all(b"q")?;
            talk.read_exact(&mut back)?;
            std::thread::sleep(Duration::from_secs(wait));
        }
        Ok("ok".into())
    };
    let told = |key: &str, r: std::io::Result<String>| match r {
        Ok(got) => say(key, &got),
        Err(e) => say(key, &format!("failed: {:?}", e.kind())),
    };
    std::thread::scope(|s| {
        s.spawn(|| {
            let mut last = String::new();
            let mut who = None;
            loop {
                let l = shared.link.status().unwrap_or_default();
                let way = match l.way.filter(|_| l.connected) {
                    Some(Way::Direct) => "direct",
                    Some(Way::Relay) => "relay",
                    Some(Way::Address) => "address",
                    _ => "none",
                };
                if last != way {
                    say("way", way);
                }
                last = way.into();
                // Checking its signatures is slow here; only a new one is.
                let list = Some(std::fs::read(dir.join(crate::who::FILE)).ok());
                if who != list {
                    who::say_node(dir);
                    who = list;
                }
                say("apps", &alone.say());
                if let Some(e) = l.error {
                    say("error", &e);
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        });
        for line in std::io::stdin().lines() {
            let line = line.unwrap();
            let (what, n) = line.split_once(' ').unwrap();
            if what == "allow" {
                let list = n.split_whitespace().map(String::from).collect::<Vec<_>>();
                let list = crate::core::allow::Allow::of(Some(&list));
                shared.settings.set_allow(list);
                continue;
            }
            if what == "takes_off" {
                ordered.left(n).unwrap();
            }
            if alone.told(what, n) || apps.told(&shared.front, what, n) {
                continue;
            }
            let n: u64 = n.parse().unwrap();
            match what {
                "push" => s.spawn(move || told("pushed", push(n as usize))),
                "quiet" => s.spawn(move || told("quiet", quiet(n))),
                other => panic!("{other}"),
            };
        }
        std::process::exit(0);
    });
}

fn part(n: usize) -> Vec<u8> {
    let mut part = vec![n as u8; 1 << 16];
    part[..8].copy_from_slice(&(n as u64).to_be_bytes());
    part
}
fn whole(mb: usize) -> String {
    let mut all = Sha256::new();
    (0..mb * 16).for_each(|n| all.update(part(n)));
    hex::encode(all.finalize())
}

/// Where the session host would be: says back what it got, or its digest.
fn sessions() -> SocketAddr {
    let door = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = door.local_addr().unwrap();
    std::thread::spawn(move || {
        for one in door.incoming() {
            let mut one = one.unwrap();
            std::thread::spawn(move || -> std::io::Result<()> {
                let mut what = [0];
                one.read_exact(&mut what)?;
                if what == *b"E" {
                    std::io::copy(&mut one.try_clone()?, &mut one)?;
                    return Ok(());
                }
                let mut all = Sha256::new();
                std::io::copy(&mut one, &mut all)?;
                one.write_all(hex::encode(all.finalize()).as_bytes())
            });
        }
    });
    at
}

// ---- the relay, and what is between it and everybody ----------------------

const PASS: usize = 0;
const DELAY: usize = 1;
const CHANGE: usize = 2;
const DROP: usize = 3;

struct World {
    url: String,
    /// What happens to the bytes on their way.
    mode: Arc<AtomicUsize>,
    /// How many bytes were changed or dropped.
    touched: Arc<AtomicUsize>,
    home: Identity,
    port: u16,
    dir: PathBuf,
    _runtime: tokio::runtime::Runtime,
    _relay: meet::Running,
}

impl World {
    fn new(name: &str) -> Self {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let door = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://localhost:{}", door.local_addr().unwrap().port());
        let home = Identity::generate();
        // Another test can take a free port before it is listened on.
        let (relay, running) = (0..20)
            .find_map(|_| {
                let relay = free();
                let config = serde_json::json!({
                    "listen": format!("127.0.0.1:{relay}"),
                    "url": url,
                    "homes": [home.public_key_hex()],
                });
                let config = serde_json::from_value(config).unwrap();
                Some((relay, runtime.block_on(meet::start(config)).ok()?))
            })
            .unwrap();
        let (mode, touched) = (Arc::<AtomicUsize>::default(), Arc::<AtomicUsize>::default());
        let (m, t) = (mode.clone(), touched.clone());
        std::thread::spawn(move || {
            for one in door.incoming() {
                let one = one.unwrap();
                let Ok(other) = TcpStream::connect(("127.0.0.1", relay)) else {
                    continue;
                };
                let back = (other.try_clone().unwrap(), one.try_clone().unwrap());
                for (from, to) in [(one, other), back] {
                    let (m, t) = (m.clone(), t.clone());
                    std::thread::spawn(move || between(from, to, &m, &t));
                }
            }
        });
        // Two tests may choose one name.
        static NEXT: AtomicU32 = AtomicU32::new(1);
        let (n, pid) = (NEXT.fetch_add(1, Ordering::Relaxed), std::process::id());
        // In memory where there is such a folder: a cut is a killed process,
        // and hundreds of them would keep the disk from the other tests.
        let memory = Some(PathBuf::from("/dev/shm")).filter(|m| m.is_dir());
        let all = memory.unwrap_or_else(std::env::temp_dir);
        let dir = all.join(format!("daedalus-line-{name}-{pid}-{n}"));
        std::fs::create_dir_all(&dir).unwrap();
        Self {
            url,
            mode,
            touched,
            home,
            port: free(),
            dir,
            _runtime: runtime,
            _relay: running,
        }
    }

    fn at(&self) -> String {
        format!("127.0.0.1:{}", self.port)
    }

    fn process(
        &self,
        role: &str,
        dir: &str,
        id: &Identity,
        at: &str,
        more: &[(&str, &str)],
    ) -> Side {
        let dir = self.dir.join(dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut command = Command::new(std::env::current_exe().unwrap());
        command
            .args(["--ignored", "--exact", "--nocapture"])
            .arg("controller::line::tests::as_a_process")
            .env(ROLE, role)
            .env(format!("{ROLE}_DIR"), &dir)
            .env(format!("{ROLE}_SEED"), hex::encode(*id.seed()))
            .env(format!("{ROLE}_AT"), at)
            .env(format!("{ROLE}_PIN"), format_fingerprint(&pin(&self.home)))
            .env(format!("{ROLE}_RELAY"), &self.url);
        for (name, value) in more {
            command.env(format!("{ROLE}_{name}"), value);
        }
        Side::start(command)
    }
    fn home(&self) -> Side {
        self.home_with(&[])
    }
    fn home_by_relay(&self) -> Side {
        self.home_with(&[("ONLY_RELAY", "1")])
    }
    fn home_with(&self, more: &[(&str, &str)]) -> Side {
        let home = self.process("home", "home", &self.home, &self.at(), more);
        home.wait("answers", "yes", 30);
        home
    }
    fn node(&self, dir: &str, id: &Identity, at: &str) -> Side {
        self.process("node", dir, id, at, &[])
    }
}
impl Drop for World {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn between(mut from: TcpStream, mut to: TcpStream, mode: &AtomicUsize, touched: &AtomicUsize) {
    let mut part = [0; 16 * 1024];
    while let Ok(n @ 1..) = from.read(&mut part) {
        match mode.load(Ordering::Relaxed) {
            DELAY => std::thread::sleep(Duration::from_millis(20)),
            CHANGE => {
                // Late in the part: what is carried, not the frame's head.
                part[n - 1] ^= 1;
                touched.fetch_add(1, Ordering::Relaxed);
            }
            DROP => {
                touched.fetch_add(n, Ordering::Relaxed);
                continue;
            }
            _ => {}
        }
        if to.write_all(&part[..n]).is_err() {
            break;
        }
    }
    let _ = from.shutdown(Half::Both);
    let _ = to.shutdown(Half::Both);
}

/// A process, and what it said last of everything.
struct Side {
    child: Child,
    tell: ChildStdin,
    said: Arc<Mutex<HashMap<String, Vec<String>>>>,
}
impl Side {
    fn start(mut command: Command) -> Self {
        let command = command.stdin(Stdio::piped()).stdout(Stdio::piped());
        let mut child = command.spawn().unwrap();
        let said = Arc::<Mutex<HashMap<String, Vec<String>>>>::default();
        let (out, saying) = (child.stdout.take().unwrap(), said.clone());
        std::thread::spawn(move || {
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                let Some((key, value)) = line.strip_prefix('@').and_then(|l| l.split_once(' '))
                else {
                    continue;
                };
                let mut all = saying.lock_ok();
                let all = all.entry(key.into()).or_default();
                if !["pushed", "put", "ordered"].contains(&key)
                    && all.last().is_some_and(|last| last == value)
                {
                    continue;
                }
                all.push(value.into());
            }
        });
        let tell = child.stdin.take().unwrap();
        Self { child, tell, said }
    }
    fn tell(&mut self, line: &str) {
        writeln!(self.tell, "{line}").unwrap();
    }
    fn all(&self, key: &str) -> Vec<String> {
        self.said.lock_ok().get(key).cloned().unwrap_or_default()
    }
    fn is(&self, key: &str, value: &str) -> bool {
        self.all(key).last().is_some_and(|last| last == value)
    }
    /// Waits until the last word on `key` is `value`; how long that took.
    #[track_caller]
    fn wait(&self, key: &str, value: &str, secs: u64) -> Duration {
        let started = Instant::now();
        while !self.is(key, value) {
            let all = self.all(key);
            assert!(
                started.elapsed() < Duration::from_secs(secs),
                "{key} is not {value} after {secs} s: {all:?} {:?}",
                self.all("error")
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        started.elapsed()
    }
    /// The next answer after the `before` first ones.
    fn answer(&self, key: &str, before: usize, secs: u64) -> String {
        let started = Instant::now();
        loop {
            if let Some(answer) = self.all(key).get(before) {
                return answer.clone();
            }
            assert!(started.elapsed() < Duration::from_secs(secs), "no {key}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    /// Gone at once, as with the power.
    fn kill(mut self) {
        self.child.kill().unwrap();
        self.child.wait().unwrap();
    }
}
impl Drop for Side {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn one() -> Identity {
    static NEXT: AtomicU32 = AtomicU32::new(1);
    let mut seed = [7; 32];
    seed[..4].copy_from_slice(&NEXT.fetch_add(1, Ordering::Relaxed).to_be_bytes());
    Identity::from_seed(seed)
}

// ---- computers and homes from before the line -----------------------------

fn shared() -> Arc<Shared> {
    Arc::new(Shared::new(
        crate::core::role::Role::plain(),
        Default::default(),
        Default::default(),
        Default::default(),
        Shutdown::new(),
    ))
}
/// One connection of `id`, as its loop makes it; `line`: with a line's file.
fn attempt(world: &World, id: &Identity, at: SocketAddr, line: bool) -> (Arc<Shared>, Shutdown) {
    use crate::node::link::{connect_once, hello_of, Cadence, Target};
    let (shared, stop) = (shared(), Shutdown::new());
    let dir = world.dir.join("attempt");
    std::fs::create_dir_all(&dir).unwrap();
    if line {
        shared.link.line.open(dir.clone(), id.clone());
        shared.link.who.open(&dir);
    }
    let target = Target {
        address: at.to_string(),
        found_via: crate::link::FoundVia::Config,
        pin: pin(&world.home),
    };
    let facts = crate::core::facts::Facts {
        os: "linux".into(),
        arch: "x86_64".into(),
        os_name: "Test OS".into(),
        ..Default::default()
    };
    let (id, linked, ends) = (id.clone(), shared.clone(), stop.clone());
    std::thread::spawn(move || {
        let hello = hello_of(&Config::default(), &id, &facts);
        let client = crate::link::tls::Client::new(&id).unwrap();
        let (config, cadence) = (dir.join("config.toml"), Cadence::default());
        connect_once(&target, &client, hello, &linked, &ends, &config, &cadence)
    });
    (shared, stop)
}
#[track_caller]
fn until(what: &str, secs: u64, f: impl Fn() -> bool) {
    let started = Instant::now();
    while !f() {
        assert!(
            started.elapsed() < Duration::from_secs(secs),
            "never {what}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// It never asks for the line: the home, which has one, serves it as before.
#[test]
fn an_agent_from_before_the_line_stays_linked_to_a_new_home() {
    let world = World::new("old-agent");
    let id = one();
    let mut home = world.home();
    home.tell(&format!("known {}", id.public_key_hex()));
    let new = one();
    home.tell(&format!(
        "known {} {}",
        id.public_key_hex(),
        new.public_key_hex()
    ));
    // Beside a new one, which is on its line.
    let node = world.node("node", &new, &world.at());
    node.wait("way", "direct", 20);
    let (old, stop) = attempt(&world, &id, world.at().parse().unwrap(), false);
    until("linked", 10, || old.link.linked());
    std::thread::sleep(Duration::from_secs(3));
    assert!(old.link.linked());
    assert_eq!(old.link.status().unwrap().way, Some(Way::Address));
    home.wait("linked", "2", 2);
    home.wait("lines", "1", 2);
    // And is said to hold no list.
    home.wait("without", "1", 2);
    stop.stop();
}

/// It answers `line` and `who` as every method it does not know.
#[test]
fn a_new_agent_stays_linked_to_a_home_from_before_the_line() {
    use crate::ipc::rpc::{ApiError, ErrorCode, Request, Response};
    use crate::link::tls::{server_config, Recv, Tls};
    use crate::link::wire::{ControllerId, Incoming, NodeState, Welcome, PROTO};
    let world = World::new("old-home");
    let id = one();
    let door = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = door.local_addr().unwrap();
    let config = server_config(&world.home).unwrap();
    let welcome = Welcome {
        proto: PROTO,
        node_id: id.node_id(),
        state: NodeState::Approved,
        controller: ControllerId::default(),
        policy: None,
        pairing: None,
        app_url: None,
        jobs: vec![],
    };
    let (asked, asking) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let (sock, _) = door.accept().unwrap();
        let mut tls = Tls::server(sock, config, Duration::from_secs(5)).unwrap();
        let mut welcome = Some(welcome);
        loop {
            let line = match tls.recv().unwrap() {
                Recv::Line(line) => line,
                Recv::Idle => continue,
                Recv::Closed => return,
            };
            let Ok(Incoming::Request(Request { id, m, .. })) = Incoming::parse(&line) else {
                continue;
            };
            let answer = match welcome.take() {
                Some(welcome) => Response::ok(id, &welcome),
                None => {
                    asked.send(m).unwrap();
                    Response::err(Some(id), ApiError::new(ErrorCode::UnknownMethod, "no"))
                }
            };
            tls.send(&serde_json::to_string(&answer).unwrap()).unwrap();
        }
    });
    let (new, stop) = attempt(&world, &id, at, true);
    let next = || asking.recv_timeout(Duration::from_secs(10)).unwrap();
    let mut first = [next(), next()];
    first.sort();
    assert_eq!(first, ["line", "who"]);
    std::thread::sleep(Duration::from_secs(3));
    assert!(new.link.linked());
    assert_eq!(new.link.status().unwrap().way, Some(Way::Address));
    // Asked once, not again and again.
    assert!(asking.try_recv().is_err());
    assert!(!new.link.line.knows(&pin(&world.home)));
    stop.stop();
}

// ---- what is said about the line ------------------------------------------

fn note(id: &Identity, number: u64, address: &str) -> String {
    let reach = Reach {
        kind: KIND.into(),
        address: address.into(),
        relays: vec![],
        direct: vec!["127.0.0.1:9".into()],
    };
    Address::sign(id, number, reach).unwrap()
}

#[test]
fn a_note_that_is_old_altered_or_somebody_elses_changes_nothing() {
    let (home, other) = (one(), one());
    let key = home.public_key().to_bytes();
    let dir = std::env::temp_dir().join(format!("daedalus-line-notes-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let line = crate::node::line::NodeLine::default();
    line.open(dir.clone(), one());
    let kept = || {
        let home = Kept::load(&dir.join(crate::node::line::FILE)).home;
        home.map(|home| (home.key.0, home.note))
    };
    let told = |note: &str| {
        line.told(
            &key,
            Told {
                note: Some(note.into()),
                ..Default::default()
            },
        )
    };
    let addresses: Vec<_> = (0..3).map(|_| one().public_key_hex()).collect();
    let (first, second) = (note(&home, 5, &addresses[0]), note(&home, 6, &addresses[1]));
    told(&first);
    assert_eq!(kept(), Some((key, first.clone())));
    told(&second);
    let good = Some((key, second.clone()));
    assert_eq!(kept(), good);
    // Said again by whoever kept the old one.
    told(&first);
    assert_eq!(kept(), good);
    // One character of it changed, anywhere.
    let newer = note(&home, 7, &addresses[2]);
    for at in 0..newer.len() {
        let mut altered = newer.clone().into_bytes();
        altered[at] ^= 1;
        if let Ok(altered) = String::from_utf8(altered) {
            told(&altered);
            assert_eq!(kept(), good, "{at}");
        }
    }
    // Signed by another key.
    told(&note(&other, 8, &addresses[2]));
    assert_eq!(kept(), good);
    told(&newer);
    assert_eq!(kept(), Some((key, newer)));
    // The home has a line no more.
    line.told(&key, Told::default());
    assert_eq!(kept(), None);
    line.close();
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The home gives a pass for the address its computer signed, and for no
/// other; it keeps the newest one.
#[test]
fn the_home_believes_only_its_computers_own_note() {
    let world = World::new("told");
    let (id, other) = (one(), one());
    let key = id.public_key().to_bytes();
    let registry = Arc::new(Registry::new(Arc::default(), Limits::default()));
    let open = HomeLine::open(Place {
        keys: Arc::new(Keys::fixed(&world.home).unwrap()),
        registry: Arc::downgrade(&registry),
        server: Server::at(&world.url),
        dir: world.dir.clone(),
        port: Some(0),
        visits: Arc::new(Visits::new(
            &world.dir,
            crate::controller::visits::moved(vec![]),
        )),
    });
    let open = open.unwrap();
    until("on", 10, || open.0.now.lock_ok().on.is_some());
    let ask = |note: &str| {
        let note = Some(note.to_string());
        open.0.tell(&key, &Ask { note })
    };
    let addresses: Vec<_> = (0..2).map(|_| one().public_key_hex()).collect();
    let (old, new) = (note(&id, 1, &addresses[0]), note(&id, 2, &addresses[1]));
    let told = ask(&new).unwrap();
    assert_eq!(told.relay.as_deref(), Some(world.url.as_str()));
    let theirs = Address::open(&told.note.unwrap(), &world.home.public_key().to_bytes());
    assert_eq!(theirs.unwrap().reach.kind, KIND);
    assert!(told.pass.is_some());
    ask(&old).unwrap();
    assert_eq!(open.0.note(&key).unwrap().reach.address, addresses[1]);
    assert!(ask(&note(&other, 3, &addresses[0])).is_err());
    assert_eq!(open.0.note(&key).unwrap().reach.address, addresses[1]);
    // Before the computer has a line it asks without a note: no pass yet.
    let told = open.0.tell(&key, &Ask::default()).unwrap();
    assert!(told.note.is_some() && told.pass.is_none());
}

/// Up for longer than a pass runs: a relay that turns an end away for its old
/// one lets it in with the new one, the home's and a computer's alike.
#[test]
fn a_pass_that_ended_is_followed_by_the_new_one() {
    let world = World::new("pass");
    let home = HomeLine {
        place: Place {
            keys: Arc::new(Keys::fixed(&world.home).unwrap()),
            registry: Weak::new(),
            server: Server::at(&world.url),
            dir: world.dir.clone(),
            port: Some(0),
            visits: Arc::new(Visits::new(
                &world.dir,
                crate::controller::visits::moved(vec![]),
            )),
        },
        now: Mutex::default(),
        stop: Shutdown::new(),
    };
    let home = Arc::new(home);
    let pass = |address: &str, at: i64| {
        let line = For::Line(address.into());
        Pass::sign(&world.home, &home.place.server.name, line, at).unwrap()
    };
    // One that ended a week ago still lets it knock (`pass::AWAY`).
    let ended = unix() - LINE_LIFE - daedalus_core::meeting::pass::AWAY - PASS_FRESH;
    let kept = Kept::load(&world.dir.join("none"));
    let line = home.start(&kept, world.home.clone()).unwrap();
    line.set_relay(&Relay {
        url: world.url.clone(),
        pass: Some(pass(&line.address(), ended)),
    })
    .unwrap();
    until("the home is turned away", 20, || line.refused());
    until("the home is at the relay", 30, || {
        home.keep_up(&kept).unwrap();
        let line = home.now.lock_ok().on.as_ref().unwrap().line.clone();
        line.online(Duration::from_secs(1))
    });

    // A computer that knows the home by its relay alone.
    let key = world.home.public_key().to_bytes();
    let mut reach = home.now.lock_ok().on.as_ref().unwrap().line.reach();
    reach.direct.clear();
    let told = |pass: Option<String>| Told {
        note: Some(Address::sign(&world.home, 1, reach.clone()).unwrap()),
        relay: Some(world.url.clone()),
        pass,
    };
    let node = crate::node::line::NodeLine::default();
    node.open(world.dir.join("node"), one());
    std::fs::create_dir_all(world.dir.join("node")).unwrap();
    node.told(&key, told(None));
    assert!(node.link(&digest(&key)).is_none(), "called without a pass");
    let line = node.running().unwrap();
    let mine = line.address();
    node.told(&key, told(Some(pass(&mine, ended))));
    until("the computer is turned away", 20, || line.refused());
    node.told(&key, told(Some(pass(&mine, unix()))));
    // Nobody answers it here, the home knows no computer: what counts is that
    // the call was made with the new pass.
    assert!(node.link(&digest(&key)).is_none());
    let line = node.running().unwrap();
    assert!(line.online(Duration::from_secs(10)) && !line.old_pass());
    node.close();
    home.off();
}

// ---- what must hold -------------------------------------------------------

#[test]
fn the_link_moves_to_the_line_and_comes_back_after_either_end() {
    let world = World::new("restart");
    let id = one();
    let mut home = world.home();
    home.tell(&format!("known {}", id.public_key_hex()));
    let node = world.node("node", &id, &world.at());
    node.wait("way", "direct", 20);
    // Joined over the network, then went on over the line.
    assert!(node.all("way").contains(&"address".into()));
    home.wait("lines", "1", 2);
    home.wait("linked", "1", 2);

    // The home, as with the power: seen gone, and back by itself.
    home.kill();
    let gone = node.wait("way", "none", 14);
    let home = world.home();
    let back = node.wait("way", "direct", 40);
    println!("the home gone after {gone:?}, back {back:?} after its start");

    // The computer: the home sees it go within seconds.
    home.wait("linked", "1", 5);
    node.kill();
    let gone = home.wait("linked", "0", 14);
    println!("a computer gone after {gone:?}");
    // It comes back where the way of before leads nowhere: by the line, first.
    let node = world.node("node", &id, NOWHERE);
    let back = node.wait("way", "direct", 15);
    assert!(!node.all("way").contains(&"address".into()));
    println!("a computer back after {back:?}, by the line alone");
}

#[test]
fn only_a_computer_of_the_home_has_a_line_and_only_while_it_is_one() {
    let world = World::new("removed");
    let (id, stranger) = (one(), one());
    let mut home = world.home();
    home.tell(&format!("known {}", id.public_key_hex()));
    let node = world.node("node", &id, &world.at());
    node.wait("way", "direct", 20);

    // A stranger that learned how the home is called.
    let known = std::fs::read(world.dir.join("node").join(crate::node::line::FILE)).unwrap();
    let mut known: serde_json::Value = serde_json::from_slice(&known).unwrap();
    known["address_key"] = hex::encode(*Identity::generate().seed()).into();
    let theirs = world.dir.join("stranger");
    std::fs::create_dir_all(&theirs).unwrap();
    std::fs::write(theirs.join(crate::node::line::FILE), known.to_string()).unwrap();
    let evil = world.node("stranger", &stranger, NOWHERE);
    std::thread::sleep(Duration::from_secs(4));
    assert_eq!(evil.all("way"), ["none"]);
    assert!(home.is("lines", "1"));

    // Removed while its line is open.
    home.tell("known ");
    let lost = node.wait("way", "none", 5);
    let gone = home.wait("lines", "0", 5);
    println!("a removed computer lost its link after {lost:?}, its line {gone:?} later");
    assert!(lost + gone < Duration::from_secs(3));
    // And gets no other one, whatever it tries.
    std::thread::sleep(Duration::from_secs(8));
    let ways = node.all("way");
    let after = ways.iter().rposition(|way| way == "direct").unwrap();
    assert!(!ways[after + 1..].contains(&"direct".into()), "{ways:?}");
    assert!(home.is("lines", "0"));
}

#[test]
fn a_relay_that_delays_changes_or_drops_is_no_more_than_a_bad_network() {
    let world = World::new("relay");
    let id = one();
    let mut home = world.home_by_relay();
    home.tell(&format!("known {}", id.public_key_hex()));
    home.tell(&format!("sessions {}", sessions()));
    let mut node = world.node("node", &id, &world.at());
    let to = |mode| world.mode.store(mode, Ordering::Relaxed);
    println!("at the relay after {:?}", node.wait("way", "relay", 30));

    to(DELAY);
    node.tell("push 2");
    assert_eq!(node.answer("pushed", 0, 60), whole(2));

    // What arrives is what was sent, or nothing does.
    to(CHANGE);
    node.tell("push 2");
    std::thread::sleep(Duration::from_secs(5));
    assert!(world.touched.swap(0, Ordering::Relaxed) > 0);
    to(PASS);
    let got = node.answer("pushed", 1, 70);
    println!("while changed: {got}");
    assert!(got == whole(2) || got.starts_with("failed"), "{got}");
    node.wait("way", "relay", 60);

    // Nothing arrives, and nobody says so: the way of before takes over.
    to(DROP);
    let fell = node.wait("way", "address", 40);
    assert!(world.touched.load(Ordering::Relaxed) > 0);
    to(PASS);
    let back = node.wait("way", "relay", 90);
    println!("the way of before after {fell:?}, the relay again after {back:?}");
    node.tell("push 2");
    assert_eq!(node.answer("pushed", 2, 60), whole(2));
}

#[test]
fn a_large_upload_and_a_long_silence_share_the_line() {
    let world = World::new("both");
    let id = one();
    let mut home = world.home();
    home.tell(&format!("known {}", id.public_key_hex()));
    home.tell(&format!("sessions {}", sessions()));
    let mut node = world.node("node", &id, &world.at());
    node.wait("way", "direct", 20);
    let ways = node.all("way").len();
    // Longer than the line's own patience.
    node.tell("quiet 20");
    let started = Instant::now();
    node.tell("push 64");
    assert_eq!(node.answer("pushed", 0, 60), whole(64));
    println!("64 MB in {:?}", started.elapsed());
    assert_eq!(node.answer("quiet", 0, 40), "ok");
    assert_eq!(node.all("way").len(), ways, "the link was lost meanwhile");
    home.wait("linked", "1", 1);
}
