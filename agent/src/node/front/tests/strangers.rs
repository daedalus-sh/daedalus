//! Whoever is not the person, from every side: each gets no, and the app
//! never hears of them.

use super::*;

const BROWSER: &str = "User-Agent: Mozilla/5.0\r\n";

/// Nobody got through to the app.
fn unasked(app: &TestApp) {
    let said = app.asked.recv_timeout(Duration::from_millis(100));
    assert!(said.is_err(), "the app was asked: {said:?}");
}

#[test]
fn from_the_home_network_nothing_answers() {
    let photos = app("photos");
    let f = front(Some(ME), vec![installed("photos", &photos)]);
    let (doors, port) = listening(&f);
    assert!(!doors.open_at().is_empty());
    for at in doors.open_at() {
        assert!(at.ip().is_loopback(), "it listens at {at}");
    }
    // At this computer's own address on its network, where it has one.
    let out = std::net::UdpSocket::bind("0.0.0.0:0").unwrap();
    if out.connect("192.0.2.1:9").is_ok() {
        let ip = out.local_addr().unwrap().ip();
        assert!(
            TcpStream::connect((ip, port)).is_err(),
            "{ip}:{port} answers"
        );
    }
    // And a connection that says it is from there is not let in.
    let (visitor, there) = pair();
    let came = Came::Network("192.0.2.7".parse().unwrap(), "photos".into());
    let served = f.clone();
    let serving = std::thread::spawn(move || served.serve(Sock::Tcp(there), came));
    (&visitor)
        .write_all(b"GET / HTTP/1.1\r\nHost: 192.0.2.1\r\n\r\n")
        .unwrap();
    assert_eq!(read(visitor).number, 403);
    serving.join().unwrap();
    unasked(&photos);
}

#[test]
fn another_account_of_this_computer_is_refused() {
    let photos = app("photos");
    // Another person, an app in its container (which runs as the apps' own
    // user), and a connection the system no longer knows.
    for caller in [Some(Peer::Uid(1001)), Some(Peer::Uid(990)), None] {
        let f = front(caller, vec![installed("photos", &photos)]);
        let (_doors, port) = listening(&f);
        let page = get(
            port,
            "photos",
            "/",
            &format!("{BROWSER}Accept: text/html\r\n"),
        );
        assert_eq!(page.number, 403);
        assert!(page.body.contains("This app is private"), "{}", page.body);
    }
    unasked(&photos);
}

/// The same, asked of a Mac itself: another program of this user knocks. No
/// other user's can be had without an administrator.
#[cfg(target_os = "macos")]
#[test]
fn this_mac_says_whose_a_connection_is() {
    let me = crate::os::own_uid().unwrap();
    for ip in ["127.0.0.1", "::1"] {
        let door = std::net::TcpListener::bind((ip, 0)).unwrap();
        let at = door.local_addr().unwrap();
        let mut nc = std::process::Command::new("/usr/bin/nc");
        nc.args([ip, &at.port().to_string()]);
        nc.stdin(std::process::Stdio::piped());
        let mut nc = nc.spawn().unwrap();
        let (sock, from) = door.accept().unwrap();
        let to = sock.local_addr().unwrap();
        // The second is the one it remembers.
        for _ in 0..2 {
            let begun = Instant::now();
            assert_eq!(crate::os::caller(from, to), Some(Peer::Uid(me)));
            println!("{ip}: known after {:?}", begun.elapsed());
        }
        // One that nobody has, and one that is over.
        let nobody = (from.ip(), 1).into();
        assert_eq!(crate::os::caller(nobody, to), None);
        nc.kill().unwrap();
        nc.wait().unwrap();
        assert_eq!(crate::os::caller(from, to), None);
    }
}

