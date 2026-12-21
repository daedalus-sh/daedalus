//! The deploy reader (wave 6.8.2): GitHub, Vercel, the box's registry and the
//! apps' icon paths, read for the controller's deploy pages from a container
//! of its own (`daedalus-deploy-reader`, `nix/stacks/daedalus/controller.nix`).
//! What it may send is `daedalus_queries::deploy`'s to decide; this file
//! sends exactly that and nothing a caller names beyond it:
//!
//! - GET or a registry manifest HEAD, no proxy, no redirect, a bounded time and body, HTTPS to the
//!   two APIs. The hosts are fixed here; the registry's base and the peer uid
//!   come from nix.
//! - GitHub with the read-only grants the host mints for this container
//!   (`host/deploy-grant.sh` → `/run/binding/github.json`), one per
//!   installation the box trusts, never the primary token: a read names its
//!   installation, the owner's by default. A grant naming any permission
//!   past `metadata`, `contents`, `pages` and `deployments`, or any value but
//!   `read`, is no grant; so is one expired, or one GitHub answered 401 for
//!   (revoked) until a new one is published. A spent quota pauses that
//!   installation's reads until its reset, answering them from the last
//!   refusal without dialing. The same file's installation facts (no token
//!   in them) answer `Ask::Installations`.
//! - Vercel with the box's token, rendered into `/run/binding/vercel-token`
//!   from its one encrypted home and read once at start (a rotation restarts
//!   the container).
//! - The registry anonymously: its access control gives anonymous pull-only.
//! - Icons over the apps network (`http://app-<name>:3000`) or an off-box
//!   site's public `https://<host>`.
use daedalus_queries::deploy::candidate as vercel_candidate;
use daedalus_queries::deploy::{Answer, Ask, BODY, FRAME, GITHUB, ICON_BODY, REPLY, VERCEL};
use serde_json::Value;
use std::{
    collections::HashMap,
    io::{self, Read as _},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt as _, AsyncWriteExt, BufReader},
    net::UnixStream,
};

pub(super) const SOCKET: &str = "/run/queries/deploy.sock";
const BINDING: &str = "/run/binding";
/// One read's time, all of it.
const TIME: Duration = Duration::from_secs(4);
/// The grant names these, each `read`, or it is no grant.
const ALLOWED: [&str; 4] = ["contents", "deployments", "metadata", "pages"];
/// A grant this close to its expiry is not used.
const MARGIN: u64 = 60;
const MAX_GRANT_FILE: u64 = 64 * 1024;
/// The request headers sent, and no other (see the test).
#[cfg(test)]
const SENT: [&str; 6] = [
    "host",
    "user-agent",
    "accept",
    "accept-encoding",
    "authorization",
    "x-github-api-version",
];

/// Where each source is, so the tests can point them at a local server.
#[derive(Clone)]
struct Bases {
    github: String,
    vercel: String,
    registry: Option<String>,
    /// `app-<name>:3000` is reached as `<scheme>://<this with {app}>`.
    app: String,
    site: String,
    https_only: bool,
}

