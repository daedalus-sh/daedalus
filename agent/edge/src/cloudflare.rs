//! The Cloudflare reader: the zone, its records and DNSSEC, and the tunnel and
//! its ingress rules, read from `api.cloudflare.com` with the box's one
//! Cloudflare token. That token can edit the whole zone, so it lives in this
//! container alone (`nix/stacks/daedalus/controller.nix`), never beside the
//! feed parser: one file the host renders into `/run/binding` from the
//! token's single encrypted home, read once at start, so a rotation restarts
//! this container.
//!
//! What goes out is fixed: GET, the one host, a path from
//! `daedalus_queries::cloudflare::Read::path` (built from the ids nix binds:
//! `DAEDALUS_CF_ZONE_ID`, `DAEDALUS_CF_ACCOUNT_ID`, `DAEDALUS_CF_TUNNEL_ID`),
//! the token as a bearer credential and nothing a caller names. HTTPS only,
//! no proxy, no redirect, a bounded time and body. Only the controller may
//! ask, one fixed frame a connection.
use daedalus_queries::cloudflare::candidate::{self, Call, Got, Provider};
use daedalus_queries::cloudflare::{Ids, Outcome, Read, BODY, HOST, REPLY};
use std::{io, io::Read as _, path::Path, sync::Arc, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::UnixStream,
};

pub(super) const SOCKET: &str = "/run/queries/cloudflare.sock";
/// One read's time, all of it: within the controller's five seconds a fill.
const TIME: Duration = Duration::from_secs(4);
/// A candidate's write (the check record's creation and removal): a
/// little longer, as the app gives its writes, and never retried.
const WRITE_TIME: Duration = Duration::from_secs(5);
/// A candidate's read. Its five calls (three reads, two writes) end within
/// 19 s, inside the connection's [`BUDGET`] and the controller's 25 s a
/// browser operation.
const CANDIDATE_READ: Duration = Duration::from_secs(3);
/// How long one connection may hold its slot: a read takes [`TIME`], a
/// candidate's check its five calls.
const BUDGET: Duration = Duration::from_secs(21);
/// The request headers the reader sends, and no other: `host`, what the
/// client always sets, and the token. `accept-encoding` is ureq's own when
/// its gzip feature is on, which a build of the whole workspace turns on.
#[cfg(test)]
const SENT: [&str; 5] = [
    "host",
    "user-agent",
    "accept",
    "accept-encoding",
    "authorization",
];

#[derive(Default)]
struct Binding {
    /// The only uid whose connections are answered: the controller's, as
    /// this container sees it.
    peer: u32,
    token: Option<String>,
    ids: Ids,
}

/// The token file: its single line, of token characters only.
fn token(dir: &Path) -> Option<String> {
    let text = std::fs::read_to_string(dir.join("token")).ok()?;
    let token = text.trim_end_matches('\n');
    (!token.is_empty()
        && token.len() <= 256
        && token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b)))
    .then(|| token.to_owned())
}

fn binding() -> io::Result<Binding> {
    let peer = std::env::var("DAEDALUS_CLOUDFLARE_PEER_UID")
        .ok()
        .and_then(|v| v.parse().ok())
        .ok_or_else(|| io::Error::other("no DAEDALUS_CLOUDFLARE_PEER_UID"))?;
    let id = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
    Ok(Binding {
        peer,
        token: token(Path::new("/run/binding")),
        ids: Ids {
            zone: id("DAEDALUS_CF_ZONE_ID"),
            account: id("DAEDALUS_CF_ACCOUNT_ID"),
            tunnel: id("DAEDALUS_CF_TUNNEL_ID"),
        },
    })
}

pub(super) fn daemon() -> io::Result<()> {
    let binding = Arc::new(binding()?);
    if binding.token.is_none() {
        eprintln!("no Cloudflare token bound: every read answers so");
    }
    let base = format!("https://{HOST}");
    super::listener::listen(SOCKET, 4, BUDGET, move |client| {
        let binding = binding.clone();
        let base = base.clone();
        async move { serve(client, binding, base, true).await }
    })
}

