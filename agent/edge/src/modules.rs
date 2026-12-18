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
//!
//! It serves declared calls too (D19, `daedalus_queries::service::calls`):
//! a module's own GETs, from the table nix renders from each module's
//! declaration (`DAEDALUS_MODULES_CALLS`), each service's key in
//! `/run/binding/<module>.<name>`. A call line names the module, the call
//! and its inputs; the answer goes back cut to the declared fields.
use daedalus_queries::service::calls::{self, CallRequest, Table, CALL_REQUEST};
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
    /// The declared calls, and the services of this instance's own (the
    /// host instance's are `on_host`) with their keys, by id.
    calls: Table,
    called: BTreeMap<String, Bound>,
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
            // Or a VPN exit's end of its private link: a private address.
            label(name)
                || name
                    .parse::<std::net::Ipv4Addr>()
                    .is_ok_and(|a| a.is_private() && a.to_string() == name)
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
    let calls = match std::env::var_os("DAEDALUS_MODULES_CALLS") {
        None => Table::default(),
        Some(path) => Table::parse(&std::fs::read(path)?)
            .ok_or_else(|| io::Error::other("invalid DAEDALUS_MODULES_CALLS"))?,
    };
    let mut called = BTreeMap::new();
    for (id, service) in &calls.services {
        if service.on_host != host {
            continue;
        }
        let address = &service.address;
        let ok = match address.split_once(':') {
            Some((name, port)) => {
                (if host {
                    name == "127.0.0.1"
                } else {
                    label(name)
                        || name
                            .parse::<std::net::Ipv4Addr>()
                            .is_ok_and(|a| a.is_private() && a.to_string() == name)
                }) && port.parse::<u16>().is_ok_and(|p| p > 0)
                    && !port.starts_with('0')
            }
            None => false,
        } && service.host.as_deref().is_none_or(hostname);
        if !ok {
            return Err(io::Error::other("invalid declared service"));
        }
        called.insert(
            id.clone(),
            Bound {
                address: address.clone(),
                host: service.host.clone(),
                key: key(dir, id),
            },
        );
    }
    Ok(Binding {
        peer,
        host,
        services,
        calls,
        called,
    })
}

/// Connections served at once; the next is dropped unanswered (listener.rs).
/// Two clients share it: the app's module calls, at most four in flight
/// (app/src/lib/modules/call.ts `IN_FLIGHT`), each its own connection, and
/// the controller's tab reads, one per input, several at once when a tab is
/// compared or filled. Four left a tab of eight calls with half of them null.
const CAPACITY: usize = 8;

