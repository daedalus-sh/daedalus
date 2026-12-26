//! Controller-only HTTP boundary. One bounded runtime, one request per
//! connection. No TCP bind, DNS, redirect following or write retries.
mod access;
pub(crate) mod activity;
mod audit;
mod boards;
pub(crate) mod broke;
mod compose;
mod connectivity;
pub(crate) mod copies;
pub(super) mod daily;
pub(in crate::service) mod deploy;
pub(in crate::service) use deploy::hook::Inputs as WebhookInputs;
pub(crate) mod ends;
mod feeds;
pub(super) mod frames;
pub(in crate::service) mod games;
pub(crate) mod health_days;
mod host;
mod infrastructure;
pub(crate) mod integrations;
mod inventory;
pub(in crate::service) mod machine_writes;
pub(super) mod machines;
mod mcp;
mod module_page;
pub(super) mod nodes;
mod operations;
pub(super) mod own_home;
mod parts;
mod phone;
pub(crate) mod placing;
pub(crate) mod playing;
mod reports;
mod routes;
pub(crate) mod runners;
pub(crate) mod runs;
mod site;
mod sole;
mod tabs;
pub(crate) mod tools;
pub(crate) mod verdict;
mod viewer;
pub(crate) mod waiting;
use crate::controller::admission::{admits, Caller};
use crate::os::neighbours::{self, UnixListener, UnixStream};
use anyhow::{ensure, Context, Result};
use daedalus_controller_core::operations::Mode;
#[cfg(test)]
pub(crate) use deploy::github::BuildCommit;
use http_body_util::{combinators::UnsyncBoxBody, BodyExt, Full, Limited};
use hyper::{
    body::{Bytes, Incoming},
    header,
    service::service_fn,
    Request, Response, StatusCode,
};
use hyper_util::rt::TokioIo;
use routes::{route, Route};
use serde::Deserialize;
use std::{
    convert::Infallible,
    env,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tokio::{
    sync::{oneshot, Semaphore},
    time::timeout,
};

type Body = UnsyncBoxBody<Bytes, Box<dyn std::error::Error + Send + Sync>>;
fn full(bytes: impl Into<Bytes>) -> Body {
    Full::new(bytes.into())
        .map_err(|never| match never {})
        .boxed_unsync()
}
fn refuse(status: StatusCode) -> Response<Body> {
    Response::builder()
        .status(status)
        .header(header::CACHE_CONTROL, "no-store")
        .body(full(""))
        .unwrap()
}
/// A failed operation: its status, and its fixed sentence for the page.
fn told(error: operations::OpError) -> Response<Body> {
    let body = serde_json::json!({ "error": error.reason() }).to_string();
    let mut response = refuse(error.status());
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        header::HeaderValue::from_static("application/json"),
    );
    *response.body_mut() = full(body);
    response
}
/// What a request that ended in an error is answered: 503 when the people
/// store could not say who asked, 502 for anything else.
fn failed(e: &anyhow::Error) -> StatusCode {
    if e.is::<access::Down>() {
        StatusCode::SERVICE_UNAVAILABLE
    } else {
        StatusCode::BAD_GATEWAY
    }
}
struct Web {
    handlers: operations::Context,
    assets: PathBuf,
    metrics: daily::Inputs,
    names: access::Names,
    revision: String,
    csp: String,
    /// The browser sign-in (access.rs): the only one there is.
    access: Arc<access::Gate>,
}
pub(super) struct Server {
    _stop: oneshot::Sender<()>,
}
impl Server {
    pub(super) fn start() -> Result<Option<Self>> {
        let Some(path) = env::var_os("DAEDALUS_WEB_SOCKET").map(PathBuf::from) else {
            return Ok(None);
        };
        let assets = PathBuf::from(env::var("DAEDALUS_WEB_ASSETS")?);
        let assets = assets.canonicalize().unwrap_or(assets);
        ensure!(
            assets.join("index.html").is_file(),
            "missing controller build"
        );
        let host = env::var("DAEDALUS_WEB_HOST")?;
        let csp = env::var("DAEDALUS_WEB_CSP")?;
        let scheme = access::scheme(&host, env::var("DAEDALUS_WEB_SCHEME").ok().as_deref())?;
        let mut names = access::Names::new(scheme, &host);
        if crate::controller::home::no_domain() {
            names = names.and_local(daedalus_names::HOME);
        }
        let web = Arc::new(Web {
            access: access::Gate::configured(names.clone())?,
            names,
            handlers: operations::Context::configured(),
            revision: assets.file_name().unwrap().to_string_lossy().into_owned(),
            assets,
            metrics: daily::Inputs::configured(),
            csp,
        });
        let uid = crate::os::own_uid().ok_or_else(|| anyhow::anyhow!("missing uid"))?;
        // The ingress adapter, under a user of its own, reaches the socket
        // through the directory's group, which may only traverse it; the
        // socket is then open and the peer check is the gate. The shotter reads
        // the pages on this socket too, with its token: as this uid, or as the
        // apps' account where they have one of their own.
        let edge = super::edge::adapter_uid("EDGE")
            .ok_or_else(|| anyhow::anyhow!("invalid DAEDALUS_EDGE_UID"))?;
        let reader = super::edge::adapter_uid("READER")
            .ok_or_else(|| anyhow::anyhow!("invalid DAEDALUS_READER_UID"))?;
        let shared = edge != uid;
        let listener = neighbours::bind_private(&path, shared).context("the web socket")?;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .max_blocking_threads(4)
            .build()?;
        let _enter = runtime.enter();
        let listener = UnixListener::from_std(listener)?;
        drop(_enter);
        let (stop, mut done) = oneshot::channel();
        std::thread::Builder::new()
            .name("controller-web".into())
            .spawn(move || {
                runtime.block_on(async move {
                    let slots = Arc::new(Semaphore::new(64));
                    loop {
                        let accepted = tokio::select! {_=&mut done =>break, a=listener.accept()=>a};
                        let Ok((socket, _)) = accepted else {
                            tokio::time::sleep(Duration::from_millis(100)).await;
                            continue;
                        };
                        let peer = socket.peer_cred().map(|c| c.uid()).ok();
                        if peer != Some(edge) && peer != Some(reader) {
                            continue;
                        }
                        let Ok(slot) = slots.clone().try_acquire_owned() else {
                            continue;
                        };
                        let web = web.clone();
                        tokio::spawn(async move {
                            let _slot = slot;
                            let service = service_fn(move |request| {
                                let web = web.clone();
                                async move {
                                    let reply =
                                        timeout(Duration::from_secs(25), web.handle(request))
                                            .await
                                            .map_err(Into::into)
                                            .flatten()
                                            .unwrap_or_else(|e| refuse(failed(&e)));
                                    Ok::<_, Infallible>(reply)
                                }
                            });
                            let mut http = hyper::server::conn::http1::Builder::new();
                            http.keep_alive(false)
                                .max_buf_size(32768)
                                .timer(hyper_util::rt::TokioTimer::new())
                                .header_read_timeout(Duration::from_secs(5));
                            let _ = timeout(
                                Duration::from_secs(3600),
                                http.serve_connection(TokioIo::new(socket), service),
                            )
                            .await;
                        });
                    }
                })
            })?;
        Ok(Some(Self { _stop: stop }))
    }
}

