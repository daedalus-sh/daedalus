//! Private browser only. An open stream owns one permit and at most one
//! page future. Dropping the HTTP body drops the pending Unix socket too.
use super::*;
use daedalus_queries::loki::viewer::{
    tail::{Subscription, MAX_STREAMS},
    wire::{Range, Request as Query, OUTPUT},
    Level, Source, Window,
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
    /// From and to, in Unix seconds: in place of `window`.
    #[serde(default)]
    between: Option<(u64, u64)>,
    #[serde(default)]
    levels: Vec<Level>,
    /// How many lines there are, in place of the lines.
    #[serde(default)]
    count: bool,
}
impl Input {
    fn range(&self) -> Range {
        match self.between {
            Some((from, to)) => Range::Between(from, to),
            None => Range::History(self.window),
        }
    }
}
struct Session {
    headers: HeaderMap,
    /// Names the owner, asked again at every page of the stream.
    gate: Arc<access::Gate>,
    socket: PathBuf,
    allowed: BTreeSet<Source>,
    owner: String,
    input: Input,
}
fn nonce() -> [u8; 16] {
    let mut bytes = [0; 16];
    OsRng.fill_bytes(&mut bytes);
    bytes
}
/// Seconds: a month of every log takes the store about twenty.
const COUNTING: u64 = daedalus_queries::loki::viewer::counts::LONGEST + 2;
fn now() -> Option<u64> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_secs()
        .checked_sub(2)
}
impl Session {
    async fn authorize(&self) -> Result<Option<String>> {
        self.gate.owner(&self.headers).await
    }
    fn ask(&self, range: Range, count: bool) -> Query {
        Query {
            source: self.input.source.clone(),
            filter: self.input.filter.clone(),
            range,
            levels: self.input.levels.clone(),
            count,
        }
    }
    async fn answer(&self, q: &Query, end: u64, id: [u8; 16]) -> Option<Vec<u8>> {
        let frame = q.encode(&self.allowed, end, id)?;
        timeout(
            Duration::from_secs(if q.count { COUNTING } else { 12 }),
            daily::read_fixed(self.socket.clone(), frame, OUTPUT),
        )
        .await
        .ok()?
        .ok()
    }
    async fn page(&self, range: Range, end: u64) -> Option<daedalus_queries::loki::viewer::Page> {
        let (q, id) = (self.ask(range, false), nonce());
        let data = self.answer(&q, end, id).await?;
        let page = q.verify(&self.allowed, end, id, &data)?;
        (self.authorize().await.ok()?? == self.owner).then_some(page)
    }
    async fn counts(&self, end: u64) -> Option<Vec<u8>> {
        let (q, id) = (self.ask(self.input.range(), true), nonce());
        let data = self.answer(&q, end, id).await?;
        let counts = q.verify_counts(&self.allowed, end, id, &data)?;
        (self.authorize().await.ok()?? == self.owner).then_some(())?;
        serde_json::to_vec(&counts).ok()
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
        || h.get(header::ORIGIN).and_then(|v| v.to_str().ok()) != Some(web.origin.as_str())
        || h.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()) != Some("application/json")
    {
        return Ok(refuse(StatusCode::FORBIDDEN));
    }
    let Ok(input) = serde_json::from_slice::<Input>(&bytes.to_bytes()) else {
        return Ok(refuse(StatusCode::BAD_REQUEST));
    };
    let allowed = serde_json::from_str(&env::var("DAEDALUS_VIEWER_SOURCES")?)?;
    let mut session = Session {
        headers: h.clone(),
        socket,
        gate: web.access.clone(),
        input,
        allowed,
        owner: String::new(),
    };
    let Some(owner) = session.authorize().await? else {
        return Ok(refuse(StatusCode::FORBIDDEN));
    };
    session.owner = owner;
    if !session.input.source.permitted(&session.allowed) {
        return Ok(refuse(StatusCode::NOT_FOUND));
    }
    let end = now().context("clock")?;
    if session.input.count {
        let Some(counts) = session.counts(end).await else {
            return Ok(refuse(StatusCode::SERVICE_UNAVAILABLE));
        };
        return Ok(Response::builder()
            .header(header::CACHE_CONTROL, "no-store")
            .header(header::CONTENT_TYPE, "application/json")
            .header("x-content-type-options", "nosniff")
            .body(full(counts))?);
    }
    // The past has no new lines.
    if session.input.live && session.input.between.is_some() {
        return Ok(refuse(StatusCode::BAD_REQUEST));
    }
    let Ok(slot) = SLOTS.try_acquire() else {
        return Ok(refuse(StatusCode::TOO_MANY_REQUESTS));
    };
    let Some(page) = session.page(session.input.range(), end).await else {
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
    #[cfg(unix)]
    use daedalus_people::People;
    #[cfg(unix)]
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    fn session(dir: &Path, gate: access::Gate, headers: HeaderMap) -> Session {
        let source = Source::Container("demo".into());
        Session {
            headers,
            gate: Arc::new(gate),
            socket: dir.join("query"),
            owner: "owner".into(),
            allowed: BTreeSet::from([source.clone()]),
            input: Input {
                source,
                filter: String::new(),
                window: Window::Hour,
                live: true,
                between: None,
                levels: vec![],
                count: false,
            },
        }
    }
    #[cfg(unix)]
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
    /// The owner is asked again at every page: signed out, or no longer an
    /// owner, the next page is refused.
    #[cfg(unix)]
    #[tokio::test]
    async fn recheck_after_read_and_disconnect_while_waiting() {
        let dir = std::env::temp_dir().join(format!("log-{}", OsRng.next_u64()));
        std::fs::create_dir(&dir).unwrap();
        let origin = "https://controller.invalid";
        let people = Arc::new(People::open(&dir.join("core.sqlite")).unwrap());
        let at = now().unwrap() as i64 + 2;
        let code = people.mint_setup_code(at).unwrap().unwrap();
        let pw = "correct horse battery";
        let (token, owner) = people.setup(&code, "owner", pw, at).unwrap().unwrap();
        let mut headers = HeaderMap::new();
        let cookie = format!("{}={}", access::COOKIE_SECURE, token.as_str());
        headers.insert(header::COOKIE, cookie.parse().unwrap());
        let gate = access::Gate::new(Some(people.clone()), origin);
        let s = session(&dir, gate, headers);
        let pages = UnixListener::bind(&s.socket).unwrap();
        timeout(Duration::from_secs(10), async {
            let end = now().unwrap();
            let (page, _) = tokio::join!(
                s.page(Range::History(Window::Hour), end),
                reply(&pages, end)
            );
            assert!(page.is_some());
            let ended = async {
                people
                    .revoke_sessions(&owner, "owner", at)
                    .unwrap()
                    .unwrap();
                reply(&pages, end).await;
            };
            let (page, _) = tokio::join!(s.page(Range::History(Window::Hour), end), ended);
            assert!(page.is_none());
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
        drop(s);
        std::fs::remove_dir_all(dir).unwrap();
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
                        session: session(
                            Path::new("/unused"),
                            access::Gate::new(None, "https://controller.invalid"),
                            HeaderMap::new(),
                        ),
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
