//! The services reader: healthchecks, Grafana and Pocket ID, each read with
//! its own key over private internal bridges shared with this container
//! alone: healthchecks, which is isolated, on a pair bridge of its own
//! (`nix/stacks/daedalus/controller.nix`); and each VPN exit's control
//! server, without a credential, on that exit's control link (the exits are
//! named by `DAEDALUS_SERVICES_EXITS`, and dialled on port 8000); and the
//! intercept proxy's state API, without a credential, at the address
//! `DAEDALUS_INTERCEPT_ADDRESS` names, on a pair bridge with the proxy. The services are
//! fixed (`daedalus_queries::services::Service`: a container name and port);
//! each key is a file the host renders into `/run/binding`, read once at
//! start; a service without one answers `null` without being dialled. Each
//! request is one fixed frame, and only the controller may ask.
//!
//! What goes out is the fixed request and that service's one credential
//! header: never a header an auth proxy sets (healthchecks logs in whoever
//! `X-Forwarded-Email` names), which is what the bridge would otherwise let
//! this reader claim.
//!
//! One door writes: Pocket ID's admin API for one account, the Profile
//! page's (`daedalus_queries::services::account`), a fixed method and path
//! per operation and the account the controller names, checked here again.
use super::outbound::{self, Credential};
use daedalus_queries::services::account::{self, Op};
use daedalus_queries::services::{Read, Service, BODY, REPLY};
use std::{io, path::Path, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::UnixStream,
};

pub(super) const SOCKET: &str = "/run/queries/services.sock";

/// How long one read may take before it answers `null`: inside the
/// controller's 5 s for a filled input, and well inside the listener's 8 s,
/// so a service that never answers is logged here rather than cut silently.
const ANSWER: Duration = Duration::from_secs(4);
/// What a connection may take, the account door's ladder included
/// (1 s, 2.5 s and 10 s for a read): the fixed reads stay inside [`ANSWER`].
const CONNECTION: Duration = Duration::from_secs(20);

#[derive(Default)]
struct Binding {
    /// The only uid whose connections are answered: the controller's, as
    /// this container sees it.
    peer: u32,
    /// healthchecks' `x-api-key`.
    healthchecks: Option<String>,
    /// The name healthchecks serves (Django's `ALLOWED_HOSTS`).
    healthchecks_host: Option<String>,
    /// Grafana's `Basic` credential, already encoded.
    grafana: Option<String>,
    /// Pocket ID's `x-api-key`.
    pocket_id: Option<String>,
    /// The VPN exits' container names, in the controller's order.
    exits: Vec<String>,
    /// The intercept addon's API, `name:port`.
    intercept: Option<String>,
}

/// `name:port`: a container name on a bridge and a port, nothing else.
fn container_address(text: &str) -> Option<String> {
    let (name, port) = text.split_once(':')?;
    (daedalus_queries::services::exit_name(name) && port.parse::<u16>().is_ok_and(|p| p > 0))
        .then(|| text.to_owned())
}

/// One key file: its single line, of key characters only.
fn key(dir: &Path, name: &str) -> Option<String> {
    let text = std::fs::read_to_string(dir.join(name)).ok()?;
    let key = text.trim_end_matches('\n');
    (!key.is_empty()
        && key.len() <= 512
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"+/=_-.".contains(&b)))
    .then(|| key.to_owned())
}

fn binding() -> io::Result<Binding> {
    let peer = std::env::var("DAEDALUS_SERVICES_PEER_UID")
        .ok()
        .and_then(|v| v.parse().ok())
        .ok_or_else(|| io::Error::other("no DAEDALUS_SERVICES_PEER_UID"))?;
    let dir = Path::new("/run/binding");
    // A bare DNS name: no port, no path, no credentials.
    let healthchecks_host = std::env::var("DAEDALUS_HEALTHCHECKS_HOST")
        .ok()
        .filter(|h| {
            !h.is_empty()
                && h.len() <= 253
                && h.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
        });
    let exits = daedalus_queries::services::exits(
        &std::env::var("DAEDALUS_SERVICES_EXITS").unwrap_or_default(),
    )
    .ok_or_else(|| io::Error::other("invalid DAEDALUS_SERVICES_EXITS"))?;
    let intercept = match std::env::var("DAEDALUS_INTERCEPT_ADDRESS") {
        Ok(text) => Some(
            container_address(&text)
                .ok_or_else(|| io::Error::other("invalid DAEDALUS_INTERCEPT_ADDRESS"))?,
        ),
        Err(_) => None,
    };
    Ok(Binding {
        peer,
        exits,
        intercept,
        healthchecks: key(dir, "healthchecks"),
        healthchecks_host,
        grafana: key(dir, "grafana"),
        pocket_id: key(dir, "pocket-id"),
    })
}

