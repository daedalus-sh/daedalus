//! Selected inputs on an authorized tab. The separate operator
//! diagnostic deliberately issues a second query for parity checks.
use super::*;
pub(super) mod compare;
pub(super) mod diagnostics;
pub(super) mod views;
use base64::{engine::general_purpose::STANDARD, Engine};
use chrono::{Local, TimeZone};
use daedalus_controller_core::operations::{Endpoint, Mode, Owner, Policy};
use daedalus_queries::{
    summary::{Projection, Summary, LIMIT},
    Daily, Point, MAX_REPLY,
};
use rand_core::{OsRng, RngCore};
use serde_json::{json, Value};
use std::{
    io::Read,
    os::unix::fs::MetadataExt,
    time::{SystemTime, UNIX_EPOCH},
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const TAB: &str = "tab.read";
const SOCKET: &str = "/run/daedalus-web/web.sock";

// Not serializable or cloneable. Consume the grant in the same bounded
// call that obtained it. Never pass cookies or the token to the reader.
struct Authorized(Daily, Value);

const CHALLENGE: &str = "x-controller-daily";

#[derive(Default)]
pub(super) struct Inputs {
    pub(super) search: Option<PathBuf>,
    pub(super) errors: Option<PathBuf>,
    node_cpu: Option<PathBuf>,
    roster: Option<PathBuf>,
    app_overview: Option<PathBuf>,
    app_volume: Option<PathBuf>,
    app_access: Option<PathBuf>,
    app_activity: Option<PathBuf>,
    webhook: Option<PathBuf>,
    last_send: Option<PathBuf>,
    app_database: Option<PathBuf>,
    app_vpn: Option<PathBuf>,
    images: Option<PathBuf>,
    packages: Option<PathBuf>,
    status: Option<PathBuf>,
    daily: Option<PathBuf>,
    summary: Option<PathBuf>,
    history: Option<PathBuf>,
    enabled: Vec<routes::Enabled>,
    /// Any number of inputs per tab (`inputs.rs`).
    tab: Vec<inputs::Enabled>,
    /// The inputs at `both` (`compare.rs`).
    pub(super) compare: Vec<compare::Compared>,
    current: Option<PathBuf>,
}
impl Inputs {
    pub(super) fn configured() -> Self {
        let socket = |name: &str| env::var_os(format!("DAEDALUS_{name}_SOCKET")).map(PathBuf::from);
        Self {
            search: socket("LOG_SEARCH"),
            errors: socket("ERROR_SUMMARY"),
            node_cpu: socket("NODE_CPU"),
            roster: socket("APP_STATUS"),
            app_overview: socket("APP_OVERVIEW"),
            app_volume: socket("APP_VOLUME"),
            app_access: socket("APP_ACCESS"),
            app_activity: socket("APP_ACTIVITY"),
            webhook: socket("WEBHOOK_FAILURES"),
            last_send: socket("LAST_SEND"),
            app_database: socket("APP_DATABASE"),
            app_vpn: socket("APP_VPN"),
            images: socket("REGISTRY_IMAGES"),
            packages: socket("REGISTRY_PACKAGES"),
            status: socket("STATUS_METRICS"),
            daily: socket("DAILY"),
            summary: socket("SUMMARY"),
            history: socket("HISTORY"),
            enabled: routes::Enabled::configured(socket),
            tab: inputs::configured(socket),
            compare: compare::configured(socket),
            current: socket("CURRENT"),
        }
    }
}
pub(super) struct Selection {
    direct: Option<(PathBuf, direct::Target)>,
    /// The reply is a direct operation's, one tab's data itself.
    whole: bool,
    route: Option<routes::Enabled>,
    inputs: Vec<inputs::Enabled>,
    current: Option<PathBuf>,
    daily: Option<PathBuf>,
    summary: Option<PathBuf>,
    history: Option<PathBuf>,
    nonce: String,
    id: String,
    start: std::time::Instant,
    query: Daily,
}
impl Selection {
    pub(super) fn new(inputs: &Inputs, msg: &Envelope) -> Option<Self> {
        let direct = direct::Target::select(inputs, msg);
        // A direct operation whose reply is one tab (System › Registry's):
        // its inputs fill as a `tab.read`'s, on the reply itself.
        let direct_tab = inputs::direct_tab(&msg.id, &msg.input);
        if msg.id != TAB && direct.is_none() && direct_tab.is_none() {
            return None;
        }
        let general = msg.input == json!({"module":"network","tab":"general"});
        let proxy = msg.input == json!({"module":"network","tab":"proxy"});
        let route = routes::Enabled::select(&inputs.enabled, &msg.input);
        let tab = if msg.id == TAB {
            inputs::select(&inputs.tab, &msg.input)
        } else if let Some((module, tab)) = direct_tab {
            inputs::select(&inputs.tab, &json!({"module":module,"tab":tab}))
        } else {
            vec![]
        };
        // The tab's other inputs, alone: the app reads every legacy one.
        let only = if tab.is_empty() {
            None
        } else {
            Some("inputs-")
        };
        let prefix = if let Some((_, target)) = &direct {
            target.prefix()
        } else if let Some(enabled) = &route {
            enabled.prefix()
        } else if general {
            match (inputs.history.is_some(), inputs.current.is_some()) {
                (false, false) => only?,
                (true, false) => "history-",
                (false, true) => "current-",
                (true, true) => "general-",
            }
        } else if proxy {
            match (inputs.daily.is_some(), inputs.summary.is_some()) {
                (false, false) => only?,
                (true, false) => "",
                (false, true) => "summary-",
                (true, true) => "both-",
            }
        } else {
            only?
        };
        let mut random = [0; 16];
        OsRng.fill_bytes(&mut random);
        Some(Self {
            whole: direct.is_some() || direct_tab.is_some(),
            direct,
            daily: inputs.daily.clone().filter(|_| proxy),
            summary: inputs.summary.clone().filter(|_| proxy),
            history: inputs.history.clone().filter(|_| general),
            route,
            inputs: tab,
            current: inputs.current.clone().filter(|_| general),
            nonce: format!("{prefix}{:032x}", u128::from_le_bytes(random)),
            id: msg.request_id.clone(),
            start: std::time::Instant::now(),
            query: Daily::now(SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs())?,
        })
    }
    /// Bind the mail scope for a read the controller answers itself: Node
    /// never sees it, so `attach` never runs, but `compose` still needs the
    /// session's scope to fill a mail section.
    pub(super) fn bind(&mut self, headers: &hyper::HeaderMap) {
        if let Some(route) = &mut self.route {
            route.bind_mail(headers, &self.nonce);
        }
    }
    pub(super) fn attach(&mut self, request: &mut Request<Body>) -> Result<()> {
        self.bind(request.headers());
        request.headers_mut().insert(CHALLENGE, self.nonce.parse()?);
        request.headers_mut().remove(inputs::HEADER);
        if !self.inputs.is_empty() {
            request
                .headers_mut()
                .insert(inputs::HEADER, inputs::header(&self.inputs).parse()?);
        }
        Ok(())
    }
    /// Mark a reply the controller made itself as answering this selection,
    /// as Node marks its own: `compose` then fills it the same way.
    pub(super) fn stamp(&self, response: &mut Response<Body>) -> Result<()> {
        response
            .headers_mut()
            .insert(CHALLENGE, self.nonce.parse()?);
        Ok(())
    }
    /// The module a tab reply must be: the route's, else the inputs', else
    /// Network's (General and Proxy).
    fn module(&self) -> &'static str {
        self.inputs.first().map_or("network", |e| e.0.module)
    }
    /// What this selection fills, for the log: the direct read's prefix, else
    /// the route's or the inputs' module. Never an input or a value.
    fn what(&self) -> &'static str {
        match (&self.direct, &self.route) {
            (Some((_, target)), _) => target.prefix(),
            (None, Some(route)) => route.route.module,
            (None, None) => self.module(),
        }
    }
}

