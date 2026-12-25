//! What passes: streams, uploads, WebSockets, and visitors who leave.

use super::carry::Beat;
use super::*;

fn one(id: &str) -> (TestApp, Arc<Front>, run::Doors, u16) {
    let a = app("photos");
    let f = front(Some(ME), vec![installed(id, &a)]);
    let (doors, port) = listening(&f);
    (a, f, doors, port)
}

/// This process' memory, in MB.
#[cfg(target_os = "linux")]
fn memory() -> u64 {
    let text = std::fs::read_to_string("/proc/self/statm").unwrap();
    text.split(' ').nth(1).unwrap().parse::<u64>().unwrap() * 4 / 1024
}

#[test]
fn a_page_a_range_and_what_the_app_is_told() {
    let (_app, _f, _doors, port) = one("photos");
    let got = get(port, "photos", "/range", "Range: bytes=2-4\r\n");
    assert_eq!((got.number, got.body.as_str()), (206, "bytes=2-4!"));
    assert!(got.head.contains("Content-Range: bytes 2-4/9"));
    let said = get(
        port,
        "photos",
        "/echo",
        "X-Forwarded-For: 8.8.8.8\r\nForwarded: for=x\r\nX-Real-IP: 8.8.8.8\r\n\
         Connection: x-secret, host\r\nX-Secret: 1\r\nCookie: a=1\r\n",
    )
    .body;
    assert!(said.contains("X-Forwarded-For: 127.0.0.1\n"), "{said}");
    assert!(said.contains(&format!("Host: photos.localhost:{port}\n")));
    assert!(said.contains("Cookie: a=1\n"));
    for no in ["8.8.8.8", "for=x", "X-Secret"] {
        assert!(!said.contains(no), "{no} in {said}");
    }
    // HEAD has a length and no body, and nobody waits for one.
    let head = format!("HEAD / HTTP/1.1\r\nHost: photos.localhost:{port}\r\n\r\n");
    let got = raw(port, &head);
    assert_eq!((got.number, got.body.as_str()), (200, ""));
}

#[test]
fn no_app_has_another_s_cookies() {
    let (_app, _f, _doors, port) = one("photos");
    // A cookie for every name under localhost would be read by them all.
    let head = get(port, "photos", "/cookie", "").head;
    assert!(head.contains("Set-Cookie: a=1; Path=/\r\n"), "{head}");
    assert!(head.contains("Set-Cookie: b=2\r\n"));
    // On the home network they share one name, and are told apart by a mark.
    assert_eq!(
        carry::cookie(b"a=1; domain=x", Some("photos~")),
        b"photos~a=1"
    );
    let all = b"notes~a=2; photos~a=1; b=3; photos~c=4";
    assert_eq!(carry::marked(all, "photos~"), b"a=1; c=4");
}

#[test]
fn a_large_upload_passes_and_is_never_held() {
    let (_app, _f, _doors, port) = one("photos");
    const SIZE: u64 = 3 << 30;
    let mut to = TcpStream::connect(("127.0.0.1", port)).unwrap();
    write!(
        to,
        "POST /upload HTTP/1.1\r\nHost: photos.localhost:{port}\r\nContent-Length: {SIZE}\r\n\r\n"
    )
    .unwrap();
    #[cfg(target_os = "linux")]
    let (before, mut most) = (memory(), 0);
    let part = vec![7u8; 1 << 20];
    for i in 0..SIZE >> 20 {
        to.write_all(&part).unwrap();
        #[cfg(target_os = "linux")]
        if i % 256 == 0 {
            most = most.max(memory());
        }
        #[cfg(not(target_os = "linux"))]
        let _ = i;
    }
    assert_eq!(read(to).body, SIZE.to_string());
    // Other tests use memory in this process meanwhile; one that was held is
    // three times this.
    #[cfg(target_os = "linux")]
    assert!(most < before + 1024, "{before} MB, then {most} MB");
}