pub(super) fn daemon() -> io::Result<()> {
    let binding = std::sync::Arc::new(binding()?);
    super::listener::listen(SOCKET, 4, CONNECTION, move |client| {
        let binding = binding.clone();
        async move {
            let at = binding.clone();
            serve(client, &binding, move |s| address(&at, s)).await
        }
    })
}

/// Where a service is dialled: its fixed address, an exit's control server
/// by its place in the list (none past its end), or the intercept API.
fn address(binding: &Binding, service: Service) -> Option<String> {
    match service {
        Service::Intercept => binding.intercept.clone(),
        Service::Exit(n) => binding
            .exits
            .get(usize::from(n))
            .map(|e| format!("{e}:{}", daedalus_queries::services::EXIT_PORT)),
        s => s.address().map(str::to_owned),
    }
}

async fn serve(
    mut client: UnixStream,
    binding: &Binding,
    address: impl Fn(Service) -> Option<String>,
) -> io::Result<()> {
    if client.peer_cred()?.uid() != binding.peer {
        return Ok(());
    }
    let mut frame = [0; 16];
    client.read_exact(&mut frame).await?;
    if let Some(op) = Op::decode(frame) {
        let reply = account_door(&mut client, op, binding.pocket_id.as_deref(), POCKET_ID).await?;
        return client.write_all(&reply.encode_for(op)).await;
    }
    let Some(read) = Read::decode(frame) else {
        return Ok(());
    };
    let address = address(read.service());
    let at = address.clone().unwrap_or_default();
    let reply = match tokio::time::timeout(ANSWER, answer(read, binding, address)).await {
        Ok(reply) => reply,
        Err(_) => {
            eprintln!(
                "services: {read:?} at {at}: no answer in {} s",
                ANSWER.as_secs()
            );
            read.project(None)
        }
    };
    if reply.len() > REPLY {
        return client.write_all(b"null").await;
    }
    client.write_all(&reply).await
}

async fn answer(read: Read, binding: &Binding, address: Option<String>) -> Vec<u8> {
    let Some(address) = address else {
        return read.project(None);
    };
    let (credential, host) = match read.service() {
        // Gluetun's control server and the intercept API take no key: the
        // request is the bare GET.
        Service::Exit(_) | Service::Intercept => {
            let body = outbound::get(&address, &address, read.path(), BODY, None).await;
            unanswered(read, &address, body.is_none());
            return read.project(body.as_deref());
        }
        Service::Healthchecks => (
            binding.healthchecks.as_deref().map(Credential::ApiKey),
            binding.healthchecks_host.as_deref(),
        ),
        Service::Grafana => (binding.grafana.as_deref().map(Credential::Basic), None),
        Service::PocketId => (binding.pocket_id.as_deref().map(Credential::ApiKey), None),
    };
    let body = match (credential, read.service()) {
        // healthchecks refuses a name it does not serve: no name, no read.
        (Some(_), Service::Healthchecks) if host.is_none() => None,
        (Some(credential), _) => {
            let host = host.unwrap_or(&address);
            let body = outbound::get(&address, host, read.path(), BODY, Some(credential)).await;
            unanswered(read, &address, body.is_none());
            body
        }
        (None, _) => None,
    };
    read.project(body.as_deref())
}

/// Pocket ID on the reader's bridge.
const POCKET_ID: &str = "http://pocket-id:1411";