impl Bases {
    fn live(registry: Option<String>) -> Self {
        Bases {
            github: format!("https://{GITHUB}"),
            vercel: format!("https://{VERCEL}"),
            registry,
            app: "http://app-{app}:3000".into(),
            site: "https://{host}".into(),
            // The apps network is plain HTTP; everything else is checked per base.
            https_only: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Grant {
    generation: u64,
    installation: i64,
    token: String,
    expires_at: u64,
}

#[derive(Default)]
struct State {
    /// Grants GitHub refused (401), by generation and installation: not
    /// used again.
    revoked: Vec<(u64, i64)>,
    /// Each installation's spent quota: until when (epoch ms), and its answer.
    paused: HashMap<i64, (i64, Answer)>,
}

struct Reader {
    peer: u32,
    dir: PathBuf,
    vercel: Option<String>,
    bases: Bases,
    state: Mutex<State>,
}

fn now_s() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn token_ok(t: &str) -> bool {
    !t.is_empty()
        && t.len() <= 4096
        && t.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))
}

/// The published file, if it is one this reader reads.
fn published(bytes: &[u8]) -> Option<Value> {
    let v: Value = serde_json::from_slice(bytes).ok()?;
    (v["version"] == 2 && v["grants"].is_array()).then_some(v)
}

/// The grant for `installation` (the owner's when None), if the file holds
/// one this reader may use now.
fn grant(file: &Value, installation: Option<i64>, now: u64) -> Option<Grant> {
    let generation = file["generation"].as_u64()?;
    let g = file["grants"]
        .as_array()?
        .iter()
        .find(|g| match installation {
            None => g["owner"] == true,
            Some(id) => g["installation"].as_i64() == Some(id),
        })?;
    let perms = g["permissions"].as_object()?;
    if perms.is_empty()
        || !perms
            .iter()
            .all(|(k, v)| ALLOWED.contains(&k.as_str()) && v == "read")
    {
        return None;
    }
    let token = g["token"].as_str().filter(|t| token_ok(t))?.to_owned();
    let expires_at = g["expiresAt"].as_u64()?;
    (expires_at > now + MARGIN).then_some(Grant {
        generation,
        installation: g["installation"].as_i64()?,
        token,
        expires_at,
    })
}

fn read_published(dir: &Path) -> Option<Value> {
    let mut bytes = Vec::new();
    std::fs::File::open(dir.join("github.json"))
        .ok()?
        .take(MAX_GRANT_FILE + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > MAX_GRANT_FILE {
        return None;
    }
    published(&bytes)
}

/// The installation facts the file carries, every `token` key dropped
/// wherever it sits: the host's script removes them already, and nothing
/// that crosses the socket may carry one.
fn facts(file: &Value) -> Value {
    fn strip(v: &Value) -> Value {
        match v {
            Value::Object(o) => Value::Object(
                o.iter()
                    .filter(|(k, _)| k.as_str() != "token")
                    .map(|(k, v)| (k.clone(), strip(v)))
                    .collect(),
            ),
            Value::Array(a) => Value::Array(a.iter().map(strip).collect()),
            v => v.clone(),
        }
    }
    let mut out = serde_json::Map::new();
    for k in ["owner", "others", "refused", "lastError", "mintedAt"] {
        if let Some(v) = file.get(k) {
            out.insert(k.into(), strip(v));
        }
    }
    Value::Object(out)
}

/// The Vercel token file: one line of token characters.
fn vercel_token(dir: &Path) -> Option<String> {
    let text = std::fs::read_to_string(dir.join("vercel-token")).ok()?;
    let t = text.trim_end_matches('\n');
    token_ok(t).then(|| t.to_owned())
}

pub(super) fn daemon() -> io::Result<()> {
    let peer = std::env::var("DAEDALUS_DEPLOY_PEER_UID")
        .ok()
        .and_then(|v| v.parse().ok())
        .ok_or_else(|| io::Error::other("no DAEDALUS_DEPLOY_PEER_UID"))?;
    let registry = std::env::var("DAEDALUS_REGISTRY_URL")
        .ok()
        .filter(|u| u.starts_with("https://") && !u[8..].contains(['/', '?', '#', '@']));
    let dir = PathBuf::from(BINDING);
    let reader = Arc::new(Reader {
        peer,
        vercel: vercel_token(&dir),
        dir,
        bases: Bases::live(registry),
        state: Mutex::new(State::default()),
    });
    if reader.vercel.is_none() {
        eprintln!("no Vercel token bound: every Vercel read answers so");
    }
    // 20 s: a Vercel candidate check asks the scopes and then each scope's
    // projects, at TIME apiece; every other ask finishes well inside it.
    super::listener::listen(SOCKET, 8, Duration::from_secs(20), move |client| {
        let reader = reader.clone();
        async move { serve(client, reader).await }
    })
}

async fn serve(client: UnixStream, reader: Arc<Reader>) -> io::Result<()> {
    if client.peer_cred()?.uid() != reader.peer {
        return Ok(());
    }
    let (read, mut write) = client.into_split();
    let mut line = Vec::new();
    BufReader::new(read)
        .take(FRAME as u64 + 1)
        .read_until(b'\n', &mut line)
        .await?;
    let Some(ask) = Ask::decode(&line) else {
        return Ok(());
    };
    let answer = tokio::task::spawn_blocking(move || reader.answer(&ask))
        .await
        .unwrap_or_else(|_| Answer::failed("unreachable"));
    let mut reply = serde_json::to_vec(&answer).unwrap_or_default();
    if reply.len() > REPLY {
        reply = serde_json::to_vec(&Answer::failed("malformed")).unwrap_or_default();
    }
    write.write_all(&reply).await
}

/// A raw GET's outcome.
enum Got {
    Answer {
        status: u16,
        body: Vec<u8>,
        digest: Option<String>,
        remaining: Option<i64>,
        reset: Option<i64>,
        retry_after: Option<i64>,
    },
    Timeout,
    Unreachable,
    TooLarge,
}

const MANIFEST_ACCEPT: &str = "application/vnd.oci.image.manifest.v1+json, application/vnd.docker.distribution.manifest.v2+json, application/vnd.oci.image.index.v1+json, application/vnd.docker.distribution.manifest.list.v2+json";

// A cold Apps list reads several paths per origin. Reuse the transport
// within each policy, keeping grants and request headers per call. ureq
// pools by scheme, host and port. Cookies are disabled in this crate.
fn transport(https: bool) -> &'static ureq::Agent {
    use std::sync::OnceLock;
    static TLS: OnceLock<ureq::Agent> = OnceLock::new();
    static LOCAL: OnceLock<ureq::Agent> = OnceLock::new();
    let pool = if https { &TLS } else { &LOCAL };
    pool.get_or_init(|| {
        ureq::AgentBuilder::new()
            .https_only(https)
            .try_proxy_from_env(false)
            .redirects(0)
            .timeout(TIME)
            .max_idle_connections(16)
            .max_idle_connections_per_host(4)
            .build()
    })
}

fn get(url: &str, accept: &str, auth: Option<&str>, github: bool, cap: usize, https: bool) -> Got {
    get_with_deadline(url, accept, auth, github, cap, https, TIME)
}
fn get_with_deadline(
    url: &str,
    accept: &str,
    auth: Option<&str>,
    github: bool,
    cap: usize,
    https: bool,
    deadline: Duration,
) -> Got {
    let mut req = transport(https)
        .get(url)
        .timeout(deadline)
        .set("Accept", accept);
    if github {
        req = req.set("X-GitHub-Api-Version", "2022-11-28");
    }
    if let Some(token) = auth {
        req = req.set("Authorization", &format!("Bearer {token}"));
    }
    let response = match req.call() {
        Ok(r) | Err(ureq::Error::Status(_, r)) => r,
        Err(ureq::Error::Transport(t)) => {
            return if timed_out(&t) {
                Got::Timeout
            } else {
                Got::Unreachable
            }
        }
    };
    let header = |name: &str| {
        response
            .header(name)
            .and_then(|v| v.trim().parse::<i64>().ok())
    };
    let status = response.status();
    let digest = response
        .header("docker-content-digest")
        .filter(|d| d.len() <= 80)
        .map(str::to_owned);
    let (remaining, reset, retry_after) = (
        header("x-ratelimit-remaining"),
        header("x-ratelimit-reset"),
        header("retry-after"),
    );
    let mut body = Vec::new();
    match response
        .into_reader()
        .take(cap as u64 + 1)
        .read_to_end(&mut body)
    {
        Ok(_) if body.len() > cap => Got::TooLarge,
        Ok(_) => Got::Answer {
            status,
            body,
            digest,
            remaining,
            reset,
            retry_after,
        },
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
            ) =>
        {
            Got::Timeout
        }
        Err(_) => Got::Unreachable,
    }
}

