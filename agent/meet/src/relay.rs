//! iroh's own relay, behind the homes' passes: it carries packets between two
//! computers of a home that no direct path joins, sealed end to end, and
//! keeps nothing. It learns who talks to whom, when and how much.

use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;
use std::num::NonZeroU32;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use daedalus_core::meeting::pass::{For, Pass};
use hyper::{body::Incoming, service::Service, Method, Request, Response};
use iroh_base::{EndpointId, RelayUrl};
use iroh_relay::{
    http::ProtocolVersion,
    server::{
        http_server::{BytesBody, RelayServiceWithNotify},
        reloading_resolver, Access, AccessControl, ClientRateLimit, ClientRequest, ConnectionId,
        Metrics, QuicConfig, RelayService, RelayUrls, Server, ServerConfig,
        DEFAULT_CERT_RELOAD_INTERVAL,
    },
};

use crate::homes::Homes;

/// Lines of one home at once.
const OF_A_HOME: usize = 64;
/// How long a pass that ended is good for: time to ask the home for a new
/// one, over the line this lets it make.
const KNOCK: i64 = 60;
/// Lines of one home at once whose pass had ended. They have places of their
/// own, so they never take one from the others.
const KNOCKING: usize = 8;
/// And of one computer, so that one that was removed does not take them all.
const KNOCKING_ALONE: usize = 2;

struct Held {
    home: [u8; 32],
    line: EndpointId,
    until: i64,
    knocks: bool,
}

#[derive(Debug)]
struct Door {
    name: String,
    homes: Arc<Homes>,
    held: Mutex<HashMap<ConnectionId, Held>>,
}
impl std::fmt::Debug for Held {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a line")
    }
}

fn now() -> i64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.map_or(0, |d| d.as_secs() as i64)
}

impl Door {
    fn held(&self) -> std::sync::MutexGuard<'_, HashMap<ConnectionId, Held>> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// iroh has proved the caller holds the key of this address; the pass
    /// must be for that address, from a home served here.
    fn admit(&self, request: &ClientRequest) -> Result<(), &'static str> {
        let line = request.endpoint_id();
        let now = now();
        let pass = Pass::open_ended(&request.auth_token().unwrap_or_default(), &self.name, now)
            .ok()
            .filter(|p| p.used_for == For::Line(line.to_string()))
            .filter(|p| self.homes.serves(&p.home.0))
            .ok_or("no pass from a home served here")?;
        let mut held = self.held();
        let home = pass.home.0;
        let knocks = pass.ended(now);
        let most = if knocks { KNOCKING } else { OF_A_HOME };
        let same = |h: &&Held| h.home == home && h.knocks == knocks;
        let alone = held.values().filter(|h| h.knocks && h.line == line).count();
        if held.values().filter(same).count() >= most || (knocks && alone >= KNOCKING_ALONE) {
            return Err("this home has too many lines");
        }
        let one = Held {
            home,
            line,
            until: if knocks { now + KNOCK } else { pass.until },
            knocks,
        };
        held.insert(request.connection_id(), one);
        Ok(())
    }
}

impl AccessControl for Door {
    async fn on_connect(&self, request: &ClientRequest) -> Access {
        match self.admit(request) {
            Ok(()) => Access::Allow,
            Err(why) => Access::Deny {
                reason: Some(why.into()),
            },
        }
    }
    fn on_disconnect(&self, _: EndpointId, connection: ConnectionId) {
        self.held().remove(&connection);
    }
}

pub struct Relay {
    service: RelayService,
    door: Arc<Door>,
    metrics: Arc<Metrics>,
}

