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

use crate::keep::{self, Keeper};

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

/// Why there is no answer, as the page is told it (ui/src/lib/client/types.ts,
/// `Trouble`). That there is no network at all is the page's to see.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Trouble {
    /// The tunnel does not reach home from here.
    Tunnel,
    /// The way there works, and the box does not answer.
    Server,
    /// The box no longer knows this device.
    Removed,
}

/// What came back: status 0 when nothing did. `body` is None when it was not
/// JSON.
#[derive(Debug, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Answer {
    pub status: u16,
    pub body: Option<String>,
    /// The name the box is reached at.
    pub host: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trouble: Option<Trouble>,
    /// When a kept answer was given, in milliseconds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub as_of: Option<u64>,
}

impl Answer {
    /// This app is no device of any box.
    pub fn removed() -> Self {
        Self {
            trouble: Some(Trouble::Removed),
            ..Self::default()
        }
    }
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
    pub fn bootstrap(&self, kept: &Keeper) -> Answer {
        let said = self.json("GET", "/operations/bootstrap", None);
        self.note(&said, kept);
        if let (200, Some(body)) = (said.status, &said.body) {
            kept.begin(body);
        }
        said
    }

    /// An action the declarations name (controller-core/src/operations.rs);
    /// the box decides whether this device may.
    pub fn act(&self, q: &Question, kept: &Keeper) -> Result<Answer, String> {
        let action = daedalus_controller_core::operations::find(&q.id)
            .ok_or_else(|| "no such action".to_string())?;
        let body = serde_json::to_string(q).map_err(|e| e.to_string())?;
        let turn = kept.turn();
        let said = self.json("POST", &format!("/operations/{}", action.id), Some(&body));
        self.note(&said, kept);
        if let (200, Some(body), Some(name)) =
            (said.status, &said.body, keep::name(&q.id, &q.input))
        {
            kept.keep(&name, body, turn);
        }
        Ok(said)
    }

    fn note(&self, said: &Answer, kept: &Keeper) {
        if said.trouble == Some(Trouble::Removed) {
            kept.drop_all();
        }
    }

    /// The last answer this computer holds. Nothing is sent.
    pub fn recall(&self, kept: &Keeper, q: Option<&Question>) -> Option<Answer> {
        let name = match q {
            Some(q) => keep::name(&q.id, &q.input)?,
            None => keep::BOOTSTRAP.into(),
        };
        let (body, at) = kept.answer(&name)?;
        Some(Answer {
            status: 200,
            body: Some(body),
            host: self.origin.host_str().map(str::to_string),
            as_of: Some(at),
            ..Answer::default()
        })
    }

    fn json(&self, method: &str, path: &str, body: Option<&str>) -> Answer {
        let host = self.origin.host_str().map(str::to_string);
        let r = match exchange(
            &self.dialer,
            &self.origin,
            method,
            path,
            Some(&self.token),
            body,
            ACTION_BYTES,
        ) {
            Ok(r) => r,
            Err(e) => {
                tracing::debug!(error = %e, "no answer from your home");
                return Answer {
                    host,
                    trouble: Some(self.trouble()),
                    ..Answer::default()
                };
            }
        };
        Answer {
            status: r.status,
            body: (r.kind == "application/json")
                .then(|| String::from_utf8(r.bytes).ok())
                .flatten(),
            host,
            trouble: (r.status == 401).then_some(Trouble::Removed),
            as_of: None,
        }
    }

    /// Why nothing came: a tunnel that has not heard from home lately is the
    /// reason, and otherwise the box is.
    fn trouble(&self) -> Trouble {
        /// WireGuard gives a session up after this long without an answer.
        #[cfg(unix)]
        const LASTS: u64 = 180;
        match &self.dialer {
            Dialer::Direct => Trouble::Server,
            #[cfg(unix)]
            Dialer::Tunnel(t) if t.status().last_handshake_secs.is_some_and(|s| s < LASTS) => {
                Trouble::Server
            }
            _ => Trouble::Tunnel,
        }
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

/// The five routes the box draws pictures on, and nothing else under /api.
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
            ["app-icon" | "deploy-shot" | "part-picture", name] => word(name),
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
        return Err(format!("your home answered {}", r.status));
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
    let host = host.ok_or("your home has no https address")?;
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
        .map_err(|e| format!("your home did not take the request: {e}"))?;
    let mut raw = Vec::new();
    let mut part = [0u8; 16 * 1024];
    loop {
        if until.passed() {
            return Err("your home did not answer in time".into());
        }
        match tls.read(&mut part) {
            Ok(0) => break,
            Ok(n) => raw.extend_from_slice(&part[..n]),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            // Closed without TLS's goodbye: `read` holds the length to it.
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(format!("your home stopped answering: {e}")),
        }
        if raw.len() as u64 > most + 16 * 1024 {
            return Err("your home's answer is too long".into());
        }
    }
    read(raw)
}

fn read(mut raw: Vec<u8>) -> Result<Picture, String> {
    let broken = || "your home's answer does not read".to_string();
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
    fn only_the_five_pictures_are_read() {
        for ok in [
            "app-icon/iris",
            "profile-picture?v=3",
            "deploy-shot/iris?v=a1",
            "part-picture/own-1f?v=a1",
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
            "part-picture/",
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
    fn no_way_home_is_said_and_changes_nothing_kept() {
        let dir = std::env::temp_dir().join(format!("daedalus-keep-{}-door", std::process::id()));
        let kept = Keeper::at(dir);
        kept.begin(r#"{"version":1,"as":"one Owner"}"#);
        let way = Way {
            origin: Url::parse("https://box.example").unwrap(),
            token: String::new().into(),
            dialer: Dialer::Refused("the tunnel did not start".into()),
        };
        let q = r#"{"id":"apps.list","version":1,"requestId":"r","revision":"v","input":null}"#;
        let q: Question = serde_json::from_str(q).unwrap();
        assert!(way.recall(&kept, Some(&q)).is_none());
        kept.keep(
            &keep::name("apps.list", &q.input).unwrap(),
            "[]",
            kept.turn(),
        );
        let said = way.act(&q, &kept).unwrap();
        assert_eq!((said.status, said.trouble), (0, Some(Trouble::Tunnel)));
        assert_eq!(way.bootstrap(&kept).trouble, Some(Trouble::Tunnel));
        let last = way.recall(&kept, Some(&q)).unwrap();
        assert_eq!((last.status, last.body.as_deref()), (200, Some("[]")));
        let told = serde_json::to_value(&last).unwrap();
        assert!(told["asOf"].is_u64() && told.get("trouble").is_none());
        // A page may ask what was kept by a change's name: there is nothing.
        let mut write = q;
        write.id = "apps.save".into();
        assert!(way.recall(&kept, Some(&write)).is_none());
        kept.drop_all();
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
        let kept = Keeper::at(std::env::temp_dir().join("daedalus-keep-none"));
        assert_eq!(way.act(&q, &kept).unwrap_err(), "no such action");
        assert!(serde_json::from_str::<Question>(
            r#"{"id":"a","version":1,"requestId":"r","revision":"v","path":"/x"}"#
        )
        .is_err());
    }
}