fn timed_out(t: &ureq::Transport) -> bool {
    use std::error::Error;
    let mut source = t.source();
    while let Some(e) = source {
        if let Some(io) = e.downcast_ref::<io::Error>() {
            if matches!(
                io.kind(),
                io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
            ) {
                return true;
            }
        }
        source = e.source();
    }
    false
}

/// Node's `MIN_BACKOFF_MS` (core/github-app.ts).
const MIN_BACKOFF_MS: i64 = 60_000;

/// A GitHub answer as `ghFetch` makes one: the status, the body parsed or
/// null (never `malformed`), and `retryAfterMs` by Node's rule. A
/// `retry-after` that is an HTTP date, not seconds, is read as absent.
fn gh_answer(got: Got, now: i64) -> Answer {
    match got {
        Got::Timeout => Answer::failed("timeout"),
        Got::Unreachable | Got::TooLarge => Answer::failed("unreachable"),
        Got::Answer {
            status,
            body,
            remaining,
            reset,
            retry_after,
            ..
        } => {
            let retry_after_ms = if !matches!(status, 403 | 429) {
                None
            } else if let Some(s) = retry_after {
                Some(MIN_BACKOFF_MS.max(s * 1000))
            } else if remaining == Some(0) {
                Some(MIN_BACKOFF_MS.max(reset.map_or(0, |r| r * 1000 - now)))
            } else {
                (status == 429).then_some(MIN_BACKOFF_MS)
            };
            Answer {
                status: Some(status),
                error: None,
                retry_after_ms,
                digest: None,
                json: serde_json::from_slice(&body).ok(),
                bytes: None,
            }
        }
    }
}

/// A candidate Vercel token's GETs (Settings › Integrations › Vercel ›
/// Replace token), with the candidate as the bearer and nothing kept.
struct VercelCalls<'a> {
    base: &'a str,
    token: &'a str,
}
impl vercel_candidate::Provider for VercelCalls<'_> {
    fn get(&mut self, path: &str) -> vercel_candidate::Got {
        if !daedalus_queries::deploy::vercel_path(path) {
            return Err(None);
        }
        let a = json_answer(get(
            &format!("{}{path}", self.base),
            "application/json",
            Some(self.token),
            false,
            BODY,
            self.base.starts_with("https://"),
        ));
        match (a.status, a.error, a.json) {
            (Some(s), None, Some(json)) if (200..300).contains(&s) => Ok(json),
            (Some(s), None, _) if !(200..300).contains(&s) => Err(Some(s)),
            _ => Err(None),
        }
    }
}

fn now_ms() -> i64 {
    (now_s() * 1000) as i64
}

