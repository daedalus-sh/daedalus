//! Dedicated hooks host. No generic proxy, token minter, or site reads.
use super::{verify, Request, Verdict, MAX_BODY_BYTES};
use daedalus_edge_protocol::webhook::{HELLO, MAX_FRAME, MAX_REPLY, READY};
use http_body_util::{BodyExt, Full};
use hyper::{
    body::{Bytes, Incoming},
    server::conn::http1,
    service::service_fn,
    Response,
};
use hyper_util::rt::{TokioIo, TokioTimer};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    convert::Infallible,
    io::{self, Read},
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, UnixStream},
    sync::{Mutex, Semaphore},
    time::timeout,
};

type Reply = Response<Full<Bytes>>;

struct Config {
    host: String,
    uid: u32,
    socket: PathBuf,
    binding: PathBuf,
    cached: Mutex<Option<(Instant, Arc<str>)>>,
}

fn invalid() -> io::Error {
    io::ErrorKind::InvalidData.into()
}

impl Config {
    async fn secret(&self) -> Option<Arc<str>> {
        let mut state = self.cached.lock().await;
        if let Some((at, value)) = &*state {
            if at.elapsed() < Duration::from_secs(60) {
                return Some(value.clone());
            }
        }
        *state = None;
        let path = self.binding.clone();
        let value = tokio::task::spawn_blocking(move || {
            let file = std::fs::File::open(path).ok()?;
            if !file.metadata().ok()?.is_file() {
                return None;
            }
            let mut raw = String::new();
            file.take(8193).read_to_string(&mut raw).ok()?;
            if raw.len() > 8192 {
                return None;
            }
            super::usable_secret(&raw).map(Arc::<str>::from)
        })
        .await
        .ok()??;
        *state = Some((Instant::now(), value.clone()));
        Some(value)
    }