/// The same, asked of the system itself: a process of another user knocks.
#[cfg(target_os = "linux")]
#[test]
fn the_system_says_whose_a_connection_is() {
    use std::os::unix::process::CommandExt;
    const PORT: &str = "DAEDALUS_TEST_FRONT_PORT";
    if let Ok(port) = std::env::var(PORT) {
        // This is that process.
        let got = get(port.parse().unwrap(), "photos", "/", "");
        println!("GOT {}", got.number);
        return;
    }
    let photos = app("photos");
    let own = crate::os::own_uid().unwrap();
    let mut f = front(None, vec![installed("photos", &photos)]);
    let ways = &mut Arc::get_mut(&mut f).unwrap().ways;
    ways.caller = Box::new(crate::os::caller);
    ways.allowed = Box::new(move || Allowed {
        peers: vec![Peer::Uid(own)],
    });
    let (_doors, port) = listening(&f);
    assert_eq!(get(port, "photos", "/", "").body, "photos");
    let _ = photos.asked.recv();
    if own != 0 {
        eprintln!("only root can be another user: that half is not tested");
        return;
    }
    // The test's own program may be where no other user can read it.
    let exe = std::env::temp_dir().join(format!("daedalus-knocks-{}", std::process::id()));
    std::fs::copy(std::env::current_exe().unwrap(), &exe).unwrap();
    let out = std::process::Command::new(&exe)
        .args(["--exact", "--nocapture"])
        .arg("node::front::tests::strangers::the_system_says_whose_a_connection_is")
        .env(PORT, port.to_string())
        .current_dir("/")
        .uid(65534)
        .gid(65534)
        .output();
    std::fs::remove_file(&exe).unwrap();
    let said = String::from_utf8(out.unwrap().stdout).unwrap();
    assert!(said.contains("GOT 403"), "{said}");
    unasked(&photos);
}

#[test]
fn another_website_in_the_same_browser_only_opens_the_app() {
    let photos = app("photos");
    let f = front(Some(ME), vec![installed("photos", &photos)]);
    let (_doors, port) = listening(&f);
    let own = format!("http://photos.localhost:{port}");
    let site = |more: &str| format!("{BROWSER}{more}");
    let from = |how: &str| site(&format!("Sec-Fetch-Site: {how}\r\n"));
    let refused = [
        // fetch(), an image, a script, a frame.
        from("cross-site")
            + "Sec-Fetch-Mode: cors\r\nSec-Fetch-Dest: empty\r\nOrigin: https://evil.example\r\n",
        from("cross-site") + "Sec-Fetch-Mode: no-cors\r\nSec-Fetch-Dest: image\r\n",
        from("cross-site") + "Sec-Fetch-Mode: no-cors\r\nSec-Fetch-Dest: script\r\n",
        from("cross-site") + "Sec-Fetch-Mode: navigate\r\nSec-Fetch-Dest: iframe\r\n",
        // Another app of this home, which a browser calls the same site.
        from("same-site") + "Sec-Fetch-Mode: cors\r\nSec-Fetch-Dest: empty\r\n",
        from("cross-site") + &format!("Origin: http://notes.localhost:{port}\r\n"),
        // A WebSocket from another page.
        site("Connection: Upgrade\r\nUpgrade: websocket\r\nOrigin: https://evil.example\r\n"),
        // A browser that says less of itself.
        site("Origin: https://evil.example\r\n"),
        site("Origin: null\r\n"),
        site("Accept: image/png\r\nReferer: https://evil.example/\r\n"),
        site(&format!("Accept: */*\r\nReferer: {own}.evil.example/\r\n")),
        site("Accept: */*\r\n"),
        // Said twice, once as it should be.
        from("same-origin") + "Sec-Fetch-Site: cross-site\r\n",
        site(&format!(
            "Origin: {own}\r\nOrigin: https://evil.example\r\n"
        )),
    ];
    for more in &refused {
        let got = get(port, "photos", "/", more);
        assert_eq!(got.number, 403, "{more}");
    }
    // A form sent from another page, however it says it is a page opened.
    let form = raw(
        port,
        &format!(
            "POST / HTTP/1.1\r\nHost: photos.localhost:{port}\r\nContent-Length: 0\r\n{}\
             Sec-Fetch-Mode: navigate\r\nSec-Fetch-Dest: document\r\n\r\n",
            from("cross-site")
        ),
    );
    assert_eq!(form.number, 403);
    unasked(&photos);

    // A link followed, an address typed, the app's own page, and a program.
    for more in [
        from("cross-site") + "Sec-Fetch-Mode: navigate\r\nSec-Fetch-Dest: document\r\n",
        from("none") + "Sec-Fetch-Mode: navigate\r\nSec-Fetch-Dest: document\r\n",
        from("same-origin") + &format!("Origin: {own}\r\n"),
        site("Accept: text/html,*/*\r\n"),
        site(&format!("Referer: {own}/album\r\n")),
        "User-Agent: curl/8\r\n".to_string(),
    ] {
        let got = get(port, "photos", "/", &more);
        assert_eq!((got.number, got.body.as_str()), (200, "photos"), "{more}");
    }
}

