//! The daedalus iOS app as a LIGHT NODE of a box, in the app's process.
//!
//! The device is a node like any machine that runs the agent — its own
//! ed25519 key, the same pinned TLS link to the controller — reached the
//! way a logged-in Mac reaches it: through its own userspace WireGuard
//! tunnel, an ordinary wg-easy client whose AllowedIPs is the box's LAN
//! address alone. No Network Extension, no VPN profile, no route. What
//! makes it light (agent/core/src/link/wire.rs `NodeKind`): it reports its
//! telemetry and nothing else, takes no policy and no command, and is on
//! the link only while the app is in the foreground, plus the moments iOS
//! wakes it in the background to send one sample.
//!
//! ```text
//! the app ─ daedalus_report ─▶ link (TLS, pinned) ──────────┐
//! URLSession ─ CONNECT ─▶ 127.0.0.1:<port>  proxy.rs        │ tunnel.connect(<port>)
//!                                                       Stream ─ smoltcp TCP ─ boringtun ─ UDP ─▶ wg-easy
//!                                    10.8.0.x ⇄ the box's LAN address: :7788 the link, :<proxy_port> the app's API
//! ```
//!
//! **Two paths, one tunnel.** The link carries the device's presence and
//! telemetry to the controller. The app's DATA — reading the box, acting on
//! it — is HTTPS to the control plane's API at the box's LAN address, which
//! `URLSession` reaches through the loopback CONNECT proxy (proxy.rs): the
//! proxy dials the tunnel's one target at the one configured port, whatever
//! host a CONNECT names, and the TLS inside proves who answers.
//!
//! **The apps of the home** (card 10.4) open in a web view of their own, through
//! a second proxy with a credential of its own. Whatever host its CONNECT
//! names, the connection goes to the home's front over the link's TLS
//! (`Light::visit`), and that front reads the request, knows the app by its
//! name and answers.
//!
//! **A home without a domain** has no tunnel and no HTTPS of its own. Its link
//! answers at its address on the home network, and everything goes over it: its
//! pages are one more app of its front, so both proxies lead there.
//!
//! **One copy of the protocol.** The key, the tunnel, the link's TLS, wire
//! and a light node's conversation are the shared crate's (agent/core),
//! which the agent builds from too; this crate is the config (config.rs),
//! the proxy, and the C ABI the app calls (ffi.rs,
//! include/daedalus_ios.h). So a build needs the repository, not this
//! directory alone.
//!
//! **Before pairing** the config has no `node`: the tunnel and the proxy
//! run alone, which is all a pairing needs. Rust callers — the tests, the
//! examples — use `Node` directly.

pub mod config;
pub mod ffi;
pub mod proxy;

use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::Value;

use daedalus_core::link::client::Light;
use daedalus_core::link::wire::ControllerId;
use daedalus_core::link::{LinkState, TunnelStatus};
use daedalus_core::net::Dialer;
use daedalus_core::tunnel::Tunnel;
use daedalus_core::util::Shutdown;

use config::Checked;
use proxy::Proxy;

/// How long a stopping link has to say goodbye (`Node::stop`).
const GOODBYE: Duration = Duration::from_millis(1500);

/// Everything one `daedalus_start` runs: the tunnel, the proxy, and — once
/// the device is paired — the link. Dropping it stops all three.
pub struct Node {
    /// None: straight to the home, on its network.
    tunnel: Option<Arc<Tunnel>>,
    proxy: Proxy,
    link: Option<Link>,
    /// The way to the home's apps, once paired.
    apps: Option<Proxy>,
}

struct Link {
    light: Arc<Light>,
    stop: Shutdown,
    thread: Option<std::thread::JoinHandle<()>>,
}

/// The proxy as the app is told it: where, and the credential of this
/// start.
#[derive(Serialize)]
pub struct ProxyInfo {
    pub port: u16,
    pub username: String,
    pub password: String,
}

impl From<&Proxy> for ProxyInfo {
    fn from(p: &Proxy) -> Self {
        Self {
            port: p.port(),
            username: p.username().to_string(),
            password: p.password().to_string(),
        }
    }
}

/// `http://photos.localhost` has no port in it, and that is this one.
const APPS_PORT: u16 = 80;

/// To the home's front, whichever app is asked for.
struct Apps(Arc<Light>);
impl proxy::Dial for Apps {
    fn dial(&self, _: u16, within: Duration) -> Result<Box<dyn proxy::Remote>, String> {
        let until = Instant::now() + within;
        loop {
            // The page asks as soon as the app is there, the link a moment later.
            let connecting = self.0.status().state == Some(LinkState::Connecting);
            match self.0.visit() {
                Err(_) if connecting && Instant::now() < until => {
                    std::thread::sleep(Duration::from_millis(50));
                }
                came => return Ok(Box::new(came?)),
            }
        }
    }
}

/// `daedalus_status`.
#[derive(Serialize)]
pub struct Status {
    /// Started, and the proxy still listening (iOS takes a suspended app's
    /// sockets: false then, and the app starts again).
    pub running: bool,
    pub tunnel: Option<TunnelStatus>,
    pub link: LinkView,
    /// Connections through the proxy to the box right now.
    pub connections: usize,
}

