//! A phone without its app: it comes by a scanned code and stays, through the C
//! interface and nothing else. The test of a home's first ten minutes runs it
//! (nix/tests/first-minutes-vm.nix).
//!
//!     phone <what the code says> <its name>
//!     phone --knock <address of a home> <its host> [a setup code]
//!
//! It prints one line of JSON once it belongs to the home: its token, and the
//! ways to the home's pages and to its apps, for a browser or curl. It then
//! stays until its input ends. The requests to the meeting server are curl's
//! here, URLSession's in the app.

use serde_json::{json, Value};
use std::ffi::{c_char, CStr, CString};
use std::io::Read;
use std::process::Command;
use std::time::{Duration, Instant};

use daedalus_ios::ffi;

fn taken(answer: *mut c_char) -> Value {
    // SAFETY: the library's own string, freed once.
    let text = unsafe {
        let text = CStr::from_ptr(answer).to_str().unwrap().to_owned();
        ffi::daedalus_free(answer);
        text
    };
    serde_json::from_str(&text).unwrap()
}
fn told(answer: *mut c_char) -> Value {
    let mut value = taken(answer);
    assert!(value["error"].is_null(), "{}", value["error"]);
    value["ok"].take()
}
fn c(text: impl ToString) -> CString {
    CString::new(text.to_string()).unwrap()
}

/// What the server answered: the status after the body, on a line of its own.
fn post(server: &str, send: &Value) -> Value {
    let (path, body) = (&send["path"], &send["body"]);
    let out = Command::new("curl")
        .args(["-sS", "-m", "30", "-w", "\n%{http_code}"])
        .args(["-H", "content-type: application/json", "--data-raw"])
        .arg(body.as_str().unwrap())
        .arg(format!("{server}{}", path.as_str().unwrap()))
        .output()
        .unwrap();
    let text = String::from_utf8(out.stdout).unwrap();
    let (body, status) = text.rsplit_once('\n').unwrap_or(("", "0"));
    json!({"status": status.parse::<u16>().unwrap_or(0), "body": body})
}

fn main() {
    let mut args = std::env::args().skip(1);
    if std::env::args().nth(1).as_deref() == Some("--knock") {
        let args: Vec<_> = args.skip(1).collect();
        knock(&args[0], &args[1], args.get(2).map(String::as_str));
    }
    let (link, name) = (args.next().expect("a code"), args.next().expect("a name"));
    let begin = c(json!({"link": link, "name": name, "os": "ios"}));
    // SAFETY: a valid C string for the call, here and below.
    let mut step = told(unsafe { ffi::meet::daedalus_meet_begin(begin.as_ptr()) });
    let (server, handle) = (step["app"].take(), c(step["handle"].as_str().unwrap()));
    let server = server.as_str().unwrap();
    let joined = loop {
        if step["send"].is_object() {
            let reply = c(post(server, &step["send"]));
            // SAFETY: as above.
            step = told(unsafe { ffi::meet::daedalus_meet_next(handle.as_ptr(), reply.as_ptr()) });
        } else if step["met"].is_object() {
            eprintln!("met {}", step["met"]["name"]);
            // SAFETY: as above.
            step = told(unsafe { ffi::meet::daedalus_meet_answer(handle.as_ptr(), true) });
        } else if step["joining"].is_object() {
            break step["joining"].take();
        } else {
            eprintln!("ended: {step}");
            std::process::exit(1);
        }
    };
    let done = &joined["done"];
    let config = c(json!({
        "wireguard": done["wireguard"],
        "proxy_port": if joined["app"].as_str().unwrap().starts_with("http:") { 80 } else { 443 },
        "node": {
            "seed": done["identity"]["seed"],
            "controller": {"pin": done["pin"], "address": done["address"]},
            "hello": {
                "hostname": name, "os": "ios", "arch": "arm64",
                "agent_version": "1.0.0", "model": "iPhone17,1",
            },
        },
    }));
    // SAFETY: as above.
    let started = told(unsafe { ffi::daedalus_start(config.as_ptr()) });
    let until = Instant::now() + Duration::from_secs(30);
    while taken(ffi::daedalus_status())["link"]["state"] != "approved" {
        let status = taken(ffi::daedalus_status());
        assert!(Instant::now() < until, "{}", status["link"]);
        std::thread::sleep(Duration::from_millis(100));
    }
    println!(
        "{}",
        json!({
            "app": joined["app"], "home": joined["home"], "token": done["token"],
            "pages": started["proxy"], "apps": started["apps"],
        })
    );
    let _ = std::io::stdin().read_to_end(&mut Vec::new());
    ffi::daedalus_stop();
}

/// A stranger at the home's one open port, with a key of its own: asks for the
/// home's pages, and with `code` to become its owner. Exits with 1 when nothing
/// was answered but a no.
fn knock(address: &str, host: &str, code: Option<&str>) -> ! {
    use daedalus_core::{identity::Identity, link, net::Dialer};
    use std::io::Write;
    let client = link::tls::Client::new(&Identity::generate()).unwrap();
    let socket = Dialer::Direct
        .connect(address, Duration::from_secs(5))
        .unwrap();
    // Whose key it is, is no secret: the home shows it to whoever calls.
    let pin = match client.connect(socket, [0; 32], Duration::from_secs(5)) {
        Err(link::tls::ConnectError::KeyMismatch {
            presented_unproven, ..
        }) => daedalus_core::identity::digest(&presented_unproven),
        _ => panic!("no home answers there"),
    };
    let own = code.map(|code| {
        let body = json!({"code": code, "username": "eve", "password": "a long enough passphrase"});
        ("POST /access/api/setup", body.to_string())
    });
    let ask = |what: &str| (what.to_owned(), String::new());
    let mut let_in = false;
    for (what, body) in [
        Some(ask("GET /access/api/session")),
        Some(ask("GET /")),
        Some(ask("POST /api/device/pair/begin")),
        own.map(|(what, body)| (what.to_owned(), body)),
    ]
    .into_iter()
    .flatten()
    {
        let mut answer = String::new();
        let came = link::client::visit(&Dialer::Direct, &client, address, pin);
        let came = came.and_then(|mut visit| {
            write!(
                visit,
                "{what} HTTP/1.1\r\nHost: {host}\r\nOrigin: http://{host}\r\n\
                 Content-Type: application/json\r\nContent-Length: {}\r\n\
                 Connection: close\r\n\r\n{body}",
                body.len()
            )
            .and_then(|()| visit.read_to_string(&mut answer))
            .map_err(|e| e.to_string())
        });
        let first = answer.lines().next().unwrap_or("nothing").to_owned();
        println!("{what}: {first} {}", came.err().unwrap_or_default());
        let_in |= first.contains(" 200 ");
    }
    std::process::exit(if let_in { 0 } else { 1 })
}
