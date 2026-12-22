//! The one door to the box: an action by name, who may use what, and four
//! pictures, each sent with this app's token over its own way there (the
//! network, or the tunnel it joined with). One connection for each request.
use std::io::{Read, Write};
use std::time::Duration;

use daedalus_agent::http::{secure, USER_AGENT};
use daedalus_agent::ipc::deadline::Deadline;
use daedalus_agent::net::Dialer;
use serde::Deserialize;
use tauri::Url;

const WITHIN: Duration = Duration::from_secs(15);
const ACTION_BYTES: u64 = 8 * 1024 * 1024;
const PICTURE_BYTES: u64 = 16 * 1024 * 1024;

/// What a page asks: the browser's own question (ui/src/lib/client/types.ts).
/// The names are fixed here, so nothing else rides along.
#[derive(Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Question {
    id: String,
    version: u32,
    request_id: String,
    revision: String,
    #[serde(default)]
    input: serde_json::Value,
}

/// What came back. `body` is None when it was not JSON.
#[derive(Debug, serde::Serialize)]
pub struct Answer {
    pub status: u16,
    pub body: Option<String>,
    /// The name the box is reached at.
    pub host: Option<String>,
}

pub struct Picture {
    pub status: u16,
    pub kind: String,
    pub bytes: Vec<u8>,
}

/// The box, and how this app is known there.
#[derive(Clone)]
pub struct Way {
    pub origin: Url,
    pub token: zeroize::Zeroizing<String>,
    pub dialer: Dialer,
}

impl Way {
    pub fn bootstrap(&self) -> Result<Answer, String> {
        self.json("GET", "/operations/bootstrap", None)
    }

    /// An action the declarations name (controller-core/src/operations.rs);
    /// the box decides whether this device may.
    pub fn act(&self, q: &Question) -> Result<Answer, String> {
        let action = daedalus_controller_core::operations::find(&q.id)
            .ok_or_else(|| "no such action".to_string())?;
        let body = serde_json::to_string(q).map_err(|e| e.to_string())?;
        self.json("POST", &format!("/operations/{}", action.id), Some(&body))
    }

    fn json(&self, method: &str, path: &str, body: Option<&str>) -> Result<Answer, String> {
        let r = exchange(
            &self.dialer,
            &self.origin,
            method,
            path,
            Some(&self.token),
            body,
            ACTION_BYTES,
        )?;
        Ok(Answer {
            status: r.status,
            body: (r.kind == "application/json")
                .then(|| String::from_utf8(r.bytes).ok())
                .flatten(),
            host: self.origin.host_str().map(str::to_string),
        })
    }

    pub fn picture(&self, route: &str) -> Result<Picture, String> {
        if !is_picture(route) {
            return Err("no such picture".into());
        }
        let path = format!("/api/{route}");
        let r = exchange(
            &self.dialer,
            &self.origin,
            "GET",
            &path,
            Some(&self.token),
            None,
            PICTURE_BYTES,
        )?;
        // Only ever drawn: nothing here is a page.
        if r.status == 200 && !r.kind.starts_with("image/") {
            return Err("not a picture".into());
        }
        Ok(r)
    }
}

/// The four routes the box draws pictures on, and nothing else under /api.
fn is_picture(route: &str) -> bool {
    let (path, query) = route.split_once('?').unwrap_or((route, ""));
    let word = |s: &str| {
        !s.is_empty()
            && !s.starts_with('.')
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.%".contains(&b))
    };
    let query_ok = query
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"-_.=&%".contains(&b));
    query_ok
        && match path.split('/').collect::<Vec<_>>()[..] {
            ["profile-picture"] => true,
            ["app-icon" | "deploy-shot", name] => word(name),
            ["shot-run", run, file] => word(run) && word(file),
            _ => false,
        }
}

/// One step of joining (device.rs), before there is a token.
pub fn post(origin: &Url, path: &str, body: &str) -> Result<String, String> {
    let r = exchange(
        &Dialer::Direct,
        origin,
        "POST",
        path,
        None,
        Some(body),
        64 * 1024,
    )?;
    if r.status != 200 {
        return Err(format!("the box answered {}", r.status));
    }
    String::from_utf8(r.bytes).map_err(|_| "an unexpected answer".into())
}