/// A JSON answer: its status and parsed body (a 2xx whose body is no JSON is
/// `malformed`; a refusal carries its body when it is JSON, as GitHub's
/// message is read).
fn json_answer(got: Got) -> Answer {
    match got {
        Got::Timeout => Answer::failed("timeout"),
        Got::Unreachable => Answer::failed("unreachable"),
        Got::TooLarge => Answer::failed("malformed"),
        Got::Answer {
            status,
            body,
            digest,
            retry_after,
            ..
        } => {
            let json = serde_json::from_slice::<Value>(&body).ok();
            if (200..300).contains(&status) && json.is_none() {
                return Answer {
                    status: Some(status),
                    ..Answer::failed("malformed")
                };
            }
            Answer {
                status: Some(status),
                error: None,
                retry_after_ms: retry_after.map(|s| s * 1000),
                digest,
                json,
                bytes: None,
            }
        }
    }
}

impl Reader {
    fn answer(&self, ask: &Ask) -> Answer {
        let b = &self.bases;
        match ask {
            Ask::Github { path, installation } => self.github(path, *installation),
            Ask::Installations => self.installations(),
            Ask::GithubOwner { path, retry } => json_answer(get_with_deadline(
                &format!("{}{path}", b.github),
                "application/vnd.github+json",
                None,
                true,
                BODY,
                b.github.starts_with("https://"),
                Duration::from_secs(if *retry { 8 } else { 3 }),
            )),
            Ask::GithubAnonymous { path } => json_answer(get(
                &format!("{}{path}", b.github),
                "application/vnd.github+json",
                None,
                true,
                BODY,
                b.github.starts_with("https://"),
            )),
            Ask::Vercel { path } => match &self.vercel {
                None => Answer::failed("no-token"),
                Some(token) => json_answer(get(
                    &format!("{}{path}", b.vercel),
                    "application/json",
                    Some(token),
                    false,
                    BODY,
                    b.vercel.starts_with("https://"),
                )),
            },
            Ask::VercelCandidate { token } => {
                let token = token.0.trim();
                let outcome = if self.vercel.as_deref() == Some(token) {
                    Err("That is the token the box already uses.".to_owned())
                } else {
                    vercel_candidate::check(&mut VercelCalls {
                        base: &b.vercel,
                        token,
                    })
                };
                Answer {
                    json: Some(vercel_candidate::reply(&outcome)),
                    ..Default::default()
                }
            }
            Ask::ManifestHead { path } => {
                let Some(base) = &b.registry else {
                    return Answer::failed("unreachable");
                };
                match transport(base.starts_with("https://"))
                    .request("HEAD", &format!("{base}{path}"))
                    .set("Accept", MANIFEST_ACCEPT)
                    .call()
                {
                    Ok(r) | Err(ureq::Error::Status(_, r)) => Answer {
                        status: Some(r.status()),
                        ..Default::default()
                    },
                    Err(_) => Answer::failed("unreachable"),
                }
            }
            Ask::Registry { path } => match &b.registry {
                None => Answer::failed("unreachable"),
                Some(base) => {
                    let accept = if path.contains("/manifests/") {
                        MANIFEST_ACCEPT
                    } else {
                        "application/json"
                    };
                    let https = base.starts_with("https://");
                    json_answer(get(
                        &format!("{base}{path}"),
                        accept,
                        None,
                        false,
                        BODY,
                        https,
                    ))
                }
            },
            Ask::Icon { app, host, path } => {
                let base = match (app, host) {
                    (Some(a), _) => b.app.replace("{app}", a),
                    (_, Some(h)) => b.site.replace("{host}", h),
                    _ => return Answer::failed("invalid-path"),
                };
                let https = b.https_only || host.is_some() && base.starts_with("https://");
                match get(
                    &format!("{base}{path}"),
                    "*/*",
                    None,
                    false,
                    ICON_BODY,
                    https,
                ) {
                    Got::Answer { status, body, .. } => Answer::raw(status, &body),
                    Got::Timeout => Answer::failed("timeout"),
                    Got::TooLarge => Answer::failed("malformed"),
                    Got::Unreachable => Answer::failed("unreachable"),
                }
            }
        }
    }