#[test]
fn a_page_that_turns_its_own_name_to_this_computer_is_refused() {
    let photos = app("photos");
    let f = front(Some(ME), vec![installed("photos", &photos)]);
    let (_doors, port) = listening(&f);
    for host in [
        format!("evil.example:{port}"),
        format!("photos.localhost.evil.example:{port}"),
        format!("photos.evil.localhost:{port}"),
        format!("127.0.0.1:{port}"),
        format!("localhost:{port}"),
        format!("[::1]:{port}"),
        // The right name at the wrong door.
        "photos.localhost".to_string(),
        "photos.localhost:1".to_string(),
        String::new(),
    ] {
        // To its own page such a request is the same origin.
        let got = raw(
            port,
            &format!(
                "GET / HTTP/1.1\r\nHost: {host}\r\n{BROWSER}Sec-Fetch-Site: same-origin\r\n\r\n"
            ),
        );
        assert_eq!(got.number, 404, "{host}");
    }
    let own = format!("Host: photos.localhost:{port}\r\n");
    for hosts in [
        String::new(),
        own.clone() + "Host: evil.example\r\n",
        own.repeat(2),
    ] {
        let got = raw(port, &format!("GET / HTTP/1.1\r\n{hosts}\r\n"));
        assert_eq!(got.number, 404, "{hosts}");
    }
    unasked(&photos);
}

#[test]
fn what_could_be_read_in_two_ways_is_not_read() {
    let photos = app("photos");
    let f = front(Some(ME), vec![installed("photos", &photos)]);
    let (_doors, port) = listening(&f);
    let host = format!("Host: photos.localhost:{port}\r\n");
    for text in [
        format!("POST / HTTP/1.1\r\n{host}Content-Length: 4\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n"),
        format!("POST / HTTP/1.1\r\n{host}Content-Length: 4\r\nContent-Length: 5\r\n\r\nabcde"),
        format!("POST / HTTP/1.1\r\n{host}Content-Length: +4\r\n\r\nabcd"),
        format!("POST / HTTP/1.1\r\n{host}Transfer-Encoding: gzip, chunked\r\n\r\n"),
        format!("GET / HTTP/1.1\r\n{host}X: a\r\n b: c\r\n\r\n"),
        format!("GET / HTTP/1.1\r\n{host}X : a\r\n\r\n"),
        format!("GET / HTTP/1.1\r\n{host}X: a\nHost: evil.example\r\n\r\n"),
        format!("GET http://evil.example/ HTTP/1.1\r\n{host}\r\n"),
        format!("CONNECT evil.example:443 HTTP/1.1\r\n{host}\r\n"),
        format!("GET /a b HTTP/1.1\r\n{host}\r\n"),
        format!("GET / HTTP/2.0\r\n{host}\r\n"),
        format!("GET / HTTP/1.1\r\n{host}X: {}\r\n\r\n", "a".repeat(70 << 10)),
    ] {
        let got = raw(port, &text);
        assert_eq!(got.number, 400, "{}", &text[..text.len().min(120)]);
    }
    unasked(&photos);
    // A second request behind the first is nobody's.
    let two = format!("GET / HTTP/1.1\r\n{host}\r\n");
    let got = raw(
        port,
        &(two + "GET /second HTTP/1.1\r\nHost: evil.example\r\n\r\n"),
    );
    assert_eq!((got.number, got.body.as_str()), (200, "photos"));
    assert_eq!(photos.asked.recv().unwrap(), "GET / HTTP/1.1");
    unasked(&photos);
}

#[test]
fn strangers_take_nobody_s_place() {
    let photos = app("photos");
    let f = front(Some(Peer::Uid(1001)), vec![installed("photos", &photos)]);
    let (_doors, port) = listening(&f);
    let held: Vec<TcpStream> = (0..REFUSED)
        .map(|_| TcpStream::connect(("127.0.0.1", port)).unwrap())
        .collect();
    let until = Instant::now() + Duration::from_secs(5);
    while f.refused.load(Ordering::Acquire) < REFUSED {
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(10));
    }
    // The next is turned away unheard, and none of the places is taken.
    assert_eq!(
        read(TcpStream::connect(("127.0.0.1", port)).unwrap()).number,
        503
    );
    assert_eq!(f.open.load(Ordering::Acquire), 0);
    drop(held);
}