/// HTTP/1.0, so the answer is never in chunks and ends with the connection.
fn exchange(
    dialer: &Dialer,
    origin: &Url,
    method: &str,
    path: &str,
    token: Option<&str>,
    body: Option<&str>,
    most: u64,
) -> Result<Picture, String> {
    let host = origin.host_str().filter(|_| origin.scheme() == "https");
    let host = host.ok_or("the box has no https address")?;
    let port = origin.port().unwrap_or(443);
    let until = Deadline::after(WITHIN);
    let sock = dialer.connect(&format!("{host}:{port}"), WITHIN)?;
    let limit = Some(until.timeout(WITHIN));
    sock.set_read_timeout(limit)
        .and_then(|()| sock.set_write_timeout(limit))
        .map_err(|e| e.to_string())?;
    let mut tls = secure(host, sock)?;
    let authority = match origin.port() {
        Some(p) => format!("{host}:{p}"),
        None => host.to_string(),
    };
    let mut head = zeroize::Zeroizing::new(format!(
        "{method} {path} HTTP/1.0\r\nHost: {authority}\r\nUser-Agent: {USER_AGENT}\r\nConnection: close\r\n"
    ));
    if let Some(t) = token {
        head.push_str("Authorization: Bearer ");
        head.push_str(t);
        head.push_str("\r\n");
    }
    if let Some(b) = body {
        head.push_str(&format!(
            "Content-Type: application/json\r\nContent-Length: {}\r\n",
            b.len()
        ));
    }
    head.push_str("\r\n");
    tls.write_all(head.as_bytes())
        .and_then(|()| tls.write_all(body.unwrap_or_default().as_bytes()))
        .and_then(|()| tls.flush())
        .map_err(|e| format!("the box did not take the request: {e}"))?;
    let mut raw = Vec::new();
    let mut part = [0u8; 16 * 1024];
    loop {
        if until.passed() {
            return Err("the box did not answer in time".into());
        }
        match tls.read(&mut part) {
            Ok(0) => break,
            Ok(n) => raw.extend_from_slice(&part[..n]),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            // Closed without TLS's goodbye: `read` holds the length to it.
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(format!("the box stopped answering: {e}")),
        }
        if raw.len() as u64 > most + 16 * 1024 {
            return Err("the box's answer is too long".into());
        }
    }
    read(raw)
}

fn read(mut raw: Vec<u8>) -> Result<Picture, String> {
    let broken = || "the box's answer does not read".to_string();
    let end = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(broken)?;
    let bytes = raw.split_off(end + 4);
    let head = String::from_utf8(raw).map_err(|_| broken())?;
    let mut lines = head.split("\r\n");
    let status = lines
        .next()
        .and_then(|l| l.strip_prefix("HTTP/1."))
        .and_then(|l| l.split(' ').nth(1))
        .and_then(|s| s.parse().ok())
        .ok_or_else(broken)?;
    let mut kind = String::new();
    for (name, value) in lines.filter_map(|l| l.split_once(':')) {
        let value = value.trim();
        if name.eq_ignore_ascii_case("content-type") {
            kind = value.split(';').next().unwrap_or("").trim().to_string();
        } else if name.eq_ignore_ascii_case("transfer-encoding")
            || name.eq_ignore_ascii_case("content-length") && value.parse() != Ok(bytes.len())
        {
            return Err(broken());
        }
    }
    Ok(Picture {
        status,
        kind,
        bytes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_four_pictures_are_read() {
        for ok in [
            "app-icon/iris",
            "profile-picture?v=3",
            "deploy-shot/iris?v=a1",
            "shot-run/2026-12-22_iris/01.png",
        ] {
            assert!(is_picture(ok), "{ok}");
        }
        for no in [
            "healthz",
            "auth/end",
            "app-icon/",
            "app-icon/../auth",
            "app-icon/a/b",
            "shot-run/..%2f/x/y",
            "app-icon/x\r\nHost: y",
            "shot-run/a/../b",
        ] {
            assert!(!is_picture(no), "{no}");
        }
    }

    #[test]
    fn an_answer_is_whole_or_refused() {
        let ok = read(b"HTTP/1.1 403 Forbidden\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: 2\r\n\r\n{}".to_vec()).unwrap();
        assert_eq!(
            (ok.status, ok.kind.as_str(), ok.bytes.as_slice()),
            (403, "application/json", &b"{}"[..])
        );
        assert!(read(b"HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\n{}".to_vec()).is_err());
        assert!(
            read(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\n{}".to_vec()).is_err()
        );
        assert!(read(b"hello".to_vec()).is_err());
    }

    #[test]
    fn a_question_carries_its_five_fields_and_a_declared_name() {
        let q = r#"{"id":"no.such","version":1,"requestId":"r","revision":"v","input":null}"#;
        let q: Question = serde_json::from_str(q).unwrap();
        let way = Way {
            origin: Url::parse("https://box.example").unwrap(),
            token: String::new().into(),
            dialer: Dialer::Refused("not dialled".into()),
        };
        assert_eq!(way.act(&q).unwrap_err(), "no such action");
        assert!(serde_json::from_str::<Question>(
            r#"{"id":"a","version":1,"requestId":"r","revision":"v","path":"/x"}"#
        )
        .is_err());
    }
}
