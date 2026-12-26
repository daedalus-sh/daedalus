//! The front against real connections: an app of a few pages, the strangers
//! who knock at it from every side, and what has to pass through whole.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::mpsc;
use std::time::Instant;

use super::http::Body;
use super::*;

mod carrying;
mod strangers;

pub const ME: Peer = Peer::Uid(1000);

/// An app with a page for each thing a test asks.
pub struct TestApp {
    pub at: SocketAddr,
    /// Each request's first line, as the app saw it.
    pub asked: mpsc::Receiver<String>,
    /// Told when a visitor to `/forever` or `/events` is gone.
    pub gone: mpsc::Receiver<()>,
    #[cfg_attr(not(all(feature = "controller", not(windows))), expect(dead_code))]
    socks: Arc<Mutex<Vec<TcpStream>>>,
}

#[cfg(all(feature = "controller", not(windows)))]
impl TestApp {
    /// Every connection to it ends, as when its container stops.
    pub fn stop(&self) {
        for sock in self.socks.lock_ok().drain(..) {
            let _ = sock.shutdown(Shutdown::Both);
        }
    }
}

pub fn app(name: &'static str) -> TestApp {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = listener.local_addr().unwrap();
    let (saw, asked) = mpsc::channel();
    let (left, gone) = mpsc::channel();
    let socks = Arc::<Mutex<Vec<TcpStream>>>::default();
    let open = socks.clone();
    std::thread::spawn(move || {
        for sock in listener.incoming().flatten() {
            open.lock_ok().extend(sock.try_clone());
            let (saw, left) = (saw.clone(), left.clone());
            let end = sock.try_clone().unwrap();
            std::thread::spawn(move || {
                page(name, sock, &saw, &left);
                let _ = Sock::Tcp(end).shutdown(Shutdown::Both);
            });
        }
    });
    TestApp {
        at,
        asked,
        gone,
        socks,
    }
}

fn page(name: &str, sock: TcpStream, saw: &mpsc::Sender<String>, left: &mpsc::Sender<()>) {
    let mut to = sock.try_clone().unwrap();
    let mut from = Reader::new(Sock::Tcp(sock));
    let Ok(Some(head)) = from.head(Some(Duration::from_secs(5))) else {
        return;
    };
    let _ = saw.send(head.first.join(" "));
    let body = head.request().unwrap();
    let mut say = |head: &str, text: &str| {
        let n = text.len();
        write!(to, "HTTP/1.1 {head}\r\nContent-Length: {n}\r\n\r\n{text}")
    };
    let _ = match head.first[1].as_str() {
        "/echo" => {
            let mut all = String::new();
            for (n, v) in &head.headers {
                all += &format!("{n}: {}\n", String::from_utf8_lossy(v));
            }
            say("200 OK", &all)
        }
        "/cookie" => say(
            "200 OK\r\nSet-Cookie: a=1; Domain=localhost; Path=/\r\nSet-Cookie: b=2",
            "",
        ),
        "/range" => {
            let asked = head.one("range").unwrap_or_default().to_string();
            say(
                "206 Partial Content\r\nContent-Range: bytes 2-4/9",
                &format!("{asked}!"),
            )
        }
        "/upload" => {
            let (mut here, there) = pair();
            let count = std::thread::spawn(move || {
                let (mut all, mut buf) = (0u64, vec![0; 1 << 16]);
                while let Ok(n @ 1..) = here.read(&mut buf) {
                    all += n as u64;
                }
                all
            });
            let whole = from.body(body, &mut Sock::Tcp(there)).is_ok();
            let n = count.join().unwrap();
            if !whole {
                let _ = left.send(());
                return;
            }
            say("200 OK", &n.to_string())
        }
        "/ws" => {
            let _ = say(
                "101 Switching Protocols\r\nConnection: Upgrade\r\nUpgrade: websocket",
                "",
            );
            from.body(Body::ToTheEnd, &mut Sock::Tcp(to))
        }
        "/events" => {
            let _ = write!(
                to,
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n"
            );
            for i in 0.. {
                if write!(to, "data: {i}\n\n").is_err() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            let _ = left.send(());
            return;
        }
        "/late" => {
            std::thread::sleep(Duration::from_millis(300));
            say("200 OK", "late")
        }
        _ => say("200 OK\r\nContent-Type: text/html", name),
    };
}

/// Two ends of one connection.
pub fn pair() -> (TcpStream, TcpStream) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let a = TcpStream::connect(l.local_addr().unwrap()).unwrap();
    (l.accept().unwrap().0, a)
}