#[test]
fn a_visit_from_the_line_is_checked_here_too() {
    let photos = app("photos");
    let f = front(Some(ME), vec![installed("photos", &photos)]);
    let visit = |head: &str| {
        let (visitor, there) = pair();
        let f = f.clone();
        let serving = std::thread::spawn(move || f.line(Sock::Tcp(there), "photos"));
        (&visitor).write_all(head.as_bytes()).unwrap();
        let got = read(visitor);
        serving.join().unwrap();
        got.number
    };
    assert_eq!(
        visit("GET / HTTP/1.1\r\nHost: photos.localhost\r\n\r\n"),
        200
    );
    assert_eq!(
        visit("GET / HTTP/1.1\r\nHost: photos--desk.localhost:8480\r\n\r\n"),
        200
    );
    let _ = photos.asked.try_iter().count();
    assert_eq!(
        visit("GET / HTTP/1.1\r\nHost: notes.localhost\r\n\r\n"),
        404
    );
    assert_eq!(
        visit("GET / HTTP/1.1\r\nHost: photosx.localhost\r\n\r\n"),
        404
    );
    let evil = "GET / HTTP/1.1\r\nHost: photos.localhost\r\nOrigin: https://evil.example\r\n\r\n";
    assert_eq!(visit(evil), 403);
    unasked(&photos);
}

/// The pages of a home its computer keeps: at the home's name, for its person
/// and its phones; for a phone on its way in, the join and nothing else.
#[cfg(unix)]
#[test]
fn the_home_s_pages_open_for_its_person_and_a_phone_that_joins_only_joins() {
    let photos = app("photos");
    let pages = app("the home");
    // The pages answer on a socket, as the controller's do.
    let at = std::env::temp_dir().join(format!("front-home-{}", std::process::id()));
    let _ = std::fs::remove_file(&at);
    let door = std::os::unix::net::UnixListener::bind(&at).unwrap();
    let to = pages.at;
    std::thread::spawn(move || {
        for from in door.incoming().flatten() {
            let to = TcpStream::connect(to).unwrap();
            std::thread::spawn(move || {
                let (mut a, mut b) = (from.try_clone().unwrap(), to.try_clone().unwrap());
                std::thread::spawn(move || io::copy(&mut a, &mut b));
                let (mut from, mut to) = (from, to);
                let _ = io::copy(&mut to, &mut from);
                let _ = from.shutdown(Shutdown::Both);
            });
        }
    });
    let whose = |caller: Option<Peer>| {
        let f = Front::new(Ways {
            caller: Box::new(move |_, _| caller.clone()),
            allowed: Box::new(|| Allowed { peers: vec![ME] }),
            app: Box::new(|at| match at.strip_prefix(SOCKET) {
                Some(path) => std::os::unix::net::UnixStream::connect(path).map(Sock::Unix),
                None => to_app(at),
            }),
            away: Box::new(|a| Err(Why::NoHome(a.name.clone()))),
            computer: "desk".into(),
        });
        f.here(vec![installed("photos", &photos)]);
        f.home("daedalus", "Your home", &at);
        Arc::new(f)
    };

    let mine = whose(Some(ME));
    let (_doors, port) = listening(&mine);
    assert_eq!(get(port, "daedalus", "/", "").body, "the home");
    let report = mine.report();
    assert_eq!(
        report.home,
        Some(format!("http://daedalus.localhost:{port}"))
    );
    assert!(report.apps.iter().all(|a| a.id == "photos"));

    // Another account of this computer, and one nobody can name.
    for caller in [Some(Peer::Uid(1001)), None] {
        let theirs = whose(caller);
        let (_doors, port) = listening(&theirs);
        assert_eq!(get(port, "daedalus", "/", "").number, 403);
        assert_eq!(get(port, "daedalus", "/access/setup", "").number, 403);
    }

    let _ = (
        pages.asked.try_iter().count(),
        photos.asked.try_iter().count(),
    );
    let ask = |joins: bool, host: &str, path: &str| {
        let (visitor, there) = pair();
        let f = mine.clone();
        let serving = std::thread::spawn(move || match joins {
            true => f.joining(Sock::Tcp(there)),
            false => f.phone(Sock::Tcp(there), &[], &|a| Err(Why::NoApp(a.id.clone()))),
        });
        let head = format!("GET {path} HTTP/1.1\r\nHost: {host}.localhost\r\n\r\n");
        (&visitor).write_all(head.as_bytes()).unwrap();
        let got = read(visitor);
        serving.join().unwrap();
        got.number
    };
    assert_eq!(ask(true, "daedalus", "/api/device/pair/claim"), 200);
    let _ = pages.asked.try_iter().count();
    for (host, path) in [
        ("daedalus", "/"),
        ("daedalus", "/api/session"),
        ("daedalus", "/access/setup"),
        ("daedalus", "/api/device/pair"),
        ("daedalus", "//api/device/pair/claim"),
        ("photos", "/"),
        ("photos", "/api/device/pair/claim"),
    ] {
        assert_eq!(ask(true, host, path), 404, "{host}{path}");
    }
    unasked(&pages);
    unasked(&photos);
    // Once it is in, all of it.
    assert_eq!(ask(false, "daedalus", "/"), 200);
    assert_eq!(ask(false, "photos", "/"), 200);
    let _ = std::fs::remove_file(&at);
}