async fn serve(
    mut client: UnixStream,
    binding: Arc<Binding>,
    base: String,
    https_only: bool,
) -> io::Result<()> {
    if client.peer_cred()?.uid() != binding.peer {
        return Ok(());
    }
    let mut frame = [0; 16];
    client.read_exact(&mut frame).await?;
    if frame == candidate::FRAME {
        return check_candidate(client, binding, base, https_only).await;
    }
    let Some(read) = Read::decode(frame) else {
        return Ok(());
    };
    let reply = tokio::task::spawn_blocking(move || {
        let outcome = match (binding.token.as_deref(), read.path(&binding.ids)) {
            (None, _) => Outcome::NoToken,
            // An id the host did not bind: nothing to ask.
            (Some(_), None) => Outcome::Unreachable,
            (Some(token), Some(path)) => get(&base, &path, token, https_only),
        };
        read.project(outcome)
    })
    .await
    .unwrap_or_else(|_| b"null".to_vec());
    if reply.len() > REPLY {
        return client.write_all(b"null").await;
    }
    client.write_all(&reply).await
}

/// One GET of `base` + `path` with the bearer token.
fn get(base: &str, path: &str, token: &str, https_only: bool) -> Outcome {
    let response = ureq::AgentBuilder::new()
        .https_only(https_only)
        .try_proxy_from_env(false)
        .redirects(0)
        .timeout(TIME)
        .build()
        .get(&format!("{base}{path}"))
        .set("Authorization", &format!("Bearer {token}"))
        .call();
    let response = match response {
        Ok(r) => r,
        Err(ureq::Error::Status(status, _)) => return Outcome::Status(status),
        Err(ureq::Error::Transport(t)) => {
            return if timed_out(&t) {
                Outcome::Timeout
            } else {
                Outcome::Unreachable
            }
        }
    };
    if !(200..300).contains(&response.status()) {
        return Outcome::Status(response.status());
    }
    let mut body = Vec::new();
    match response
        .into_reader()
        .take(BODY as u64 + 1)
        .read_to_end(&mut body)
    {
        // A body past the cap is cut, which is no JSON.
        Ok(_) if body.len() > BODY => Outcome::Answer(Vec::new()),
        Ok(_) => Outcome::Answer(body),
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
            ) =>
        {
            Outcome::Timeout
        }
        Err(_) => Outcome::Unreachable,
    }
}

/// Settings › Integrations › Cloudflare › Replace token: the candidate that
/// follows the frame, checked as the app checks it
/// (`daedalus_queries::cloudflare::candidate`). It is held for these calls
/// alone and dropped with them: never stored, logged or answered. The box's
/// own token is only compared with it, never sent.
async fn check_candidate(
    mut client: UnixStream,
    binding: Arc<Binding>,
    base: String,
    https_only: bool,
) -> io::Result<()> {
    let mut raw = Vec::new();
    (&mut client)
        .take(candidate::MAX_TOKEN as u64 + 2)
        .read_to_end(&mut raw)
        .await?;
    let outcome = match std::str::from_utf8(&raw).map(str::trim) {
        Ok(token) if raw.len() <= candidate::MAX_TOKEN + 1 => {
            if let Some(shape) = candidate::shape_error(token) {
                Err(shape.to_owned())
            } else if binding.token.as_deref() == Some(token) {
                Err("That is the token the box already uses.".to_owned())
            } else {
                let token = token.to_owned();
                tokio::task::spawn_blocking(move || {
                    let mut calls = Calls {
                        base,
                        token,
                        https_only,
                    };
                    candidate::check(&mut calls, &binding.ids)
                })
                .await
                .unwrap_or_else(|_| Err("Cloudflare did not answer; nothing was changed.".into()))
            }
        }
        _ => Err("that does not look like a Cloudflare API token.".to_owned()),
    };
    client.write_all(&candidate::reply(&outcome)).await
}

