//! Controller-only HTTP boundary. One bounded runtime, one request per
//! connection. No TCP bind, DNS, redirect following or write retries.
mod access;
mod boards;
mod compose;
mod connectivity;
pub(super) mod daily;
pub(in crate::service) mod deploy;
pub(in crate::service) use deploy::hook::Inputs as WebhookInputs;
mod dispatch;
mod feeds;
pub(super) mod frames;
pub(in crate::service) mod games;
mod infrastructure;
pub(in crate::service) mod machine_writes;
pub(super) mod machines;
mod mcp;
mod module_page;
pub(super) mod nodes;
mod operations;
mod phone;
mod reports;
mod routes;
pub(crate) mod runners;
mod site;
mod sole;
mod tabs;
mod viewer;
use crate::service::legacy_calls;
use anyhow::{ensure, Context, Result};
use daedalus_controller_core::operations::{
    parse_dispatch, rust_sign_in, Access, Catalog, DispatchTable, Endpoint, Owner,
};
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
    net::{UnixListener, UnixStream},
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
    catalog: Arc<Catalog>,
    handlers: operations::Context,
    assets: PathBuf,
    legacy: PathBuf,
    metrics: daily::Inputs,
    host: String,
    revision: String,
    csp: String,
    /// Who serves each operation: the generation's table, reloaded live
    /// from the checkout's `site/dispatch.json` (dispatch.rs).
    dispatch: dispatch::State,
    /// The checkout's site directory, for what the next Apply will apply.
    site: Option<PathBuf>,
    /// The scheme and host the browser uses: every same-origin check.
    origin: String,
    /// The controller's own browser sign-in (access.rs): None while switched off.
    access: Option<Arc<access::Gate>>,
}
pub(super) struct Server {
    _stop: oneshot::Sender<()>,
}
impl Server {
    pub(super) fn start(catalog: Catalog) -> Result<Option<Self>> {
        use std::os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt};
        let Some(path) = env::var_os("DAEDALUS_WEB_SOCKET").map(PathBuf::from) else {
            return Ok(None);
        };
        let assets = PathBuf::from(env::var("DAEDALUS_WEB_ASSETS")?);
        ensure!(
            assets.join("index.html").is_file(),
            "missing controller build"
        );
        let var = |name: &str| -> Result<String> {
            env::var_os(name)
                .unwrap_or_default()
                .into_string()
                .map_err(|_| anyhow::anyhow!("{name}: not UTF-8"))
        };
        let dispatch = dispatch::State::start(
            &var("DAEDALUS_DISPATCH")?,
            &var("DAEDALUS_DISPATCH_INACTIVE")?,
        )?;
        let host = env::var("DAEDALUS_WEB_HOST")?;
        let csp = env::var("DAEDALUS_WEB_CSP")?;
        let scheme = access::scheme(&host, env::var("DAEDALUS_WEB_SCHEME").ok().as_deref())?;
        let origin = format!("{scheme}://{host}");
        let web = Arc::new(Web {
            access: access::Gate::configured(&origin)?,
            origin,
            dispatch,
            site: env::var_os("DAEDALUS_CONTROLLER_SITE").map(PathBuf::from),
            catalog: Arc::new(catalog),
            handlers: operations::Context::configured(),
            revision: assets.file_name().unwrap().to_string_lossy().into_owned(),
            assets,
            metrics: daily::Inputs::configured(),
            legacy: env::var("DAEDALUS_WEB_LEGACY")?.into(),
            host,
            csp,
        });
        let uid = crate::os::own_uid().ok_or_else(|| anyhow::anyhow!("missing uid"))?;
        // The ingress adapter, under a user of its own, reaches the socket
        // through the directory's group, which may only traverse it; the
        // socket is then open and the peer check is the gate. This uid stays
        // admitted: the shotter reads the pages on this socket with its token.
        let edge = super::edge::adapter_uid("EDGE")
            .ok_or_else(|| anyhow::anyhow!("invalid DAEDALUS_EDGE_UID"))?;
        let shared = edge != uid;
        let closed = if shared { 0o067 } else { 0o077 };
        let dir = std::fs::symlink_metadata(path.parent().unwrap())?;
        ensure!(
            dir.is_dir() && dir.uid() == uid && dir.mode() & closed == 0,
            "unsafe web socket directory"
        );
        if let Ok(meta) = std::fs::symlink_metadata(&path) {
            ensure!(
                meta.file_type().is_socket() && meta.uid() == uid,
                "unsafe web socket"
            );
            match std::os::unix::net::UnixStream::connect(&path) {
                Err(e) if e.kind() == std::io::ErrorKind::ConnectionRefused => {
                    std::fs::remove_file(&path)?
                }
                _ => anyhow::bail!("web socket occupied"),
            }
        }
        let listener = std::os::unix::net::UnixListener::bind(&path)?;
        let mode = if shared { 0o666 } else { 0o600 };
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode))?;
        listener.set_nonblocking(true)?;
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
                    tokio::spawn(dispatch::watch(web.clone()));
                    let slots = Arc::new(Semaphore::new(64));
                    loop {
                        let accepted = tokio::select! {_=&mut done =>break, a=listener.accept()=>a};
                        let Ok((socket, _)) = accepted else {
                            tokio::time::sleep(Duration::from_millis(100)).await;
                            continue;
                        };
                        let peer = socket.peer_cred().map(|c| c.uid()).ok();
                        if peer != Some(edge) && peer != Some(uid) {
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

/// A `site/dispatch.json` table (one JSON object) assigned onto the catalog.
/// An entry the controller cannot serve as asked refuses the whole table:
/// at start the controller fails rather than serve part of it.
fn assign_dispatch(catalog: &mut Catalog, raw: &str) -> Result<DispatchTable> {
    parse_dispatch(raw)
        .and_then(|table| {
            catalog.assign(&table, has_handler)?;
            Ok(table)
        })
        .map_err(|e| anyhow::anyhow!("DAEDALUS_DISPATCH: {e}"))
}
/// Whether the controller can serve a dispatch id: a browser operation by its
/// handler, an MCP tool (`mcp.<tool>`) by its tool handler, a phone route's
/// operation (`phone.<operation>`) by the phone adapter.
fn has_handler(id: &str) -> bool {
    if let Some(operation) = id.strip_prefix("phone.") {
        return phone::handler(operation);
    }
    match id.strip_prefix("mcp.") {
        Some(tool) => mcp::handler(tool).is_some(),
        // The login page's read, only with the legacy sign-in off (6.4.5).
        None if rust_sign_in(id) => access::sign_in_only() && operations::handler(id).is_some(),
        None => operations::handler(id).is_some(),
    }
}
/// Sent to Node in place of a request for a Rust-owned operation: run every
/// check you run today, then answer 204 echoing this nonce instead of calling
/// the handler. Never on the inbound allow-list, so only this process sets it.
const AUTHORIZE_ONLY: &str = "x-controller-authorize-only";
/// The largest app reply a `both` comparison reads; above it the request
/// fails rather than reaching the browser cut short.
const COMPARE_LIMIT: usize = 8 * 1024 * 1024;
tokio::task_local! {
    /// Set while a handler runs as a `both` comparison, holding whether it
    /// answered from a stale copy (deploy.rs `comparing`, `mark_stale`).
    pub(super) static COMPARING: std::cell::Cell<bool>;
}
/// The `both` comparison, after Node's reply has gone: the handler on the
/// same input, and one logged verdict.
async fn compared(
    handler: operations::Handler,
    context: operations::Context,
    msg: Envelope,
    reply: Bytes,
    before: Option<deploy::writes::Before>,
) {
    // Under COMPARING: the deploy write handlers plan only here, and refuse
    // anywhere else; one that answered from a copy behind Node says so.
    let (rust, stale) = COMPARING
        .scope(std::cell::Cell::new(false), async {
            let run = handler(&context, msg.input);
            let rust = timeout(Duration::from_secs(10), deploy::writes::scoped(before, run))
                .await
                .unwrap_or(Err(operations::OpError::Failed));
            (rust, COMPARING.with(std::cell::Cell::get))
        })
        .await;
    let body = rust
        .as_ref()
        .ok()
        .and_then(|value| operations::envelope(&msg.request_id, value).ok());
    let verdict = if stale {
        "stale"
    } else {
        operations::verdict(&msg.id, &reply, &msg.request_id, rust)
    };
    crate::service::comparisons::record(&msg.id, verdict);
    if verdict == "match" {
        tracing::info!(operation = %msg.id, verdict, "dispatch comparison");
    } else if let (Some(body), "mismatch") = (body, verdict) {
        // Where, never what: paths and kinds, no value of either side.
        let at = operations::differences(&body, &reply);
        tracing::warn!(operation = %msg.id, verdict, at = %at, "dispatch comparison");
    } else {
        tracing::warn!(operation = %msg.id, verdict, "dispatch comparison");
    }
}
/// Node's whole reply for a `both` comparison, at most `COMPARE_LIMIT`.
async fn read_reply(mut body: Body) -> Option<Bytes> {
    let mut bytes = Vec::new();
    while let Some(frame) = body.frame().await {
        if let Some(data) = frame.ok()?.data_ref() {
            if data.len() > COMPARE_LIMIT - bytes.len() {
                return None;
            }
            bytes.extend_from_slice(data);
        }
    }
    Some(bytes.into())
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
impl Web {
    async fn handle(&self, req: Request<Incoming>) -> Result<Response<Body>> {
        let (mut parts, body) = req.into_parts();
        let headers = &parts.headers;
        if parts.uri.authority().is_some()
            || headers.get_all(header::HOST).iter().count() != 1
            || headers.get(header::HOST).and_then(|h| h.to_str().ok()) != Some(&self.host)
        {
            return Ok(refuse(StatusCode::MISDIRECTED_REQUEST));
        }
        if let Some(gate) = self
            .access
            .as_ref()
            .filter(|_| access::owns(parts.uri.path()))
        {
            let class = legacy_calls::classify(parts.uri.path());
            legacy_calls::record(legacy_calls::OWN, class);
            return gate.handle(parts, body).await;
        }
        // With the legacy panel sign-in off (6.4.5), its own doors are shut
        // and the controller answers everything itself: no request below
        // reaches the dial of Node.
        let sole = self.access.as_ref().filter(|gate| gate.sole());
        if let Some(gate) = sole
            .filter(|_| parts.method == hyper::Method::GET && parts.uri.path() == "/api/auth/end")
        {
            legacy_calls::record(legacy_calls::OWN, "sign-out");
            return gate.end_session(&parts.headers).await;
        }
        if let Some(retired) = sole.and_then(|_| access::retired(parts.uri.path())) {
            return Ok(retired);
        }
        let headers = &parts.headers;
        let path = parts.uri.path();
        let route = route(&self.catalog, &parts.method, path);
        // The health route is the agent's (6.10.1): the census, gatus and
        // the edge's container check read it, and none may wait on Node.
        if path == "/api/healthz" && matches!(route, Route::Resource) {
            legacy_calls::record(legacy_calls::OWN, "healthz");
            return Ok(self.health().await);
        }
        // What this request is called if it reaches Node (legacy_calls.rs).
        let class = match &route {
            Route::Bootstrap => "bootstrap".to_owned(),
            Route::Reader(id) => format!("read:{id}"),
            Route::Operation(id) => format!("operation:{id}"),
            _ => legacy_calls::classify(path).to_owned(),
        };
        // The networkless browser uses the existing GET-only reader credential.
        // A proxied browser never participates, even if it sends reader headers.
        let reader = parts.method == hyper::Method::GET
            && headers.contains_key("x-reader-token")
            && !headers.contains_key("x-proxy-proof")
            && !headers.contains_key(header::COOKIE)
            && !headers.contains_key(header::AUTHORIZATION);
        let mut selection = None;
        // A Rust-owned operation: Node authorizes it, the controller serves it.
        let mut rust = None;
        // A `both` operation: Node serves it, the controller compares after.
        let mut compare = None;
        // Tab inputs at `both`: Node computes them, the controller compares after.
        let mut compared = (Vec::new(), String::new());
        // A phone route the controller answers (after Node grants the token,
        // with a nonce) or compares (without one): phone.rs.
        let mut phone_call: Option<(Option<String>, phone::Call)> = None;
        let bootstrap = matches!(route, Route::Bootstrap);
        let resource = matches!(route, Route::Resource);
        // The deploy platform's three image routes are the controller's alone
        // (6.8.6): deploy/served.rs gates them as Node's request gate did.
        if resource && parts.method == hyper::Method::GET {
            if let Some(image) = deploy::served::route(path) {
                legacy_calls::record(legacy_calls::OWN, legacy_calls::classify(path));
                return deploy::served::serve(self, headers, reader, image).await;
            }
        }
        // The signed-in person's Pocket ID picture, for a session of the
        // controller's: the account its people store links to them
        // (site/profile.rs). A request without one goes to Node as before,
        // unless the legacy sign-in is off: then it is nobody's, a 404 here.
        if resource && parts.method == hyper::Method::GET && path == "/api/profile-picture" {
            if let Some(gate) = &self.access {
                let who = gate.pocket_id_of(headers).await;
                if who != site::Who::Nobody || gate.sole() {
                    legacy_calls::record(legacy_calls::OWN, "profile-picture");
                    return Ok(site::profile_picture(&self.handlers, &who).await);
                }
            }
        }
        // A native-app view whose inputs the controller fills or compares
        // (`daily/views.rs`).
        let view = if resource && sole.is_none() {
            daily::views::View::new(&self.metrics, &parts.method, path, headers)
        } else {
            None
        };
        let mut request = match route {
            Route::Viewer => return viewer::handle(self, parts, body).await,
            Route::Dispatch => return dispatch::handle(self, parts).await,
            Route::Page => return self.page(path, parts.method == hyper::Method::HEAD).await,
            Route::Missing => return Ok(refuse(StatusCode::NOT_FOUND)),
            Route::Resource
                if path == "/settings/github/callback"
                    && std::env::var("DAEDALUS_DEPLOY_GENERATION").as_deref() == Ok("rust") =>
            {
                legacy_calls::record(legacy_calls::OWN, "github-callback");
                return deploy::writes::github_live::callback(
                    self,
                    headers,
                    parts.uri.query().unwrap_or_default(),
                )
                .await;
            }
            // The three MCP endpoints are the controller's alone (6.9.5):
            // the store proves the token (mcp/gate.rs) and every request is
            // answered here, the SDK's refusals included (mcp/door.rs).
            Route::Resource if mcp::endpoint(path) => {
                legacy_calls::record(legacy_calls::OWN, legacy_calls::classify(path));
                if parts.method != hyper::Method::POST {
                    return Ok(mcp::not_post());
                }
                // The token first: a stranger's body is not kept, only a
                // small one read so that dropping it cannot reset the
                // connection ahead of the refusal (as in viewer.rs).
                let who = match mcp::gate::authenticate(headers).await {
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
                    mcp::Plan::Rust(call) => {
                        let live = self.dispatch.live();
                        self.mcp_own(call, &live, who).await
                    }
                });
            }
            // With the legacy sign-in off nothing below asks the app: the
            // phone API, the retired joins and the page's bootstrap are
            // answered here, and no other resource is left (sole.rs).
            Route::Resource if sole.is_some() => {
                legacy_calls::record(legacy_calls::OWN, legacy_calls::classify(path));
                return Ok(match path {
                    _ if phone::endpoint(&parts.method, path) => {
                        phone::door::serve(self, parts, body).await
                    }
                    "/api/node/pair" | "/api/agent/enroll" => sole::paused(body).await,
                    _ => refuse(StatusCode::NOT_FOUND),
                });
            }
            Route::Resource if phone::endpoint(&parts.method, path) => {
                // A little over what is accepted, for the app's own answer.
                let Ok(bytes) = Limited::new(body, phone::MAX_BODY + 1024)
                    .collect()
                    .await
                    .map(|b| b.to_bytes())
                else {
                    return Ok(refuse(StatusCode::PAYLOAD_TOO_LARGE));
                };
                let live = self.dispatch.live();
                phone_call = match phone::plan(
                    &live.catalog,
                    &parts.method,
                    path,
                    parts.uri.query(),
                    &bytes,
                ) {
                    phone::Plan::Legacy => None,
                    phone::Plan::Rust(call) => Some((Some(nonce()), call)),
                    phone::Plan::Compare(call) => Some((None, call)),
                };
                Request::new(full(bytes))
            }
            Route::Resource => Request::new(Limited::new(body, 32 * 1024 * 1024).boxed_unsync()),
            Route::Bootstrap => {
                if parts.uri.query().is_some() {
                    return Ok(refuse(StatusCode::BAD_REQUEST));
                }
                if let Some(gate) = sole {
                    legacy_calls::record(legacy_calls::OWN, "bootstrap");
                    return sole::bootstrap(self, gate, headers, reader).await;
                }
                parts.uri = "/api/controller/bootstrap".parse()?;
                Request::new(full(""))
            }
            Route::Reader(id) => {
                use base64::{engine::general_purpose::STANDARD, Engine};
                if !reader
                    || parts.uri.query().is_some()
                    || (sole.is_some() && !sole::reader(headers))
                {
                    return Ok(refuse(StatusCode::FORBIDDEN));
                }
                let Some(encoded) = headers.get("x-controller-read").filter(|h| h.len() <= 8192)
                else {
                    return Ok(refuse(StatusCode::BAD_REQUEST));
                };
                let Some(msg) = STANDARD
                    .decode(encoded.as_bytes())
                    .ok()
                    .and_then(|v| serde_json::from_slice::<Envelope>(&v).ok())
                else {
                    return Ok(refuse(StatusCode::BAD_REQUEST));
                };
                if msg.id != id || !valid_uuid(&msg.request_id) {
                    return Ok(refuse(StatusCode::BAD_REQUEST));
                }
                if msg.version != 1 || msg.revision != self.revision {
                    return Ok(refuse(StatusCode::PRECONDITION_FAILED));
                }
                if sole.is_some() {
                    if !sole::readable(&self.dispatch.live().catalog, id) {
                        return Ok(refuse(StatusCode::FORBIDDEN));
                    }
                    if self.owner(id) != Owner::Rust {
                        return Ok(refuse(StatusCode::NOT_FOUND));
                    }
                    let grant = machine_writes::Grant::own(None, &msg.request_id);
                    let selection = daily::Selection::own(&self.metrics, &msg, headers);
                    return machine_writes::GRANT
                        .scope(grant, self.answer(msg, selection))
                        .await;
                }
                if daily::DEPLOY_COMPOSED.contains(&id) {
                    selection = daily::Selection::new(&self.metrics, &msg);
                }
                match self.owner(id) {
                    Owner::Rust => rust = Some(msg),
                    Owner::Compare => compare = Some(msg),
                    Owner::Legacy => {
                        selection = daily::Selection::new(&self.metrics, &msg);
                        compared = (
                            daily::compare::select(&self.metrics.compare, &msg),
                            msg.request_id.clone(),
                        );
                    }
                }
                parts.uri = format!("/api/controller/{id}").parse()?;
                let mut r = Request::new(full(""));
                r.headers_mut().insert("x-controller-read", encoded.clone());
                r
            }
            Route::Operation(id) => {
                if headers.get_all(header::ORIGIN).iter().count() != 1
                    || headers.get(header::ORIGIN).and_then(|h| h.to_str().ok())
                        != Some(&self.origin)
                    || headers
                        .get("sec-fetch-site")
                        .is_some_and(|v| v != "same-origin")
                {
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
                let Ok(msg) = serde_json::from_slice::<Envelope>(&bytes) else {
                    return Ok(refuse(StatusCode::BAD_REQUEST));
                };
                if msg.id != id || !valid_uuid(&msg.request_id) {
                    return Ok(refuse(StatusCode::BAD_REQUEST));
                }
                if msg.version != 1 || msg.revision != self.revision {
                    return Ok(refuse(StatusCode::PRECONDITION_FAILED));
                }
                let access = self.catalog.access(id).context("missing operation role")?;
                // The controller's own sign-in (access.rs), when switched on,
                // decides only the operations Rust serves. Every other one goes
                // to Node unchanged, so a Pocket ID session keeps working there
                // whatever role a session of ours carries. With the legacy
                // sign-in off (`only`) it decides every operation, and a
                // request without a session of ours is nobody's.
                let owner = self.owner(id);
                let decided = self
                    .access
                    .as_ref()
                    .filter(|gate| gate.sole() || owner == Owner::Rust);
                if let Some(gate) = decided {
                    // The login page's read is anyone's (6.4.5): served here,
                    // signed in or not, and Node is not asked.
                    let decision = match gate.decide(headers, access).await? {
                        access::Decision::Absent
                            if access == Access::SignIn && owner == Owner::Rust =>
                        {
                            access::Decision::Allowed { actor: None }
                        }
                        decision => decision,
                    };
                    match decision {
                        access::Decision::Absent if gate.sole() => {
                            return Ok(refuse(StatusCode::UNAUTHORIZED))
                        }
                        access::Decision::Absent => {}
                        access::Decision::Denied => return Ok(refuse(StatusCode::FORBIDDEN)),
                        // Under `only` there is no Node to serve it: what has
                        // no handler here does not exist.
                        access::Decision::Allowed { .. } if owner != Owner::Rust => {
                            return Ok(refuse(StatusCode::NOT_FOUND));
                        }
                        access::Decision::Allowed { actor } => {
                            // Its owner is the grant, as Node's would be.
                            let grant = machine_writes::Grant::own(actor, &msg.request_id);
                            // The Profile operations' account: the person's
                            // Pocket ID link, looked up for them alone.
                            let who = if site::PROFILE_OPERATIONS.contains(&id) {
                                gate.pocket_id_of(headers).await
                            } else {
                                site::Who::Nobody
                            };
                            let selection = daily::Selection::own(&self.metrics, &msg, headers);
                            return machine_writes::GRANT
                                .scope(
                                    grant,
                                    site::PROFILE_WHO.scope(who, self.answer(msg, selection)),
                                )
                                .await;
                        }
                    }
                }
                if daily::DEPLOY_COMPOSED.contains(&id) {
                    selection = daily::Selection::new(&self.metrics, &msg);
                }
                match owner {
                    Owner::Rust => rust = Some(msg),
                    Owner::Compare => compare = Some(msg),
                    Owner::Legacy => {
                        selection = daily::Selection::new(&self.metrics, &msg);
                        compared = (
                            daily::compare::select(&self.metrics.compare, &msg),
                            msg.request_id.clone(),
                        );
                    }
                }
                parts.uri = format!("/api/controller/{id}").parse()?;
                let mut request = Request::new(full(bytes));
                // Derived on the private channel. The inbound header allow-list
                // deliberately excludes this field. This is a requirement, never a grant.
                request.headers_mut().insert(
                    "x-controller-required",
                    header::HeaderValue::from_static(access.label()),
                );
                request
            }
        };
        if reader && (!resource || parts.uri.path() == "/api/profile-picture") {
            request
                .headers_mut()
                .insert("x-reader-token", headers["x-reader-token"].clone());
        }
        *request.uri_mut() = parts.uri;
        *request.method_mut() = parts.method;
        for (name, value) in headers {
            if matches!(
                name.as_str(),
                "host"
                    | "x-proxy-proof"
                    | "cookie"
                    | "origin"
                    | "user-agent"
                    | "accept"
                    | "content-type"
                    | "authorization"
                    | "last-event-id"
                    | "x-github-event"
                    | "x-github-delivery"
                    | "x-hub-signature-256"
                    | "if-none-match"
                    | "range"
                    | "if-modified-since"
            ) {
                // Node never holds a credential of the controller's sign-in.
                if name == header::COOKIE {
                    if let Some(kept) = access::without_ours(value) {
                        request.headers_mut().append(name, kept);
                    }
                    continue;
                }
                request.headers_mut().append(name, value.clone());
            }
        }
        request
            .headers_mut()
            .insert("x-forwarded-host", self.host.parse()?);
        let scheme = self.origin.split_once("://").map_or("https", |(s, _)| s);
        request
            .headers_mut()
            .insert("x-forwarded-proto", scheme.parse()?);
        request
            .headers_mut()
            .insert("x-controller-revision", self.revision.parse()?);
        // A Rust-owned read keeps its selection to itself: Node only
        // authorizes it, so it is never challenged.
        let own = if rust.is_some() {
            selection.take().map(|mut s| {
                s.bind(request.headers());
                s
            })
        } else {
            None
        };
        if let Some(s) = &mut selection {
            s.attach(&mut request)?;
        }
        if let Some(v) = &view {
            v.attach(&mut request)?;
        }
        let rust = rust.map(|msg| (nonce(), msg));
        if let Some((nonce, _)) = &rust {
            request.headers_mut().insert(AUTHORIZE_ONLY, nonce.parse()?);
        }
        if let Some((nonce, call)) = &phone_call {
            request
                .headers_mut()
                .insert(phone::OPERATION, header::HeaderValue::from_static(call.op));
            if let Some(nonce) = nonce {
                request.headers_mut().insert(AUTHORIZE_ONLY, nonce.parse()?);
            }
        }
        let pending = if resource && !headers.contains_key("x-reader-token") {
            daily::diagnostics::attach(
                &mut request,
                self.metrics.search.clone(),
                self.metrics.errors.clone(),
            )?
        } else {
            None
        };
        // A deploy write at `both` plans from the copy as it stood before
        // Node writes (deploy/writes.rs): taken now, ahead of the forward.
        let before = match &compare {
            Some(msg) => deploy::writes::before(&msg.id).await,
            None => None,
        };
        // Counted before the dial: a call Node refuses or never answers was
        // still sent to it.
        let (kind, class) = match &phone_call {
            Some((Some(_), call)) => (legacy_calls::AUTHORIZE, format!("v1:{}", call.op)),
            Some((None, call)) => (legacy_calls::COMPARE, format!("v1:{}", call.op)),
            None if rust.is_some() => (legacy_calls::AUTHORIZE, class),
            None if compare.is_some() => (legacy_calls::COMPARE, class),
            None => (legacy_calls::FORWARD, class),
        };
        // The structural half of `only`: whatever route a later change adds,
        // nothing is sent to Node while the controller is the only sign-in.
        if sole.is_some() {
            tracing::error!(%class, "nothing answers this route with the app's sign-in off");
            return Ok(refuse(StatusCode::NOT_FOUND));
        }
        legacy_calls::record(kind, &class);
        let socket = UnixStream::connect(&self.legacy).await?;
        ensure!(
            Some(socket.peer_cred()?.uid()) == crate::os::own_uid(),
            "unexpected legacy peer"
        );
        let (mut sender, connection) =
            hyper::client::conn::http1::handshake(TokioIo::new(socket)).await?;
        tokio::spawn(async move {
            let _ = timeout(Duration::from_secs(3600), connection).await;
        });
        let mut response = sender.send_request(request).await?;
        response.headers_mut().remove("x-log-viewer");
        if bootstrap
            && !reader
            && env::var_os("DAEDALUS_VIEWER_SOCKET").is_some_and(|s| Path::new(&s).is_absolute())
        {
            response
                .headers_mut()
                .insert("x-log-viewer", header::HeaderValue::from_static("1"));
        }
        for name in [
            "connection",
            "keep-alive",
            "proxy-authenticate",
            "proxy-authorization",
            "te",
            "trailer",
            "transfer-encoding",
            "upgrade",
        ] {
            response.headers_mut().remove(name);
        }
        let response = response.map(|b| b.map_err(Into::into).boxed_unsync());
        match phone_call {
            Some((Some(nonce), call)) => {
                return phone::serve(&phone::Live(&self.handlers), &nonce, call, response).await
            }
            Some((None, call)) => {
                // The app's reply is the phone's, with any input the controller
                // fills (`/api/v1/claude`'s release gaps) filled before it is
                // compared: the controller computes those itself.
                let response = daily::views::compose(view, response).await?;
                return phone::compare(self.handlers.clone(), call, response).await;
            }
            None => {}
        }
        if let Some((nonce, msg)) = rust {
            return self.serve(&nonce, msg, own, response).await;
        }
        if let Some(msg) = compare {
            let response = self.compare(msg, response, before).await?;
            return daily::compose(selection, response).await;
        }
        let response = daily::diagnostics::compose(pending, response, self.legacy.clone()).await?;
        let response = daily::views::compose(view, response).await?;
        let response = daily::compose(selection, response).await?;
        daily::compare::compose(compared.0, compared.1, response).await
    }
    /// `/api/healthz`, answered here (6.10.1): 200 `{"status":"ok"}` while
    /// this front serves and the controller's store is readable, 503 with the
    /// reason otherwise. A status word and nothing else, unauthenticated, as
    /// Node's was; it starts nothing and asks Node nothing.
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
    /// One read of the table in force: a request asks once.
    fn owner(&self, id: &str) -> Owner {
        self.dispatch
            .live()
            .catalog
            .lookup(&Endpoint::Browser, id)
            .map_or(Owner::Legacy, |a| a.owner)
    }
    /// `both`: Node served the request as it always does, and its reply goes
    /// to the browser unchanged. Only a 200 is compared: the handler then
    /// runs on the same input, off the request's path, and the verdict alone
    /// is logged, never the input or either value. A refusal is Node's, as
    /// sent: nothing runs.
    async fn compare(
        &self,
        msg: Envelope,
        response: Response<Body>,
        before: Option<deploy::writes::Before>,
    ) -> Result<Response<Body>> {
        if response.status() != StatusCode::OK {
            return Ok(response);
        }
        if response.headers().contains_key(header::CONTENT_ENCODING) {
            tracing::warn!(operation = %msg.id, "dispatch comparison skipped: encoded reply");
            return Ok(response);
        }
        let (parts, body) = response.into_parts();
        let Ok(Some(legacy)) = timeout(Duration::from_secs(20), read_reply(body)).await else {
            tracing::warn!(operation = %msg.id, "dispatch comparison: unreadable app reply");
            return Ok(refuse(StatusCode::BAD_GATEWAY));
        };
        let Some(handler) = operations::handler(&msg.id) else {
            return Ok(Response::from_parts(parts, full(legacy)));
        };
        tokio::spawn(compared(
            handler,
            self.handlers.clone(),
            msg,
            legacy.clone(),
            before,
        ));
        Ok(Response::from_parts(parts, full(legacy)))
    }
    /// After an authorize-only request: Node's refusal passes through as Node
    /// sent it; only a 204 carrying this request's nonce, once, runs the
    /// handler. Any other success is refused: Node did not grant this
    /// request, or ran the handler itself. A grant is never kept.
    async fn serve(
        &self,
        nonce: &str,
        msg: Envelope,
        selection: Option<daily::Selection>,
        mut response: Response<Body>,
    ) -> Result<Response<Body>> {
        let unique = response.headers().get_all(AUTHORIZE_ONLY).iter().count() == 1;
        let echo = response.headers_mut().remove(AUTHORIZE_ONLY);
        let status = response.status();
        if !status.is_success() && !status.is_informational() {
            return Ok(response);
        }
        let Some(handler) = operations::handler(&msg.id).filter(|_| {
            status == StatusCode::NO_CONTENT && unique && echo.is_some_and(|v| v == nonce)
        }) else {
            tracing::warn!(operation = %msg.id, %status, "authorize-only answer without its grant");
            return Ok(refuse(StatusCode::BAD_GATEWAY));
        };
        // Whom Node granted it to, for a write recorded under them.
        let grant = machine_writes::Grant::of(response.headers(), &msg.request_id);
        drop(response);
        machine_writes::GRANT
            .scope(grant, self.run(handler, msg, selection))
            .await
    }
    /// An MCP call the store authenticated (mcp/gate.rs), answered here alone:
    /// Node is not asked. A write token's grant names its actor, the nonce is
    /// the run's key, and diagnostics confirm the token through the store.
    async fn mcp_own(
        &self,
        call: mcp::Call,
        live: &dispatch::Live,
        who: mcp::gate::Who,
    ) -> Response<Body> {
        let nonce = nonce();
        let grant = machine_writes::Grant::own(who.actor(), &nonce);
        let pending = daily::diagnostics::own(
            who.recheck(),
            self.metrics.search.clone(),
            self.metrics.errors.clone(),
        )
        .ok()
        .flatten();
        daily::diagnostics::MCP
            .scope(
                pending,
                machine_writes::GRANT.scope(
                    grant,
                    mcp::answer(&self.handlers, &live.catalog, call, who.scope),
                ),
            )
            .await
    }
    /// A Rust-owned operation the controller's own session authorized
    /// (access.rs), on this request alone: Node is not asked.
    async fn answer(
        &self,
        msg: Envelope,
        selection: Option<daily::Selection>,
    ) -> Result<Response<Body>> {
        let Some(handler) = operations::handler(&msg.id) else {
            return Ok(refuse(StatusCode::BAD_GATEWAY));
        };
        self.run(handler, msg, selection).await
    }
    /// A handler's reply, under its selection when it has one: the reply then
    /// carries the metrics pending, and `compose` fills them as for Node's.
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
            Err(error) => return Ok(refuse(error.status())),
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
        // and never return the app shell for missing scripts.
        let relative = path.trim_start_matches('/');
        let candidate = self.assets.join(relative);
        let file = match tokio::fs::canonicalize(&candidate).await {
            Ok(p) if p.starts_with(&self.assets) && tokio::fs::metadata(&p).await?.is_file() => p,
            _ if relative.starts_with("assets/") || Path::new(relative).extension().is_some() => {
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
mod tests;