/// An app that goes in the middle of an upload, while everything on the way
/// is full: each visitor hears of it, and none waits for a word that the
/// system never sends.
#[test]
fn an_upload_whose_app_goes_ends_at_once() {
    const VISITORS: usize = 24;
    let door = TcpListener::bind("127.0.0.1:0").unwrap();
    let app = App {
        id: "photos".into(),
        name: "Photos".into(),
        who: Who::Devices,
        network: false,
        at: door.local_addr().unwrap().to_string(),
        not: None,
    };
    let f = front(Some(ME), vec![app]);
    let (_doors, port) = listening(&f);
    let full = Duration::from_secs(1);
    let all: Vec<_> = (0..VISITORS)
        .map(|_| {
            std::thread::spawn(move || {
                let mut to = TcpStream::connect(("127.0.0.1", port)).unwrap();
                to.set_write_timeout(Some(Duration::from_secs(10))).unwrap();
                let size = 1u64 << 40;
                let head = format!("Host: photos.localhost:{port}\r\nContent-Length: {size}");
                write!(to, "POST /upload HTTP/1.1\r\n{head}\r\n\r\n").unwrap();
                let (part, started) = (vec![7; 1 << 20], Instant::now());
                while to.write_all(&part).is_ok() {}
                started.elapsed()
            })
        })
        .collect();
    // It takes them all, reads nothing, and is gone.
    let open: Vec<_> = (0..VISITORS).map(|_| door.accept().unwrap()).collect();
    std::thread::sleep(full);
    drop((open, door));
    for one in all {
        let took = one.join().unwrap();
        assert!(took < full + Duration::from_secs(5), "{took:?}");
    }
}

/// The rare one of these: the last of what was sent is read as the visit
/// ends, so nothing unread is left to make the system cut the connection.
#[test]
fn whoever_still_sends_hears_the_end_even_when_all_was_read() {
    let door = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut to = TcpStream::connect(door.local_addr().unwrap()).unwrap();
    let here = Sock::Tcp(door.accept().unwrap().0);
    to.set_write_timeout(Some(Duration::from_secs(10))).unwrap();
    let sends = std::thread::spawn(move || while to.write_all(&[7; 1 << 16]).is_ok() {});
    std::thread::sleep(Duration::from_millis(500));
    let mut visitor = Reader::new(here.try_clone().unwrap());
    let beat = Beat::new();
    visitor.beat(&beat);
    beat.end();
    here.shutdown(Shutdown::Both).unwrap();
    let mut all = here;
    while matches!(all.read(&mut [0; 1 << 16]), Ok(1..)) {}
    visitor.drain(false);
    let begun = Instant::now();
    drop((visitor, all));
    sends.join().unwrap();
    assert!(begun.elapsed() < Duration::from_secs(5));
}

#[test]
fn an_upload_in_parts_passes_and_half_of_one_is_not_whole() {
    let (app, _f, _doors, port) = one("photos");
    let head = format!(
        "POST /upload HTTP/1.1\r\nHost: photos.localhost:{port}\r\nTransfer-Encoding: chunked\r\n\r\n"
    );
    let got = raw(
        port,
        &format!("{head}5;x=y\r\nhello\r\n3\r\nyou\r\n0\r\nT: 1\r\n\r\n"),
    );
    // Its parts as they were, without the extension and the trailer.
    let whole = "5\r\nhello\r\n3\r\nyou\r\n0\r\n\r\n".len();
    assert_eq!((got.number, got.body), (200, whole.to_string()));
    let mut to = TcpStream::connect(("127.0.0.1", port)).unwrap();
    to.write_all(format!("{head}5\r\nhel").as_bytes()).unwrap();
    drop(to);
    app.gone.recv_timeout(Duration::from_secs(5)).unwrap();
}

