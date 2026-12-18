//! The modules reader (waves 6.1.4 and 6.1.5): the service reads of the
//! module tabs (`daedalus_queries::service::reader`), each sent to one fixed
//! service with that service's own key, over private internal bridges the
//! host gives this container alone with the services it reads: a pair
//! bridge of its own to an isolated app (one that trusts an identity header),
//! a shared one to the rest (`nix/stacks/daedalus/modules-reader.nix`).
//!
//! Where each service is comes from `DAEDALUS_MODULES_SERVICES`
//! (`id=name:port`, comma-separated; `id=name:port@host` where the service
//! serves only its published name); each key is a file the host renders into
//! `/run/binding/<id>`, read once at start. A service that is not bound is
//! never dialled, and a credentialed one without its key is not either: its
//! GETs read as unanswered. Each request is one JSON line naming a read and
//! the controller's clock, and only the controller may ask; only the
//! projection goes back.
//!
//! What goes out is the fixed GET, `host`, `connection` and that service's
//! one credential: never a header an auth proxy sets, which a header-trusting
//! app on the pair bridge would take as a signed-in user.
//!
//! A read can take follow-up rounds (`Read::follow`): Seerr's titles, four at
//! a time, and n8n's executions cursor. The host instance
//! (`--modules-host-reader`) answers the reads of the services on the host's
//! own network, dialled on the loopback with keys from systemd's credentials.
use daedalus_queries::service::reader::{Auth, Read, Request, Service, BODY, REPLY, ROUNDS};
use http_body_util::{BodyExt, Empty, Limited};
use hyper::{
    body::Bytes,
    header::{HeaderName, HeaderValue},
    Request as HttpRequest, StatusCode,
};
use hyper_util::rt::TokioIo;
use std::{collections::BTreeMap, io, path::Path, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::{TcpStream, UnixStream},
    time::timeout,
};

pub(super) const SOCKET: &str = "/run/queries/modules.sock";

/// The host instance (`--modules-host-reader`): a dynamic user in the host's
/// own network namespace, for the services only the host reaches (Home
/// Assistant runs on the host's network). It dials the loopback alone, and
/// its keys are the credentials systemd hands it.
pub(super) const HOST_SOCKET: &str = "/run/daedalus-modules-host/modules.sock";

/// A bound service: where it is dialled, the name it is asked for, its key.
#[derive(Clone, Debug, Default, PartialEq)]
struct Bound {
    address: String,
    host: Option<String>,
    key: Option<String>,
}

#[derive(Default)]
struct Binding {
    /// The only uid whose connections are answered: the controller's, as
    /// this container sees it.
    peer: u32,
    /// The host instance: answers the reads `Read::on_host` names, and no
    /// other; the container answers the rest.
    host: bool,
    services: BTreeMap<&'static str, Bound>,
}

/// A container's name on a bridge: a DNS label.
fn label(name: &str) -> bool {
    let b = name.as_bytes();
    !b.is_empty()
        && b.len() <= 63
        && b[0].is_ascii_lowercase()
        && b.iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-')
}

/// A published name: DNS labels joined by dots, nothing else.
fn hostname(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 253
        && name.split('.').all(|l| {
            !l.is_empty()
                && l.len() <= 63
                && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
}

/// `DAEDALUS_MODULES_SERVICES`: `id=name:port[@host]`, comma-separated, each
/// id a known service once; `None` for anything else.
fn services(
    list: &str,
    loopback: bool,
) -> Option<BTreeMap<&'static str, (String, Option<String>)>> {
    let mut out = BTreeMap::new();
    for entry in list.split(',').filter(|e| !e.is_empty()) {
        let (id, target) = entry.split_once('=')?;
        let service = Service::parse(id)?;
        let (address, host) = match target.split_once('@') {
            Some((address, host)) => (address, Some(host)),
            None => (target, None),
        };
        let (name, port) = address.split_once(':')?;
        // The host instance dials the loopback, the container a bridge name.
        if !(if loopback {
            name == "127.0.0.1"
        } else {
            label(name)
        }) || !port.parse::<u16>().is_ok_and(|p| p > 0)
            || port.starts_with('0')
            || host.is_some_and(|h| !hostname(h))
        {
            return None;
        }
        if out
            .insert(service.id(), (address.to_owned(), host.map(str::to_owned)))
            .is_some()
        {
            return None;
        }
    }
    Some(out)
}

/// One key file: its single line, of key characters only.
fn key(dir: &Path, name: &str) -> Option<String> {
    let text = std::fs::read_to_string(dir.join(name)).ok()?;
    let key = text.trim_end_matches('\n');
    (!key.is_empty()
        && key.len() <= 512
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"+/=_-.:".contains(&b)))
    .then(|| key.to_owned())
}

