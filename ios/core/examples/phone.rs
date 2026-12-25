//! A phone without its app: it comes by a scanned code and stays, through the C
//! interface and nothing else. The test of a home's first ten minutes runs it
//! (nix/tests/first-minutes-vm.nix).
//!
//!     phone <what the code says> <its name>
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
            step =
                told(unsafe { ffi::meet::daedalus_meet_next(handle.as_ptr(), reply.as_ptr()) });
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
        "proxy_port": 443,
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