async fn series(socket: PathBuf, grant: Authorized) -> Result<Vec<Value>> {
    let (points, _) = read(
        grant,
        UnixStream::connect(socket).await?,
        super::super::edge::adapter_uid("QUERY"),
    )
    .await?;
    points
        .iter()
        .map(|point| {
            let day = label(&Local, point).context("invalid site date")?;
            Ok(json!({"date":day.to_string(),"requests":point.requests}))
        })
        .collect()
}

async fn bounded_bytes(mut body: Body, limit: usize) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    while let Some(frame) = body.frame().await {
        let frame = frame.map_err(|_| anyhow::anyhow!("invalid tab reply"))?;
        if let Some(data) = frame.data_ref() {
            ensure!(data.len() <= limit - bytes.len(), "oversized reply");
            bytes.extend_from_slice(data);
        }
    }
    Ok(bytes)
}
/// `fill`, with its refusal logged: the caller answers any error as a bare
/// 502, so this is the one place that can say which check refused. The
/// messages are the checks' own fixed words and I/O errors, never a value.
pub(super) async fn compose(
    selection: Option<Selection>,
    response: Response<Body>,
) -> Result<Response<Body>> {
    let what = selection.as_ref().map(Selection::what);
    let composed = fill(selection, response).await;
    if let (Err(error), Some(what)) = (&composed, what) {
        tracing::warn!(
            read = what,
            error = format!("{error:#}"),
            "a composed read was refused"
        );
    }
    composed
}
async fn fill(
    selection: Option<Selection>,
    mut response: Response<Body>,
) -> Result<Response<Body>> {
    let unique = response.headers().get_all(CHALLENGE).iter().count() == 1;
    let echo = response.headers_mut().remove(CHALLENGE);
    let Some(selected) = selection.filter(|_| response.status() == StatusCode::OK) else {
        return Ok(response);
    };
    ensure!(
        unique && echo.is_some_and(|v| v == selected.nonce.as_str()),
        "missing daily authorization"
    );
    let (mut parts, body) = response.into_parts();
    ensure!(
        !parts.headers.contains_key(header::CONTENT_ENCODING),
        "encoded tab"
    );
    let bytes = timeout(Duration::from_secs(3), bounded_bytes(body, 2 * 1024 * 1024)).await??;
    let mut reply: Value = serde_json::from_slice(&bytes)?;
    ensure!(
        selected.start.elapsed() < Duration::from_secs(8)
            && reply["version"] == 1
            && reply["requestId"] == selected.id
            && (selected.whole
                || reply["value"]["kind"]
                    == selected
                        .route
                        .as_ref()
                        .map_or_else(|| selected.module(), |e| e.route.module)),
        "stale or unrelated tab"
    );
    // The inputs a route kind joins on fill first (`inputs::before_routes`).
    let (early, late) = inputs::before_routes(selected.inputs);
    if reply["value"]["off"] != true && !early.is_empty() {
        inputs::fill(&mut reply["value"]["data"], early).await?;
    }
    let whole = selected.whole;
    if let Some((path, target)) = selected.direct {
        reply["value"] = target
            .populate(reply["value"].take(), path, selected.query)
            .await?;
    } else if reply["value"]["off"] == true {
        return Ok(Response::from_parts(parts, full(bytes)));
    } else if let Some(route) = selected.route {
        route
            .populate(&mut reply["value"]["data"], selected.query)
            .await?;
    } else if selected.history.is_some() || selected.current.is_some() {
        let data = &mut reply["value"]["data"];
        ensure!(data["tab"] == "general", "unexpected network response");
        if let Some(path) = selected.history {
            history::populate(data, path, selected.query).await?;
        }
        if let Some(path) = selected.current {
            current::populate(data, path, selected.query).await?;
        }
    } else if selected.daily.is_some() || selected.summary.is_some() {
        let grant = authorized(selected.query, &selected.id, &reply)?;
        let data = &mut reply["value"]["data"];
        let traffic = &data["traffic"];
        if selected.daily.is_some() {
            ensure!(
                traffic["dailyState"] == "pending" && traffic["daily"] == json!([]),
                "unexpected daily input"
            );
        }
        if selected.summary.is_some() {
            ensure!(
                traffic["summaryState"] == "pending"
                    && data["config"].is_object()
                    && data["tls"].is_array(),
                "unexpected summary input"
            );
        }
        // Both inputs use exactly this admission second. A diagnostic can
        // replay it even when inventory discovery takes more than a second.
        data["traffic"]["metricsAsOf"] = json!(grant.0.as_of());
        let summary = Summary::new(grant.0);
        let (daily, summary) = tokio::join!(
            optional(selected.daily, |socket| series(socket, grant)),
            optional(selected.summary, |socket| read_summary(socket, summary))
        );
        if let Some((state, rows)) = daily {
            data["traffic"]["dailyState"] = json!(state);
            data["traffic"]["daily"] = Value::Array(rows);
        }
        if let Some((state, values)) = summary {
            populate(data, state, values)?;
        }
    }
    if whole && !late.is_empty() {
        inputs::fill_direct(&mut reply["value"], late).await?;
    } else if reply["value"]["off"] != true && !late.is_empty() {
        inputs::fill(&mut reply["value"]["data"], late).await?;
    }
    parts.headers.remove(header::CONTENT_LENGTH);
    parts.headers.remove(header::ETAG);
    parts
        .headers
        .insert(header::CACHE_CONTROL, "no-store".parse()?);
    Ok(Response::from_parts(
        parts,
        full(serde_json::to_vec(&reply)?),
    ))
}

