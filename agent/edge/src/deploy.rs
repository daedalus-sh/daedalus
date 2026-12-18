//! The deploy reader (wave 6.8.2): GitHub, Vercel, the box's registry and the
//! apps' icon paths, read for the controller's deploy pages from a container
//! of its own (`daedalus-deploy-reader`, `nix/stacks/daedalus/controller.nix`).
//! What it may send is `daedalus_queries::deploy`'s to decide; this file
//! sends exactly that and nothing a caller names beyond it:
//!
//! - GET only, no proxy, no redirect, a bounded time and body, HTTPS to the
//!   two APIs. The hosts are fixed here; the registry's base and the peer uid
//!   come from nix.
//! - GitHub with the read-only installation grant the host mints for this
//!   container (`host/deploy-grant.sh` → `/run/binding/github.json`), never
//!   the primary token. A grant naming any permission past `metadata`,
//!   `contents` and `pages`, or any value but `read`, is no grant; so is one
//!   expired, or one GitHub answered 401 for (revoked) until a new one is
//!   published. A spent quota pauses GitHub reads until its reset, answering
//!   them from the last refusal without dialing.
//! - Vercel with the box's token, rendered into `/run/binding/vercel-token`
//!   from its one encrypted home and read once at start (a rotation restarts
//!   the container).
//! - The registry anonymously: its access control gives anonymous pull-only.
//! - Icons over the apps network (`http://app-<name>:3000`) or an off-box
//!   site's public `https://<host>`.
use daedalus_queries::deploy::{Answer, Ask, BODY, FRAME, GITHUB, ICON_BODY, REPLY, VERCEL};
use serde_json::Value;
use std::{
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
const ALLOWED: [&str; 3] = ["contents", "metadata", "pages"];
/// A grant this close to its expiry is not used.
const MARGIN: u64 = 60;
const MAX_GRANT_FILE: u64 = 8192;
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
    token: String,
    expires_at: u64,
}

#[derive(Default)]
struct State {
    /// A generation GitHub refused (401): not used again.
    revoked: Option<u64>,
    /// GitHub's quota is spent until this (epoch ms), and its answer then.
    paused: Option<(i64, Answer)>,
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

/// The published grant, if it is one this reader may use now.
fn grant(bytes: &[u8], now: u64) -> Option<Grant> {
    let v: Value = serde_json::from_slice(bytes).ok()?;
    if v["version"] != 1 || v["state"] != "ok" {
        return None;
    }
    let perms = v["permissions"].as_object()?;
    if perms.is_empty()
        || !perms
            .iter()
            .all(|(k, v)| ALLOWED.contains(&k.as_str()) && v == "read")
    {
        return None;
    }
    let token = v["token"].as_str().filter(|t| token_ok(t))?.to_owned();
    let expires_at = v["expiresAt"].as_u64()?;
    (expires_at > now + MARGIN).then_some(Grant {
        generation: v["generation"].as_u64()?,
        token,
        expires_at,
    })
}

fn read_grant(dir: &Path, now: u64) -> Option<Grant> {
    let mut bytes = Vec::new();
    std::fs::File::open(dir.join("github.json"))
        .ok()?
        .take(MAX_GRANT_FILE + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > MAX_GRANT_FILE {
        return None;
    }
    grant(&bytes, now)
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
    super::listener::listen(SOCKET, 8, Duration::from_secs(10), move |client| {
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

fn get(url: &str, accept: &str, auth: Option<&str>, github: bool, cap: usize, https: bool) -> Got {
    let mut req = ureq::AgentBuilder::new()
        .https_only(https)
        .try_proxy_from_env(false)
        .redirects(0)
        .timeout(TIME)
        .build()
        .get(url)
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
            Ask::Github { path } => self.github(path),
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

    fn github(&self, path: &str) -> Answer {
        let now = now_s();
        {
            let mut st = self.state.lock().unwrap_or_else(|p| p.into_inner());
            match &st.paused {
                Some((until, answer)) if *until > now_ms() => {
                    return Answer {
                        retry_after_ms: Some(until - now_ms()),
                        ..answer.clone()
                    };
                }
                Some(_) => st.paused = None,
                None => {}
            }
        }
        let grant = read_grant(&self.dir, now).filter(|g| {
            let st = self.state.lock().unwrap_or_else(|p| p.into_inner());
            st.revoked != Some(g.generation)
        });
        let Some(grant) = grant else {
            return Answer::failed("no-token");
        };
        let got = get(
            &format!("{}{path}", self.bases.github),
            "application/vnd.github+json",
            Some(&grant.token),
            true,
            BODY,
            self.bases.github.starts_with("https://"),
        );
        let (status, remaining, reset) = match &got {
            Got::Answer {
                status,
                remaining,
                reset,
                ..
            } => (*status, *remaining, *reset),
            _ => return json_answer(got),
        };
        let answer = json_answer(got);
        let mut st = self.state.lock().unwrap_or_else(|p| p.into_inner());
        if status == 401 {
            // Revoked or expired early: this generation is done.
            st.revoked = Some(grant.generation);
            return Answer::failed("no-token");
        }
        if matches!(status, 403 | 429) && remaining == Some(0) {
            if let Some(reset) = reset {
                let until = reset * 1000;
                st.paused = Some((until, answer.clone()));
                return Answer {
                    retry_after_ms: Some((until - now_ms()).max(0)),
                    ..answer
                };
            }
        }
        answer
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

    fn grant_file(d: &Path, generation: u64, perms: &str, expires: u64) {
        std::fs::write(
            d.join("github.json"),
            format!(
                r#"{{"version":1,"state":"ok","reason":null,"generation":{generation},"installation":7,"permissions":{perms},"token":"ghs_grant{generation}","expiresAt":{expires},"mintedAt":"x"}}"#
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

    const READ: &str = r#"{"metadata":"read","contents":"read","pages":"read"}"#;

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
        let file = |perms: &str, exp: u64, state: &str| {
            format!(
                r#"{{"version":1,"state":"{state}","generation":3,"permissions":{perms},"token":"ghs_x","expiresAt":{exp}}}"#
            )
        };
        assert!(grant(file(READ, now + 3600, "ok").as_bytes(), now).is_some());
        for (perms, exp, state) in [
            (r#"{"contents":"write"}"#, now + 3600, "ok"),
            (r#"{"metadata":"read","checks":"read"}"#, now + 3600, "ok"),
            (
                r#"{"metadata":"read","administration":"read"}"#,
                now + 3600,
                "ok",
            ),
            ("{}", now + 3600, "ok"),
            (READ, now + 30, "ok"),
            (READ, now + 3600, "refused"),
        ] {
            assert!(
                grant(file(perms, exp, state).as_bytes(), now).is_none(),
                "{perms} {exp} {state}"
            );
        }
    }

    #[tokio::test]
    async fn no_grant_a_revoked_one_or_an_expired_one_sends_nothing_to_github() {
        let d = dir("none");
        let nowhere = "http://127.0.0.1:9";
        let a = |r: Vec<u8>| serde_json::from_slice::<Answer>(&r).unwrap();
        let frame = Ask::Github {
            path: "/rate_limit".into(),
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

        // A 401 retires the generation: the next read sends nothing until a new one.
        grant_file(&d, 3, READ, now_s() + 3600);
        let (base, heads) = upstream(1, 401, "", r#"{"message":"Bad credentials"}"#);
        let r = Arc::new(reader(d.clone(), &base));
        let ask = Ask::Github {
            path: "/rate_limit".into(),
        };
        assert_eq!(r.answer(&ask).error.as_deref(), Some("no-token"));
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
                path: "/rate_limit".into()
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
}