fn binding(host: bool) -> io::Result<Binding> {
    let peer = std::env::var("DAEDALUS_MODULES_PEER_UID")
        .ok()
        .and_then(|v| v.parse().ok())
        .ok_or_else(|| io::Error::other("no DAEDALUS_MODULES_PEER_UID"))?;
    let listed = services(
        &std::env::var("DAEDALUS_MODULES_SERVICES").unwrap_or_default(),
        host,
    )
    .ok_or_else(|| io::Error::other("invalid DAEDALUS_MODULES_SERVICES"))?;
    let credentials = std::env::var_os("CREDENTIALS_DIRECTORY").map(std::path::PathBuf::from);
    let dir = match (host, &credentials) {
        (false, _) => Path::new("/run/binding"),
        (true, Some(dir)) => dir.as_path(),
        (true, None) => Path::new("/nonexistent"),
    };
    let services = listed
        .into_iter()
        .map(|(id, (address, host))| {
            let key = key(dir, id);
            (id, Bound { address, host, key })
        })
        .collect();
    Ok(Binding {
        peer,
        host,
        services,
    })
}

pub(super) fn daemon(host: bool) -> io::Result<()> {
    let binding = std::sync::Arc::new(binding(host)?);
    let socket = if host { HOST_SOCKET } else { SOCKET };
    super::listener::listen(socket, 4, Duration::from_secs(9), move |client| {
        let binding = binding.clone();
        async move { serve(client, &binding).await }
    })
}

async fn serve(client: UnixStream, binding: &Binding) -> io::Result<()> {
    if client.peer_cred()?.uid() != binding.peer {
        return Ok(());
    }
    let mut client = BufReader::new(client);
    let mut line = Vec::new();
    (&mut client)
        .take(daedalus_queries::service::reader::REQUEST as u64 + 1)
        .read_until(b'\n', &mut line)
        .await?;
    let Some(request) = Request::decode(&line) else {
        return Ok(());
    };
    if request.read.on_host() != binding.host {
        return Ok(());
    }
    let reply = answer(&request, binding).await;
    let mut client = client.into_inner();
    if reply.len() > REPLY {
        return client.write_all(b"null").await;
    }
    client.write_all(&reply).await
}

/// Every GET of the read at once, then each follow-up round the replies call
/// for (`Read::follow`, at most `ROUNDS`), then the projection.
async fn answer(request: &Request, binding: &Binding) -> Vec<u8> {
    let read: Read = request.read;
    let fixed = read.gets().iter().map(|g| (g.service, g.path.to_owned()));
    let mut replies = futures_join(fixed.collect(), binding).await;
    for _ in 0..ROUNDS {
        let borrowed: Vec<Option<&[u8]>> = replies.iter().map(|r| r.as_deref()).collect();
        let calls = read.follow(&borrowed);
        if calls.is_empty() {
            break;
        }
        let next = calls.into_iter().map(|c| (c.service, c.path)).collect();
        replies.extend(futures_join(next, binding).await);
    }
    let borrowed: Vec<Option<&[u8]>> = replies.iter().map(|r| r.as_deref()).collect();
    read.project(request, &borrowed)
}

/// At most this many GETs of one round in flight, as Node's loader pools
/// Seerr's title lookups.
const POOL: usize = 4;

async fn futures_join(gets: Vec<(Service, String)>, binding: &Binding) -> Vec<Option<Bytes>> {
    let mut replies = vec![None; gets.len()];
    let mut tasks = tokio::task::JoinSet::new();
    for (i, (service, path)) in gets.into_iter().enumerate() {
        while tasks.len() >= POOL {
            if let Some(Ok((i, body))) = tasks.join_next().await {
                replies[i] = body;
            }
        }
        let bound = binding.services.get(service.id()).cloned();
        tasks.spawn(async move {
            let body = match bound {
                Some(bound) => fetch(service, &bound, &path).await,
                None => None,
            };
            (i, body)
        });
    }
    while let Some(Ok((i, body))) = tasks.join_next().await {
        replies[i] = body;
    }
    replies
}