    async fn connect(&self) -> io::Result<UnixStream> {
        let mut s = UnixStream::connect(&self.socket).await?;
        if s.peer_cred()?.uid() != self.uid {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        s.write_all(HELLO).await?;
        let mut version = [0; 8];
        s.read_exact(&mut version).await?;
        if &version != READY {
            return Err(invalid());
        }
        Ok(s)
    }

    async fn send(&self, mut delivery: Value, body: &[u8]) -> io::Result<Reply> {
        let job = delivery.as_object_mut().ok_or_else(invalid)?.remove("job");
        let digest: [u8; 32] = Sha256::digest(body).into();
        let msg = serde_json::to_vec(&json!({"delivery":delivery,"bodySha256":digest,"job":job}))?;
        if msg.len() > MAX_FRAME {
            return Err(invalid());
        }
        let mut s = self.connect().await?;
        s.write_u32(msg.len() as u32).await?;
        s.write_all(&msg).await?;
        s.shutdown().await?;
        let len = s.read_u32().await? as usize;
        if !(1..=MAX_REPLY).contains(&len) {
            return Err(invalid());
        }
        let mut raw = vec![0; len];
        s.read_exact(&mut raw).await?;
        if s.read(&mut [0]).await? != 0 {
            return Err(invalid());
        }
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Answer {
            status: u16,
            body: Value,
        }
        let answer: Answer = serde_json::from_slice(&raw)?;
        if !matches!(answer.status, 200 | 400 | 409 | 500 | 503) || !answer.body.is_object() {
            return Err(invalid());
        }
        Ok(reply(answer.status, answer.body))
    }
}

fn reply(status: u16, body: Value) -> Reply {
    let mut r = Response::builder()
        .status(status)
        .header("content-type", "application/json")
        .header("cache-control", "no-store");
    if status == 405 {
        r = r.header("allow", "POST")
    }
    r.body(Full::new(Bytes::from(body.to_string())))
        .expect("fixed headers")
}

async fn handle(req: hyper::Request<Incoming>, cfg: Arc<Config>) -> Reply {
    let (parts, mut incoming) = req.into_parts();
    let h = &parts.headers;
    let get = |k: &str| h.get(k).and_then(|v| v.to_str().ok());
    let bad = || reply(400, json!({"error":"invalid request"}));
    if [
        "host",
        "content-length",
        "transfer-encoding",
        "content-encoding",
        "x-github-delivery",
        "x-github-event",
        "x-hub-signature-256",
    ]
    .iter()
    .any(|k| h.get_all(*k).iter().count() > 1)
        || (h.contains_key("transfer-encoding") && h.contains_key("content-length"))
        || (h.contains_key("transfer-encoding")
            && !get("transfer-encoding").is_some_and(|s| s.eq_ignore_ascii_case("chunked")))
        || (h.contains_key("content-encoding")
            && !get("content-encoding").is_some_and(|s| s.eq_ignore_ascii_case("identity")))
        || h.contains_key("trailer")
    {
        return bad();
    }
    if parts.uri.authority().is_some()
        || parts.uri != "/api/github/webhook"
        || !get("host").is_some_and(|s| s.eq_ignore_ascii_case(&cfg.host))
    {
        return reply(404, json!({"error":"not found"}));
    }
    let mut request = Request {
        method: parts.method.as_str(),
        content_length: get("content-length"),
        delivery: get("x-github-delivery"),
        event: get("x-github-event"),
        signature: get("x-hub-signature-256"),
        body: None,
    };
    let mut body = Vec::new();
    let secret = if request.method == "POST" && !super::declared_too_large(request.content_length) {
        cfg.secret().await
    } else {
        None
    };
    if secret.is_some() {
        while let Some(frame) = incoming.frame().await {
            let Some(data) = frame.ok().and_then(|f| f.into_data().ok()) else {
                return reply(400, json!({"error":"body could not be read"}));
            };
            if data.len() > MAX_BODY_BYTES - body.len() {
                return reply(413, json!({"error":"payload too large"}));
            }
            body.extend_from_slice(&data);
        }
        request.body = Some(Ok(&body));
    }
    match verify(&request, secret.as_deref()) {
        Verdict::Answer { status, body } => {
            if status == 401 {
                // Counted by the daily report (GitHub, "rejected").
                eprintln!("{}", daedalus_queries::loki::platform::BAD_SIGNATURE);
            }
            reply(status, body)
        }
        Verdict::Deliver(delivery) => cfg
            .send(delivery, &body)
            .await
            .unwrap_or_else(|_| reply(503, json!({"error":"delivery could not be processed"}))),
    }
}

async fn serve(
    stream: impl tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + 'static,
    cfg: Arc<Config>,
) {
    let service = service_fn(move |req| {
        let config = cfg.clone();
        async move { Ok::<_, Infallible>(handle(req, config).await) }
    });
    let _ = timeout(
        Duration::from_secs(15),
        http1::Builder::new()
            .keep_alive(false)
            .max_headers(64)
            .max_buf_size(32768)
            .timer(TokioTimer::new())
            .header_read_timeout(Duration::from_secs(4))
            .serve_connection(TokioIo::new(stream), service),
    )
    .await;
}

pub(crate) fn run(check: bool) -> io::Result<()> {
    let host = std::env::var("WEBHOOK_HOST").map_err(|_| invalid())?;
    if host.is_empty()
        || host.len() > 253
        || !host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
    {
        return Err(invalid());
    }
    let cfg = Arc::new(Config {
        host,
        uid: std::env::var("CONTROLLER_UID")
            .ok()
            .and_then(|v| v.parse().ok())
            .ok_or_else(invalid)?,
        socket: "/run/queries/webhook.sock".into(),
        binding: "/run/binding/webhook-secret".into(),
        cached: Mutex::new(None),
    });
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            if check {
                timeout(Duration::from_secs(3), async {
                    // A fresh site has no binding until its first App Apply.
                    // Only this health probe changes. Ingress always rejects
                    // a delivery without a usable secret and verified HMAC.
                    if std::env::var("WEBHOOK_UNCONFIGURED").as_deref() != Ok("1") {
                        cfg.secret().await.ok_or_else(invalid)?;
                    }
                    cfg.connect().await?.shutdown().await
                })
                .await??;
                return Ok(());
            }
            let listener = TcpListener::bind(("0.0.0.0", 8080)).await?;
            let permits = Arc::new(Semaphore::new(4));
            loop {
                let permit = permits
                    .clone()
                    .acquire_owned()
                    .await
                    .map_err(|_| invalid())?;
                let (s, _) = listener.accept().await?;
                let cfg = cfg.clone();
                tokio::spawn(async move {
                    let _permit = permit;
                    serve(s, cfg).await;
                });
            }
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fmt::Write;
    use tokio::net::UnixListener;

    fn fixture() -> Arc<Config> {
        let (a, _) = UnixStream::pair().unwrap();
        Arc::new(Config {
            host: "hooks.invalid".into(),
            uid: a.peer_cred().unwrap().uid(),
            socket: std::env::temp_dir().join(format!("hook-test-{}.sock", std::process::id())),
            binding: "/missing-webhook-fixture".into(),
            cached: Mutex::new(Some((Instant::now(), Arc::from("fixture")))),
        })
    }
    fn post(body: &[u8], event: &str) -> Vec<u8> {
        let mut signature = String::new();
        for byte in super::super::hmac_sha256(b"fixture", body) {
            write!(signature, "{byte:02x}").unwrap()
        }
        let mut header=format!("POST /api/github/webhook HTTP/1.1\r\nHost: hooks.invalid\r\nX-GitHub-Delivery: 00000000-0000-0000-0000-000000000001\r\nX-GitHub-Event: {event}\r\nX-Hub-Signature-256: sha256={signature}\r\nContent-Length: {}\r\n\r\n",body.len()).into_bytes();
        header.extend_from_slice(body);
        header
    }
    async fn request(cfg: Arc<Config>, wire: &[u8]) -> u16 {
        let (server, mut client) = tokio::io::duplex(65536);
        let task = tokio::spawn(serve(server, cfg));
        let _ = client.write_all(wire).await;
        let mut response = Vec::new();
        client.read_to_end(&mut response).await.unwrap();
        task.await.unwrap();
        std::str::from_utf8(&response)
            .unwrap()
            .split_ascii_whitespace()
            .nth(1)
            .unwrap()
            .parse()
            .unwrap()
    }
    #[tokio::test]
    async fn only_a_signed_typed_projection_crosses() {
        let cfg = fixture();
        let listener = UnixListener::bind(&cfg.socket).unwrap();
        let peer = tokio::spawn(async move {
            let (mut s, _) = listener.accept().await.unwrap();
            let mut hello = [0; 8];
            s.read_exact(&mut hello).await.unwrap();
            assert_eq!(&hello, HELLO);
            s.write_all(READY).await.unwrap();
            let len = s.read_u32().await.unwrap();
            let mut msg = Vec::new();
            s.read_to_end(&mut msg).await.unwrap();
            assert_eq!(msg.len(), len as usize);
            let payload: Value = serde_json::from_slice(&msg).unwrap();
            assert!(payload["delivery"].get("job").is_none());
            assert_eq!(payload["job"]["ownerId"], 88);
            assert_eq!(payload["job"]["owner"], "acme");
            assert!(payload["job"].get("extra").is_none());
            assert_eq!(payload["bodySha256"].as_array().unwrap().len(), 32);
            let data = serde_json::to_vec(&json!({"status":200,"body":{"status":"noted","job":4}}))
                .unwrap();
            s.write_u32(data.len() as u32).await.unwrap();
            s.write_all(&data).await.unwrap();
        });
        let data=serde_json::to_vec(&json!({"repository":{"name":"widget","owner":{"id":88,"login":"acme"}},"action":"queued","workflow_job":{
            "id":4,"run_id":31,"name":"build","status":"queued","labels":["self-hosted"],"created_at":"2026-12-01T00:00:00Z","extra":1}})).unwrap();
        let mut tampered = post(&data, "workflow_job");
        *tampered.last_mut().unwrap() = b' ';
        assert_eq!(request(cfg.clone(), &tampered).await, 401);
        assert_eq!(
            request(cfg.clone(), &post(&data, "workflow_job")).await,
            200
        );
        peer.await.unwrap();
        std::fs::remove_file(&cfg.socket).unwrap();
    }

    #[tokio::test]
    async fn refuses_bad_paths_headers_and_oversize_before_forwarding() {
        let cfg = fixture();
        for (line, host, headers, status) in [
            ("GET /api/github/webhook", "hooks.invalid", "", 405),
            ("POST /api/github/webhook", "other.invalid", "", 404),
            ("POST /api/github/webhook?x", "hooks.invalid", "", 404),
            (
                "POST /api/github/webhook",
                "hooks.invalid",
                "Content-Length: 5242881\r\n",
                413,
            ),
            (
                "POST /api/github/webhook",
                "hooks.invalid",
                "Content-Encoding: gzip\r\n",
                400,
            ),
            (
                "POST /api/github/webhook",
                "hooks.invalid",
                "X-GitHub-Event: push\r\nX-GitHub-Event: push\r\n",
                400,
            ),
            (
                "POST /api/github/webhook",
                "hooks.invalid",
                "X-Hub-Signature-256: a\r\nX-Hub-Signature-256: b\r\n",
                400,
            ),
        ] {
            let wire = format!("{line} HTTP/1.1\r\nHost: {host}\r\n{headers}\r\n");
            assert_eq!(request(cfg.clone(), wire.as_bytes()).await, status)
        }
        let mut chunked=b"POST /api/github/webhook HTTP/1.1\r\nHost: hooks.invalid\r\nTransfer-Encoding: chunked\r\n\r\n500001\r\n".to_vec();
        chunked.resize(chunked.len() + MAX_BODY_BYTES + 1, b'x');
        chunked.extend_from_slice(b"\r\n0\r\n\r\n");
        assert_eq!(request(cfg.clone(), &chunked).await, 413);
        assert_eq!(request(cfg.clone(), &post(b"{}", "push")).await, 400);
        *cfg.cached.lock().await = None;
        assert_eq!(request(cfg, &post(b"{}", "ping")).await, 503);
    }
}
