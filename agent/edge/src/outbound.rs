//! Bounded HTTP transport. Only reviewed GETs, never follow redirects.
use daedalus_queries::{Daily, MAX_BODY};
use http_body_util::{BodyExt, Empty, Limited};
use hyper::{body::Bytes, Request, StatusCode};
use hyper_util::rt::TokioIo;
use tokio::net::TcpStream;

fn storage_root(root: daedalus_queries::StorageRoot) -> Option<String> {
    use daedalus_queries::StorageRoot;
    std::env::var(match root {
        StorageRoot::Books => "DAEDALUS_STORAGE_BOOKS",
        StorageRoot::Photos => "DAEDALUS_STORAGE_PHOTOS",
        StorageRoot::Tv => "DAEDALUS_STORAGE_TV",
    })
    .ok()
}

pub(super) enum Endpoint<'a> {
    Viewer(&'a daedalus_queries::loki::viewer::Read<'a>),
    Search(&'a daedalus_queries::loki::diagnostics::Search),
    ErrorCounts(&'a daedalus_queries::loki::diagnostics::Errors, usize),
    Vpn(&'a daedalus_queries::vpn::Bound),
    Apps(&'a daedalus_queries::app_status::Batch, bool),
    Relay(daedalus_queries::loki::relay::Query),
    /// Grafana's notifications per rule (`daedalus_queries::loki::notifier`).
    Notifier(daedalus_queries::loki::notifier::Query),
    Access(
        &'a daedalus_queries::loki::access::Bound,
        daedalus_queries::loki::access::Read,
    ),
    AppLog(daedalus_queries::loki::apps::Query),
    Platform(daedalus_queries::loki::platform::Query),
    Banner(daedalus_queries::loki::banner::Query),
    Bridge(daedalus_queries::loki::bridge::Query),
    Media(daedalus_queries::loki::media::Query, usize),
    Gaming(daedalus_queries::loki::gaming::Query, bool),
    Ddns(
        daedalus_queries::loki::ddns::Query,
        daedalus_queries::loki::ddns::Read,
    ),
    Loki(daedalus_queries::loki::Logs, daedalus_queries::loki::Read),
    Daily(Daily),
    History(daedalus_queries::history::History),
    Summary(daedalus_queries::summary::Summary),
    Observed(daedalus_queries::observed::Component, Daily),
    Version,
    Overview,
    Routers,
    /// Monitoring › Metrics' scrape targets (`daedalus_queries::targets`).
    Targets,
    /// A version-label series (`daedalus_queries::labels`).
    Labels(daedalus_queries::labels::Series),
    /// A monitoring server's own version (`daedalus_queries::buildinfo`).
    BuildInfo(daedalus_queries::buildinfo::Build),
    TcpRouters,
}
pub(super) async fn fetch(address: &str, endpoint: Endpoint<'_>) -> Option<Bytes> {
    let limit = if matches!(endpoint, Endpoint::Viewer(_)) {
        daedalus_queries::loki::viewer::MAX_BODY
    } else if matches!(endpoint, Endpoint::Search(_)) {
        daedalus_queries::loki::diagnostics::MAX_BODY
    } else if matches!(
        endpoint,
        Endpoint::Access(_, daedalus_queries::loki::access::Read::Sample)
    ) {
        daedalus_queries::loki::access::BODY
    } else if matches!(endpoint, Endpoint::Relay(_)) {
        daedalus_queries::loki::relay::BODY
    } else if matches!(endpoint, Endpoint::Bridge(_)) {
        daedalus_queries::loki::bridge::BODY
    } else if matches!(
        endpoint,
        Endpoint::Platform(_)
            | Endpoint::Banner(_)
            | Endpoint::AppLog(_)
            | Endpoint::Access(..)
            | Endpoint::ErrorCounts(..)
            | Endpoint::Observed(..)
            | Endpoint::Loki(..)
            | Endpoint::Ddns(..)
            | Endpoint::Gaming(..)
            | Endpoint::Media(..)
            | Endpoint::Notifier(_)
    ) {
        daedalus_queries::loki::BODY
    } else if matches!(endpoint, Endpoint::Routers | Endpoint::TcpRouters) {
        daedalus_queries::service::ROUTER_BODY
    } else if matches!(endpoint, Endpoint::Labels(_)) {
        daedalus_queries::labels::BODY
    } else if matches!(endpoint, Endpoint::Targets) {
        daedalus_queries::targets::BODY
    } else if matches!(endpoint, Endpoint::History(_)) {
        daedalus_queries::history::RESPONSE
    } else if matches!(
        endpoint,
        Endpoint::Summary(_) | Endpoint::Apps(..) | Endpoint::Vpn(_)
    ) {
        daedalus_queries::summary::MAX_RESPONSE
    } else {
        MAX_BODY
    };
    let (host, path) = match endpoint {
        Endpoint::Viewer(q) => ("loki:3100", q.path()),
        Endpoint::Search(q) => ("loki:3100", q.path()),
        Endpoint::ErrorCounts(q, i) => ("loki:3100", q.paths().nth(i)?),
        Endpoint::Relay(q) => ("loki:3100", q.path()),
        Endpoint::Notifier(q) => ("loki:3100", q.path()),
        Endpoint::Access(q, r) => ("loki:3100", q.path(r)),
        Endpoint::AppLog(q) => ("loki:3100", q.path()),
        Endpoint::Platform(q) => ("loki:3100", q.path()),
        Endpoint::Banner(q) => ("loki:3100", q.path()),
        Endpoint::Bridge(q) => ("loki:3100", q.path()),
        Endpoint::Media(q, i) => ("loki:3100", q.path(i)?),
        Endpoint::Gaming(q, joins) => ("loki:3100", q.path(joins)?),
        Endpoint::Ddns(q, read) => ("loki:3100", q.path(read)),
        Endpoint::Loki(q, read) => ("loki:3100", q.path(read)),
        Endpoint::Vpn(bound) => ("prometheus:9090", bound.path()?),
        Endpoint::Apps(batch, history) => ("prometheus:9090", batch.path(history)?),
        Endpoint::History(q) => ("prometheus:9090", q.path(storage_root)?),
        Endpoint::Summary(q) => ("prometheus:9090", q.path(storage_root)?),
        Endpoint::Daily(q) => ("prometheus:9090", q.path()),
        Endpoint::Targets => ("prometheus:9090", daedalus_queries::targets::PATH.into()),
        Endpoint::Labels(series) => ("prometheus:9090", series.path()),
        Endpoint::BuildInfo(build) => (
            match build {
                daedalus_queries::buildinfo::Build::Prometheus => "prometheus:9090",
                daedalus_queries::buildinfo::Build::Loki => "loki:3100",
            },
            build.path().into(),
        ),
        Endpoint::TcpRouters => ("traefik:8080", "/api/tcp/routers".into()),
        Endpoint::Routers => ("traefik:8080", "/api/http/routers".into()),
        Endpoint::Observed(component, time) => (component.address(), component.path(time)?),
        Endpoint::Version => ("traefik:8080", "/api/version".into()),
        Endpoint::Overview => ("traefik:8080", "/api/overview".into()),
    };
    // Only loopback fixtures may substitute a transport address.
    #[cfg(not(test))]
    if address != host {
        return None;
    }
    get(address, host, path, limit, None).await
}
pub(super) enum IndexerRead {
    Status,
    Health,
    Stats,
    Indexers,
}

pub(super) async fn indexer(
    peer: std::net::SocketAddrV4,
    key: &str,
    operation: IndexerRead,
) -> Option<Bytes> {
    let path = match operation {
        IndexerRead::Status => "/api/v1/system/status",
        IndexerRead::Health => "/api/v1/health",
        IndexerRead::Stats => "/api/v1/indexerstats",
        IndexerRead::Indexers => "/api/v1/indexer",
    };
    let host = peer.to_string();
    get(
        &host,
        &host,
        path.into(),
        1024 * 1024,
        Some(Credential::ApiKey(key)),
    )
    .await
}

pub(super) enum WantedRead {
    Status,
    Health,
    Series,
    Movie,
    Missing,
    Queue,
    Calendar(chrono::NaiveDate, chrono::NaiveDate),
    History,
    Disk,
}

pub(super) async fn wanted(
    peer: std::net::SocketAddrV4,
    key: &str,
    operation: WantedRead,
) -> Option<Bytes> {
    use WantedRead::*;
    let path = match operation {
        Status => "system/status".into(),
        Health => "health".into(),
        Series => "series".into(),
        Movie => "movie".into(),
        Missing => "wanted/missing?pageSize=1".into(),
        Queue => {
            "queue?pageSize=20&includeEpisode=true&includeSeries=true&includeMovie=true".into()
        }
        Calendar(start, end) => format!("calendar?start={start}&end={end}&includeSeries=true"),
        History => "history?pageSize=12&sortKey=date&sortDirection=descending".into(),
        Disk => "diskspace".into(),
    };
    let host = peer.to_string();
    get(
        &host,
        &host,
        format!("/api/v3/{path}"),
        1024 * 1024,
        Some(Credential::ApiKey(key)),
    )
    .await
}

/// The one credential a read may carry, each under a header name fixed
/// here. Nothing else a reader sends is chosen at run time: `request` adds
/// `host` and `connection` and this, and no other header exists to send.
/// Above all no auth-proxy header (`X-Forwarded-Email`, `X-Forwarded-User`,
/// `Remote-User`): the services behind them trust those as a sign-in.
#[derive(Clone, Copy)]
#[allow(dead_code)] // Bearer and Basic: the credentialed readers that use them come next.
pub(super) enum Credential<'a> {
    /// `x-api-key` (the *arrs, healthchecks, Pocket ID).
    ApiKey(&'a str),
    /// FTL's session id, `sid`.
    Session(&'a str),
    /// `authorization: Bearer …` (Cloudflare).
    Bearer(&'a str),
    /// `authorization: Basic …`, already encoded (Grafana).
    Basic(&'a str),
}

impl Credential<'_> {
    pub(super) fn header(self) -> Option<(&'static str, hyper::header::HeaderValue)> {
        let (name, value) = match self {
            Self::ApiKey(v) => ("x-api-key", v.to_owned()),
            Self::Session(v) => ("sid", v.to_owned()),
            Self::Bearer(v) => ("authorization", format!("Bearer {v}")),
            Self::Basic(v) => ("authorization", format!("Basic {v}")),
        };
        let mut value = hyper::header::HeaderValue::from_str(&value).ok()?;
        value.set_sensitive(true);
        Some((name, value))
    }
}

/// Every header name a reader can send.
#[cfg(test)]
pub(super) const SENT: [&str; 6] = [
    "host",
    "connection",
    "content-type",
    "x-api-key",
    "sid",
    "authorization",
];

pub(super) async fn get(
    address: &str,
    host: &str,
    path: String,
    limit: usize,
    credential: Option<Credential<'_>>,
) -> Option<Bytes> {
    let socket = TcpStream::connect(address).await.ok()?;
    let (mut sender, connection) = hyper::client::conn::http1::Builder::new()
        .max_buf_size(16384)
        .handshake(TokioIo::new(socket))
        .await
        .ok()?;
    let mut request = Request::get(path)
        .header("host", host)
        .header("connection", "close");
    if let Some(credential) = credential {
        let (name, value) = credential.header()?;
        request = request.header(name, value);
    }
    let request = request.body(Empty::<Bytes>::new()).ok()?;
    // Drive the HTTP exchange in the same task. Dropping the read closes
    // the upstream immediately, even if it never finishes its headers.
    let read = async {
        let response = sender.send_request(request).await.ok()?;
        if response.status() != StatusCode::OK {
            return None;
        }
        Limited::new(response.into_body(), limit)
            .collect()
            .await
            .ok()?
            .to_bytes()
            .into()
    };
    tokio::pin!(read);
    tokio::select! {
        result=&mut read=>result,
        result=connection=>{result.ok()?; read.await}
    }
}

/// FTL's session for the blank password (`piholeSid`): `POST /api/auth`
/// with the one fixed body, the session id out of the answer, or `None`.
/// The password is blank on purpose (`nix/modules/pihole`: the Pocket ID
/// gate is the boundary), so there is no secret to bind.
pub(super) async fn ftl_session(address: &str) -> Option<String> {
    use http_body_util::Full;
    let socket = TcpStream::connect(address).await.ok()?;
    let (mut sender, connection) = hyper::client::conn::http1::Builder::new()
        .max_buf_size(16384)
        .handshake(TokioIo::new(socket))
        .await
        .ok()?;
    let request = Request::post("/api/auth")
        .header("host", address)
        .header("connection", "close")
        .header("content-type", "application/json")
        .body(Full::new(Bytes::from_static(br#"{"password":""}"#)))
        .ok()?;
    let read = async {
        let response = sender.send_request(request).await.ok()?;
        if response.status() != StatusCode::OK {
            return None;
        }
        let body = Limited::new(response.into_body(), 16 * 1024)
            .collect()
            .await
            .ok()?
            .to_bytes();
        let value: serde_json::Value = serde_json::from_slice(&body).ok()?;
        value["session"]["sid"]
            .as_str()
            .filter(|sid| sid.len() <= 128 && sid.bytes().all(|b| b.is_ascii_graphic()))
            .map(str::to_owned)
    };
    tokio::pin!(read);
    tokio::select! {
        result=&mut read=>result,
        result=connection=>{result.ok()?; read.await}
    }
}

#[cfg(test)]
mod credential_tests {
    use super::*;

    /// No credential can put an auth-proxy header on the wire: every name a
    /// credential sends is one of `SENT`, and none of those is a header the
    /// services behind an auth proxy read as a sign-in.
    #[test]
    fn no_credential_sends_an_auth_proxy_header() {
        const PROXY: [&str; 8] = [
            "x-forwarded-email",
            "x-forwarded-user",
            "x-forwarded-preferred-username",
            "x-forwarded-groups",
            "x-webauth-user",
            "remote-user",
            "remote-email",
            "x-auth-request-email",
        ];
        for credential in [
            Credential::ApiKey("k"),
            Credential::Session("s"),
            Credential::Bearer("t"),
            Credential::Basic("dTpw"),
        ] {
            let (name, value) = credential.header().unwrap();
            assert!(SENT.contains(&name), "{name}");
            assert!(value.is_sensitive());
        }
        for name in SENT {
            assert!(!PROXY.contains(&name), "{name}");
            assert!(!name.starts_with("x-forwarded"), "{name}");
        }
        // A value cannot smuggle a second header in.
        assert!(Credential::ApiKey("k\r\nx-forwarded-email: a@b")
            .header()
            .is_none());
    }
}