/// The candidate's calls: the one host, its fixed paths, the candidate as
/// the bearer, one attempt each.
struct Calls {
    base: String,
    token: String,
    https_only: bool,
}
impl Provider for Calls {
    fn call(&mut self, call: Call) -> Got {
        let agent = ureq::AgentBuilder::new()
            .https_only(self.https_only)
            .try_proxy_from_env(false)
            .redirects(0)
            .timeout(if call.writes() {
                WRITE_TIME
            } else {
                CANDIDATE_READ
            })
            .build();
        let url = format!("{}{}", self.base, call.path());
        let request = agent
            .request(call.method(), &url)
            .set("Authorization", &format!("Bearer {}", self.token));
        let response = match call.body() {
            Some(body) => request
                .set("Content-Type", "application/json")
                .send_string(body),
            None => request.call(),
        };
        let response = match response {
            Ok(r) => r,
            Err(ureq::Error::Status(status, _)) => return Got::Status(status),
            Err(ureq::Error::Transport(_)) => return Got::Nothing,
        };
        if !(200..300).contains(&response.status()) {
            return Got::Status(response.status());
        }
        let mut body = Vec::new();
        match response
            .into_reader()
            .take(BODY as u64 + 1)
            .read_to_end(&mut body)
        {
            Ok(_) if body.len() <= BODY => {
                serde_json::from_slice(&body).map_or(Got::Nothing, Got::Json)
            }
            _ => Got::Nothing,
        }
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

#[cfg(test)]
mod tests {
    use super::*;
    use daedalus_queries::cloudflare::ALL;
    use serde_json::{json, Value};
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
    };

    fn ids() -> Ids {
        Ids {
            zone: Some("0123456789abcdef0123456789abcdef".into()),
            account: Some("fedcba9876543210fedcba9876543210".into()),
            tunnel: Some("f67bc172-3096-4b17-961e-3cb3d1b5b523".into()),
        }
    }

    fn bound() -> Binding {
        Binding {
            peer: own_uid(),
            token: Some("cf-token_0".into()),
            ids: ids(),
        }
    }

    /// A local upstream answering one request with `status` and `body`; the
    /// request head it saw comes back on the channel.
    fn upstream(status: u16, body: &'static str) -> (String, std::sync::mpsc::Receiver<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(socket.try_clone().unwrap());
            let mut head = String::new();
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                head.push_str(&line);
                if line == "\r\n" {
                    break;
                }
            }
            write!(
                socket,
                "HTTP/1.1 {status} X\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
            tx.send(head).unwrap();
        });
        (base, rx)
    }

    async fn exchange(binding: Binding, read: Read, base: String) -> Value {
        let (mut core, reader) = UnixStream::pair().unwrap();
        let job = tokio::spawn(serve(reader, Arc::new(binding), base, false));
        core.write_all(&read.frame()).await.unwrap();
        let mut reply = Vec::new();
        core.read_to_end(&mut reply).await.unwrap();
        job.await.unwrap().unwrap();
        serde_json::from_slice(&reply).unwrap()
    }

    async fn candidate_exchange(binding: Binding, token: &str, base: String) -> Value {
        let (mut core, reader) = UnixStream::pair().unwrap();
        let job = tokio::spawn(serve(reader, Arc::new(binding), base, false));
        core.write_all(&candidate::FRAME).await.unwrap();
        core.write_all(token.as_bytes()).await.unwrap();
        core.shutdown().await.unwrap();
        let mut reply = Vec::new();
        core.read_to_end(&mut reply).await.unwrap();
        job.await.unwrap().unwrap();
        let text = String::from_utf8(reply).unwrap();
        assert!(
            !text.contains(token.trim()) || token.trim().is_empty(),
            "{text}"
        );
        serde_json::from_str(&text).unwrap()
    }

    /// A candidate is checked with itself as the bearer, never with the
    /// box's token, and never comes back in the answer.
    #[tokio::test]
    async fn a_candidate_is_checked_as_itself_and_never_answered() {
        let own = "b".repeat(40);
        let binding = || Binding {
            token: Some(own.clone()),
            ..bound()
        };
        let reply = candidate_exchange(binding(), &own, "http://127.0.0.1:9".into()).await;
        assert_eq!(
            reply,
            json!({"ok": false, "reason": "That is the token the box already uses."})
        );
        let reply = candidate_exchange(binding(), "short", "http://127.0.0.1:9".into()).await;
        assert_eq!(
            reply["reason"],
            json!("that does not look like a Cloudflare API token.")
        );
        let candidate = "c".repeat(40);
        let (base, head) = upstream(401, "{}");
        let reply = candidate_exchange(binding(), &format!("{candidate}\n"), base).await;
        assert_eq!(
            reply,
            json!({"ok": false, "reason": "Cloudflare does not recognise this token."})
        );
        let head = head.recv().unwrap().to_ascii_lowercase();
        assert!(
            head.starts_with("get /client/v4/user/tokens/verify http/1.1"),
            "{head}"
        );
        assert!(head.contains(&format!("authorization: bearer {candidate}")));
        assert!(!head.contains(&own));
    }

    /// Every read is a GET of its fixed path carrying the token and nothing
    /// else a server could act on: no header an auth proxy sets, no cookie.
    #[tokio::test]
    async fn every_read_is_its_fixed_get_with_the_token_alone() {
        for read in ALL {
            let (base, head) = upstream(200, r#"{"result":{}}"#);
            let reply = exchange(bound(), read, base).await;
            assert_eq!(reply["error"], Value::Null, "{read:?}");
            let head = head.recv().unwrap();
            let path = read.path(&ids()).unwrap();
            assert!(
                head.starts_with(&format!("GET {path} HTTP/1.1\r\n")),
                "{head}"
            );
            assert!(
                head.contains("\r\nAuthorization: Bearer cf-token_0\r\n"),
                "{head}"
            );
            for line in head.lines().skip(1).filter(|l| !l.is_empty()) {
                let name = line.split(':').next().unwrap().to_ascii_lowercase();
                assert!(SENT.contains(&name.as_str()), "{read:?}: {name}");
                assert!(!name.starts_with("x-"), "{read:?}: {name}");
            }
        }
    }

    #[tokio::test]
    async fn a_refused_read_crosses_as_its_status() {
        let (base, _head) = upstream(403, r#"{"success":false}"#);
        assert_eq!(
            exchange(bound(), Read::Tunnel, base).await,
            json!({"status": 403, "error": null, "value": null})
        );
        let (base, _head) = upstream(200, "not json");
        assert_eq!(
            exchange(bound(), Read::Zone, base).await["error"],
            json!("malformed")
        );
    }

    #[tokio::test]
    async fn no_token_no_id_another_uid_or_frame_sends_nothing() {
        // Nothing listens on the port: a dial would read as unreachable.
        let nowhere = "http://127.0.0.1:9".to_owned();
        let none = Binding {
            token: None,
            ..bound()
        };
        assert_eq!(
            exchange(none, Read::Records, nowhere.clone()).await["error"],
            json!("token")
        );
        let unbound = Binding {
            ids: Ids::default(),
            ..bound()
        };
        assert_eq!(
            exchange(unbound, Read::Ingress, nowhere.clone()).await["error"],
            json!("unreachable")
        );
        for (binding, frame) in [
            (
                Binding {
                    peer: own_uid().wrapping_add(1),
                    ..bound()
                },
                Read::Zone.frame(),
            ),
            (bound(), *b"CF\nuser/tokens\0\0"),
        ] {
            let (mut core, reader) = UnixStream::pair().unwrap();
            core.write_all(&frame).await.unwrap();
            serve(reader, Arc::new(binding), nowhere.clone(), false)
                .await
                .unwrap();
            let mut reply = Vec::new();
            let _ = core.read_to_end(&mut reply).await;
            assert!(reply.is_empty());
        }
    }

    #[test]
    fn the_token_file_is_one_line_of_token_characters() {
        let dir = std::env::temp_dir().join(format!("cf-token-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for (text, ok) in [
            ("abc_DEF-09\n", Some("abc_DEF-09")),
            ("abc\nX-Forwarded-Email: a@b", None),
            ("abc def", None),
            ("", None),
        ] {
            std::fs::write(dir.join("token"), text).unwrap();
            assert_eq!(token(&dir).as_deref(), ok, "{text:?}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(token(&dir), None);
    }

    fn own_uid() -> u32 {
        use std::os::unix::fs::MetadataExt;
        std::fs::metadata("/proc/self").unwrap().uid()
    }
}