/// The account door: the request after its frame, Pocket ID asked as the
/// app asked it, and what came back. A request that is not one of the
/// door's is answered with nothing at all.
async fn account_door(
    client: &mut UnixStream,
    op: Op,
    key: Option<&str>,
    base: &str,
) -> io::Result<account::Reply> {
    let mut len = [0; 4];
    client.read_exact(&mut len).await?;
    let len = u32::from_be_bytes(len) as usize;
    if len > account::REQUEST {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut payload = vec![0; len];
    client.read_exact(&mut payload).await?;
    let request = account::Request::decode(op, &payload)
        .ok_or(io::Error::from(io::ErrorKind::InvalidData))?;
    let Some(key) = key.map(str::to_owned) else {
        return Ok(account::Reply::NoKey);
    };
    let base = base.to_owned();
    let reply = tokio::task::spawn_blocking(move || ask_pocket_id(&base, &key, &request))
        .await
        .unwrap_or(account::Reply::Silent);
    if reply == account::Reply::Silent {
        eprintln!("services: account {op:?}: no answer from Pocket ID");
    }
    Ok(reply)
}

/// One request on the app's attempts: a read again on a rising budget while
/// nothing answers, a write once. No redirect is followed.
fn ask_pocket_id(base: &str, key: &str, request: &account::Request) -> account::Reply {
    let agent = ureq::AgentBuilder::new().redirects(0).build();
    let url = format!("{base}{}", request.op.path(&request.id));
    let form = request
        .content_type
        .map(|kind| account::picture_form(kind, &request.body));
    for ms in request.op.attempts() {
        let call = agent
            .request(request.op.method(), &url)
            .timeout(Duration::from_millis(*ms))
            .set("X-API-KEY", key);
        let sent = match (request.op, &form) {
            (Op::Save, _) => call
                .set("Content-Type", "application/json")
                .send_bytes(&request.body),
            (Op::PictureSave, Some((kind, body))) => {
                call.set("Content-Type", kind).send_bytes(body)
            }
            _ => call.call(),
        };
        let response = match sent {
            Ok(r) | Err(ureq::Error::Status(_, r)) => r,
            Err(ureq::Error::Transport(_)) => continue,
        };
        let status = response.status();
        // The picture read carries the content type Pocket ID gave first.
        let mut body = match request.op {
            Op::Picture => {
                format!("{}\n", response.header("Content-Type").unwrap_or_default()).into_bytes()
            }
            _ => Vec::new(),
        };
        let read = std::io::Read::read_to_end(
            &mut std::io::Read::take(response.into_reader(), request.op.body_cap() as u64 + 1),
            &mut body,
        );
        // A cut-off body is retried like a stalled connection.
        if read.is_err() {
            continue;
        }
        return account::Reply::Answered { status, body };
    }
    account::Reply::Silent
}

/// Logs a read the service did not answer: the read and the address only,
/// never a credential or a body.
fn unanswered(read: Read, address: &str, missing: bool) {
    if missing {
        eprintln!(
            "services: {read:?} at {address}: no answer (refused, a status other than 200, or over the cap)"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;

    /// Answers one connection with `body`, and gives back its request head.
    async fn upstream(listener: &TcpListener, body: &'static [u8]) -> String {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut head = Vec::new();
        while !head.ends_with(b"\r\n\r\n") {
            head.push(socket.read_u8().await.unwrap());
        }
        socket
            .write_all(
                format!(
                    "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                    body.len()
                )
                .as_bytes(),
            )
            .await
            .unwrap();
        socket.write_all(body).await.unwrap();
        String::from_utf8(head).unwrap()
    }

    fn bound() -> Binding {
        Binding {
            peer: own_uid(),
            healthchecks: Some("hc-key".into()),
            healthchecks_host: Some("healthchecks.example.org".into()),
            grafana: Some("dXNlcjpwYXNz".into()),
            pocket_id: Some("pid-key".into()),
            exits: vec!["gluetun".into()],
            intercept: Some("intercept:8082".into()),
        }
    }

    /// One read through `serve`, against a local upstream: the request head
    /// the service saw and the reply the controller got.
    async fn exchange(binding: Binding, read: Read, body: &'static [u8]) -> (String, Vec<u8>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap().to_string();
        let (mut core, reader) = UnixStream::pair().unwrap();
        let job =
            tokio::spawn(async move { serve(reader, &binding, |_| Some(address.clone())).await });
        core.write_all(&read.frame()).await.unwrap();
        let head = upstream(&listener, body).await;
        let mut reply = Vec::new();
        core.read_to_end(&mut reply).await.unwrap();
        job.await.unwrap().unwrap();
        (head, reply)
    }

    /// The header names a request carried.
    fn names(head: &str) -> Vec<String> {
        head.lines()
            .skip(1)
            .filter(|l| !l.is_empty())
            .map(|l| l.split(':').next().unwrap().to_ascii_lowercase())
            .collect()
    }

    /// Whatever the read, the reader sends the request line, `host`,
    /// `connection` and that service's one credential: never a header an
    /// auth proxy sets, which healthchecks (and any service behind the
    /// forward-auth gate) would take as a signed-in user.
    #[tokio::test]
    async fn every_read_sends_its_credential_and_no_auth_proxy_header() {
        const PROXY: [&str; 8] = [
            "x-forwarded-email",
            "x-forwarded-user",
            "x-forwarded-preferred-username",
            "x-forwarded-groups",
            "x-forwarded-for",
            "x-auth-request-email",
            "x-auth-request-user",
            "remote-user",
        ];
        for read in daedalus_queries::services::ALL {
            let (head, _) = exchange(bound(), read, b"{}").await;
            let names = names(&head);
            let expected: &[&str] = match read.service() {
                Service::Grafana => &["host", "connection", "authorization"],
                // An exit's control server: no credential at all.
                Service::Exit(_) | Service::Intercept => &["host", "connection"],
                _ => &["host", "connection", "x-api-key"],
            };
            assert_eq!(names, expected, "{read:?}: {head}");
            for name in &names {
                assert!(!PROXY.contains(&name.as_str()), "{read:?}: {name}");
                assert!(!name.starts_with("x-forwarded-"), "{read:?}: {name}");
                assert!(outbound::SENT.contains(&name.as_str()), "{read:?}: {name}");
            }
            assert!(head.starts_with(&format!("GET {} HTTP/1.1\r\n", read.path())));
        }
        let (head, _) = exchange(bound(), Read::Checks, b"{}").await;
        assert!(head.contains("host: healthchecks.example.org\r\n"));
        assert!(head.contains("x-api-key: hc-key\r\n"));
        let (head, _) = exchange(bound(), Read::Rules, b"{}").await;
        assert!(head.contains("authorization: Basic dXNlcjpwYXNz\r\n"));
    }

    #[tokio::test]
    async fn the_reply_is_the_projection() {
        let (_, reply) = exchange(
            bound(),
            Read::Health,
            br#"{"commit":"abc","database":"ok","version":"12.3.1"}"#,
        )
        .await;
        assert_eq!(reply, br#"{"version":"12.3.1"}"#);
    }

    #[tokio::test]
    async fn no_key_no_name_another_uid_or_frame_reads_nothing() {
        // No key: null, and nothing dialled (the address refuses).
        let (mut core, reader) = UnixStream::pair().unwrap();
        core.write_all(&Read::Clients.frame()).await.unwrap();
        let binding = Binding {
            peer: own_uid(),
            ..Binding::default()
        };
        serve(reader, &binding, |_| Some("127.0.0.1:9".into()))
            .await
            .unwrap();
        let mut reply = Vec::new();
        core.read_to_end(&mut reply).await.unwrap();
        assert_eq!(reply, b"null");
        // healthchecks without the name it serves: null.
        let (mut core, reader) = UnixStream::pair().unwrap();
        core.write_all(&Read::Checks.frame()).await.unwrap();
        let binding = Binding {
            healthchecks_host: None,
            ..bound()
        };
        serve(reader, &binding, |_| Some("127.0.0.1:9".into()))
            .await
            .unwrap();
        let mut reply = Vec::new();
        core.read_to_end(&mut reply).await.unwrap();
        assert_eq!(reply, b"null");
        // An exit past the list: null, nothing dialled.
        assert_eq!(address(&bound(), Service::Exit(1)), None);
        assert_eq!(
            address(&bound(), Service::Exit(0)).as_deref(),
            Some("gluetun:8000")
        );
        assert_eq!(
            address(&bound(), Service::Intercept).as_deref(),
            Some("intercept:8082")
        );
        assert_eq!(address(&Binding::default(), Service::Intercept), None);
        for bad in [
            "intercept",
            "intercept:0",
            "a.b:80",
            "intercept:8082/x",
            "user@h:1",
        ] {
            assert_eq!(container_address(bad), None, "{bad}");
        }
        let (mut core, reader) = UnixStream::pair().unwrap();
        core.write_all(&Read::PublicIp(1).frame()).await.unwrap();
        let at = bound();
        serve(reader, &bound(), move |s| address(&at, s))
            .await
            .unwrap();
        let mut reply = Vec::new();
        core.read_to_end(&mut reply).await.unwrap();
        assert_eq!(reply, b"null");
        // Another uid, an unknown frame: refused unread.
        for (binding, frame) in [
            (
                Binding {
                    peer: own_uid().wrapping_add(1),
                    ..bound()
                },
                Read::Rules.frame(),
            ),
            (bound(), *b"SVC\nnot a read!!"),
        ] {
            let (mut core, reader) = UnixStream::pair().unwrap();
            core.write_all(&frame).await.unwrap();
            serve(reader, &binding, |_| Some("127.0.0.1:9".into()))
                .await
                .unwrap();
            let mut reply = Vec::new();
            let _ = core.read_to_end(&mut reply).await;
            assert!(reply.is_empty());
        }
    }

    #[test]
    fn a_key_file_is_one_line_of_key_characters() {
        let dir = std::env::temp_dir().join(format!("services-keys-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("ok"), "abc_DEF-0.9+/=\n").unwrap();
        std::fs::write(dir.join("two"), "abc\nX-Forwarded-Email: a@b").unwrap();
        std::fs::write(dir.join("empty"), "").unwrap();
        assert_eq!(key(&dir, "ok").as_deref(), Some("abc_DEF-0.9+/="));
        assert_eq!(key(&dir, "two"), None);
        assert_eq!(key(&dir, "empty"), None);
        assert_eq!(key(&dir, "missing"), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A Pocket ID stand-in: answers each connection with the next of
    /// `answers` (None: closes it unanswered), and hands back every request
    /// it saw, head and body.
    fn pocket_id(
        answers: Vec<Option<(u16, &'static str)>>,
    ) -> (String, std::sync::mpsc::Receiver<Vec<u8>>) {
        use std::io::{Read as _, Write as _};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for answer in answers {
                let (mut socket, _) = listener.accept().unwrap();
                let mut seen = Vec::new();
                let mut buf = [0; 65536];
                // The head, then as many body bytes as it announced.
                loop {
                    let n = socket.read(&mut buf).unwrap();
                    seen.extend_from_slice(&buf[..n]);
                    let text = String::from_utf8_lossy(&seen).to_string();
                    if let Some(end) = text.find("\r\n\r\n") {
                        let length = text[..end]
                            .lines()
                            .find_map(|l| {
                                l.to_ascii_lowercase()
                                    .strip_prefix("content-length: ")
                                    .map(|v| v.trim().parse::<usize>().unwrap())
                            })
                            .unwrap_or(0);
                        if seen.len() >= end + 4 + length {
                            break;
                        }
                    }
                    if n == 0 {
                        break;
                    }
                }
                tx.send(seen).unwrap();
                if let Some((status, body)) = answer {
                    let _ = socket.write_all(
                        format!(
                            "HTTP/1.1 {status} X\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                            body.len()
                        )
                        .as_bytes(),
                    );
                }
            }
        });
        (base, rx)
    }

    async fn door(
        op: Op,
        request: account::Request,
        key: Option<&str>,
        base: &str,
    ) -> io::Result<account::Reply> {
        let (mut core, mut reader) = UnixStream::pair().unwrap();
        core.write_all(&request.encode().unwrap()).await.unwrap();
        account_door(&mut reader, op, key, base).await
    }
    fn get(id: &str) -> account::Request {
        account::Request {
            op: Op::Get,
            id: id.into(),
            body: vec![],
            content_type: None,
        }
    }

    #[tokio::test]
    async fn the_account_door_sends_the_fixed_request_and_its_key_alone() {
        const ID: &str = "3f1c2b9e-0d4a-4c8e-9b1f-6a7d5e2c4b10";
        let (base, seen) = pocket_id(vec![Some((200, r#"{"id":"x"}"#))]);
        let reply = door(Op::Get, get(ID), Some("pid-key"), &base)
            .await
            .unwrap();
        assert_eq!(
            reply,
            account::Reply::Answered {
                status: 200,
                body: br#"{"id":"x"}"#.to_vec()
            }
        );
        let head = String::from_utf8(seen.recv().unwrap()).unwrap();
        assert!(
            head.starts_with(&format!("GET /api/admin/users/{ID} HTTP/1.1\r\n")),
            "{head}"
        );
        let lower = head.to_ascii_lowercase();
        assert!(lower.contains("x-api-key: pid-key\r\n"));
        assert!(!lower.contains("x-forwarded-"));
        // A save is one PUT of the body as given.
        let (base, seen) = pocket_id(vec![Some((200, "{}"))]);
        let save = account::Request {
            op: Op::Save,
            id: ID.into(),
            body: br#"{"username":"ana"}"#.to_vec(),
            content_type: None,
        };
        door(Op::Save, save, Some("pid-key"), &base).await.unwrap();
        let sent = String::from_utf8(seen.recv().unwrap()).unwrap();
        assert!(sent.starts_with(&format!("PUT /api/admin/users/{ID} HTTP/1.1\r\n")));
        assert!(sent
            .to_ascii_lowercase()
            .contains("content-type: application/json\r\n"));
        assert!(sent.ends_with(r#"{"username":"ana"}"#));
        // A picture is a form; a reset a DELETE.
        let (base, seen) = pocket_id(vec![Some((204, "")), Some((204, ""))]);
        let picture = account::Request {
            op: Op::PictureSave,
            id: ID.into(),
            body: b"PNGBYTES".to_vec(),
            content_type: Some("image/png"),
        };
        door(Op::PictureSave, picture, Some("k"), &base)
            .await
            .unwrap();
        let sent = String::from_utf8(seen.recv().unwrap()).unwrap();
        assert!(sent.starts_with(&format!(
            "PUT /api/admin/users/{ID}/profile-picture HTTP/1.1\r\n"
        )));
        assert!(sent
            .contains("filename=\"picture.png\"\r\nContent-Type: image/png\r\n\r\nPNGBYTES\r\n"));
        let reset = account::Request {
            op: Op::PictureReset,
            ..get(ID)
        };
        door(Op::PictureReset, reset, Some("k"), &base)
            .await
            .unwrap();
        let sent = String::from_utf8(seen.recv().unwrap()).unwrap();
        assert!(sent.starts_with(&format!(
            "DELETE /api/admin/users/{ID}/profile-picture HTTP/1.1\r\n"
        )));
        // The picture itself: a GET of the public path, with the key alone;
        // its answer leads with the content type Pocket ID gave (none here).
        let (base, seen) = pocket_id(vec![Some((200, "PNGBYTES"))]);
        let picture = account::Request {
            op: Op::Picture,
            ..get(ID)
        };
        let reply = door(Op::Picture, picture, Some("k"), &base).await.unwrap();
        assert_eq!(
            reply,
            account::Reply::Answered {
                status: 200,
                body: b"\nPNGBYTES".to_vec()
            }
        );
        let sent = String::from_utf8(seen.recv().unwrap()).unwrap();
        assert!(sent.starts_with(&format!(
            "GET /api/users/{ID}/profile-picture.png HTTP/1.1\r\n"
        )));
        assert!(sent.to_ascii_lowercase().contains("x-api-key: k\r\n"));
    }

    #[tokio::test]
    async fn a_read_tries_again_a_write_never_and_no_key_dials_nothing() {
        // The first two connections close unanswered: the third answers.
        let (base, seen) = pocket_id(vec![None, None, Some((404, r#"{"detail":"no"}"#))]);
        let reply = door(Op::Get, get("abc"), Some("k"), &base).await.unwrap();
        assert_eq!(
            reply,
            account::Reply::Answered {
                status: 404,
                body: br#"{"detail":"no"}"#.to_vec()
            }
        );
        assert_eq!(seen.try_iter().count(), 3);
        let (base, seen) = pocket_id(vec![None, Some((200, "{}"))]);
        let save = account::Request {
            op: Op::Save,
            id: "abc".into(),
            body: b"{}".to_vec(),
            content_type: None,
        };
        assert_eq!(
            door(Op::Save, save, Some("k"), &base).await.unwrap(),
            account::Reply::Silent
        );
        assert!(!seen.recv().unwrap().is_empty());
        assert!(seen.try_recv().is_err(), "one attempt only");
        assert_eq!(
            door(Op::Get, get("abc"), None, "http://127.0.0.1:9")
                .await
                .unwrap(),
            account::Reply::NoKey
        );
        // A request the door does not send is no request at all.
        let (mut core, mut reader) = UnixStream::pair().unwrap();
        let mut bad = 4u32.to_be_bytes().to_vec();
        bad.extend_from_slice(b"../x");
        core.write_all(&bad).await.unwrap();
        assert!(
            account_door(&mut reader, Op::Get, Some("k"), "http://127.0.0.1:9")
                .await
                .is_err()
        );
    }

    fn own_uid() -> u32 {
        use std::os::unix::fs::MetadataExt;
        std::fs::metadata("/proc/self").unwrap().uid()
    }
}