mod app;
mod bridge;
mod current;
mod database;
mod ddns;
mod direct;
mod gaming;
mod gateway;
mod hardware;
mod history;
mod inbound;
pub(super) mod inputs;
mod instant;
mod loki;
mod media;
mod monitoring;
mod network;
mod paired;
mod platform;
pub(super) mod relay;
mod resources;
mod roster;
mod routes;
mod status;
mod storage;
mod system;
pub(super) use system::{host_vitals, memory_vitals, node_cpu};
mod targets;
async fn optional<T: Default, F: std::future::Future<Output = Result<T>>>(
    socket: Option<PathBuf>,
    load: impl FnOnce(PathBuf) -> F,
) -> Option<(&'static str, T)> {
    let socket = socket?;
    Some(if socket == Path::new("disabled") {
        ("disabled", T::default())
    } else {
        match timeout(Duration::from_secs(3), load(socket)).await {
            Ok(Ok(value)) => ("available", value),
            _ => ("unavailable", T::default()),
        }
    })
}
pub(super) async fn read_fixed<const N: usize>(
    socket: PathBuf,
    frame: [u8; N],
    limit: usize,
) -> Result<Vec<u8>> {
    ensure!(socket.is_absolute(), "missing query socket");
    let mut edge = UnixStream::connect(socket).await?;
    ensure!(
        Some(edge.peer_cred()?.uid()) == super::super::edge::adapter_uid("QUERY"),
        "unexpected query peer"
    );
    edge.write_all(&frame).await?;
    let mut body = Vec::new();
    edge.take(limit as u64 + 1).read_to_end(&mut body).await?;
    ensure!(body.len() <= limit, "oversized projection");
    Ok(body)
}
async fn read_scoped(
    socket: PathBuf,
    header: [u8; 16],
    name: Option<daedalus_queries::scope::Name>,
    limit: usize,
) -> Result<Vec<u8>> {
    match name {
        Some(app) => read_fixed(socket, app.frame(header), limit).await,
        None => read_fixed(socket, header, limit).await,
    }
}
async fn read_summary(socket: PathBuf, q: Summary) -> Result<Projection> {
    let body = read_scoped(socket, q.encode(), q.scope(), LIMIT).await?;
    q.reply(&body).context("invalid summary")
}
// This joins inventory for display only. It makes no TLS trust decisions.
fn covers(san: &str, host: &str) -> bool {
    match san.strip_prefix("*.") {
        Some(suffix) => host
            .split_once('.')
            .is_some_and(|(label, rest)| !label.is_empty() && rest == suffix),
        None => san == host,
    }
}