impl Relay {
    pub fn new(url: &str, name: String, homes: Arc<Homes>, rate: u32) -> Result<Self> {
        let door = Arc::new(Door {
            name,
            homes,
            held: Mutex::default(),
        });
        let metrics = Arc::new(Metrics::default());
        let rate = NonZeroU32::new(rate).context("`line_bytes_per_second` is zero")?;
        let service = RelayService::builder()
            .access(door.clone())
            .metrics(metrics.clone())
            .client_rx_ratelimit(ClientRateLimit::new(rate))
            .relay_urls(RelayUrls::new([url.parse::<RelayUrl>()?])?)
            // Before it, another relay could use a caller's signature here.
            .min_protocol_version(ProtocolVersion::V3)
            .build()?;
        Ok(Self {
            service,
            door,
            metrics,
        })
    }

    /// The relay's own paths, or nothing.
    pub async fn answer(&self, request: Request<Incoming>) -> Option<Response<BytesBody>> {
        match (request.method(), request.uri().path()) {
            (&Method::GET, "/relay") => RelayServiceWithNotify::with_timeout(
                self.service.clone(),
                Arc::default(),
                Duration::from_secs(10),
            )
            .call(request)
            .await
            .ok(),
            // How a computer times its relays.
            (&Method::GET, "/ping") => Some(crate::plain(200, "text/plain", "")),
            // How it learns that a hotel's sign-in page is in the way: the
            // question's own word comes back.
            (&Method::GET, "/generate_204") => {
                let asked = request.headers().get("X-Iroh-Challenge");
                let asked = asked.and_then(|v| v.to_str().ok()).filter(|v| {
                    let ours = |b: u8| b.is_ascii_alphanumeric() || b".-_".contains(&b);
                    v.len() < 64 && v.bytes().all(ours)
                });
                let mut response = crate::plain(204, "text/plain", "");
                if let Some(value) = asked.and_then(|v| format!("response {v}").parse().ok()) {
                    response.headers_mut().insert("X-Iroh-Response", value);
                }
                Some(response)
            }
            _ => None,
        }
    }

    /// Ends the lines whose pass has ended; a computer with a newer one calls
    /// again by itself.
    pub fn sweep(&self) {
        let now = now();
        let over: Vec<_> = self
            .door
            .held()
            .iter()
            .filter(|(_, h)| h.until <= now)
            .map(|(c, h)| (h.line, *c))
            .collect();
        for (line, connection) in over {
            self.service.clients().disconnect(line, Some(connection));
            // One that broke while it opened: the relay tells nobody.
            self.door.held().remove(&connection);
        }
    }

    pub fn figures(&self) -> String {
        let (lines, homes) = {
            let held = self.door.held();
            let homes: HashSet<_> = held.values().map(|h| h.home).collect();
            (held.len(), homes.len())
        };
        format!(
            "# TYPE meet_relay_lines gauge\nmeet_relay_lines {lines}\n\
             # TYPE meet_relay_homes gauge\nmeet_relay_homes {homes}\n\
             # TYPE meet_relay_received_bytes_total counter\nmeet_relay_received_bytes_total {}\n\
             # TYPE meet_relay_sent_bytes_total counter\nmeet_relay_sent_bytes_total {}\n",
            self.metrics.bytes_recv.get(),
            self.metrics.bytes_sent.get(),
        )
    }
}

pub async fn certificate(cert: &Path, key: &Path) -> Result<rustls::ServerConfig> {
    let provider = iroh_relay::tls::default_provider();
    let resolver = reloading_resolver(
        &provider,
        cert.into(),
        key.into(),
        DEFAULT_CERT_RELOAD_INTERVAL,
    )
    .await
    .map_err(|e| anyhow::anyhow!("the certificate: {e:#}"))?;
    Ok(rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()?
        .with_no_client_auth()
        .with_cert_resolver(resolver))
}

/// Answers "from where do you see me?" over UDP, which is how a computer
/// learns its address outside its router. Open to all, like any such server.
pub async fn address_question(at: SocketAddr, tls: rustls::ServerConfig) -> Result<Server> {
    let mut quic = QuicConfig::new(at);
    quic.server_config = Some(tls);
    let mut config = ServerConfig::default();
    config.quic = Some(quic);
    Ok(Server::spawn(config).await?)
}