/// The request an operation came in, checked against its route and, for a
/// page, this build of it.
fn envelope(id: &str, bytes: &[u8], page: Option<&str>) -> Result<Envelope, StatusCode> {
    let msg: Envelope = serde_json::from_slice(bytes).map_err(|_| StatusCode::BAD_REQUEST)?;
    if msg.id != id || !valid_uuid(&msg.request_id) {
        return Err(StatusCode::BAD_REQUEST);
    }
    if msg.version != 1 || page.is_some_and(|page| msg.revision != page) {
        return Err(StatusCode::PRECONDITION_FAILED);
    }
    Ok(msg)
}
fn nonce() -> String {
    use rand_core::{OsRng, RngCore};
    let mut random = [0; 16];
    OsRng.fill_bytes(&mut random);
    format!("{:032x}", u128::from_le_bytes(random))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Envelope {
    id: String,
    version: u32,
    revision: String,
    request_id: String,
    #[serde(default)]
    input: serde_json::Value,
}
fn valid_uuid(id: &str) -> bool {
    id.len() == 36
        && id.bytes().enumerate().all(|(i, c)| match i {
            8 | 13 | 18 | 23 => c == b'-',
            14 => c == b'4',
            19 => matches!(c, b'8' | b'9' | b'a' | b'b'),
            _ => c.is_ascii_hexdigit(),
        })
}
/// The digest of a device's token. A request with a cookie is a page's.
fn device_token(headers: &hyper::HeaderMap) -> Option<[u8; 32]> {
    phone::presented(headers).filter(|_| !headers.contains_key(header::COOKIE))
}

impl Web {
    async fn handle(&self, req: Request<Incoming>) -> Result<Response<Body>> {
        let (parts, body) = req.into_parts();
        let headers = &parts.headers;
        let path = parts.uri.path();
        if parts.uri.authority().is_some()
            || headers.get_all(header::HOST).iter().count() != 1
            || !self.names.host(headers.get(header::HOST))
        {
            return Ok(refuse(StatusCode::MISDIRECTED_REQUEST));
        }
        let gate = &self.access;
        if access::owns(path) {
            return gate.handle(parts, body).await;
        }
        let get = parts.method == hyper::Method::GET;
        if get && path == "/api/auth/end" {
            return gate.end_session(headers).await;
        }
        if let Some(retired) = access::retired(path) {
            return Ok(retired);
        }
        // The networkless browser uses the existing GET-only reader credential.
        // A proxied browser never participates, even if it sends reader headers.
        let reader = get
            && headers.contains_key("x-reader-token")
            && !headers.contains_key("x-proxy-proof")
            && !headers.contains_key(header::COOKIE)
            && !headers.contains_key(header::AUTHORIZATION);
        match route(&parts.method, path) {
            Route::Viewer => viewer::handle(self, parts, body).await,
            Route::Page => self.page(path, parts.method == hyper::Method::HEAD).await,
            Route::Missing => Ok(refuse(StatusCode::NOT_FOUND)),
            Route::Bootstrap => {
                if parts.uri.query().is_some() {
                    return Ok(refuse(StatusCode::BAD_REQUEST));
                }
                sole::bootstrap(self, gate, headers, reader).await
            }
            Route::Resource => self.resource(parts, body, reader).await,
            Route::Reader(action) => {
                use base64::{engine::general_purpose::STANDARD, Engine};
                if !reader || parts.uri.query().is_some() || !sole::reader(headers) {
                    return Ok(refuse(StatusCode::FORBIDDEN));
                }
                let Some(encoded) = headers.get("x-controller-read").filter(|h| h.len() <= 8192)
                else {
                    return Ok(refuse(StatusCode::BAD_REQUEST));
                };
                let Ok(bytes) = STANDARD.decode(encoded.as_bytes()) else {
                    return Ok(refuse(StatusCode::BAD_REQUEST));
                };
                let msg = match envelope(action.id, &bytes, Some(&self.revision)) {
                    Ok(msg) => msg,
                    Err(status) => return Ok(refuse(status)),
                };
                let grant = machine_writes::Grant::own(None, &msg.request_id);
                let selection = daily::Selection::own(&self.metrics, &msg, headers);
                machine_writes::GRANT
                    .scope(grant, self.answer(msg, selection))
                    .await
            }
            Route::Operation(action) => {
                // A page's request says where it came from; a device's is sent
                // by no page.
                let ours = self.names.origin(headers)
                    && headers
                        .get("sec-fetch-site")
                        .is_none_or(|v| v == "same-origin");
                if device_token(headers).is_none() && !ours {
                    return Ok(refuse(StatusCode::FORBIDDEN));
                }
                if parts.uri.query().is_some()
                    || headers.get_all(header::CONTENT_TYPE).iter().count() != 1
                    || headers
                        .get(header::CONTENT_TYPE)
                        .is_none_or(|v| v != "application/json")
                    || headers.contains_key(header::CONTENT_ENCODING)
                {
                    return Ok(refuse(StatusCode::UNSUPPORTED_MEDIA_TYPE));
                }
                let Ok(bytes) = Limited::new(body, 2 * 1024 * 1024)
                    .collect()
                    .await
                    .map(|b| b.to_bytes())
                else {
                    return Ok(refuse(StatusCode::PAYLOAD_TOO_LARGE));
                };
                let device = match self.device(headers).await {
                    Ok(device) => device,
                    Err(status) => return Ok(refuse(status)),
                };
                // A device brings its own screens: what the bootstrap
                // offers is its contract, not this build of the page.
                let page = device.is_none().then_some(self.revision.as_str());
                let msg = match envelope(action.id, &bytes, page) {
                    Ok(msg) => msg,
                    Err(status) => return Ok(refuse(status)),
                };
                let person = device.as_ref().map(|d| d.person);
                let actor = if let Some(device) = device {
                    if !admits(action, device.caller) {
                        return Ok(refuse(StatusCode::FORBIDDEN));
                    }
                    (action.mode != Mode::Read).then(|| format!("node:{}", device.name))
                } else {
                    match gate.decide(headers, action).await? {
                        access::Decision::Allowed { actor } => actor,
                        // The login page's read is anyone's, signed in or not.
                        access::Decision::Absent if admits(action, Caller::Stranger) => None,
                        access::Decision::Absent => return Ok(refuse(StatusCode::UNAUTHORIZED)),
                        access::Decision::Denied => return Ok(refuse(StatusCode::FORBIDDEN)),
                    }
                };
                let asker = actor.clone().filter(|_| action.mode != Mode::Read);
                let through = if person.is_some() { "device" } else { "screen" };
                let began = std::time::Instant::now();
                // Its owner is the grant.
                let grant = machine_writes::Grant::own(actor, &msg.request_id);
                // The Profile operations' account: the person's Pocket ID
                // link, looked up for them alone.
                let who = if site::PROFILE_OPERATIONS.contains(&action.id) {
                    gate.pocket_id_of(headers, person).await
                } else {
                    site::Who::Nobody
                };
                let selection = daily::Selection::own(&self.metrics, &msg, headers);
                let reply = machine_writes::GRANT
                    .scope(
                        grant,
                        site::PROFILE_WHO.scope(who, self.answer(msg, selection)),
                    )
                    .await;
                if let Some(who) = asker {
                    use hyper::body::Body as _;
                    let ok = reply.as_ref().ok();
                    audit::asked(&audit::Asked {
                        who: &who,
                        through,
                        action,
                        went: ok.is_some_and(|r| r.status().is_success()),
                        took: began.elapsed(),
                        bytes: ok.and_then(|r| r.body().size_hint().exact()),
                    });
                }
                reply
            }
        }
    }
    /// The paired device behind a request; None for a page's.
    async fn device(
        &self,
        headers: &hyper::HeaderMap,
    ) -> Result<Option<access::Device>, StatusCode> {
        let Some(digest) = device_token(headers) else {
            return Ok(None);
        };
        let device = self.access.device(digest).await;
        device.map(Some).ok_or(StatusCode::UNAUTHORIZED)
    }
    /// The named resources beside the operations, each with its own credential.
    async fn resource(
        &self,
        parts: hyper::http::request::Parts,
        body: Incoming,
        reader: bool,
    ) -> Result<Response<Body>> {
        let headers = &parts.headers;
        let path = parts.uri.path();
        // The census, gatus and the edge's container check read it.
        if path == "/api/healthz" {
            return Ok(self.health().await);
        }
        // The deploy platform's three image routes (deploy/served.rs).
        if let Some(image) = deploy::served::route(path) {
            return deploy::served::serve(self, headers, reader, image).await;
        }
        // The pictures a person added to a part (parts.rs).
        if let Some(id) = parts::route(path) {
            if !deploy::served::admitted(self, headers, reader).await? {
                return Ok(refuse(if reader {
                    StatusCode::FORBIDDEN
                } else {
                    StatusCode::UNAUTHORIZED
                }));
            }
            return parts::serve(id).await;
        }
        // The signed-in person's Pocket ID picture: the account the people
        // store links to them (site/profile.rs).
        if path == "/api/profile-picture" {
            let person = match self.device(headers).await {
                Ok(device) => device.map(|d| d.person),
                Err(status) => return Ok(refuse(status)),
            };
            let who = self.access.pocket_id_of(headers, person).await;
            return Ok(site::profile_picture(&self.handlers, &who).await);
        }
        if path == "/settings/github/callback" {
            return deploy::writes::github_live::callback(
                self,
                headers,
                parts.uri.query().unwrap_or_default(),
            )
            .await;
        }
        // The three MCP endpoints: the store proves the token (mcp/gate.rs)
        // and every request is answered here, refusals included (mcp/door.rs).
        if mcp::endpoint(path) {
            if parts.method != hyper::Method::POST {
                return Ok(mcp::not_post());
            }
            // The token first: a stranger's body is not kept, only a
            // small one read so that dropping it cannot reset the
            // connection ahead of the refusal (as in viewer.rs).
            let who = match mcp::gate::authenticate(path, headers).await {
                Ok(who) => who,
                Err(refusal) => {
                    let _ = Limited::new(body, 64 * 1024).collect().await;
                    return Ok(refusal);
                }
            };
            let Ok(bytes) = Limited::new(body, 32 * 1024 * 1024)
                .collect()
                .await
                .map(|b| b.to_bytes())
            else {
                return Ok(refuse(StatusCode::PAYLOAD_TOO_LARGE));
            };
            return Ok(match mcp::plan(path, headers, &bytes) {
                mcp::Plan::Reply(status, body) => mcp::Plan::reply(status, body),
                mcp::Plan::Rust(call) => self.mcp_own(call, who).await,
            });
        }
        if phone::endpoint(&parts.method, path) {
            return Ok(phone::serve(self, &parts.headers).await);
        }
        Ok(refuse(StatusCode::NOT_FOUND))
    }
    /// `/api/healthz`, answered here (6.10.1): 200 `{"status":"ok"}` while
    /// this front serves and the controller's store is readable, 503 with the
    /// reason otherwise. A status word and nothing else, unauthenticated; it starts
    /// nothing.
    async fn health(&self) -> Response<Body> {
        let ok = match env::var_os("DAEDALUS_CONTROLLER_STORE").map(PathBuf::from) {
            Some(path) => tokio::task::spawn_blocking(move || {
                std::fs::File::open(&path)
                    .and_then(|f| f.metadata())
                    .is_ok_and(|m| m.is_file())
            })
            .await
            .unwrap_or(false),
            None => true,
        };
        let (status, word) = if ok {
            (StatusCode::OK, "ok")
        } else {
            (StatusCode::SERVICE_UNAVAILABLE, "store_unavailable")
        };
        let body = format!("{{\"status\":\"{word}\"}}");
        Response::builder()
            .status(status)
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::CONTENT_LENGTH, body.len())
            .header(header::CACHE_CONTROL, "no-store")
            .header("x-content-type-options", "nosniff")
            .body(full(body))
            .unwrap_or_else(|_| refuse(StatusCode::INTERNAL_SERVER_ERROR))
    }
    /// An MCP call the store authenticated (mcp/gate.rs). A write token's grant names its actor, the nonce is
    /// the run's key, and diagnostics confirm the token through the store.
    async fn mcp_own(&self, call: mcp::Call, who: mcp::gate::Who) -> Response<Body> {
        let nonce = nonce();
        let grant = machine_writes::Grant::own(who.actor(), &nonce);
        let pending = daily::diagnostics::own(
            who.recheck(),
            self.metrics.search.clone(),
            self.metrics.errors.clone(),
        );
        daily::diagnostics::MCP
            .scope(
                pending,
                machine_writes::GRANT.scope(
                    grant,
                    mcp::answer(&self.handlers, call, who.scope, who.name()),
                ),
            )
            .await
    }
    /// An operation the session or the reader token authorized, on this
    /// request alone.
    async fn answer(
        &self,
        msg: Envelope,
        selection: Option<daily::Selection>,
    ) -> Result<Response<Body>> {
        let Some(handler) = operations::handler(&msg.id) else {
            return Ok(refuse(StatusCode::NOT_FOUND));
        };
        self.run(handler, msg, selection).await
    }
    /// A handler's reply, under its selection when it has one: the reply then
    /// carries the metrics pending, and `compose` fills them.
    async fn run(
        &self,
        handler: operations::Handler,
        msg: Envelope,
        selection: Option<daily::Selection>,
    ) -> Result<Response<Body>> {
        let body = match handler(&self.handlers, msg.input)
            .await
            .and_then(|value| operations::envelope(&msg.request_id, &value))
        {
            Ok(body) => body,
            Err(error) => return Ok(told(error)),
        };
        let mut response = Response::builder()
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::CONTENT_LENGTH, body.len())
            .header(header::CACHE_CONTROL, "no-store")
            .header("x-content-type-options", "nosniff")
            .body(full(body))?;
        let Some(selected) = selection else {
            return Ok(response);
        };
        selected.stamp(&mut response)?;
        daily::compose(Some(selected), response).await
    }
    async fn page(&self, path: &str, head: bool) -> Result<Response<Body>> {
        // Assets are a read-only Nix output. Reject links escaping the root
        // and never return the app shell for a missing file. Files are at the
        // root or under assets/; a deeper address is a page, dots and all
        // (`/computers/<phone>.watch`).
        let relative = path.trim_start_matches('/');
        let candidate = self.assets.join(relative);
        let file = match tokio::fs::canonicalize(&candidate).await {
            Ok(p) if p.starts_with(&self.assets) && tokio::fs::metadata(&p).await?.is_file() => p,
            _ if relative.starts_with("assets/")
                || (!relative.contains('/') && Path::new(relative).extension().is_some()) =>
            {
                return Ok(refuse(StatusCode::NOT_FOUND))
            }
            _ => self.assets.join("index.html"),
        };
        let mime = match file.extension().and_then(|e| e.to_str()) {
            Some("html") => "text/html; charset=utf-8",
            Some("js") => "text/javascript; charset=utf-8",
            Some("css") => "text/css; charset=utf-8",
            Some("svg") => "image/svg+xml",
            Some("png") => "image/png",
            Some("webp") => "image/webp",
            Some("woff2") => "font/woff2",
            _ => return Ok(refuse(StatusCode::NOT_FOUND)),
        };
        let bytes = tokio::fs::read(file).await?;
        Ok(Response::builder()
            .header(header::CONTENT_TYPE, mime)
            .header(header::CONTENT_LENGTH, bytes.len())
            .header(
                header::CACHE_CONTROL,
                if relative.starts_with("assets/") {
                    "public,max-age=31536000,immutable"
                } else {
                    "no-cache"
                },
            )
            .header("content-security-policy", &self.csp)
            .header("x-content-type-options", "nosniff")
            .header("referrer-policy", "same-origin")
            .header("x-frame-options", "DENY")
            .header("cross-origin-opener-policy", "same-origin")
            .header("cross-origin-resource-policy", "same-origin")
            .header(
                "permissions-policy",
                "camera=(), microphone=(), geolocation=(), payment=(), usb=()",
            )
            .body(if head { full("") } else { full(bytes) })?)
    }
}

#[cfg(test)]
mod actions;
#[cfg(test)]
mod tests;