/// The link as the app shows it.
#[derive(Serialize)]
pub struct LinkView {
    /// `off` (not started, or no `node` in the config), `connecting`,
    /// `pending` (waiting for an admin's approval), `approved`, `revoked`,
    /// `refused` (the controller speaks another protocol), `key-changed`
    /// (it proved another key than the pin).
    pub state: String,
    /// Whether a connection to the controller is open now.
    pub connected: bool,
    pub controller: Option<ControllerView>,
    /// The fingerprint of the controller key trusted now. It is the
    /// config's until the controller rotates its key (a statement the
    /// trusted key signed): the app keeps what it reads here and passes it
    /// as `controller.pin` from then on. Null while off.
    pub pin: Option<String>,
    pub error: Option<String>,
}

#[derive(Serialize)]
pub struct ControllerView {
    pub version: String,
    pub hostname: String,
}

impl From<ControllerId> for ControllerView {
    fn from(c: ControllerId) -> Self {
        Self {
            version: c.version,
            hostname: c.hostname,
        }
    }
}

impl LinkView {
    fn off() -> Self {
        Self {
            state: "off".into(),
            connected: false,
            controller: None,
            pin: None,
            error: None,
        }
    }
}

impl Status {
    /// Nothing started.
    pub fn stopped() -> Self {
        Self {
            running: false,
            tunnel: None,
            link: LinkView::off(),
            connections: 0,
        }
    }
}

impl Node {
    /// Bring it up: the tunnel (nothing is sent until the first dial), the
    /// proxy on a loopback port of the system's choosing, and the link's
    /// thread when the config names a node.
    pub fn start(config: Checked) -> Result<Self, String> {
        let tunnel = config
            .settings
            .map(Tunnel::start)
            .transpose()
            .map_err(|e| format!("the tunnel could not start: {e}"))?;
        let dialer = tunnel.clone().map_or(Dialer::Direct, Dialer::Tunnel);
        let link = config.node.map(|node| Link::start(node, dialer));
        let link = link.transpose()?;
        let proxy = match (&tunnel, &link) {
            (Some(tunnel), _) => Proxy::start(tunnel.clone(), config.proxy_port),
            (None, Some(link)) => {
                Proxy::start(Arc::new(Apps(Arc::clone(&link.light))), config.proxy_port)
            }
            (None, None) => return Err("neither a tunnel nor a home to reach".into()),
        }
        .map_err(|e| format!("the proxy could not listen on the loopback: {e}"))?;
        let apps = link
            .as_ref()
            .map(|link| Proxy::start(Arc::new(Apps(Arc::clone(&link.light))), APPS_PORT))
            .transpose()
            .map_err(|e| format!("the way to the apps could not listen on the loopback: {e}"))?;
        Ok(Self {
            tunnel,
            proxy,
            link,
            apps,
        })
    }

    pub fn proxy(&self) -> ProxyInfo {
        (&self.proxy).into()
    }

    /// The proxy for the web view an app opens in; none before pairing.
    pub fn apps(&self) -> Option<ProxyInfo> {
        self.apps.as_ref().map(Into::into)
    }

    /// A telemetry sample for the controller (the shared crate's
    /// `Light::report`): sent now if the link is up and approved, else when
    /// it is, and again every minute until the next.
    pub fn report(&self, telemetry: &Value) -> Result<(), String> {
        match &self.link {
            Some(l) => l.light.report(telemetry),
            None => {
                Err("this start has no node (the device is not paired): nothing reports".into())
            }
        }
    }

    /// The link, for a call that waits on it outside any lock (ffi.rs
    /// `daedalus_leave`).
    pub fn link_handle(&self) -> Option<Arc<Light>> {
        self.link.as_ref().map(|l| Arc::clone(&l.light))
    }

    pub fn status(&self) -> Status {
        let link = self.link.as_ref().map_or_else(LinkView::off, Link::view);
        Status {
            running: self.proxy.running() && self.apps.as_ref().is_none_or(Proxy::running),
            tunnel: self.tunnel.as_ref().map(|t| t.status()),
            link,
            connections: self.proxy.connections(),
        }
    }

    /// Stop all of it and wait for every thread. The link goes first and
    /// has `GOODBYE` to close its connection while the tunnel still carries
    /// it, so the controller sees the device leave at once rather than fall
    /// silent; then the tunnel, which fails whatever dial is under way —
    /// the link's or the proxy's — and then the proxy. Idempotent.
    pub fn stop(&mut self) {
        if let Some(l) = &self.link {
            l.stop.stop();
            let until = Instant::now() + GOODBYE;
            while l.thread.as_ref().is_some_and(|t| !t.is_finished()) && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        if let Some(tunnel) = &self.tunnel {
            tunnel.stop();
        }
        if let Some(t) = self.link.as_mut().and_then(|l| l.thread.take()) {
            let _ = t.join();
        }
        self.proxy.stop();
        if let Some(apps) = &self.apps {
            apps.stop();
        }
    }
}

impl Drop for Node {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Link {
    fn start(node: config::CheckedNode, dialer: Dialer) -> Result<Self, String> {
        let light = Light::new(&node.identity, dialer, node.address, node.pin, node.hello)
            .map_err(|e| format!("the link: {e:#}"))?;
        let stop = Shutdown::new();
        let thread = {
            let (light, stop) = (Arc::clone(&light), stop.clone());
            std::thread::Builder::new()
                .name("link".into())
                .spawn(move || light.run(&stop))
                .map_err(|e| format!("the link's thread: {e}"))?
        };
        Ok(Self {
            light,
            stop,
            thread: Some(thread),
        })
    }

    fn view(&self) -> LinkView {
        let s = self.light.status();
        LinkView {
            state: s.state.map_or_else(|| "off".into(), |s| s.to_string()),
            connected: s.connected,
            controller: s.controller.map(Into::into),
            pin: Some(s.pin),
            error: s.error,
        }
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        self.stop.stop();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