fn populate(data: &mut Value, state: &str, p: Projection) -> Result<()> {
    let t = &mut data["traffic"];
    t["summaryState"] = json!(state);
    t["rpm"] = json!(p.scalar("rpm"));
    t["open"] = json!(p.scalar("open"));
    t["p95Ms"] = json!(p.scalar("p95").map(|n| n * 1000.0));
    for (field, key) in [
        ("byEntrypoint", "entrypoint"),
        ("byService", "service"),
        ("byCode", "code"),
    ] {
        t[field] = Value::Array(
            p.bars(key)
                .into_iter()
                .map(|(label, value)| json!({ "label":label,"value":value }))
                .collect(),
        );
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64();
    data["config"]["reloadedAgo"] = json!(p.scalar("reloadAt").map(|at| now - at));
    data["config"]["reloads"] = json!(p.scalar("reloads"));
    let tls = p.bars("tls_version");
    let total: f64 = tls.iter().map(|(_, n)| n).sum();
    data["tls"] = Value::Array(if total > 0.0 && total.is_finite() {
        tls.into_iter()
            .map(|(version, n)| json!({"version":version,"share":n/total*100.0}))
            .collect()
    } else {
        vec![]
    });
    // Names are private join keys from the challenged tab response. Strip
    // them on unavailable/disabled replies as well as on success.
    let names = data
        .as_object_mut()
        .and_then(|o| o.remove("routerNames"))
        .context("missing router names")?;
    let names: Vec<Vec<String>> = serde_json::from_value(names)?;
    let routes = data["routes"].as_array_mut().context("missing routes")?;
    ensure!(
        routes.len() == names.len() && routes.len() <= 1024,
        "inconsistent route inventory"
    );
    let counts: std::collections::BTreeMap<_, _> = p.bars("router").into_iter().collect();
    for (route, routers) in routes.iter_mut().zip(names) {
        ensure!(
            route["host"].is_string() && route["requests"].is_null(),
            "unexpected route input"
        );
        route["requests"] = json!(routers
            .iter()
            .filter_map(|r| counts.get(r.as_str()).copied())
            .reduce(|a, b| a + b));
    }
    let mut certs: Vec<_> = p.certs().collect();
    certs.sort_by(|a, b| a.2.total_cmp(&b.2));
    let hosts: std::collections::BTreeSet<_> =
        routes.iter().filter_map(|r| r["host"].as_str()).collect();
    let inventory = certs
        .into_iter()
        .map(|(cn, list, expiry)| {
            let sans: Vec<_> = list.split(',').filter(|s| !s.is_empty()).collect();
            let covered = hosts
                .iter()
                .filter(|host| sans.iter().any(|s| covers(s, host)))
                .count();
            json!({"cn":cn,"sans":sans,"days":(expiry-now)/86400.0,"covers":covered})
        })
        .collect();
    data["certs"] = Value::Array(inventory);
    Ok(())
}

fn compare<T: TimeZone>(zone: &T, legacy: &Value, points: &[Point]) -> Result<()> {
    let rows = legacy
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("missing legacy series"))?;
    ensure!(rows.len() == points.len(), "different sample count");
    ensure!(
        !rows.is_empty(),
        "legacy empty or unavailable, comparison inconclusive"
    );
    for (row, point) in rows.iter().zip(points) {
        let day = label(zone, point).ok_or_else(|| anyhow::anyhow!("invalid site date"))?;
        ensure!(row["date"] == day.to_string(), "different site date");
        let matches = match (row.get("requests"), point.requests) {
            (Some(Value::Null), None) => true,
            (Some(v), Some(n)) => v.as_f64().is_some_and(|x| (x - n).abs() <= n.abs() * 1e-12),
            _ => false,
        };
        ensure!(matches, "different sample value");
    }
    Ok(())
}

fn authorized(query: Daily, id: &str, reply: &Value) -> Result<Authorized> {
    ensure!(
        reply["version"] == 1 && reply["requestId"] == id,
        "unrelated controller reply"
    );
    let value = &reply["value"];
    ensure!(
        value["kind"] == "network"
            && value.get("off").is_none()
            && value["data"]["tab"] == "proxy"
            && value["data"]["windowDays"] == 14
            && value["data"]["traffic"]["daily"].is_array(),
        "daily series unavailable"
    );
    Ok(Authorized(query, value["data"]["traffic"]["daily"].clone()))
}

