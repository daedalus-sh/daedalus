//! The parts of the meeting server (main.rs): `homes`, `rooms`, `relay`, and here the
//! one port both answer on.

mod homes;
mod relay;
mod rooms;

use std::convert::Infallible;
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{ensure, Context, Result};
use daedalus_core::meeting::{code, room};
use daedalus_core::who;
use http_body_util::{BodyExt, Full, Limited};
use hyper::{
    body::{Bytes, Incoming},
    header::{HeaderName, CACHE_CONTROL, CONTENT_TYPE},
    server::conn::http1,
    service::service_fn,
    Method, Request, Response,
};
use hyper_util::rt::{TokioIo, TokioTimer};
use iroh_relay::server::{http_server::BytesBody, streams::MaybeTlsStream};
use serde::Deserialize;
use subtle::ConstantTimeEq;
use tokio::{net::TcpListener, sync::Semaphore, time::timeout};

use homes::Homes;
use rooms::Rooms;

/// A request's longest body: one message and what is around it.
const BODY: usize = 12 * 1024;
/// Homes that say their words at once: those are longer (`who::MAX`).
const SAYING: usize = 8;
/// Connections at once, over all.
const CONNECTIONS: usize = 4096;
/// A connection says something, or a request ends, within this.
const PATIENCE: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    /// Where it listens: `0.0.0.0:8080`.
    pub listen: SocketAddr,
    /// What computers call it: `https://meet.example.org`. Passes are for this
    /// name, and so are the signatures the relay takes.
    pub url: String,
    /// The homes it serves: their public keys, in hex. None, nobody. A home
    /// that got a new key says so itself (`homes`).
    pub homes: Vec<String>,
    /// Any other home may meet its newcomers here too: a new one is on nobody's
    /// list. The relay stays for the listed.
    #[serde(default)]
    pub rooms_for_all: bool,
    /// Behind a proxy that writes the caller's address in a header: its name.
    /// Without a proxy it must stay unset, or any caller writes its own.
    #[serde(default)]
    pub address_header: Option<String>,
    /// The secret that proxy sends with every request as `X-Proxy-Proof`. Set,
    /// nobody who goes around the proxy is answered (`PROXY_PROOF`, main.rs).
    #[serde(skip)]
    pub proof: Option<String>,
    /// To answer https itself, and to tell computers their own address (UDP),
    /// without which most lines stay on the relay.
    #[serde(default)]
    pub tls: Option<Tls>,
    /// The most one line may send through the relay.
    #[serde(default = "line_rate")]
    pub line_bytes_per_second: u32,
    /// Where the figures are read, for the operator's network only.
    #[serde(default)]
    pub metrics: Option<SocketAddr>,
}
fn line_rate() -> u32 {
    2_500_000
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tls {
    /// PEM files; read again every day.
    pub cert: PathBuf,
    pub key: PathBuf,
    /// The address question's own port. Computers ask at 7842.
    pub udp: SocketAddr,
}

/// The server, until dropped.
pub struct Running {
    pub address: SocketAddr,
    pub metrics: Option<SocketAddr>,
    tasks: tokio::task::JoinSet<()>,
    _quic: Option<iroh_relay::server::Server>,
}
impl Running {
    pub async fn wait(mut self) {
        self.tasks.join_next().await;
    }
}

struct Server {
    homes: Arc<Homes>,
    saying: Semaphore,
    rooms: Rooms,
    relay: relay::Relay,
    address_header: Option<HeaderName>,
    proof: Option<String>,
}

/// `host[:port]` of the address, as passes and links write it.
fn name_of(url: &str) -> Result<&str> {
    let host = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .context("`url` is not a web address")?;
    let host = host.strip_suffix('/').unwrap_or(host);
    ensure!(
        code::is_server(host),
        "`url` is more than a name and a port"
    );
    Ok(host)
}

pub async fn start(config: Config) -> Result<Running> {
    let name = name_of(&config.url)?.to_owned();
    let homes = config.homes.iter().map(|k| {
        let mut key = [0; 32];
        hex::decode_to_slice(k, &mut key).with_context(|| format!("not a home's key: {k}"))?;
        Ok(key)
    });
    let homes = Arc::new(Homes::new(homes.collect::<Result<_>>()?));
    let address_header = config.address_header.as_deref().map(str::parse);
    let server = Arc::new(Server {
        homes: homes.clone(),
        saying: Semaphore::new(SAYING),
        rooms: Rooms::new(name.clone(), homes.clone(), config.rooms_for_all),
        relay: relay::Relay::new(&config.url, name, homes, config.line_bytes_per_second)?,
        address_header: address_header.transpose()?,
        proof: config.proof.clone(),
    });

    let mut tasks = tokio::task::JoinSet::new();
    let (mut accept, mut quic) = (None, None);
    if let Some(tls) = &config.tls {
        let config = relay::certificate(&tls.cert, &tls.key).await?;
        quic = Some(relay::address_question(tls.udp, config.clone()).await?);
        accept = Some(tokio_rustls::TlsAcceptor::from(Arc::new(config)));
    }

    let listener = TcpListener::bind(config.listen).await?;
    let address = listener.local_addr()?;
    tasks.spawn(listen(listener, accept, server.clone()));
    let metrics = match config.metrics {
        Some(at) => {
            let listener = TcpListener::bind(at).await?;
            let at = listener.local_addr()?;
            tasks.spawn(figures(listener, server.clone()));
            Some(at)
        }
        None => None,
    };
    tasks.spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(5)).await;
            server.rooms.sweep(std::time::Instant::now());
            server.relay.sweep();
        }
    });
    Ok(Running {
        address,
        metrics,
        tasks,
        _quic: quic,
    })
}