pub fn installed(id: &str, at: &TestApp) -> App {
    App {
        id: id.into(),
        name: format!("The {id}"),
        who: Who::Devices,
        network: false,
        at: at.at.to_string(),
        not: None,
    }
}

pub fn to_app(at: &str) -> io::Result<Sock> {
    TcpStream::connect(at).map(Sock::Tcp)
}

/// A front whose visitors are all `caller`.
pub fn front(caller: Option<Peer>, apps: Vec<App>) -> Arc<Front> {
    let front = Front::new(Ways {
        caller: Box::new(move |_, _| caller.clone()),
        allowed: Box::new(|| Allowed { peers: vec![ME] }),
        app: Box::new(to_app),
        away: Box::new(|a| Err(Why::NoHome(a.name.clone()))),
        computer: "desk".into(),
    });
    front.here(apps);
    Arc::new(front)
}

#[cfg(all(feature = "controller", not(windows)))]
/// The front of a computer in a home: its apps are test apps, its visitors
/// itself, and the other computers' apps are reached for real.
pub fn in_a_home(link: &Arc<LinkHub>) -> Arc<Front> {
    let link = link.clone();
    Arc::new(Front::new(Ways {
        caller: Box::new(|_, _| Some(ME)),
        allowed: Box::new(|| Allowed { peers: vec![ME] }),
        app: Box::new(to_app),
        away: Box::new(move |app| away::open(&link.line, app)),
        computer: "desk".into(),
    }))
}

/// It listens, on a port of its own.
pub fn listening(front: &Arc<Front>) -> (run::Doors, u16) {
    let free = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = free.local_addr().unwrap().port();
    drop(free);
    let mut doors = run::Doors::at(front.clone(), port);
    doors.look();
    assert_eq!(front.report().problem, None);
    (doors, port)
}

/// What came back: the number, the head and the body.
#[derive(Debug)]
pub struct Got {
    pub number: u16,
    pub head: String,
    pub body: String,
}

pub fn read(sock: TcpStream) -> Got {
    sock.set_read_timeout(Some(Duration::from_secs(20)))
        .unwrap();
    let mut from = BufReader::new(sock);
    let mut head = String::new();
    while !head.ends_with("\r\n\r\n") {
        assert!(
            from.read_line(&mut head).unwrap() > 0,
            "cut in the head: {head}"
        );
    }
    let mut body = String::new();
    from.read_to_string(&mut body).unwrap();
    let number = head.split(' ').nth(1).unwrap().parse().unwrap();
    Got { number, head, body }
}

/// Sends `text` as it is.
pub fn raw(port: u16, text: &str) -> Got {
    let mut to = TcpStream::connect(("127.0.0.1", port)).unwrap();
    to.write_all(text.as_bytes()).unwrap();
    read(to)
}

/// A GET of `path` at `name.localhost`, with more headers.
pub fn get(port: u16, name: &str, path: &str, more: &str) -> Got {
    raw(
        port,
        &format!("GET {path} HTTP/1.1\r\nHost: {name}.localhost:{port}\r\n{more}\r\n"),
    )
}

/// The home says an app's address as every other computer finds it: its own
/// name while only one has it, else with the computer in it.
#[test]
fn an_address_leads_to_the_app_it_stands_beside() {
    let there = |id: &str, computer: &str| Elsewhere {
        id: id.into(),
        name: id.into(),
        computer: computer.into(),
        computer_name: format!("The {computer}"),
    };
    let all = [
        there("photos", "desk"),
        there("photos", "attic"),
        there("notes", "desk"),
    ];
    let opens = |id: &str, computer: Option<&str>| Opens {
        id: id.into(),
        name: id.into(),
        computer: computer.map(Into::into),
        address: Some(format!("http://{id}.localhost:8480")),
        network: None,
        network_address: None,
    };
    let mut report = FrontReport {
        apps: vec![
            opens("photos", None),
            opens("notes", None),
            opens("notes", Some("attic")),
        ],
        problem: None,
        home: None,
        models: None,
    };
    addresses(&all, "desk", &mut report);
    let said: Vec<_> = report
        .apps
        .iter()
        .filter_map(|a| a.address.as_deref())
        .collect();
    assert_eq!(
        said,
        [
            "http://photos--the-desk.localhost",
            "http://notes.localhost",
            "http://notes.localhost:8480"
        ]
    );
}