async fn authorize(
    socket: UnixStream,
    host: &str,
    revision: &str,
    token: &str,
) -> Result<Authorized> {
    ensure!(
        Some(socket.peer_cred()?.uid()) == crate::os::own_uid(),
        "unexpected controller peer"
    );
    let catalog = Catalog::load().map_err(anyhow::Error::msg)?;
    ensure!(
        catalog
            .lookup(&Endpoint::Browser, TAB)
            .is_some_and(|a| a.mode == Mode::Read
                && a.policy == Policy::Session
                && a.owner == Owner::Legacy),
        "unexpected tab policy"
    );
    let end = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    let query = Daily::now(end).ok_or_else(|| anyhow::anyhow!("invalid clock"))?;
    let n = OsRng.next_u64();
    let id = format!(
        "{:08x}-{:04x}-4{:03x}-8{:03x}-{:012x}",
        n as u32,
        (n >> 32) as u16,
        n >> 52,
        (n >> 48) & 0xfff,
        OsRng.next_u64() & 0xffffffffffff
    );
    let msg = json!({"version":1,"revision":revision,"id":TAB,"requestId":id,"input":{"module":"network","tab":"proxy"}});
    let mut credential = header::HeaderValue::from_str(token)?;
    credential.set_sensitive(true);
    let request = Request::get("/operations/tab.read")
        .header("host", host)
        .header("x-reader-token", credential)
        .header("x-controller-read", STANDARD.encode(msg.to_string()))
        .body(full(""))?;
    let (mut tx, conn) = hyper::client::conn::http1::handshake(TokioIo::new(socket)).await?;
    let receive = async {
        let response = tx.send_request(request).await?;
        ensure!(
            response.status() == StatusCode::OK,
            "controller refused tab ({})",
            response.status()
        );
        let bytes = Limited::new(response.into_body(), 2 * 1024 * 1024)
            .collect()
            .await
            .map_err(|_| anyhow::anyhow!("invalid tab reply"))?
            .to_bytes();
        let reply: Value =
            serde_json::from_slice(&bytes).map_err(|_| anyhow::anyhow!("invalid tab JSON"))?;
        let state = reply["value"]["data"]["traffic"].get("dailyState");
        let summary = reply["value"]["data"]["traffic"].get("summaryState");
        if env::var_os("DAEDALUS_EXPECT_SUMMARY").is_some() {
            ensure!(
                summary.is_some_and(|s| s == "available"),
                "summary unavailable"
            );
        } else {
            ensure!(summary.is_none(), "legacy summary not active");
        }
        if env::var_os("DAEDALUS_EXPECT_DAILY").is_some() {
            ensure!(
                state.is_some_and(|s| s == "available"),
                "Rust reader not active"
            );
        } else {
            ensure!(state.is_none(), "legacy reader not active");
        }
        let admitted = if env::var_os("DAEDALUS_EXPECT_DAILY").is_some() {
            let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
            reply["value"]["data"]["traffic"]["metricsAsOf"]
                .as_u64()
                .filter(|at| *at >= end && *at <= now)
                .and_then(Daily::now)
                .context("invalid query timestamp")?
        } else {
            query
        };
        authorized(admitted, &id, &reply)
    };
    tokio::pin!(receive);
    tokio::select! {
        result=&mut receive=>result,
        result=conn=>{result?; receive.await}
    }
}
/// `peer`: the uid the reader must run as.
async fn read(
    grant: Authorized,
    mut edge: UnixStream,
    peer: Option<u32>,
) -> Result<(Vec<Point>, Value)> {
    ensure!(
        peer.is_some() && Some(edge.peer_cred()?.uid()) == peer,
        "unexpected query peer"
    );
    // A reader that has given up (no metrics to read) may close before it
    // takes the grant, or while its reply is read: that is its answer, an
    // empty or partial reply judged below, never a write error.
    let mut bytes = Vec::new();
    match edge.write_all(&grant.0.encode()).await {
        Err(e) if closed(&e) => {}
        written => {
            written?;
            match edge
                .take(MAX_REPLY as u64 + 1)
                .read_to_end(&mut bytes)
                .await
            {
                Err(e) if closed(&e) => {}
                read => {
                    read?;
                }
            }
        }
    }
    grant
        .0
        .reply(&bytes)
        .map(|points| (points, grant.1))
        .ok_or_else(|| anyhow::anyhow!("metrics unavailable"))
}
/// The peer hung up: its reply is what arrived before.
fn closed(e: &std::io::Error) -> bool {
    matches!(
        e.kind(),
        std::io::ErrorKind::BrokenPipe | std::io::ErrorKind::ConnectionReset
    )
}
fn label<T: TimeZone>(zone: &T, point: &Point) -> Option<chrono::NaiveDate> {
    Some(
        zone.timestamp_opt(point.at.try_into().ok()?, 0)
            .single()?
            .date_naive(),
    )
}

pub fn check_daily(args: &[String]) -> Result<()> {
    let (dir, parity) = match args {
        [dir] => (dir, false),
        [dir, flag] if flag == "--compare" => (dir, true),
        _ => anyhow::bail!("usage: check-daily PRIVATE_DIRECTORY [--compare] < reader-token"),
    };
    let dir = Path::new(dir);
    let meta = dir.symlink_metadata()?;
    ensure!(
        meta.is_dir() && meta.mode() & 0o077 == 0 && Some(meta.uid()) == crate::os::own_uid(),
        "private directory required"
    );
    let path = dir.join("daily.sock");
    let mut token = String::new();
    std::io::stdin().take(1024).read_to_string(&mut token)?;
    let token = token.trim();
    ensure!(
        !token.is_empty() && token.len() < 1024,
        "reader credential required"
    );
    let host = env::var("DAEDALUS_WEB_HOST")?;
    let assets = env::var("DAEDALUS_WEB_ASSETS")?;
    let revision = Path::new(&assets)
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or_else(|| anyhow::anyhow!("missing revision"))?;
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    rt.block_on(async {
        let listener = UnixListener::bind(&path)?;
        let result = timeout(Duration::from_secs(18), async {
            let (edge, _) = listener.accept().await?;
            // Legacy chooses its own epoch second. Only accept a comparison
            // when the entire tab read fits in one second on the same host.
            let legacy_window = parity && env::var_os("DAEDALUS_EXPECT_DAILY").is_none();
            if legacy_window {
                let elapsed = SystemTime::now().duration_since(UNIX_EPOCH)?;
                tokio::time::sleep(
                    Duration::from_secs(1) - Duration::from_nanos(elapsed.subsec_nanos() as u64),
                )
                .await;
            }
            let started = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
            let grant = timeout(
                Duration::from_secs(5),
                authorize(UnixStream::connect(SOCKET).await?, &host, revision, token),
            )
            .await??;
            ensure!(
                !legacy_window
                    || SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs() == started,
                "legacy window crossed a second, comparison inconclusive"
            );
            let (points, legacy) = timeout(
                Duration::from_secs(3),
                read(grant, edge, crate::os::own_uid()),
            )
            .await??;
            if parity {
                compare(&Local, &legacy, &points)?;
            }
            for p in &points {
                ensure!(label(&Local, p).is_some(), "invalid site date")
            }
            println!(
                "network.proxy.daily: {} samples, {} nonfinite",
                points.len(),
                points.iter().filter(|p| p.requests.is_none()).count()
            );
            Ok(())
        })
        .await;
        std::fs::remove_file(path)?;
        result?
    })
}