    fn github(&self, path: &str, installation: Option<i64>) -> Answer {
        let now = now_s();
        let file = read_published(&self.dir);
        let grant = file
            .as_ref()
            .and_then(|f| grant(f, installation, now))
            .filter(|g| {
                let st = self.state.lock().unwrap_or_else(|p| p.into_inner());
                !st.revoked.contains(&(g.generation, g.installation))
            });
        let Some(grant) = grant else {
            return Answer::failed("no-token");
        };
        {
            let mut st = self.state.lock().unwrap_or_else(|p| p.into_inner());
            match st.paused.get(&grant.installation) {
                Some((until, answer)) if *until > now_ms() => {
                    return Answer {
                        retry_after_ms: Some(MIN_BACKOFF_MS.max(until - now_ms())),
                        ..answer.clone()
                    };
                }
                Some(_) => {
                    st.paused.remove(&grant.installation);
                }
                None => {}
            }
        }
        let got = get(
            &format!("{}{path}", self.bases.github),
            "application/vnd.github+json",
            Some(&grant.token),
            true,
            BODY,
            self.bases.github.starts_with("https://"),
        );
        let (remaining, reset) = match &got {
            Got::Answer {
                remaining, reset, ..
            } => (*remaining, *reset),
            _ => (None, None),
        };
        let answer = gh_answer(got, now_ms());
        let (status, remaining, reset) = (answer.status.unwrap_or(0), remaining, reset);
        let mut st = self.state.lock().unwrap_or_else(|p| p.into_inner());
        if status == 401 {
            // Revoked or expired early: this grant is done, and the 401 is
            // the answer, as Node's ghApp gives it.
            st.revoked.push((grant.generation, grant.installation));
            return answer;
        }
        if matches!(status, 403 | 429) && remaining == Some(0) {
            if let Some(reset) = reset {
                st.paused
                    .insert(grant.installation, (reset * 1000, answer.clone()));
            }
        }
        answer
    }

    /// `Ask::Installations`: whether a Vercel token is bound, and the
    /// published facts when there are any (`published` says which).
    fn installations(&self) -> Answer {
        let mut json = match read_published(&self.dir) {
            None => serde_json::json!({ "published": false }),
            Some(f) => {
                let mut v = facts(&f);
                v["published"] = Value::Bool(true);
                v
            }
        };
        json["vercel"] = Value::Bool(self.vercel.is_some());
        Answer {
            status: Some(200),
            error: None,
            retry_after_ms: None,
            digest: None,
            json: Some(json),
            bytes: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader as StdBufReader, Write},
        net::TcpListener,
        sync::mpsc,
    };
    use tokio::io::AsyncReadExt;