#[test]
fn a_websocket_goes_both_ways_and_ends() {
    let (_app, _f, _doors, port) = one("photos");
    let mut to = TcpStream::connect(("127.0.0.1", port)).unwrap();
    write!(
        to,
        "GET /ws HTTP/1.1\r\nHost: photos.localhost:{port}\r\nOrigin: http://photos.localhost:{port}\r\n\
         Connection: keep-alive, Upgrade\r\nUpgrade: websocket\r\n\r\nearly"
    )
    .unwrap();
    to.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let mut from = BufReader::new(to.try_clone().unwrap());
    let mut head = String::new();
    while !head.ends_with("\r\n\r\n") {
        from.read_line(&mut head).unwrap();
    }
    assert!(head.starts_with("HTTP/1.1 101 "), "{head}");
    assert!(head.contains("Upgrade: websocket\r\n"));
    let mut said = [0; 5];
    from.read_exact(&mut said).unwrap();
    assert_eq!(&said, b"early");
    for word in [b"hello", b"again"] {
        to.write_all(word).unwrap();
        from.read_exact(&mut said).unwrap();
        assert_eq!(&said, word);
    }
    to.shutdown(Shutdown::Write).unwrap();
    assert_eq!(from.read(&mut said).unwrap(), 0);
}

#[test]
fn events_come_as_they_happen_and_a_visitor_who_leaves_ends_them() {
    let (app, f, _doors, port) = one("photos");
    let mut to = TcpStream::connect(("127.0.0.1", port)).unwrap();
    write!(
        to,
        "GET /events HTTP/1.1\r\nHost: photos.localhost:{port}\r\n\r\n"
    )
    .unwrap();
    to.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let mut from = BufReader::new(to);
    let mut line = String::new();
    while line != "data: 2\n" {
        line.clear();
        from.read_line(&mut line).unwrap();
    }
    drop(from);
    app.gone.recv_timeout(Duration::from_secs(5)).unwrap();
    // Nothing of the visit is left, or its place would be gone for good.
    let until = Instant::now() + Duration::from_secs(5);
    while f.open.load(Ordering::Acquire) > 0 || !f.now.lock_ok().visits.is_empty() {
        assert!(Instant::now() < until, "a visit stays");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn an_app_that_is_off_says_why_at_once() {
    let (app, f, _doors, port) = one("photos");
    let person = "Accept: text/html\r\n";
    let off = |why: Option<&str>| {
        let mut a = installed("photos", &app);
        a.not = why.map(String::from);
        f.here(vec![a]);
    };
    off(Some("Its folder is on a disk that is not here."));
    let begun = Instant::now();
    let page = get(port, "photos", "/", person);
    assert!(begun.elapsed() < Duration::from_secs(1));
    assert_eq!(page.number, 503);
    assert!(page.body.contains("The photos is not running"));
    assert!(page
        .body
        .contains("Its folder is on a disk that is not here."));
    // A program gets the number and a line.
    let plain = get(port, "photos", "/", "");
    assert_eq!(plain.number, 503);
    assert!(plain.head.contains("text/plain") && !plain.body.contains('<'));
    off(None);
    assert_eq!(get(port, "photos", "/", person).body, "photos");

    // It runs, and nobody answers inside it.
    let mut silent = installed("photos", &app);
    silent.at = "127.0.0.1:1".into();
    f.here(vec![silent]);
    let page = get(port, "photos", "/", person);
    assert!(page.number == 503 && page.body.contains("does not answer"));
    // Removed, while its page is open.
    f.here(vec![installed("notes", &app)]);
    let page = get(port, "photos", "/", person);
    assert!(page.number == 404 && page.body.contains("no app called photos"));
}

#[test]
fn a_page_says_a_name_and_never_runs_it() {
    let (_app, _f, _doors, port) = one("photos");
    let page = get(port, "<img src=x>", "/", "Accept: text/html\r\n");
    assert_eq!(page.number, 404);
    assert!(!page.body.contains("<img"), "{}", page.body);
}

#[test]
fn doors_open_with_the_first_app_and_close_with_the_last() {
    let photos = app("photos");
    let f = front(Some(ME), vec![]);
    let taken = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = taken.local_addr().unwrap().port();
    let mut doors = run::Doors::at(f.clone(), port);
    doors.look();
    assert!(doors.open_at().is_empty(), "no app, and something listens");

    // Another program has the port: a port of its own, and it is said.
    f.here(vec![installed("photos", &photos)]);
    doors.look();
    let r = f.report();
    let said = r.problem.unwrap();
    assert!(said.contains(&format!("uses port {port}")), "{said}");
    let instead = r.apps[0].address.clone().unwrap();
    let at: u16 = instead.rsplit(':').next().unwrap().parse().unwrap();
    assert_ne!(at, port);
    assert_eq!(get(at, "photos", "/", "").body, "photos");

    // It is free again: the front moves, and open pages go on.
    drop(taken);
    for _ in 0..6 {
        doors.look();
    }
    let r = f.report();
    assert_eq!(r.problem, None);
    let now = format!("http://photos.localhost:{port}");
    assert_eq!(r.apps[0].address.as_deref(), Some(now.as_str()));
    assert_eq!(get(port, "photos", "/", "").body, "photos");
    assert_eq!(get(at, "photos", "/", "").body, "photos");

    f.here(vec![]);
    doors.look();
    assert!(doors.open_at().is_empty());
    assert!(TcpStream::connect(("127.0.0.1", port)).is_err());
}

#[test]
fn the_home_network_is_a_switch_of_each_app() {
    let photos = app("photos");
    let f = front(
        None,
        vec![installed("photos", &photos), installed("notes", &photos)],
    );
    let file = std::env::temp_dir().join(format!("daedalus-front-{}.json", std::process::id()));
    f.open(file.clone());
    let (mut doors, _) = listening(&f);
    f.set_network("photos", true).unwrap();
    assert!(f.set_network("nothing", true).is_err());
    doors.look();
    let on = |f: &Front| {
        f.report()
            .apps
            .iter()
            .map(|a| a.network)
            .collect::<Vec<_>>()
    };
    assert_eq!(on(&f), [Some(true), Some(false)]);
    let port = f.now.lock_ok().kept.network["photos"].port;
    // By its number or the computer's own name, and by no other name.
    let ask = |host: &str| {
        raw(
            port,
            &format!("GET /cookie HTTP/1.1\r\nHost: {host}:{port}\r\n\r\n"),
        )
    };
    let got = ask("192.0.2.1");
    assert!(
        got.head.contains("Set-Cookie: photos~a=1; Path=/\r\n"),
        "{}",
        got.head
    );
    assert_eq!(ask("desk.local").number, 200);
    assert_eq!(ask("evil.example").number, 404);

    // Kept over a restart, and off closes the port.
    let again = front(None, vec![installed("photos", &photos)]);
    again.open(file.clone());
    assert_eq!(on(&again), [Some(true)]);
    f.set_network("photos", false).unwrap();
    doors.look();
    assert!(TcpStream::connect(("127.0.0.1", port)).is_err());
    std::fs::remove_file(file).unwrap();
}

#[test]
fn two_apps_of_one_name_have_an_address_each() {
    let photos = app("photos");
    let there = |computer: &str, name: &str| Elsewhere {
        id: "photos".into(),
        name: "Photos".into(),
        computer: computer.into(),
        computer_name: name.into(),
    };
    let f = front(Some(ME), vec![]);
    f.there(vec![there("k1", "Ana's Mac"), there("k2", "Attic")]);
    let (_doors, port) = listening(&f);
    let which = get(port, "photos", "/", "Accept: text/html\r\n");
    assert_eq!(which.number, 300);
    for has in [
        "photos--ana-s-mac.localhost",
        "photos--attic.localhost",
        "Attic",
    ] {
        assert!(which.body.contains(has), "{has} in {}", which.body);
    }
    // One of this computer's own keeps the short name.
    f.here(vec![installed("photos", &photos)]);
    assert_eq!(get(port, "photos", "/", "").body, "photos");
    let addresses: Vec<_> = f
        .report()
        .apps
        .into_iter()
        .map(|a| a.address.unwrap())
        .collect();
    let at = |name: &str| format!("http://{name}.localhost:{port}");
    assert_eq!(
        addresses,
        ["photos", "photos--ana-s-mac", "photos--attic"].map(at)
    );
    // Two computers of one name.
    f.there(vec![there("k1", "Mac"), there("k2", "Mac")]);
    assert_eq!(f.report().apps[1].address, Some(at("photos--mac-k1")));
}