/// The deploy platform's reads whose metrics the controller fills
/// (`direct`'s roster, app and webhook targets), and the two registry tabs
/// (its registry targets; the handler answers the app's skeleton,
/// site/doors.rs). At `both` and `rust` they are selected too, so both
/// sides answer `pending` and the comparison never races two metric reads;
/// every other operation selects at `legacy` alone.
pub(super) const DEPLOY_COMPOSED: [&str; 7] = [
    "tab.read",
    "apps.list",
    "apps.get",
    "registry.app_tab",
    "builds.builder_tab",
    "registry.images_tab",
    "registry.packages_tab",
];

/// Would this read be selected, so its reply leaves the metrics pending?
/// What a handler asks to answer as Node does under the same challenge.
pub(super) fn selected(id: &str, input: &Value) -> bool {
    let msg = Envelope {
        id: id.to_owned(),
        version: 1,
        revision: String::new(),
        request_id: String::new(),
        input: input.clone(),
    };
    direct::Target::select(&Inputs::configured(), &msg).is_some()
}

/// The MCP list and detail reuse the same status reader and authorized
/// registry selection as the browser. No arbitrary route or other tab.
pub(super) async fn mcp_roster(id: &str, input: Value, data: Value) -> Result<Value> {
    ensure!(
        matches!(id, "apps.get" | "apps.list"),
        "unexpected roster operation"
    );
    let msg = Envelope {
        id: id.into(),
        version: 1,
        revision: String::new(),
        request_id: String::new(),
        input,
    };
    let selected = Selection::new(&Inputs::configured(), &msg).context("missing roster")?;
    let (path, target) = selected.direct.context("missing roster reader")?;
    target.populate(data, path, selected.query).await
}

/// `shell.rail_badges` served by the controller (site/shell.rs): the facts
/// the app's handler handed over, rendered by the same status reader.
pub(super) async fn rail_badges(facts: Value) -> Result<Value> {
    let msg = Envelope {
        id: "shell.rail_badges".into(),
        version: 1,
        revision: String::new(),
        request_id: String::new(),
        input: Value::Null,
    };
    let selected = Selection::new(&Inputs::configured(), &msg).context("missing status")?;
    let (path, target) = selected.direct.context("missing status reader")?;
    target.populate(facts, path, selected.query).await
}

/// `tab_status.tab_status` served by the controller (site/shell.rs): one
/// module's facts, rendered by the same status reader under the same
/// selection (`{ module }`, alone) Node's reply was.
pub(super) async fn tab_status(input: Value, facts: Value) -> Result<Value> {
    let msg = Envelope {
        id: "tab_status.tab_status".into(),
        version: 1,
        revision: String::new(),
        request_id: String::new(),
        input,
    };
    let selected = Selection::new(&Inputs::configured(), &msg).context("missing status")?;
    let (path, target) = selected.direct.context("missing status reader")?;
    target.populate(facts, path, selected.query).await
}

