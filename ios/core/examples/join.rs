//! Joins a box as the app does, through the C interface and nothing else.
//! `agent/e2e-join.sh` runs it against the controller's own web door.
//!
//!     cargo run --example join <folder>
//!
//! The folder brings `code` (the door's address, then the pairing link) and
//! takes `digits`, then `joined` (this device's key, then its API token).
//! The door is plain HTTP on loopback: TLS is Traefik's and URLSession's.

use serde_json::{json, Value};
use std::ffi::{c_char, CStr, CString};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::time::Duration;

fn taken(answer: *mut c_char) -> Value {
    // SAFETY: the library's own string, freed once.
    let text = unsafe {
        let text = CStr::from_ptr(answer).to_str().unwrap().to_owned();
        daedalus_ios::ffi::daedalus_free(answer);
        text
    };
    let mut value: Value = serde_json::from_str(&text).unwrap();
    assert!(value["error"].is_null(), "{}", value["error"]);
    value["ok"].take()
}

fn post(door: &str, host: &str, path: &str, body: &str) -> String {
    let mut socket = TcpStream::connect(door).unwrap();
    write!(
        socket,
        "POST {path} HTTP/1.1\r\nHost: {host}\r\nContent-Type: application/json\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    let mut answer = String::new();
    socket.read_to_string(&mut answer).unwrap();
    let (head, body) = answer.split_once("\r\n\r\n").unwrap();
    assert!(head.starts_with("HTTP/1.1 200 "), "{path}: {head}");
    println!("{path}: 200");
    body.to_owned()
}

/// Whole or not there: the other side reads the file once it exists.
fn leave(folder: &Path, name: &str, text: &str) {
    let part = folder.join(format!("{name}.part"));
    std::fs::write(&part, text).unwrap();
    std::fs::rename(part, folder.join(name)).unwrap();
}

fn main() {
    let folder = std::env::args().nth(1).expect("a folder");
    let folder = Path::new(&folder);
    let code = std::fs::read_to_string(folder.join("code")).unwrap();
    let (door, link) = code.trim().split_once('\n').unwrap();
    let input = CString::new(json!({"link": link, "name": "A phone"}).to_string()).unwrap();
    // SAFETY: a valid C string for the call, here and below.
    let mut step = taken(unsafe { daedalus_ios::ffi::pair::daedalus_pair_begin(input.as_ptr()) });
    let handle = CString::new(step["handle"].as_str().unwrap()).unwrap();
    let host = step["app"].as_str().unwrap().replace("https://", "");
    while let Some(path) = step["send"]["path"].as_str() {
        if step["wait"] == true {
            std::thread::sleep(Duration::from_millis(500));
        }
        let body = step["send"]["body"].as_str().unwrap();
        let answer = CString::new(post(door, &host, path, body)).unwrap();
        // SAFETY: as above.
        step = taken(unsafe {
            daedalus_ios::ffi::pair::daedalus_pair_next(handle.as_ptr(), answer.as_ptr())
        });
        if let Some(digits) = step["digits"].as_str() {
            leave(folder, "digits", digits);
        }
    }
    let done = &step["done"];
    let key = done["identity"]["public_key"].as_str().expect("joined");
    let token = done["token"].as_str().unwrap();
    leave(folder, "joined", &format!("{key}\n{token}"));
}