/// The credential headers a service is sent with its key; `None` when it
/// takes one and has none (nothing is sent).
fn credential(auth: Auth, key: Option<&str>) -> Option<Vec<(HeaderName, HeaderValue)>> {
    let header = |name: &'static str, value: String| {
        let mut value = HeaderValue::from_str(&value).ok()?;
        value.set_sensitive(true);
        Some((HeaderName::from_static(name), value))
    };
    Some(match (auth, key) {
        (Auth::None, _) => vec![],
        (_, None) => return None,
        (Auth::Header(name), Some(k)) => vec![header(name, k.to_owned())?],
        (Auth::Bearer, Some(k)) => vec![header("authorization", format!("Bearer {k}"))?],
        (Auth::Basic, Some(k)) => vec![header("authorization", format!("Basic {k}"))?],
        (Auth::MediaBrowser, Some(k)) => vec![header(
            "authorization",
            format!("MediaBrowser Token=\"{k}\""),
        )?],
        (Auth::NextcloudToken, Some(k)) => vec![
            header("nc-token", k.to_owned())?,
            (
                HeaderName::from_static("ocs-apirequest"),
                HeaderValue::from_static("true"),
            ),
        ],
    })
}

/// Waits for the connection, growing: a stalled connect is abandoned fast and
/// tried again (wave 3.13), a slow answer is waited out once.
const CONNECT: [u64; 4] = [400, 800, 1_500, 2_500];
const ANSWER: Duration = Duration::from_secs(6);

async fn fetch(service: Service, bound: &Bound, path: &str) -> Option<Bytes> {
    let headers = credential(service.auth(), bound.key.as_deref())?;
    let mut socket = None;
    for ms in CONNECT {
        match timeout(
            Duration::from_millis(ms),
            TcpStream::connect(&bound.address),
        )
        .await
        {
            Ok(Ok(s)) => {
                socket = Some(s);
                break;
            }
            // Refused or unresolvable: the service is not there, no retry.
            Ok(Err(_)) => return None,
            Err(_) => continue,
        }
    }
    let host = bound.host.as_deref().unwrap_or(&bound.address);
    timeout(ANSWER, get(socket?, host, path, &headers))
        .await
        .ok()
        .flatten()
}