async fn listen(on: TcpListener, tls: Option<tokio_rustls::TlsAcceptor>, server: Arc<Server>) {
    let places = Arc::new(Semaphore::new(CONNECTIONS));
    loop {
        let Ok(place) = places.clone().acquire_owned().await else {
            return;
        };
        let (stream, from) = match on.accept().await {
            Ok(one) => one,
            Err(_) => {
                // Out of files, most likely: some connection will end.
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            }
        };
        let _ = stream.set_nodelay(true);
        let (tls, server) = (tls.clone(), server.clone());
        tokio::spawn(async move {
            let _place = place;
            // The relay takes the connection over, and only in this wrapping.
            let stream = match tls {
                None => MaybeTlsStream::Plain(stream),
                Some(tls) => match timeout(PATIENCE, tls.accept(stream)).await {
                    Ok(Ok(stream)) => MaybeTlsStream::Tls(stream),
                    _ => return,
                },
            };
            let answer = service_fn(move |request| {
                let server = server.clone();
                async move { Ok::<_, Infallible>(server.answer(request, from.ip()).await) }
            });
            let _ = http1::Builder::new()
                .timer(TokioTimer::new())
                .header_read_timeout(PATIENCE)
                .max_buf_size(16 * 1024)
                .serve_connection(TokioIo::new(stream), answer)
                .with_upgrades()
                .await;
        });
    }
}

fn plain(status: u16, kind: &'static str, body: impl Into<Bytes>) -> Response<BytesBody> {
    let body: BytesBody = Box::new(Full::new(body.into()));
    let mut response = Response::new(body);
    *response.status_mut() = status.try_into().expect("a status");
    let headers = response.headers_mut();
    headers.insert(CONTENT_TYPE, kind.parse().expect("a type"));
    headers.insert(CACHE_CONTROL, "no-store".parse().expect("a value"));
    response
}

impl Server {
    async fn answer(&self, request: Request<Incoming>, from: IpAddr) -> Response<BytesBody> {
        if let Some(proof) = &self.proof {
            let sent = request.headers().get("X-Proxy-Proof");
            // In constant time.
            if !sent.is_some_and(|s| s.as_bytes().ct_eq(proof.as_bytes()).into()) {
                return plain(403, "text/plain", "ask by its name");
            }
        }
        let path = request.uri().path().to_owned();
        match (request.method(), path.as_str()) {
            (&Method::POST, room::OPEN | room::JOIN | room::SAY | room::HEAR | room::LEAVE) => {
                match self.room(&path, request, from).await {
                    Ok(said) => plain(
                        200,
                        "application/json",
                        serde_json::to_vec(&said).expect("plain JSON"),
                    ),
                    Err(no) => plain(
                        no.status(),
                        "application/json",
                        serde_json::to_vec(&room::Refusal { no }).expect("plain JSON"),
                    ),
                }
            }
            (&Method::POST, who::PATH) => match self.words(request).await {
                Ok(()) => plain(200, "text/plain", "heard"),
                Err(_) => plain(403, "text/plain", "not a home served here"),
            },
            (&Method::GET, "/healthz") => plain(200, "text/plain", "ok"),
            // For a person who opens the address.
            (&Method::GET, "/") => plain(
                200,
                "text/plain",
                "Two computers of one home meet here by a code. There is nothing to see.",
            ),
            _ => match self.relay.answer(request).await {
                Some(response) => response,
                None => plain(404, "text/plain", "nothing here"),
            },
        }
    }

    async fn words(&self, request: Request<Incoming>) -> Result<()> {
        let _place = self.saying.try_acquire()?;
        let body = Limited::new(request.into_body(), who::MAX).collect();
        let body = timeout(PATIENCE, body).await?;
        let body = body.map_err(|e| anyhow::anyhow!(e))?.to_bytes();
        self.homes.hear(&body)
    }

    async fn room(
        &self,
        path: &str,
        request: Request<Incoming>,
        from: IpAddr,
    ) -> Result<room::Said, room::No> {
        let from = match &self.address_header {
            None => from,
            // A proxy that forgot it is a mistake to see at once, not one
            // address for everybody.
            Some(name) => request
                .headers()
                .get(name)
                .and_then(|v| v.to_str().ok()?.trim().parse().ok())
                .ok_or(room::No::Unreadable)?,
        };
        let body = Limited::new(request.into_body(), BODY).collect();
        let body = timeout(PATIENCE, body).await.ok().and_then(Result::ok);
        let body = body.ok_or(room::No::Unreadable)?.to_bytes();
        let ask = serde_json::from_slice(&body).map_err(|_| room::No::Unreadable)?;
        self.rooms.answer(path, ask, from).await
    }
}

async fn figures(on: TcpListener, server: Arc<Server>) {
    loop {
        let Ok((stream, _)) = on.accept().await else {
            tokio::time::sleep(Duration::from_millis(100)).await;
            continue;
        };
        let server = server.clone();
        tokio::spawn(async move {
            let answer = service_fn(|_| {
                let text = server.rooms.figures() + &server.relay.figures();
                async { Ok::<_, Infallible>(plain(200, "text/plain; version=0.0.4", text)) }
            });
            let _ = http1::Builder::new()
                .timer(TokioTimer::new())
                .header_read_timeout(PATIENCE)
                .serve_connection(TokioIo::new(stream), answer)
                .await;
        });
    }
}