/// The models of a home kept here (card 11.11): for its owner's own programs.
#[test]
fn the_home_s_models_answer_its_person_and_no_other() {
    let models = app("models");
    let to = models.at;
    let whose = move |caller: Option<Peer>| {
        let f = Front::new(Ways {
            caller: Box::new(move |_, _| caller.clone()),
            allowed: Box::new(|| Allowed { peers: vec![ME] }),
            app: Box::new(move |at| {
                assert_eq!(at, MODELS);
                TcpStream::connect(to).map(Sock::Tcp)
            }),
            away: Box::new(|a| Err(Why::NoHome(a.name.clone()))),
            computer: "desk".into(),
        });
        f.home("daedalus", "Your home", std::path::Path::new("/nowhere"));
        f.models();
        Arc::new(f)
    };
    let mine = whose(Some(ME));
    let (_doors, port) = listening(&mine);
    let at = format!("http://models.localhost:{port}");
    assert_eq!(mine.report().models.as_deref(), Some(&*at));
    assert!(mine.report().apps.is_empty());
    assert!(mine.offers().iter().all(|(id, _)| id != MODELS));
    let curl = "User-Agent: curl/8\r\nAuthorization: Bearer any\r\n";
    assert_eq!(get(port, "models", "/v1/models", curl).body, "models");
    let _ = models.asked.try_iter().count();

    // Another site's page, and an app's, in the owner's own browser.
    for from in [
        "Origin: https://evil.example\r\nSec-Fetch-Site: cross-site\r\nSec-Fetch-Mode: cors\r\n",
        "Origin: http://chat.localhost\r\nSec-Fetch-Site: same-site\r\nSec-Fetch-Mode: cors\r\n",
        "Origin: null\r\n",
    ] {
        let post = format!(
            "POST /v1/chat/completions HTTP/1.1\r\nHost: models.localhost:{port}\r\n\
             Content-Type: text/plain\r\nContent-Length: 2\r\n{BROWSER}{from}\r\n{{}}"
        );
        assert_eq!(raw(port, &post).number, 403, "{from}");
    }
    // Another account of this computer, and one nobody can name.
    for caller in [Some(Peer::Uid(1001)), None] {
        let (_doors, port) = listening(&whose(caller));
        assert_eq!(get(port, "models", "/v1/models", curl).number, 403);
    }
    // Over the line it is nobody's: no phone and no other computer has it.
    let (visitor, there) = pair();
    let f = mine.clone();
    let serving = std::thread::spawn(move || {
        f.phone(Sock::Tcp(there), &[], &|a| Err(Why::NoApp(a.id.clone())));
    });
    (&visitor)
        .write_all(b"GET /v1/models HTTP/1.1\r\nHost: models.localhost\r\n\r\n")
        .unwrap();
    assert_eq!(read(visitor).number, 404);
    serving.join().unwrap();
    unasked(&models);
}