pub(super) fn daemon(host: bool) -> io::Result<()> {
    let binding = std::sync::Arc::new(binding(host)?);
    let socket = if host { HOST_SOCKET } else { SOCKET };
    super::listener::listen(socket, CAPACITY, Duration::from_secs(9), move |client| {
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
        .take(CALL_REQUEST as u64 + 1)
        .read_until(b'\n', &mut line)
        .await?;
    let Some(request) = Request::decode(&line) else {
        let Some(call) = CallRequest::decode(&line) else {
            return Ok(());
        };
        let reply = answer_call(&call, binding).await;
        let mut client = client.into_inner();
        if reply.len() > REPLY {
            return client.write_all(b"null").await;
        }
        return client.write_all(&reply).await;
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
    // A read behind a login: the session's cookie becomes the service's key
    // for this read's GETs, and without one no GET is made.
    let opened;
    let binding = match read.session() {
        None => binding,
        Some(service) => {
            let bound = binding.services.get(service.id());
            let Some(cookie) = (match bound {
                Some(bound) => {
                    login(
                        bound,
                        daedalus_queries::service::reader::SESSION_LOGIN,
                        "username",
                        "password",
                        "SID",
                    )
                    .await
                }
                None => None,
            }) else {
                return read.project(request, &[]);
            };
            let mut services = binding.services.clone();
            if let Some(b) = services.get_mut(service.id()) {
                b.key = Some(cookie);
            }
            opened = Binding {
                peer: binding.peer,
                host: binding.host,
                services,
                ..Binding::default()
            };
            &opened
        }
    };
    let fixed = read.calls(request).into_iter().map(|c| (c.service, c.path));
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

/// One declared call: the declared GET to its service, with its key sent
/// as the service declares (after its login, for a form login), the answer
/// cut to the declared fields. `null` for a call not declared, of another
/// instance, without its key, or unanswered.
async fn answer_call(request: &CallRequest, binding: &Binding) -> Vec<u8> {
    let value = call(request, binding)
        .await
        .unwrap_or(serde_json::Value::Null);
    serde_json::to_vec(&value).unwrap_or_else(|_| b"null".to_vec())
}

async fn call(request: &CallRequest, binding: &Binding) -> Option<serde_json::Value> {
    let (id, service, declared, path) = binding.calls.resolve(request)?;
    let bound = binding.called.get(id)?;
    let mut headers = Vec::new();
    for (name, value) in &service.headers {
        headers.push((
            HeaderName::from_bytes(name.as_bytes()).ok()?,
            HeaderValue::from_str(value).ok()?,
        ));
    }
    let secret = |name: &str, value: String| {
        let mut value = HeaderValue::from_str(&value).ok()?;
        value.set_sensitive(true);
        Some((HeaderName::from_bytes(name.as_bytes()).ok()?, value))
    };
    let key = || bound.key.as_deref();
    match &service.auth {
        calls::Auth::None => {}
        calls::Auth::Bearer => headers.push(secret("authorization", format!("Bearer {}", key()?))?),
        calls::Auth::Basic => headers.push(secret("authorization", format!("Basic {}", key()?))?),
        calls::Auth::Header { name } => headers.push(secret(name, key()?.to_owned())?),
        calls::Auth::Template { name, template } => {
            headers.push(secret(name, template.replacen("{key}", key()?, 1))?)
        }
        calls::Auth::FormLogin {
            path,
            user,
            password,
            cookie,
        } => {
            let session = login(bound, path, user, password, cookie).await?;
            headers.push(secret("cookie", session)?);
        }
    }
    let socket = connect(bound).await?;
    let host = bound.host.as_deref().unwrap_or(&bound.address);
    let body = timeout(ANSWER, get(socket, host, &path, &headers, declared.text))
        .await
        .ok()
        .flatten()?;
    match declared.text {
        Some(n) => Some(calls::text(&body, n)),
        None => calls::cut(&body, &declared.fields),
    }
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
        // The session's cookie, put in place of the key by `answer`.
        (Auth::Session, Some(k)) => vec![header("cookie", k.to_owned())?],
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
    let socket = connect(bound).await?;
    let host = bound.host.as_deref().unwrap_or(&bound.address);
    timeout(
        ANSWER,
        get(socket, host, path, &headers, service.head(path)),
    )
    .await
    .ok()
    .flatten()
}

/// Standard base64, padded: the session key (`user:password`).
fn unbase64(text: &str) -> Option<Vec<u8>> {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let bytes = text.as_bytes();
    if bytes.is_empty() || !bytes.len().is_multiple_of(4) {
        return None;
    }
    let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
    for (n, chunk) in bytes.chunks(4).enumerate() {
        let last = n == bytes.len() / 4 - 1;
        let pad = chunk.iter().rev().take_while(|&&b| b == b'=').count();
        if pad > 2 || (pad > 0 && !last) {
            return None;
        }
        let mut v = 0u32;
        for &b in &chunk[..4 - pad] {
            v = v << 6 | ALPHABET.iter().position(|&a| a == b)? as u32;
        }
        v <<= 6 * pad as u32;
        out.extend_from_slice(&v.to_be_bytes()[1..4 - pad]);
    }
    Some(out)
}

/// A form login (`Auth::Session`, a declared `form-login`): one form POST
/// of the user and password the key encodes to `path`, under the form's
/// field names, answered with the session cookie, `<cookie>=…`. Any other
/// answer, a refused password among them (qBittorrent says `Fails.` with no
/// cookie), is no session.
async fn login(
    bound: &Bound,
    path: &str,
    user_field: &str,
    password_field: &str,
    cookie: &str,
) -> Option<String> {
    let key = String::from_utf8(unbase64(bound.key.as_deref()?)?).ok()?;
    let (user, password) = key.split_once(':')?;
    let body = url::form_urlencoded::Serializer::new(String::new())
        .append_pair(user_field, user)
        .append_pair(password_field, password)
        .finish();
    let socket = connect(bound).await?;
    let host = bound.host.as_deref().unwrap_or(&bound.address);
    timeout(ANSWER, post_login(socket, host, path, cookie, body))
        .await
        .ok()
        .flatten()
}

async fn post_login(
    socket: TcpStream,
    host: &str,
    path: &str,
    name: &str,
    body: String,
) -> Option<String> {
    let (mut sender, connection) = hyper::client::conn::http1::Builder::new()
        .max_buf_size(16384)
        .handshake(TokioIo::new(socket))
        .await
        .ok()?;
    let request = HttpRequest::post(path)
        .header("host", host)
        .header("connection", "close")
        .header("content-type", "application/x-www-form-urlencoded")
        // qBittorrent refuses a login whose referer is not its own host.
        .header("referer", format!("http://{host}"))
        .body(http_body_util::Full::new(Bytes::from(body)))
        .ok()?;
    let read = async {
        let response = sender.send_request(request).await.ok()?;
        // qBittorrent 5 answers a login with 204 and no body; 4 answered 200 "Ok.".
        if !response.status().is_success() {
            return None;
        }
        session_cookie(
            response
                .headers()
                .get_all("set-cookie")
                .iter()
                .filter_map(|v| v.to_str().ok()),
            name,
        )
    };
    tokio::pin!(read);
    tokio::select! {
        result = &mut read => result,
        result = connection => { result.ok()?; read.await }
    }
}

/// The session cookie a login handed back, as `name=value`: the one named
/// `name`, or one whose name carries it as an `_`-separated part (qBittorrent 5
/// names its `SID` `QBT_SID_<port>`). Its value stays in the cookie alphabet.
fn session_cookie<'a>(set_cookies: impl Iterator<Item = &'a str>, name: &str) -> Option<String> {
    set_cookies
        .map(|v| v.split(';').next().unwrap_or_default().trim())
        .find_map(|cookie| {
            let (n, value) = cookie.split_once('=')?;
            ((n == name || n.split('_').any(|part| part == name))
                && !value.is_empty()
                && cookie.len() <= 256
                && value
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"+/=_-.".contains(&b)))
            .then(|| cookie.to_owned())
        })
}

/// The connection to a bound service, on the growing ladder.
async fn connect(bound: &Bound) -> Option<TcpStream> {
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
    socket
}

async fn get(
    socket: TcpStream,
    host: &str,
    path: &str,
    headers: &[(HeaderName, HeaderValue)],
    head: Option<usize>,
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
        let Some(keep) = head else {
            return Limited::new(response.into_body(), BODY)
                .collect()
                .await
                .ok()?
                .to_bytes()
                .into();
        };
        // The head alone: read until it is in, then hang up.
        let mut body = response.into_body();
        let mut out = Vec::with_capacity(keep);
        while out.len() < keep {
            match body.frame().await {
                Some(Ok(frame)) => {
                    if let Ok(data) = frame.into_data() {
                        out.extend_from_slice(&data);
                    }
                }
                Some(Err(_)) => return None,
                None => break,
            }
        }
        out.truncate(keep);
        Some(Bytes::from(out))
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

    /// Answers a login with a session cookie when `accept`, `Fails.` with
    /// none otherwise, and any GET with `{}`; sends back each request, its
    /// body included.
    async fn session_upstream(
        listener: TcpListener,
        accept: bool,
        requests: tokio::sync::mpsc::UnboundedSender<String>,
    ) {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let requests = requests.clone();
            tokio::spawn(async move {
                let mut head = Vec::new();
                while !head.ends_with(b"\r\n\r\n") {
                    let Ok(b) = socket.read_u8().await else {
                        return;
                    };
                    head.push(b);
                }
                let head = String::from_utf8(head).unwrap();
                let length = head
                    .lines()
                    .find_map(|l| l.strip_prefix("content-length: "))
                    .map_or(0, |n| n.trim().parse().unwrap());
                let mut body = vec![0; length];
                socket.read_exact(&mut body).await.unwrap();
                let post = head.starts_with("POST ");
                let _ = requests.send(head + &String::from_utf8(body).unwrap());
                // As qBittorrent 5 answers: a login is 204 with an empty body and
                // the session cookie named `QBT_SID_<port>`; a refused one is 200 "Fails.".
                let (status, cookie, answer): (&str, &str, &[u8]) = match (post, accept) {
                    (true, true) => (
                        "204 No Content",
                        "set-cookie: QBT_SID_8090=abc123; HttpOnly; SameSite=Lax; path=/\r\n",
                        b"",
                    ),
                    (true, false) => ("200 OK", "", b"Fails."),
                    (false, _) => ("200 OK", "", b"{}"),
                };
                let _ = socket
                    .write_all(
                        format!(
                            "HTTP/1.1 {status}\r\n{cookie}content-length: {}\r\nconnection: close\r\n\r\n",
                            answer.len()
                        )
                        .as_bytes(),
                    )
                    .await;
                let _ = socket.write_all(answer).await;
            });
        }
    }

    /// qBittorrent: one login with the user and password the key encodes,
    /// then the four GETs with its cookie; a refused login reads nothing more.
    #[tokio::test]
    async fn a_session_read_logs_in_once_and_sends_its_cookie() {
        for accept in [true, false] {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap().to_string();
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
            let server = tokio::spawn(session_upstream(listener, accept, tx));
            let mut binding = bound(&address);
            binding.services.get_mut("qbittorrent").unwrap().key = Some("YWRtaW46cCZzcyB3".into());
            let reply: serde_json::Value =
                serde_json::from_slice(&exchange(&binding, Read::Qbittorrent).await).unwrap();
            let login = rx.recv().await.unwrap();
            assert!(
                login.starts_with("POST /api/v2/auth/login HTTP/1.1\r\n"),
                "{login}"
            );
            assert!(login.contains(&format!("referer: http://{address}\r\n")));
            assert!(login.contains("content-type: application/x-www-form-urlencoded\r\n"));
            assert!(
                login.ends_with("\r\n\r\nusername=admin&password=p%26ss+w"),
                "{login}"
            );
            if accept {
                for _ in 0..4 {
                    let get = rx.recv().await.unwrap();
                    assert!(get.starts_with("GET /api/v2/"), "{get}");
                    assert!(get.contains("cookie: QBT_SID_8090=abc123\r\n"), "{get}");
                    assert!(!get.contains("authorization"));
                }
                assert_eq!(reply["data"]["reachable"], true);
            } else {
                assert_eq!(reply["data"]["reachable"], false);
            }
            assert!(rx.try_recv().is_err());
            server.abort();
        }
        assert_eq!(unbase64("YWRtaW46cCZzcyB3").unwrap(), b"admin:p&ss w");
        assert_eq!(unbase64("YQ==").unwrap(), b"a");
        for bad in ["", "YQ=", "Y===", "YQ==YQ==", "Y!==", "YWJj\n"] {
            assert_eq!(unbase64(bad), None, "{bad:?}");
        }
    }

    /// The cookie by its declared name, plain (qBittorrent 4) or as a part of
    /// the name (qBittorrent 5's `QBT_SID_<port>`); never another cookie, an
    /// empty one, or one outside the cookie alphabet.
    #[test]
    fn a_session_cookie_is_found_by_its_name_or_a_part_of_it() {
        let find = |headers: &[&str]| session_cookie(headers.iter().copied(), "SID");
        assert_eq!(
            find(&["SID=abc; HttpOnly; path=/"]).as_deref(),
            Some("SID=abc")
        );
        assert_eq!(
            find(&["lang=en", "QBT_SID_8090=n4b+g/F=; HttpOnly"]).as_deref(),
            Some("QBT_SID_8090=n4b+g/F=")
        );
        for none in [
            &["SIDE=abc"][..],
            &["QBT_SIDX_8090=abc"],
            &["SID="],
            &["SID=a b"],
            &["lang=en"],
            &[],
        ] {
            assert_eq!(find(none), None, "{none:?}");
        }
    }

    fn declared(address: &str, auth: &str, on_host: bool) -> Binding {
        let table = Table::parse(
            format!(
                r#"{{"services":{{"shelf.api":{{"address":"{address}","on_host":{on_host},"auth":{auth},
                    "headers":{{"ocs-apirequest":"true"}}}}}},
                  "calls":{{"shelf":{{
                    "title":{{"service":"shelf.api","path":"/api/{{kind}}/{{id}}",
                      "inputs":{{"kind":{{"kind":"enum","values":["movie","tv"]}},"id":{{"kind":"int"}}}},
                      "fields":["/title","/seasons/*/n"]}},
                    "version":{{"service":"shelf.api","path":"/version","text":3}}}}}}}}"#
            )
            .as_bytes(),
        )
        .unwrap();
        let called = table
            .services
            .keys()
            .map(|id| {
                (
                    id.clone(),
                    Bound {
                        address: address.to_owned(),
                        host: None,
                        key: Some("YWRtaW46cCZzcyB3".into()),
                    },
                )
            })
            .collect();
        Binding {
            peer: own_uid(),
            host: on_host,
            calls: table,
            called,
            ..Binding::default()
        }
    }

    async fn ask(binding: &Binding, call: &str, inputs: &[(&str, &str)]) -> serde_json::Value {
        let (mut core, reader) = UnixStream::pair().unwrap();
        let request = CallRequest {
            module: "shelf".into(),
            call: call.into(),
            inputs: inputs
                .iter()
                .map(|(a, b)| ((*a).into(), (*b).into()))
                .collect(),
        };
        core.write_all(&request.encode()).await.unwrap();
        serve(reader, binding).await.unwrap();
        let mut out = Vec::new();
        core.read_to_end(&mut out).await.unwrap();
        serde_json::from_slice(&out).unwrap()
    }

    /// A declared call: its path with the inputs put in, the key as the
    /// service declares it beside the fixed headers, and only the declared
    /// fields back; anything not declared, or of the other instance, is
    /// never dialled.
    #[tokio::test]
    async fn a_declared_call_sends_its_key_and_cuts_its_answer() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap().to_string();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let server = tokio::spawn(upstream(
            listener,
            br#"{"title":"A","secret":"k","seasons":[{"n":1,"x":2}]}"#,
            tx,
        ));
        let binding = declared(&address, r#"{"kind":"header","name":"x-api-key"}"#, false);
        let reply = ask(&binding, "title", &[("kind", "tv"), ("id", "7")]).await;
        assert_eq!(reply, serde_json::json!({"title":"A","seasons":[{"n":1}]}));
        let head = rx.recv().await.unwrap();
        assert!(head.starts_with("GET /api/tv/7 HTTP/1.1\r\n"), "{head}");
        assert!(head.contains("x-api-key: YWRtaW46cCZzcyB3\r\n"), "{head}");
        assert!(head.contains("ocs-apirequest: true\r\n"), "{head}");
        assert_eq!(
            ask(&binding, "version", &[]).await,
            serde_json::json!("{\"t")
        );
        rx.recv().await.unwrap();
        for (call, inputs) in [
            ("title", &[("kind", "book"), ("id", "7")][..]),
            ("title", &[("kind", "tv")][..]),
            ("delete", &[][..]),
        ] {
            assert_eq!(ask(&binding, call, inputs).await, serde_json::Value::Null);
        }
        // The host instance does not serve the container's services.
        let host = Binding {
            host: true,
            called: BTreeMap::new(),
            ..declared(&address, r#"{"kind":"none"}"#, false)
        };
        assert_eq!(
            ask(&host, "title", &[("kind", "tv"), ("id", "7")]).await,
            serde_json::Value::Null
        );
        // A template puts the key in its place.
        let binding = declared(
            &address,
            r#"{"kind":"template","name":"authorization","template":"MediaBrowser Token=\"{key}\""}"#,
            false,
        );
        ask(&binding, "title", &[("kind", "movie"), ("id", "1")]).await;
        let head = rx.recv().await.unwrap();
        assert!(
            head.contains("authorization: MediaBrowser Token=\"YWRtaW46cCZzcyB3\"\r\n"),
            "{head}"
        );
        assert!(rx.try_recv().is_err());
        server.abort();
    }

    /// A form login: one POST of the user and password the key encodes, the
    /// declared cookie then the GET's credential; a refused login, no GET.
    #[tokio::test]
    async fn a_declared_form_login_posts_once_then_sends_its_cookie() {
        for accept in [true, false] {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap().to_string();
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
            let server = tokio::spawn(session_upstream(listener, accept, tx));
            let binding = declared(
                &address,
                r#"{"kind":"form-login","path":"/login","user":"username","password":"password","cookie":"SID"}"#,
                false,
            );
            let reply = ask(&binding, "title", &[("kind", "tv"), ("id", "7")]).await;
            let login = rx.recv().await.unwrap();
            assert!(login.starts_with("POST /login HTTP/1.1\r\n"), "{login}");
            assert!(login.ends_with("\r\n\r\nusername=admin&password=p%26ss+w"));
            if accept {
                let get = rx.recv().await.unwrap();
                assert!(get.contains("cookie: QBT_SID_8090=abc123\r\n"), "{get}");
                assert_eq!(reply, serde_json::json!({}));
            } else {
                assert_eq!(reply, serde_json::Value::Null);
            }
            assert!(rx.try_recv().is_err());
            server.abort();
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
            ..Binding::default()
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
            // A session read logs in first: its own test, below.
            if read.session().is_some() {
                continue;
            }
            let one = Binding {
                host: read.on_host(),
                ..bound(&address)
            };
            exchange(&one, read).await;
            let calls = read.calls(&Request {
                read,
                now: 1_709_251_200_000,
                offset: 0,
            });
            for g in &calls {
                let head = rx.recv().await.unwrap();
                let first = head.lines().next().unwrap();
                let path = first
                    .strip_prefix("GET ")
                    .and_then(|r| r.strip_suffix(" HTTP/1.1"))
                    .unwrap();
                let got = calls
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
                    Auth::Session => vec!["host", "connection", "cookie"],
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
        // A VPN tenant, at its exit's end of the private link.
        assert_eq!(
            services("bazarr=10.89.239.2:6767", false).unwrap()["bazarr"],
            ("10.89.239.2:6767".into(), None)
        );
        for bad in [
            "bazarr=8.8.8.8:6767",
            "bazarr=127.0.0.1:6767",
            "bazarr=10.089.239.2:6767",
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