async fn get(
    socket: TcpStream,
    host: &str,
    path: &str,
    headers: &[(HeaderName, HeaderValue)],
) -> Option<Bytes> {
    let (mut sender, connection) = hyper::client::conn::http1::Builder::new()
        .max_buf_size(16384)
        .handshake(TokioIo::new(socket))
        .await
        .ok()?;
    let mut request = HttpRequest::get(path)
        .header("host", host)
        .header("connection", "close");
    for (name, value) in headers {
        request = request.header(name, value);
    }
    let request = request.body(Empty::<Bytes>::new()).ok()?;
    let read = async {
        let response = sender.send_request(request).await.ok()?;
        if response.status() != StatusCode::OK {
            return None;
        }
        Limited::new(response.into_body(), BODY)
            .collect()
            .await
            .ok()?
            .to_bytes()
            .into()
    };
    tokio::pin!(read);
    tokio::select! {
        result = &mut read => result,
        result = connection => { result.ok()?; read.await }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use daedalus_queries::service::reader::{READS, SERVICES};
    use tokio::net::TcpListener;

    /// Answers each connection with `body` until dropped, sending back every
    /// request head it saw.
    async fn upstream(
        listener: TcpListener,
        body: &'static [u8],
        heads: tokio::sync::mpsc::UnboundedSender<String>,
    ) {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let heads = heads.clone();
            tokio::spawn(async move {
                let mut head = Vec::new();
                while !head.ends_with(b"\r\n\r\n") {
                    let Ok(b) = socket.read_u8().await else {
                        return;
                    };
                    head.push(b);
                }
                let _ = heads.send(String::from_utf8(head).unwrap());
                let _ = socket
                    .write_all(
                        format!(
                            "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                            body.len()
                        )
                        .as_bytes(),
                    )
                    .await;
                let _ = socket.write_all(body).await;
            });
        }
    }

    fn own_uid() -> u32 {
        use std::os::unix::fs::MetadataExt;
        std::fs::metadata("/proc/self").unwrap().uid()
    }

    /// Every service bound to one local upstream, each with a key.
    fn bound(address: &str) -> Binding {
        Binding {
            peer: own_uid(),
            host: false,
            services: SERVICES
                .into_iter()
                .map(|s| {
                    (
                        s.id(),
                        Bound {
                            address: address.to_owned(),
                            host: (s == Service::Nextcloud).then(|| "cloud.example.org".into()),
                            key: Some(format!("{}-key", s.id())),
                        },
                    )
                })
                .collect(),
        }
    }

    async fn exchange(binding: &Binding, read: Read) -> Vec<u8> {
        let (mut core, reader) = UnixStream::pair().unwrap();
        let request = Request {
            read,
            now: 1_709_251_200_000,
            offset: 0,
        };
        core.write_all(&request.encode()).await.unwrap();
        serve(reader, binding).await.unwrap();
        let mut reply = Vec::new();
        core.read_to_end(&mut reply).await.unwrap();
        reply
    }

    /// The header names a request carried.
    fn names(head: &str) -> Vec<String> {
        head.lines()
            .skip(1)
            .filter(|l| !l.is_empty())
            .map(|l| l.split(':').next().unwrap().to_ascii_lowercase())
            .collect()
    }

    /// Whatever the read, each GET carries the request line, `host`,
    /// `connection` and its service's credential: never a header an auth
    /// proxy sets, which grocy, Calibre-Web and the knowledge base (each
    /// trusting one on its bridges) would take as a signed-in user.
    #[tokio::test]
    async fn every_get_sends_its_credential_and_no_auth_proxy_header() {
        const PROXY: [&str; 9] = [
            "x-forwarded-email",
            "x-forwarded-user",
            "x-forwarded-preferred-username",
            "x-forwarded-groups",
            "x-forwarded-for",
            "x-auth-request-email",
            "x-auth-request-user",
            "remote-user",
            "x-webauth-user",
        ];
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap().to_string();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let server = tokio::spawn(upstream(listener, b"{}", tx));
        let binding = bound(&address);
        for read in READS {
            let one = Binding {
                host: read.on_host(),
                ..bound(&address)
            };
            exchange(&one, read).await;
            for g in read.gets() {
                let head = rx.recv().await.unwrap();
                let first = head.lines().next().unwrap();
                let path = first
                    .strip_prefix("GET ")
                    .and_then(|r| r.strip_suffix(" HTTP/1.1"))
                    .unwrap();
                let got = read
                    .gets()
                    .iter()
                    .find(|x| x.path == path)
                    .unwrap_or_else(|| panic!("{read:?}: {path}"));
                let names = names(&head);
                let expected: Vec<&str> = match got.service.auth() {
                    Auth::None => vec!["host", "connection"],
                    Auth::Header(name) => vec!["host", "connection", name],
                    Auth::NextcloudToken => {
                        vec!["host", "connection", "nc-token", "ocs-apirequest"]
                    }
                    Auth::Bearer | Auth::Basic | Auth::MediaBrowser => {
                        vec!["host", "connection", "authorization"]
                    }
                };
                assert_eq!(names, expected, "{read:?} {g:?}: {head}");
                for name in &names {
                    assert!(!PROXY.contains(&name.as_str()), "{read:?}: {name}");
                    assert!(!name.starts_with("x-forwarded-"), "{read:?}: {name}");
                }
                if got.service == Service::Nextcloud {
                    assert!(head.contains("host: cloud.example.org\r\n"));
                    assert!(head.contains("nc-token: nextcloud-key\r\n"));
                } else {
                    assert!(head.contains(&format!("host: {address}\r\n")));
                }
            }
        }
        let jellyfin = {
            exchange(&binding, Read::Jellyfin).await;
            let mut heads = vec![];
            for _ in 0..4 {
                heads.push(rx.recv().await.unwrap());
            }
            heads
        };
        assert!(jellyfin
            .iter()
            .all(|h| h.contains("authorization: MediaBrowser Token=\"jellyfin-key\"\r\n")));
        exchange(&binding, Read::Pantry).await;
        for _ in 0..5 {
            assert!(rx
                .recv()
                .await
                .unwrap()
                .contains("grocy-api-key: grocy-key\r\n"));
        }
        server.abort();
    }

    #[tokio::test]
    async fn the_reply_is_the_projection() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap().to_string();
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let server = tokio::spawn(upstream(
            listener,
            br#"{"version":"1.2.3","status":"UP","private":"x"}"#,
            tx,
        ));
        let reply = exchange(&bound(&address), Read::Tools).await;
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&reply).unwrap(),
            serde_json::json!({"data":{"version":"1.2.3","status":"UP"},"unavailable":[]})
        );
        server.abort();
    }

    #[tokio::test]
    async fn unbound_keyless_another_uid_or_request_reads_nothing() {
        // Not bound: nothing dialled, every GET unanswered.
        let none = Binding {
            peer: own_uid(),
            ..Binding::default()
        };
        let reply: serde_json::Value =
            serde_json::from_slice(&exchange(&none, Read::Tools).await).unwrap();
        assert_eq!(reply["unavailable"], serde_json::json!(["status"]));
        // A credentialed service without its key: not dialled (port 9 would
        // refuse anyway; the reply says unanswered either way).
        let mut keyless = bound("127.0.0.1:9");
        for b in keyless.services.values_mut() {
            b.key = None;
        }
        assert_eq!(credential(Auth::Header("x-api-key"), None), None);
        assert_eq!(credential(Auth::None, None), Some(vec![]));
        let reply: serde_json::Value =
            serde_json::from_slice(&exchange(&keyless, Read::Pantry).await).unwrap();
        assert_eq!(reply["unavailable"].as_array().unwrap().len(), 5);
        // Another uid, an unknown request: refused unread.
        for (binding, line) in [
            (
                Binding {
                    peer: own_uid().wrapping_add(1),
                    ..bound("127.0.0.1:9")
                },
                Request {
                    read: Read::Tools,
                    now: 1_709_251_200_000,
                    offset: 0,
                }
                .encode(),
            ),
            (bound("127.0.0.1:9"), b"{\"read\":\"grafana\"}\n".to_vec()),
            // A host read at the container, a container read at the host.
            (
                bound("127.0.0.1:9"),
                Request {
                    read: Read::House,
                    now: 1_709_251_200_000,
                    offset: 0,
                }
                .encode(),
            ),
            (
                Binding {
                    host: true,
                    ..bound("127.0.0.1:9")
                },
                Request {
                    read: Read::Tools,
                    now: 1_709_251_200_000,
                    offset: 0,
                }
                .encode(),
            ),
            (bound("127.0.0.1:9"), vec![b'x'; 4096]),
        ] {
            let (mut core, reader) = UnixStream::pair().unwrap();
            core.write_all(&line).await.unwrap();
            serve(reader, &binding).await.unwrap();
            let mut reply = Vec::new();
            let _ = core.read_to_end(&mut reply).await;
            assert!(reply.is_empty());
        }
    }

    #[test]
    fn the_binding_is_known_services_at_container_names() {
        let s = services(
            "grocy=grocy:80,nextcloud=nextcloud-app:80@cloud.example.org",
            false,
        )
        .unwrap();
        assert_eq!(s["grocy"], ("grocy:80".into(), None));
        assert_eq!(
            s["nextcloud"],
            ("nextcloud-app:80".into(), Some("cloud.example.org".into()))
        );
        assert_eq!(services("", false), Some(BTreeMap::new()));
        for bad in [
            "grafana=grafana:3000",
            "grocy=grocy",
            "grocy=grocy:0",
            "grocy=grocy:080",
            "grocy=Grocy:80",
            "grocy=a.b:80",
            "grocy=grocy:80,grocy=grocy:81",
            "grocy=grocy:80@bad host",
            "grocy=user@grocy:80",
        ] {
            assert_eq!(services(bad, false), None, "{bad}");
        }
        // The host instance dials the loopback and nothing else.
        assert_eq!(
            services("home-assistant=127.0.0.1:8123", true).unwrap()["home-assistant"],
            ("127.0.0.1:8123".into(), None)
        );
        for bad in [
            "home-assistant=hass:8123",
            "home-assistant=192.168.1.2:8123",
        ] {
            assert_eq!(services(bad, true), None, "{bad}");
        }
        assert_eq!(services("home-assistant=127.0.0.1:8123", false), None);
    }

    #[test]
    fn a_key_file_is_one_line_of_key_characters() {
        let dir = std::env::temp_dir().join(format!("modules-keys-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("ok"), "abc_DEF-0.9+/=\n").unwrap();
        std::fs::write(dir.join("two"), "abc\nRemote-User: admin").unwrap();
        std::fs::write(dir.join("quote"), "a\"b").unwrap();
        assert_eq!(key(&dir, "ok").as_deref(), Some("abc_DEF-0.9+/="));
        assert_eq!(key(&dir, "two"), None);
        assert_eq!(key(&dir, "quote"), None);
        assert_eq!(key(&dir, "missing"), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