    #[test]
    fn reuse_connection_without_reusing_request_headers() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (socket, _) = listener.accept().unwrap();
            socket.set_read_timeout(Some(TIME)).unwrap();
            let mut stream = StdBufReader::new(socket);
            for expected in [true, false] {
                let mut auth = false;
                let mut github = false;
                loop {
                    let mut line = String::new();
                    assert_ne!(stream.read_line(&mut line).unwrap(), 0);
                    if line == "\r\n" {
                        break;
                    }
                    let name = line.split(':').next().unwrap();
                    auth |= name.eq_ignore_ascii_case("authorization");
                    github |= name.eq_ignore_ascii_case("x-github-api-version");
                    assert!(!name.eq_ignore_ascii_case("cookie"));
                }
                assert_eq!((auth, github), (expected, expected));
                stream
                    .get_mut()
                    .write_all(
                        b"HTTP/1.1 200 OK\r\nSet-Cookie: test=1\r\nContent-Length: 2\r\n\r\n{}",
                    )
                    .unwrap();
            }
        });
        for token in [Some("fixture"), None] {
            assert!(matches!(
                get(&url, "*/*", token, token.is_some(), 100, false),
                Got::Answer { status: 200, .. }
            ));
        }
        server.join().unwrap();
        assert!(matches!(
            get(&url, "*/*", None, false, 100, true),
            Got::Unreachable
        ));
    }

    fn own_uid() -> u32 {
        use std::os::unix::fs::MetadataExt;
        std::fs::metadata("/proc/self")
            .map(|m| m.uid())
            .unwrap_or(0)
    }

    /// A local upstream answering `n` requests with `status`, `headers` and
    /// `body`; each request head comes back on the channel.
    fn upstream(
        n: usize,
        status: u16,
        headers: &'static str,
        body: &'static str,
    ) -> (String, mpsc::Receiver<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            for _ in 0..n {
                let Ok((mut socket, _)) = listener.accept() else {
                    return;
                };
                let mut reader = StdBufReader::new(socket.try_clone().unwrap());
                let mut head = String::new();
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    head.push_str(&line);
                    if line == "\r\n" || line.is_empty() {
                        break;
                    }
                }
                let _ = write!(
                    socket,
                    "HTTP/1.1 {status} X\r\n{headers}content-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = tx.send(head);
            }
        });
        (base, rx)
    }

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("deploy-reader-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// A published file: the owner's grant (installation 7) and another
    /// account's (installation 8), both with `perms`.
    fn grant_file(d: &Path, generation: u64, perms: &str, expires: u64) {
        std::fs::write(
            d.join("github.json"),
            format!(
                r#"{{"version":2,"generation":{generation},"mintedAt":"x",
                "owner":{{"mtimeMs":1,"document":{{"state":"ok","installationId":7,"hasToken":true,"token":"ghs_primary"}}}},
                "others":{{"mtimeMs":1,"document":{{"version":1,"installations":[{{"state":"ok","installationId":8,"hasToken":true}}]}}}},
                "refused":[],
                "grants":[
                  {{"account":"Example","accountId":12,"installation":7,"owner":true,"permissions":{perms},"token":"ghs_grant{generation}","expiresAt":{expires}}},
                  {{"account":"Other","accountId":13,"installation":8,"owner":false,"permissions":{perms},"token":"ghs_other{generation}","expiresAt":{expires}}}]}}"#
            ),
        )
        .unwrap();
    }

    fn reader(d: PathBuf, base: &str) -> Reader {
        Reader {
            peer: own_uid(),
            dir: d,
            vercel: Some("vercel_tok".into()),
            bases: Bases {
                github: base.into(),
                vercel: base.into(),
                registry: Some(base.into()),
                app: base.into(),
                site: base.into(),
                https_only: false,
            },
            state: Mutex::new(State::default()),
        }
    }

    const READ: &str =
        r#"{"metadata":"read","contents":"read","pages":"read","deployments":"read"}"#;

    async fn exchange(r: Reader, frame: Vec<u8>) -> Vec<u8> {
        let (mut core, server) = UnixStream::pair().unwrap();
        let job = tokio::spawn(serve(server, Arc::new(r)));
        core.write_all(&frame).await.unwrap();
        core.shutdown().await.unwrap();
        let mut reply = Vec::new();
        // A connection dropped unanswered may reset: that is no answer too.
        let _ = core.read_to_end(&mut reply).await;
        job.await.unwrap().unwrap();
        reply
    }

    fn headers_sent(head: &str) {
        for line in head.lines().skip(1).filter(|l| !l.is_empty()) {
            let name = line.split(':').next().unwrap().to_ascii_lowercase();
            assert!(SENT.contains(&name.as_str()), "{name}");
        }
    }

    /// A candidate Vercel token is read with as itself, the box's token never
    /// sent, and the reply names the outcome and never the candidate.
    #[tokio::test]
    async fn a_vercel_candidate_is_checked_as_itself() {
        let d = dir("vc");
        let candidate = "c".repeat(24);
        let (base, heads) = upstream(3, 401, "", "{}");
        let frame = Ask::VercelCandidate {
            token: vercel_candidate::Candidate(candidate.clone()),
        }
        .frame();
        let reply = exchange(reader(d.clone(), &base), frame).await;
        assert!(!String::from_utf8_lossy(&reply).contains(&candidate));
        let a: Answer = serde_json::from_slice(&reply).unwrap();
        assert_eq!(
            a.json,
            Some(serde_json::json!({"ok": false,
                "reason": "Not applied: Vercel does not recognise the token (expired or revoked?)."}))
        );
        for _ in 0..3 {
            let head = heads.recv().unwrap();
            assert!(head.contains(&format!("Authorization: Bearer {candidate}\r\n")));
            assert!(!head.contains("vercel_tok"));
        }
        // A candidate of no token's shape is no ask at all.
        let short = Ask::VercelCandidate {
            token: vercel_candidate::Candidate("short".into()),
        };
        assert_eq!(Ask::decode(&short.frame()), None);
    }

    #[tokio::test]
    async fn github_reads_carry_the_grant_alone_and_vercel_its_token() {
        let d = dir("gh");
        grant_file(&d, 1, READ, now_s() + 3600);
        let (base, heads) = upstream(3, 200, "", r#"{"ok":true}"#);
        let ask = |a: Ask| a.frame();
        let reply = exchange(
            reader(d.clone(), &base),
            ask(Ask::Github {
                path: "/rate_limit".into(),
                installation: None,
            }),
        )
        .await;
        let a: Answer = serde_json::from_slice(&reply).unwrap();
        assert_eq!(
            (a.status, a.json),
            (Some(200), Some(serde_json::json!({"ok": true})))
        );
        let head = heads.recv().unwrap();
        assert!(head.starts_with("GET /rate_limit HTTP/1.1\r\n"), "{head}");
        assert!(
            head.contains("\r\nAuthorization: Bearer ghs_grant1\r\n"),
            "{head}"
        );
        headers_sent(&head);

        exchange(
            reader(d.clone(), &base),
            ask(Ask::GithubAnonymous {
                path: "/users/octo".into(),
            }),
        )
        .await;
        let head = heads.recv().unwrap();
        assert!(
            !head.to_ascii_lowercase().contains("authorization"),
            "{head}"
        );
        headers_sent(&head);

        exchange(
            reader(d.clone(), &base),
            ask(Ask::Vercel {
                path: "/v2/user".into(),
            }),
        )
        .await;
        let head = heads.recv().unwrap();
        assert!(
            head.contains("\r\nAuthorization: Bearer vercel_tok\r\n"),
            "{head}"
        );
        assert!(!head.contains("ghs_"), "{head}");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_grant_past_read_or_near_expiry_is_no_grant() {
        let now = 1_000_000;
        let file = |perms: &str, exp: u64, version: u8| {
            published(
                format!(
                    r#"{{"version":{version},"generation":3,"grants":[{{"installation":7,"owner":true,"permissions":{perms},"token":"ghs_x","expiresAt":{exp}}}]}}"#
                )
                .as_bytes(),
            )
        };
        let ok = file(READ, now + 3600, 2).unwrap();
        assert!(grant(&ok, None, now).is_some());
        assert!(grant(&ok, Some(7), now).is_some());
        assert!(grant(&ok, Some(8), now).is_none(), "another installation's");
        assert!(file(READ, now + 3600, 1).is_none(), "the old single grant");
        for (perms, exp) in [
            (r#"{"contents":"write"}"#, now + 3600),
            (r#"{"metadata":"read","checks":"read"}"#, now + 3600),
            (r#"{"metadata":"read","administration":"read"}"#, now + 3600),
            (r#"{"deployments":"write"}"#, now + 3600),
            ("{}", now + 3600),
            (READ, now + 30),
        ] {
            assert!(
                grant(&file(perms, exp, 2).unwrap(), None, now).is_none(),
                "{perms} {exp}"
            );
        }
    }

    #[tokio::test]
    async fn each_installation_reads_with_its_own_grant_and_the_facts_carry_no_token() {
        let d = dir("each");
        grant_file(&d, 5, READ, now_s() + 3600);
        let (base, heads) = upstream(2, 200, "", r#"{"ok":true}"#);
        let r = reader(d.clone(), &base);
        let path = "/repos/other/site/pages".to_owned();
        r.answer(&Ask::Github {
            path: path.clone(),
            installation: Some(8),
        });
        let head = heads.recv().unwrap();
        assert!(head.contains("Bearer ghs_other5\r\n"), "{head}");
        r.answer(&Ask::Github {
            path,
            installation: None,
        });
        assert!(heads.recv().unwrap().contains("Bearer ghs_grant5\r\n"));
        // An installation with no grant sends nothing.
        assert_eq!(
            r.answer(&Ask::Github {
                path: "/rate_limit".into(),
                installation: Some(9),
            })
            .error
            .as_deref(),
            Some("no-token")
        );

        let facts = exchange(reader(d.clone(), &base), Ask::Installations.frame()).await;
        let text = String::from_utf8(facts).unwrap();
        assert!(!text.contains("ghs_"), "{text}");
        assert!(!text.contains("\\\"token\\\""), "{text}");
        let a: Answer = serde_json::from_str(&text).unwrap();
        let json = a.json.unwrap();
        assert_eq!(json["owner"]["document"]["installationId"], 7);
        assert_eq!(
            (&json["published"], &json["vercel"]),
            (&Value::Bool(true), &Value::Bool(true))
        );
        assert_eq!(
            json["others"]["document"]["installations"][0]["installationId"],
            8
        );
        assert!(json.get("grants").is_none());
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[tokio::test]
    async fn no_grant_a_revoked_one_or_an_expired_one_sends_nothing_to_github() {
        let d = dir("none");
        let nowhere = "http://127.0.0.1:9";
        let a = |r: Vec<u8>| serde_json::from_slice::<Answer>(&r).unwrap();
        let frame = Ask::Github {
            path: "/rate_limit".into(),
            installation: None,
        }
        .frame();
        assert_eq!(
            a(exchange(reader(d.clone(), nowhere), frame.clone()).await)
                .error
                .as_deref(),
            Some("no-token")
        );
        grant_file(&d, 2, READ, now_s() + 10);
        assert_eq!(
            a(exchange(reader(d.clone(), nowhere), frame.clone()).await)
                .error
                .as_deref(),
            Some("no-token")
        );

        // A 401 retires the grant: the next read sends nothing until a new one.
        grant_file(&d, 3, READ, now_s() + 3600);
        let (base, heads) = upstream(1, 401, "", r#"{"message":"Bad credentials"}"#);
        let r = Arc::new(reader(d.clone(), &base));
        let ask = Ask::Github {
            path: "/rate_limit".into(),
            installation: None,
        };
        // The 401 is the answer, as Node gives it; the grant is then retired.
        assert_eq!(r.answer(&ask).status, Some(401));
        heads.recv().unwrap();
        assert_eq!(r.answer(&ask).error.as_deref(), Some("no-token"));
        assert!(
            heads.recv_timeout(Duration::from_millis(200)).is_err(),
            "dialed again"
        );
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_spent_quota_pauses_github_until_its_reset() {
        let d = dir("quota");
        grant_file(&d, 4, READ, now_s() + 3600);
        let reset = now_s() + 120;
        let headers: &'static str = Box::leak(
            format!("x-ratelimit-remaining: 0\r\nx-ratelimit-reset: {reset}\r\n").into_boxed_str(),
        );
        let (base, heads) = upstream(1, 403, headers, r#"{"message":"API rate limit exceeded"}"#);
        let r = reader(d.clone(), &base);
        let ask = Ask::Github {
            path: "/rate_limit".into(),
            installation: None,
        };
        let first = r.answer(&ask);
        assert_eq!(first.status, Some(403));
        assert!(
            first.retry_after_ms.is_some_and(|ms| ms > 100_000),
            "{first:?}"
        );
        heads.recv().unwrap();
        let second = r.answer(&ask);
        assert_eq!(second.status, Some(403));
        assert!(
            heads.recv_timeout(Duration::from_millis(200)).is_err(),
            "dialed during the pause"
        );
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[tokio::test]
    async fn first_image_uses_only_a_manifest_head() {
        for status in [200, 302, 404, 503] {
            let (base, heads) = upstream(1, status, "location: /unused\r\n", "");
            let a: Answer = serde_json::from_slice(
                &exchange(
                    reader(dir("head"), &base),
                    Ask::ManifestHead {
                        path: "/v2/iris/manifests/latest".into(),
                    }
                    .frame(),
                )
                .await,
            )
            .unwrap();
            assert_eq!(
                a,
                Answer {
                    status: Some(status),
                    ..Default::default()
                }
            );
            let head = heads.recv().unwrap();
            assert!(head.starts_with("HEAD /v2/iris/manifests/latest "));
            assert!(head.contains("application/vnd.oci.image.manifest.v1+json"));
            assert!(!head.to_ascii_lowercase().contains("authorization"));
        }
    }

    #[tokio::test]
    async fn registry_and_icons_answer_their_bodies_and_nothing_follows_a_redirect() {
        let d = dir("icons");
        let (base, heads) = upstream(
            1,
            200,
            "docker-content-digest: sha256:abc\r\n",
            r#"{"config":{}}"#,
        );
        let a: Answer = serde_json::from_slice(
            &exchange(
                reader(d.clone(), &base),
                Ask::Registry {
                    path: "/v2/iris/manifests/latest".into(),
                }
                .frame(),
            )
            .await,
        )
        .unwrap();
        assert_eq!(a.digest.as_deref(), Some("sha256:abc"));
        let head = heads.recv().unwrap();
        assert!(
            head.contains("application/vnd.oci.image.manifest.v1+json"),
            "{head}"
        );
        assert!(
            !head.to_ascii_lowercase().contains("authorization"),
            "{head}"
        );

        let (base, _heads) = upstream(1, 302, "location: http://169.254.169.254/\r\n", "");
        let a: Answer = serde_json::from_slice(
            &exchange(
                reader(d.clone(), &base),
                Ask::Icon {
                    app: Some("iris".into()),
                    host: None,
                    path: "/icon.svg".into(),
                }
                .frame(),
            )
            .await,
        )
        .unwrap();
        assert_eq!(a.status, Some(302));
        assert_eq!(a.body(), Some(Vec::new()));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[tokio::test]
    async fn another_uid_or_a_read_not_allowed_gets_no_answer() {
        let d = dir("refuse");
        let nowhere = "http://127.0.0.1:9";
        let mut other = reader(d.clone(), nowhere);
        other.peer = own_uid().wrapping_add(1);
        assert!(exchange(
            other,
            Ask::Github {
                path: "/rate_limit".into(),
                installation: None
            }
            .frame()
        )
        .await
        .is_empty());
        for frame in [
            br#"{"source":"github","path":"/repos/o/n/hooks"}"#.to_vec(),
            b"{\"source\":\"vercel\",\"path\":\"/v9/projects/x/env\"}\n".to_vec(),
            b"{\"source\":\"registry\",\"path\":\"/v2/_catalog\"}\n".to_vec(),
        ] {
            assert!(exchange(reader(d.clone(), nowhere), frame).await.is_empty());
        }
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn github_answers_as_node_s_gh_fetch() {
        let now = 1_000_000_000;
        let got = |status, body: &str, remaining, reset, retry_after| Got::Answer {
            status,
            body: body.as_bytes().to_vec(),
            digest: None,
            remaining,
            reset,
            retry_after,
        };
        let a = gh_answer(got(200, "not json", None, None, None), now);
        assert_eq!((a.status, a.error, a.json), (Some(200), None, None));
        assert_eq!(
            gh_answer(got(404, "{}", Some(0), None, Some(5)), now).retry_after_ms,
            None
        );
        assert_eq!(
            gh_answer(got(403, "{}", None, None, Some(5)), now).retry_after_ms,
            Some(60_000)
        );
        assert_eq!(
            gh_answer(got(403, "{}", None, None, Some(600)), now).retry_after_ms,
            Some(600_000)
        );
        assert_eq!(
            gh_answer(got(403, "{}", Some(0), Some(now / 1000 + 300), None), now).retry_after_ms,
            Some(300_000)
        );
        assert_eq!(
            gh_answer(got(429, "{}", None, None, None), now).retry_after_ms,
            Some(60_000)
        );
        assert_eq!(
            gh_answer(got(403, "{}", Some(5), None, None), now).retry_after_ms,
            None
        );
    }
}
