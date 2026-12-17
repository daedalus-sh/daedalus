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
use super::outbound::{self, Credential};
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
    super::listener::listen(SOCKET, 4, Duration::from_secs(8), move |client| {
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

    fn own_uid() -> u32 {
        use std::os::unix::fs::MetadataExt;
        std::fs::metadata("/proc/self").unwrap().uid()
    }
}
