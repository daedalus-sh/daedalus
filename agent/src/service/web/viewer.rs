//! Private browser only. An open stream owns one permit and at most one
//! page future. Dropping the HTTP body drops the pending Unix socket too.
use super::*;
use daedalus_queries::loki::viewer::{
    tail::{Subscription, MAX_STREAMS},
    wire::{Range, Request as Query, OUTPUT},
    Source, Window,
};
use hyper::{body::Frame, http::request::Parts, HeaderMap};
use rand_core::{OsRng, RngCore};
use std::{
    collections::BTreeSet,
    future::Future,
    pin::Pin,
    task::{Context as Task, Poll},
    time::{Instant, SystemTime, UNIX_EPOCH},
};
use tokio::sync::SemaphorePermit;
static SLOTS: Semaphore = Semaphore::const_new(MAX_STREAMS);
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    source: Source,
    filter: String,
    window: Window,
    live: bool,
}
struct Session {
    headers: HeaderMap,
    legacy: PathBuf,
    /// Our sign-in with the legacy one off (6.4.5): it, not Node, names the
    /// owner, asked again at every page of the stream.
    sole: Option<Arc<access::Gate>>,
    socket: PathBuf,
    allowed: BTreeSet<Source>,
    owner: String,
    input: Input,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Grant {
    check: String,
    owner: String,
}
fn nonce() -> [u8; 16] {
    let mut bytes = [0; 16];
    OsRng.fill_bytes(&mut bytes);
    bytes
}
fn now() -> Option<u64> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_secs()
        .checked_sub(2)
}
/// The browser's identity, as Node's bootstrap reads it, and nothing else.
pub(super) fn identity(web: &Web, h: &HeaderMap) -> Result<HeaderMap> {
    let mut headers = HeaderMap::new();
    for name in ["host", "cookie", "x-proxy-proof", "user-agent"] {
        for v in h.get_all(name) {
            headers.append(name, v.clone());
        }
    }
    headers.insert("x-forwarded-host", web.host.parse()?);
    headers.insert("x-forwarded-proto", "https".parse()?);
    headers.insert("x-controller-revision", web.revision.parse()?);
    Ok(headers)
}
/// Asks Node, now, whether the browser behind `headers` is an
/// administrator: the bootstrap with a fresh check it must echo beside the
/// owner. None on any doubt; nothing is kept.
pub(super) async fn administrator(legacy: PathBuf, headers: HeaderMap) -> Option<String> {
    timeout(Duration::from_secs(3), async {
        let check = format!("{:032x}", u128::from_le_bytes(nonce()));
        let mut req = Request::get("/api/controller/bootstrap")
            .body(Full::new(Bytes::new()))
            .ok()?;
        *req.headers_mut() = headers;
        req.headers_mut()
            .insert("x-controller-viewer", check.parse().ok()?);
        crate::service::legacy_calls::record(crate::service::legacy_calls::AUTHORIZE, "viewer");
        let socket = UnixStream::connect(&legacy).await.ok()?;
        if Some(socket.peer_cred().ok()?.uid()) != crate::os::own_uid() {
            return None;
        }
        let (mut sender, conn) = hyper::client::conn::http1::handshake(TokioIo::new(socket))
            .await
            .ok()?;
        tokio::spawn(async move {
            let _ = timeout(Duration::from_secs(3), conn).await;
        });
        let response = sender.send_request(req).await.ok()?;
        if response.status() != StatusCode::OK {
            return None;
        }
        let bytes = Limited::new(response.into_body(), 2048)
            .collect()
            .await
            .ok()?
            .to_bytes();
        let g: Grant = serde_json::from_slice(&bytes).ok()?;
        (g.check == check && !g.owner.is_empty()).then_some(g.owner)
    })
    .await
    .ok()?
}
impl Session {
    async fn authorize(&self) -> Result<Option<String>> {
        match &self.sole {
            Some(gate) => gate.owner(&self.headers).await,
            None => Ok(administrator(self.legacy.clone(), self.headers.clone()).await),
        }
    }
    async fn page(&self, range: Range, end: u64) -> Option<daedalus_queries::loki::viewer::Page> {
        let q = Query {
            source: self.input.source.clone(),
            filter: self.input.filter.clone(),
            range,
        };
        let id = nonce();
        let frame = q.encode(&self.allowed, end, id)?;
        let data = timeout(
            Duration::from_secs(12),
            daily::read_fixed(self.socket.clone(), frame, OUTPUT),
        )
        .await
        .ok()?
        .ok()?;
        let page = q.verify(&self.allowed, end, id, &data)?;
        (self.authorize().await.ok()?? == self.owner).then_some(page)
    }
}
struct Tail {
    session: Session,
    subscription: Subscription,
    _slot: SemaphorePermit<'static>,
}
type Next = Pin<Box<dyn Future<Output = Option<(Tail, Bytes)>> + Send>>;
fn next(mut tail: Tail) -> Next {
    let expires = tail.subscription.expires();
    Box::pin(async move {
        tokio::time::timeout_at(expires.into(), async move {
            tokio::time::sleep(Duration::from_secs(3)).await;
            let authorized = tail.session.authorize().await.ok()?? == tail.session.owner;
            let start = tail.subscription.ready(Instant::now(), authorized).ok()? / 1_000_000_000;
            let end = now()?;
            let page = tail.session.page(Range::Since(start), end).await?;
            let batch = tail
                .subscription
                .accept(Instant::now(), true, end.checked_mul(1_000_000_000)?, page)
                .ok()?;
            let mut bytes = serde_json::to_vec(&batch).ok()?;
            bytes.push(b'\n');
            Some((tail, Bytes::from(bytes)))
        })
        .await
        .ok()?
    })
}
struct Stream {
    first: Option<Bytes>,
    pending: Next,
}
impl hyper::body::Body for Stream {
    type Data = Bytes;
    type Error = Infallible;
    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Task<'_>,
    ) -> Poll<Option<std::result::Result<Frame<Bytes>, Infallible>>> {
        if let Some(first) = self.first.take() {
            return Poll::Ready(Some(Ok(Frame::data(first))));
        }
        match self.pending.as_mut().poll(cx) {
            Poll::Pending => Poll::Pending,
            Poll::Ready(None) => Poll::Ready(None),
            Poll::Ready(Some((tail, data))) => {
                self.pending = next(tail);
                Poll::Ready(Some(Ok(Frame::data(data))))
            }
        }
    }
}
pub(super) async fn handle(web: &Web, parts: Parts, body: Incoming) -> Result<Response<Body>> {
    // Traefik can send headers and a small POST body in separate writes.
    // Dropping an unread body can reset the relay before it forwards our
    // 403 or 404. Bound and consume it even on the disabled path.
    let Ok(bytes) = Limited::new(body, 4096).collect().await else {
        return Ok(refuse(StatusCode::PAYLOAD_TOO_LARGE));
    };
    let Some(socket) = env::var_os("DAEDALUS_VIEWER_SOCKET")
        .map(PathBuf::from)
        .filter(|s| s.is_absolute())
    else {
        return Ok(refuse(StatusCode::NOT_FOUND));
    };
    let h = &parts.headers;
    if parts.method != hyper::Method::POST
        || parts.uri.query().is_some()
        || h.contains_key("x-reader-token")
        || h.contains_key(header::AUTHORIZATION)
        || !h.contains_key("x-proxy-proof")
        || !h.contains_key(header::COOKIE)
        || h.get_all(header::ORIGIN).iter().count() != 1
        || h.get(header::ORIGIN).and_then(|v| v.to_str().ok())
            != Some(format!("https://{}", web.host).as_str())
        || h.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()) != Some("application/json")
    {
        return Ok(refuse(StatusCode::FORBIDDEN));
    }
    let Ok(input) = serde_json::from_slice::<Input>(&bytes.to_bytes()) else {
        return Ok(refuse(StatusCode::BAD_REQUEST));
    };
    let headers = identity(web, h)?;
    let allowed = serde_json::from_str(&env::var("DAEDALUS_VIEWER_SOURCES")?)?;
    let mut session = Session {
        headers,
        socket,
        legacy: web.legacy.clone(),
        sole: web.access.clone().filter(|gate| gate.sole()),
        input,
        allowed,
        owner: String::new(),
    };
    let Some(owner) = session.authorize().await? else {
        return Ok(refuse(StatusCode::FORBIDDEN));
    };
    session.owner = owner;
    if !session.allowed.contains(&session.input.source) {
        return Ok(refuse(StatusCode::NOT_FOUND));
    }
    let Ok(slot) = SLOTS.try_acquire() else {
        return Ok(refuse(StatusCode::TOO_MANY_REQUESTS));
    };
    let end = now().context("clock")?;
    let Some(page) = session
        .page(Range::History(session.input.window), end)
        .await
    else {
        return Ok(refuse(StatusCode::SERVICE_UNAVAILABLE));
    };
    let mut first = serde_json::to_vec(&page)?;
    first.push(b'\n');
    let body = if session.input.live {
        let subscription = Subscription::start(
            Instant::now(),
            end.checked_mul(1_000_000_000).context("clock")?,
            false,
        )
        .context("expiry")?;
        Stream {
            first: Some(first.into()),
            pending: next(Tail {
                session,
                subscription,
                _slot: slot,
            }),
        }
        .map_err(|never| match never {})
        .boxed_unsync()
    } else {
        full(first)
    };
    Ok(Response::builder()
        .header(header::CACHE_CONTROL, "no-store, no-transform")
        .header(header::CONTENT_TYPE, "application/x-ndjson")
        .header("x-content-type-options", "nosniff")
        .body(body)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    fn session(dir: &Path) -> Session {
        let source = Source::Container("demo".into());
        Session {
            headers: HeaderMap::new(),
            legacy: dir.join("grant"),
            sole: None,
            socket: dir.join("query"),
            owner: "owner".into(),
            allowed: BTreeSet::from([source.clone()]),
            input: Input {
                source,
                filter: String::new(),
                window: Window::Hour,
                live: true,
            },
        }
    }
    async fn issue(listener: &UnixListener, owner: &'static str) {
        let (socket, _) = listener.accept().await.unwrap();
        hyper::server::conn::http1::Builder::new()
            .keep_alive(false)
            .serve_connection(
                TokioIo::new(socket),
                service_fn(move |r: Request<Incoming>| async move {
                    assert_eq!(r.uri(), "/api/controller/bootstrap");
                    let check = r.headers()["x-controller-viewer"].to_str().unwrap();
                    Ok::<_, Infallible>(Response::new(full(
                        serde_json::json!({"check":check,"owner":owner}).to_string(),
                    )))
                }),
            )
            .await
            .unwrap();
    }
    async fn reply(listener: &UnixListener, end: u64) {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut header = [0; 16];
        let mut payload = [0; daedalus_queries::loki::viewer::wire::INPUT];
        socket.read_exact(&mut header).await.unwrap();
        socket.read_exact(&mut payload).await.unwrap();
        let (t, id, req) = Query::decode(header, &payload, end).unwrap();
        assert_eq!(req.source, Source::Container("demo".into()));
        let data = serde_json::json!([t,id,{"entries":[{"atNs":(t*1_000_000_000-1).to_string(),"line":"fixture","shortened":false}],"truncated":false}]);
        socket.write_all(data.to_string().as_bytes()).await.unwrap();
    }
    #[tokio::test]
    async fn recheck_after_read_and_disconnect_while_waiting() {
        let dir = std::env::temp_dir().join(format!("log-{}", OsRng.next_u64()));
        std::fs::create_dir(&dir).unwrap();
        let s = session(&dir);
        let grants = UnixListener::bind(&s.legacy).unwrap();
        let pages = UnixListener::bind(&s.socket).unwrap();
        timeout(Duration::from_secs(10), async {
            let end = now().unwrap();
            for actor in ["owner", "changed"] {
                let (result, _, _) = tokio::join!(
                    s.page(Range::History(Window::Hour), end),
                    reply(&pages, end),
                    issue(&grants, actor)
                );
                assert_eq!(result.is_some(), actor == "owner");
            }
            let mut blocked = Box::pin(s.page(Range::History(Window::Hour), end));
            let (mut connection, _) = tokio::select! {
            _=&mut blocked=>panic!("unexpected reply"),
            pair=pages.accept()=>pair.unwrap()
            };
            let mut frame = [0; 16 + daedalus_queries::loki::viewer::wire::INPUT];
            tokio::select! {
                _ = &mut blocked => panic!("unexpected reply"),
                received = connection.read_exact(&mut frame) => received.unwrap(),
            };
            drop(blocked);
            assert_eq!(connection.read(&mut [0]).await.unwrap(), 0);
        })
        .await
        .unwrap();
        std::fs::remove_file(s.legacy).unwrap();
        std::fs::remove_file(s.socket).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }
    #[tokio::test]
    async fn stalled_consumers_leave_capacity_and_release_on_drop() {
        let end = now().unwrap() * 1_000_000_000;
        let mut bodies = Vec::new();
        for _ in 0..64 {
            if let Ok(slot) = SLOTS.try_acquire() {
                let subscription = Subscription::start(Instant::now(), end, false).unwrap();
                let mut stream = Stream {
                    first: Some(Bytes::from_static(b"first")),
                    pending: next(Tail {
                        session: session(Path::new("/unused")),
                        subscription,
                        _slot: slot,
                    }),
                };
                assert!(stream.frame().await.is_some());
                bodies.push(stream);
            }
        }
        assert_eq!(bodies.len(), MAX_STREAMS);
        assert!(SLOTS.try_acquire().is_err());
        drop(bodies);
        assert_eq!(SLOTS.available_permits(), MAX_STREAMS);
    }
}