/// What a `tab.read` of this input selects, as `Selection::new` attaches it:
/// the nonce's prefix (the metric Node names it by) and the input ids the
/// controller fills. `None` when nothing is selected: the handler then
/// answers only what needs no metric (boards.rs).
pub(super) fn tab_selection(input: &Value) -> Option<(String, Vec<String>)> {
    let msg = Envelope {
        id: TAB.to_owned(),
        version: 1,
        revision: String::new(),
        request_id: String::new(),
        input: input.clone(),
    };
    let s = Selection::new(&Inputs::configured(), &msg)?;
    let prefix = s.nonce[..s.nonce.len() - 32].to_owned();
    let header = inputs::header(&s.inputs);
    let ids = header
        .split(',')
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
        .collect();
    Some((prefix, ids))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::FixedOffset;
    use hyper::Method;

    fn answer() -> Value {
        json!({"version":1,"requestId":"id","value":{"kind":"network","data":{
            "tab":"proxy","windowDays":14,"traffic":{"daily":[]}
        }}})
    }
    fn selected(path: &Path) -> Selection {
        Selection::new(
            &Inputs {
                daily: Some(path.to_owned()),
                ..Default::default()
            },
            &Envelope {
                id: TAB.into(),
                request_id: "id".into(),
                version: 1,
                revision: "rev".into(),
                input: json!({"module":"network","tab":"proxy"}),
            },
        )
        .unwrap()
    }
    fn pending(s: &Selection) -> Response<Body> {
        let mut value = answer();
        value["value"]["data"]["traffic"]["dailyState"] = json!("pending");
        Response::builder()
            .header(CHALLENGE, &s.nonce)
            .body(full(value.to_string()))
            .unwrap()
    }
    // A tab the controller answers itself never reaches `attach`; its mail
    // section must still be bound to the session (Communications › Relay,
    // Monitoring › Alerts answered "unbound mail read" before).
    #[test]
    fn a_controller_answered_mail_read_is_bound() {
        let inputs = Inputs {
            enabled: routes::Enabled::configured(|key| Some(key.into())),
            ..Default::default()
        };
        for tab in [
            json!({"module":"communications","tab":"relay"}),
            json!({"module":"monitoring","tab":"alerts"}),
        ] {
            let msg = Envelope {
                id: TAB.into(),
                request_id: "id".into(),
                version: 1,
                revision: "rev".into(),
                input: tab,
            };
            let mut s = Selection::new(&inputs, &msg).unwrap();
            assert!(!s.route.as_ref().unwrap().mail_bound());
            s.bind(&hyper::HeaderMap::new());
            assert!(s.route.as_ref().unwrap().mail_bound());
        }
    }
    #[tokio::test]
    async fn grant_is_request_bound_and_never_forwarded() {
        let path = Path::new("disabled");
        let mut s = selected(path);
        assert!(compose(Some(selected(path)), pending(&s)).await.is_err());
        let r = pending(&s);
        s.start -= Duration::from_secs(10);
        assert!(compose(Some(s), r).await.is_err());
        let s = selected(path);
        let mut r = pending(&s);
        *r.status_mut() = StatusCode::FORBIDDEN;
        let r = compose(Some(s), r).await.unwrap();
        assert_eq!(r.status(), StatusCode::FORBIDDEN);
        assert!(!r.headers().contains_key(CHALLENGE));
    }
    #[tokio::test]
    async fn compose_only_one_granted_read() {
        let path = env::temp_dir().join(format!("daily-{}.sock", OsRng.next_u64()));
        for expected in ["unavailable", "disabled", "available"] {
            let s = selected(if expected == "disabled" {
                Path::new("disabled")
            } else {
                &path
            });
            let admitted = s.query.as_of();
            let r = pending(&s);
            let listener = (expected == "available").then(|| UnixListener::bind(&path).unwrap());
            let (r, ()) = tokio::join!(compose(Some(s), r), async {
                if let Some(l) = listener {
                    let (mut sock, _) = l.accept().await.unwrap();
                    let mut frame = [0; 16];
                    sock.read_exact(&mut frame).await.unwrap();
                    let at = u64::from_be_bytes(frame[8..].try_into().unwrap());
                    sock.write_all(
                        json!([{"at":at-86400,"requests":null},{"at":at,"requests":0}])
                            .to_string()
                            .as_bytes(),
                    )
                    .await
                    .unwrap();
                    sock.shutdown().await.unwrap();
                    assert!(timeout(Duration::from_millis(50), l.accept())
                        .await
                        .is_err());
                }
            });
            let r = r.unwrap();
            assert!(!r.headers().contains_key(CHALLENGE));
            let bytes = r.into_body().collect().await.unwrap().to_bytes();
            let v: Value = serde_json::from_slice(&bytes).unwrap();
            let t = &v["value"]["data"]["traffic"];
            assert_eq!(t["metricsAsOf"], admitted);
            assert_eq!(t["dailyState"], expected);
            if expected == "available" {
                assert!(t["daily"][0]["requests"].is_null());
                assert_eq!(t["daily"][1]["requests"], 0.0);
            } else {
                assert_eq!(t["daily"], json!([]));
            }
        }
        std::fs::remove_file(path).unwrap();
    }
    #[tokio::test]
    async fn summary_is_independent_and_does_not_replace_other_inputs() {
        let mut s = selected(Path::new("disabled"));
        s.summary = s.daily.take();
        let mut value = answer();
        let data = &mut value["value"]["data"];
        data["config"] = json!({});
        data["tls"] = json!([]);
        data["routes"] = json!([{"host":"a.example","requests":null},{"host":"b.a.example","requests":null},{"host":"example","requests":null}]);
        data["routerNames"] = json!([["a", "b"], ["c"], []]);
        data["traffic"]["summaryState"] = json!("pending");
        data["traffic"]["daily"] = json!([{"requests":3}]);
        let r = Response::builder()
            .header(CHALLENGE, &s.nonce)
            .body(full(value.to_string()))
            .unwrap();
        let r = compose(Some(s), r).await.unwrap();
        let mut v: Value =
            serde_json::from_slice(&bounded_bytes(r.into_body(), 2 * 1024 * 1024).await.unwrap())
                .unwrap();
        let data = &mut v["value"]["data"];
        assert_eq!(data["traffic"]["summaryState"], "disabled");
        assert_eq!(data["traffic"]["daily"][0]["requests"], 3);
        assert!(data["traffic"]["open"].is_null());
        assert!(data.get("routerNames").is_none());
        data["routerNames"] = json!([["a", "b"], ["c"], []]);
        let p=Summary::new(Daily::now(1800000000).unwrap()).reply(br#"[{"field":"router","label":"a","value":4},{"field":"router","label":"b","value":3},{"field":"router","label":"c","value":0},{"field":"cn","label":"x","sans":"*.example,a.example","value":1800000000},{"field":"p95","value":0.25},{"field":"open","value":0},{"field":"tls_version","label":"1.3","value":3},{"field":"tls_version","label":"1.2","value":1}]"#).unwrap();
        populate(data, "available", p).unwrap();
        assert!(data.get("routerNames").is_none());
        assert_eq!(data["routes"][0]["requests"], 7.0);
        assert_eq!(data["routes"][1]["requests"], 0.0);
        assert!(data["routes"][2]["requests"].is_null());
        assert_eq!(data["certs"][0]["covers"], 1);
        assert_eq!(data["traffic"]["open"], 0.0);
        assert_eq!(data["traffic"]["p95Ms"], 250.0);
        assert_eq!(data["tls"][0]["share"], 75.0);
    }

    #[test]
    fn no_grant_for_other_calls_or_disabled_targets() {
        let q = Daily::now(1800000000).unwrap();
        assert!(authorized(q, "id", &answer()).is_ok());
        for (key, value) in [
            ("/requestId", json!("other")),
            ("/version", json!(2)),
            ("/value/kind", json!("other")),
            ("/value/data/tab", json!("dns")),
            ("/value/data/windowDays", json!(7)),
            ("/value/data/traffic/daily", json!(null)),
        ] {
            let mut bad = answer();
            *bad.pointer_mut(key).unwrap() = value;
            assert!(authorized(q, "id", &bad).is_err());
        }
        let mut off = answer();
        off["value"]["off"] = json!(true);
        assert!(authorized(q, "id", &off).is_err());
    }
    #[test]
    fn parity_preserves_gaps_zero_fractions_and_nulls() {
        let rows = json!([{"date":"2025-12-28","requests":0},{"date":"2025-12-30","requests":2.5},{"date":"2025-12-31","requests":null}]);
        let site = FixedOffset::west_opt(10800).unwrap();
        let points = [(3, Some(0.)), (1, Some(2.5)), (0, None)].map(|(days, requests)| Point {
            at: 1767225600 - days * 86400,
            requests,
        });
        compare(&site, &rows, &points).unwrap();
        assert!(compare(&chrono::Utc, &rows, &points).is_err());
        assert!(compare(&site, &json!([]), &[]).is_err());
        assert!(compare(&site, &rows, &points[..2]).is_err());
        for (i, v) in [(0, json!(1e-14)), (1, json!(2)), (2, json!(0))] {
            let mut bad = rows.clone();
            bad[i]["requests"] = v;
            assert!(compare(&site, &bad, &points).is_err());
        }
    }
    #[test]
    fn site_day_uses_the_offset_at_each_sample() {
        let p = Point {
            at: 1_767_225_600,
            requests: Some(1.),
        };
        assert_eq!(
            label(&FixedOffset::west_opt(3 * 3600).unwrap(), &p)
                .unwrap()
                .to_string(),
            "2025-12-31"
        );
        assert_eq!(label(&chrono::Utc, &p).unwrap().to_string(), "2026-01-01");
    }
    #[tokio::test]
    async fn private_reader_must_get_a_matching_authority_reply() {
        for status in [200, 401, 403, 503] {
            let (client, server) = UnixStream::pair().unwrap();
            let backend = tokio::spawn(async move {
                let handler = service_fn(move |r: Request<Incoming>| async move {
                    assert_eq!(r.method(), Method::GET);
                    assert_eq!(r.uri(), "/operations/tab.read");
                    assert_eq!(r.headers()["x-reader-token"], "fixture");
                    assert!(!r.headers().contains_key("cookie"));
                    let body = STANDARD
                        .decode(r.headers()["x-controller-read"].as_bytes())
                        .unwrap();
                    let msg: Envelope = serde_json::from_slice(&body).unwrap();
                    assert_eq!(msg.input, json!({"module":"network","tab":"proxy"}));
                    assert!(valid_uuid(&msg.request_id));
                    assert_eq!(msg.revision, "one");
                    assert_eq!(msg.id, TAB);
                    let mut response = answer();
                    response["requestId"] = json!(msg.request_id);
                    Ok::<_, Infallible>(
                        Response::builder()
                            .status(status)
                            .body(full(response.to_string()))
                            .unwrap(),
                    )
                });
                hyper::server::conn::http1::Builder::new()
                    .keep_alive(false)
                    .serve_connection(TokioIo::new(server), handler)
                    .await
                    .unwrap();
            });
            assert_eq!(
                authorize(client, "controller.invalid", "one", "fixture")
                    .await
                    .is_ok(),
                status == 200
            );
            backend.await.unwrap();
        }
    }
    #[tokio::test]
    async fn no_authority_or_invalid_projection_fails_closed() {
        let (client, peer) = UnixStream::pair().unwrap();
        drop(peer);
        assert!(authorize(client, "controller.invalid", "one", "fixture")
            .await
            .is_err());
        let (core, mut edge) = UnixStream::pair().unwrap();
        let job = tokio::spawn(async move {
            let mut bytes = [0; 16];
            edge.read_exact(&mut bytes).await.unwrap();
            edge.write_all(b"not metrics").await.unwrap();
        });
        assert!(read(
            Authorized(Daily::now(1800000000).unwrap(), Value::Null),
            core,
            crate::os::own_uid()
        )
        .await
        .is_err());
        job.await.unwrap();
    }
    #[tokio::test]
    async fn a_reader_that_hangs_up_first_is_metrics_unavailable() {
        // Closed before reading the grant (the reader found no metrics and
        // exited): the outcome is the decided one, never a broken pipe.
        let (core, edge) = UnixStream::pair().unwrap();
        drop(edge);
        let error = read(
            Authorized(Daily::now(1800000000).unwrap(), Value::Null),
            core,
            crate::os::own_uid(),
        )
        .await
        .unwrap_err();
        assert_eq!(error.to_string(), "metrics unavailable");
        // Closed after taking the grant, with nothing written back.
        let (core, mut edge) = UnixStream::pair().unwrap();
        let job = tokio::spawn(async move {
            let mut bytes = [0; 16];
            edge.read_exact(&mut bytes).await.unwrap();
        });
        let error = read(
            Authorized(Daily::now(1800000000).unwrap(), Value::Null),
            core,
            crate::os::own_uid(),
        )
        .await
        .unwrap_err();
        assert_eq!(error.to_string(), "metrics unavailable");
        job.await.unwrap();
    }
}
