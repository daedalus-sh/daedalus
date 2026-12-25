//! The machine's side of the link: finding the controller, deciding whether
//! to trust it, and keeping one connection to it — the hello, the pushes,
//! the box's word back.
//!
//! **Where to.** config.toml's `settings_address`; else the SRV record
//! `_home-settings._tcp` under the search domains (discover.rs),
//! asked again every `REDISCOVER`. With neither the machine reaches nobody
//! and asks again every `IDLE_RETRY`.
//!
//! **Whom to trust** (`Target::pin`): config.toml's `settings_key`, set
//! by `install --key` or `pair` (pair.rs), and nothing else — no key is
//! trusted on first use (trust T1). Without a pin the machine is
//! **unpaired**: it resolves nothing and dials nobody, and the status page
//! and the tray say `unpaired` until it is paired, which the service hands
//! this loop at once (shared/link.rs `LinkHub::set_keys`) — a pairing, or any change
//! of the two keys, ends the connection in hand and starts over under them.
//! A connection whose key is not the pinned one is refused: the page and
//! the tray say "controller key changed", with the key that came
//! (unproven: the pin check runs before the handshake signature) and the
//! one expected, and nothing is re-pinned — a new `pair --key` is the
//! operator's, if the controller really did get a new key outside a
//! rotation.
//!
//! **Rotation** (rotation.rs). A controller handing its trust to a new key
//! sends, over a connection the pinned key's handshake just proved, a
//! `rotate` request: the new key and the pinned key's signature over it
//! (identity.rs `verify_rotation`). The machine checks it against THAT key
//! — never against anything the request carries — rewrites config.toml's
//! `settings_key`, then acknowledges and reconnects, asking for the new
//! key by name (tls.rs `server_name_for`). A statement that does not verify
//! is refused and nothing moves; only the holder of the pinned key can make
//! one, so an impostor, which cannot finish the handshake, cannot either.
//! A machine that holds the home's list follows its words alone (who.rs).
//!
//! **The connection.** `hello` first (wire.rs): who the machine is. The
//! answer says where it stands. PENDING: the machine sends heartbeats only
//! and waits, showing the six digits the box's page shows for it
//! (`pairing_code`). The box ends that connection when it decides, and the
//! next one says what was decided. APPROVED: the policy
//! applies (the awake hold, Claude, providers: wire.rs `Policy`), commands
//! are taken and acknowledged at once, and the machine pushes:
//!
//! - `status` — the status page's document without its telemetry — when it
//!   changes (uptimes and report clocks aside) and every `PUSH_EVERY`; the
//!   OS's power requests in it are read every `PUSH_EVERY`;
//! - `telemetry`, the whole document at the machine's level, when a sample
//!   carries newly read static or slow facts or OS updates, and otherwise
//!   every `PUSH_EVERY` — not every 15-second sample;
//! - `claude`, the session's full report, when it changes (its clock
//!   aside) and every `PUSH_EVERY`;
//! - `providers`, what the machine's model servers answered on loopback
//!   (providers/), when it changes (its clocks aside) and every
//!   `PUSH_EVERY`;
//! - `claude_roster`, the session's roster of Claude sessions
//!   (claude/roster/), when it changes (its clock and ticking costs
//!   aside) and every `PUSH_EVERY`.
//!
//! and takes the controller's `claude_session` requests — one verb on one
//! session, checked, handed to the session, acknowledged at once; the
//! outcome rides the next roster (`actions`).
//!
//! It asks, too: the settings its user changed from the menu bar or santree
//! go up as one `policy_request` of absolute values (settings.rs), and the
//! answer is only an acknowledgement — the box's next `policy` is what
//! changes anything.
//!
//! REVOKED: the machine says so and leaves; it tries again at the slowest
//! step, in case the box changes its mind.
//!
//! **The direct line** (node/line.rs) comes first where the home has one:
//! the same conversation, under the same keys, as a talk over it. Otherwise
//! the link goes to the address, and moves over once the line is up.

use crate::util::Shutdown;
use std::path::Path;
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::core::allow::Entry;
use crate::core::config::Config;
use crate::core::shared::Shared;
use crate::core::state::now_rfc3339;
use crate::identity::{digest, format_fingerprint, parse_fingerprint, Identity};
use crate::ipc::rpc::{ApiError, ErrorCode, Request, Response};
use crate::link::asked::Asked;
use crate::link::tls::{self, Recv, Tls};
use crate::link::wire::{
    self, name, Accepted, ClaudeSessionParams, Command, CommandParams, Hello, HelloFacts, Incoming,
    NodeState, Policy, StateEvent, Welcome, PROTO,
};
use crate::link::{FoundVia, LinkState, Way};
use crate::link::{BACKOFF_MAX, BACKOFF_MIN, DEAD_AFTER, HEARTBEAT};
use crate::net::Sock;
use crate::node::inventory::{self, Inventory};
use daedalus_core::net::line::Held;

/// The slowest a push waits when nothing changed.
pub const PUSH_EVERY: Duration = Duration::from_secs(60);
/// How often the pushes are looked at.
const PUSH_CHECK: Duration = Duration::from_secs(2);
/// The id of `leave`, the one fixed request a machine sends after `hello`
/// (1); a settings request takes its own from `settings::FIRST_REQUEST` on.
const LEAVE_ID: u64 = 2;
/// The `tunnel` request's, one at a time (enroll.rs).
#[cfg(any(target_os = "macos", target_os = "linux"))]
const TUNNEL_ID: u64 = 3;
/// The `meeting` request's, one at a time (ipc/local, `code`).
const MEETING_ID: u64 = 4;
/// The `line` request's, one at a time (node/line.rs).
const LINE_ID: u64 = 5;
/// The `who` request's, one at a time (node/who.rs).
const WHO_ID: u64 = 6;
/// Why a link the way of before ends when the line is up: it goes on over
/// the line at once.
const MOVED: &str = "going on over the direct line";
/// What `connect_once` says where only the line could reach the home.
const NO_ADDRESS: &str = "your home has no address on this network, and its line does not answer";
/// How long a DNS-found address is used before the record is asked again.
const REDISCOVER: Duration = Duration::from_secs(10 * 60);
/// How long the loop waits when there is no controller to try.
const IDLE_RETRY: Duration = Duration::from_secs(60);

/// Where the next attempt goes, and the key it accepts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    /// Empty where nothing names one: the line alone may reach the home.
    pub address: String,
    pub found_via: FoundVia,
    /// The SHA-256 of the key to accept: config.toml's `settings_key`.
    pub pin: [u8; 32],
}

/// Why a machine without a pin has no target (module doc); the loop never
/// asks, it shows `unpaired` instead.
pub const NO_PIN: &str = "no settings_key in config.toml: this computer is unpaired and trusts \
     no home until it is paired (`daedalus-agent pair --key <fingerprint>`)";

/// The pure half of choosing a target (module doc). The pin is config.toml's
/// and nothing else: without one, or with one that does not parse, there is
/// no target and the error says why. `dns` is asked only when config.toml
/// names no address.
pub fn resolve_target(
    config_address: Option<&str>,
    config_pin: Option<&str>,
    dns: impl FnOnce() -> Option<(String, String)>,
) -> Result<Option<Target>, String> {
    let pin = match config_pin.map(str::trim).filter(|p| !p.is_empty()) {
        Some(p) => parse_fingerprint(p).map_err(|e| format!("settings_key in config.toml: {e}"))?,
        None => return Err(NO_PIN.into()),
    };
    let (address, found_via) = match config_address.map(str::trim).filter(|a| !a.is_empty()) {
        Some(a) => (a.to_string(), FoundVia::Config),
        None => match dns() {
            Some((a, suffix)) => {
                tracing::debug!(address = %a, suffix, "link: the controller found by DNS");
                (a, FoundVia::Dns)
            }
            None => return Ok(None),
        },
    };
    if !crate::core::config::valid_host_port(&address) {
        return Err(format!("your home's address {address:?} is not host:port"));
    }
    Ok(Some(Target {
        address,
        found_via,
        pin,
    }))
}

pub use daedalus_core::link::client::{take_rotate, Ended};

/// What the machine is, for `hello`.
pub fn hello_of(cfg: &Config, id: &Identity, facts: &crate::core::facts::Facts) -> Hello {
    let adapter = crate::net::primary();
    Hello {
        proto: PROTO,
        node_id: id.node_id(),
        agent_version: crate::VERSION.into(),
        os: facts.os.clone(),
        arch: facts.arch.clone(),
        hostname: crate::core::facts::hostname(),
        mac: adapter.mac,
        lan_ip: adapter.ipv4,
        facts: HelloFacts {
            os_name: facts.os_name.clone(),
            os_version: facts.os_version.clone(),
            cpu: facts.cpu.clone(),
            memory_bytes: facts.memory_bytes,
            model: None,
        },
        capabilities: crate::api::capabilities(cfg, crate::api::Serves::default()),
        telemetry: cfg.telemetry,
        kind: None,
    }
}

/// `hello` as this machine lets it be: without `state` (core/allow.rs) it is
/// what joining needs, and no more.
fn told(mut h: Hello, shared: &Shared) -> Hello {
    if !shared.settings.allow().permits(Entry::State) {
        h.facts.cpu.clear();
        h.facts.memory_bytes = None;
        h.telemetry = crate::core::config::TelemetryLevel::Off;
        h.capabilities.retain(|c| {
            use crate::api::wire::Capability as C;
            !matches!(c, C::TelemetryFull | C::TelemetryMinimal)
        });
    }
    h
}

/// The service's link thread (module doc).
pub fn run_loop(
    cfg: Config,
    id: Identity,
    facts: crate::core::facts::Facts,
    shared: Arc<Shared>,
    stop: Shutdown,
) {
    run_loop_at(
        cfg,
        id,
        facts,
        shared,
        stop,
        &crate::core::paths::config_path(),
    )
}

/// Wait `total`, cut short by a stop (true) or by the link's keys moving
/// past `seen` (shared/link.rs `LinkHub::set_keys`); other nudges are slept through.
fn wait_keys(stop: &Shutdown, shared: &Shared, seen: u64, total: Duration) -> bool {
    let until = Instant::now() + total;
    loop {
        let nudges = stop.nudges();
        if shared.link.keys().1 != seen {
            return false;
        }
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return stop.is_stopped();
        }
        if stop.wait_nudged(nudges, left) {
            return true;
        }
    }
}

/// `run_loop` on the config.toml at `config_path`, where a rotation
/// re-pins; the keys it follows are the service's (`LinkHub::keys`), set
/// here from `cfg` and moved by a pairing or a new tunnel.
pub fn run_loop_at(
    cfg: Config,
    id: Identity,
    facts: crate::core::facts::Facts,
    shared: Arc<Shared>,
    stop: Shutdown,
    config_path: &Path,
) {
    shared.link.set_keys(crate::link::LinkKeys::of(&cfg));
    // The TLS side, once: the key's DER is made and loaded one time.
    let client = match tls::Client::new(&id) {
        Ok(c) => c,
        Err(e) => {
            tracing::error!(
                error = format!("{e:#}"),
                "link: no TLS client; no controller will be reached"
            );
            return;
        }
    };
    let mut dns_found: Option<((String, String), Instant)> = None;
    let mut backoff = BACKOFF_MIN;
    let mut last_keys = u64::MAX;
    // The pin the loop last ran under, to tell a pairing with another box
    // (the santree grant goes) from a rotation (it stays).
    let mut last_pin: Option<Option<String>> = None;
    shared.link.set_status(|l| {
        l.fingerprint = id.fingerprint();
        l.jobs = crate::node::jobs::load(config_path);
    });
    let _line = LineUp::start(&shared, &id, config_path, &stop);
    loop {
        if stop.is_stopped() {
            return;
        }
        let (keys, keys_at) = shared.link.keys();
        // What this machine holds of who belongs and the key it trusts are two
        // files: whichever was written last, the words lead on (node/who.rs).
        let pinned = keys.pin.as_deref().and_then(|p| parse_fingerprint(p).ok());
        if let Some(new) = pinned.and_then(|pin| shared.link.who.settle(&pin)) {
            if let Err(e) = follow(&shared, config_path, &new) {
                tracing::error!(error = %e, "link: the home's key of today was not kept");
            }
            let pin = Some(crate::identity::fingerprint(&new));
            last_pin = Some(pin.clone());
            let address = keys.address.clone();
            shared.link.set_keys(crate::link::LinkKeys { pin, address });
            continue;
        }
        if keys_at != last_keys {
            // Paired, or pointed elsewhere: start afresh.
            last_keys = keys_at;
            dns_found = None;
            backoff = BACKOFF_MIN;
            if last_pin.as_ref().is_some_and(|p| *p != keys.pin) {
                drop_santree(&shared);
                forget_jobs(&shared, config_path);
                shared.link.line.forget();
                if pinned.is_none() {
                    shared.link.who.forget();
                }
            }
            last_pin = Some(keys.pin.clone());
        }
        if !keys.paired() {
            // Unpaired: no address is resolved and nothing is dialled
            // until a pin arrives (module doc).
            shared.link.set_status(|l| {
                l.address = keys.address.clone();
                l.found_via = keys.address.as_ref().map(|_| FoundVia::Config);
                l.state = Some(LinkState::Unpaired);
                l.connected = false;
                l.since = None;
                l.controller_fingerprint = None;
                l.error = None;
            });
            if wait_keys(&stop, &shared, keys_at, IDLE_RETRY) {
                return;
            }
            continue;
        }
        let target = resolve_target(keys.address.as_deref(), keys.pin.as_deref(), || {
            // A machine with a tunnel config reaches the box at its tunnel
            // address, which config.toml names; DNS is never asked for one.
            if shared.link.dialer().tunnelled() {
                return None;
            }
            if let Some((f, at)) = &dns_found {
                if at.elapsed() < REDISCOVER {
                    return Some(f.clone());
                }
            }
            let found = crate::discover::find_controller(&cfg, &crate::net::primary());
            dns_found = found.clone().map(|f| (f, Instant::now()));
            found
        });
        // Away from home nothing names its address, and the line needs none.
        let by_line = || {
            let pin = pinned.filter(|pin| shared.link.line.knows(pin))?;
            Some(Target {
                address: String::new(),
                found_via: FoundVia::Dns,
                pin,
            })
        };
        let target = match target.map(|t| t.or_else(by_line)) {
            Ok(Some(t)) => t,
            Ok(None) => {
                shared.link.set_status(|l| {
                    l.address = None;
                    l.found_via = None;
                    l.state = None;
                    l.connected = false;
                    l.error = None;
                });
                if wait_keys(&stop, &shared, keys_at, IDLE_RETRY) {
                    return;
                }
                continue;
            }
            Err(e) => {
                tracing::warn!(error = %e, "link: no controller to try");
                shared.link.set_status(|l| {
                    l.state = Some(LinkState::Refused);
                    l.connected = false;
                    l.error = Some(e);
                });
                if wait_keys(&stop, &shared, keys_at, IDLE_RETRY) {
                    return;
                }
                continue;
            }
        };
        shared.link.set_status(|l| {
            let named = !target.address.is_empty();
            l.address = named.then(|| target.address.clone());
            l.found_via = named.then_some(target.found_via);
            l.controller_fingerprint = Some(format_fingerprint(&target.pin));
            l.state = Some(LinkState::Connecting);
        });
        let hello = told(hello_of(&cfg, &id, &facts), &shared);
        let ended = connect_once(
            &target,
            &client,
            hello,
            &shared,
            &stop,
            config_path,
            &Cadence::default(),
        );
        let wait = match &ended {
            Ended::Stopped => return,
            Ended::Rotated { from, new } => {
                let fp = format_fingerprint(new);
                tracing::warn!(
                    fingerprint = %fp,
                    "link: re-pinned to the controller's new key (a signed rotation); connecting under it"
                );
                // config.toml was rewritten; the keys held follow it.
                // The same box under its new key: the santree grant stays.
                last_pin = Some(Some(fp.clone()));
                shared.link.set_keys(crate::link::LinkKeys {
                    pin: Some(fp.clone()),
                    address: keys.address.clone(),
                });
                backoff = BACKOFF_MIN;
                shared.link.set_status(|l| {
                    l.connected = false;
                    l.since = None;
                    l.error = None;
                    l.rotated = Some(format!(
                        "re-pinned from {} to {fp} at {} (your home's signed rotation)",
                        format_fingerprint(from),
                        now_rfc3339()
                    ));
                });
                Duration::ZERO
            }
            Ended::Dropped(why) if why == MOVED => {
                tracing::info!(why, "link: the direct line is up");
                backoff = BACKOFF_MIN;
                Duration::ZERO
            }
            Ended::Dropped(why) => {
                tracing::info!(why, "link: the connection to the controller ended");
                // It was up: the machine is quick to come back.
                backoff = BACKOFF_MIN;
                shared.link.set_status(|l| {
                    l.connected = false;
                    l.since = None;
                    l.error = Some(why.clone());
                });
                BACKOFF_MIN
            }
            Ended::Failed(why) => {
                tracing::info!(address = %target.address, why, "link: controller not reached");
                shared.link.set_status(|l| {
                    l.connected = false;
                    l.state = Some(LinkState::Connecting);
                    l.error = Some(why.clone());
                });
                // An address found by DNS may have moved.
                if target.found_via == FoundVia::Dns {
                    dns_found = None;
                }
                let w = backoff;
                backoff = (backoff * 2).min(BACKOFF_MAX);
                w
            }
            Ended::KeyChanged {
                presented_unproven,
                pinned,
            } => {
                let e = format!(
                    "home key changed: {} presented {} (unproven), but this computer trusts {} (config.toml); \
                     refusing it. If your home really has a new key, pin it (`daedalus-agent pair --key`)",
                    target.address,
                    format_fingerprint(&digest(presented_unproven)),
                    format_fingerprint(pinned),
                );
                tracing::error!("{e}");
                shared.link.set_status(|l| {
                    l.connected = false;
                    l.state = Some(LinkState::KeyChanged);
                    l.error = Some(e);
                });
                BACKOFF_MAX
            }
            Ended::Revoked => {
                tracing::warn!("link: the box revoked this machine");
                drop_santree(&shared);
                forget_jobs(&shared, config_path);
                shared.link.line.forget();
                shared.link.who.forget();
                // What was allowed was allowed to a server that no longer
                // has this machine (node/permit.rs).
                crate::node::permit::forget(&shared, config_path);
                // The app deletes its tunnel's wg-easy client with the
                // revocation: the pairing is over, and the machine says so
                // (enroll.rs).
                #[cfg(any(target_os = "macos", target_os = "linux"))]
                if shared.link.dialer().tunnelled() {
                    if let Err(e) = crate::node::enroll::forget_box(
                        &shared,
                        &crate::node::enroll::Files::here(),
                        "your home revoked this computer",
                    ) {
                        tracing::error!(
                            error = format!("{e:#}"),
                            "link: the revoked pairing was not forgotten whole"
                        );
                    }
                }
                shared.link.set_status(|l| {
                    l.connected = false;
                    l.since = None;
                    l.state = Some(LinkState::Revoked);
                    l.error = None;
                });
                BACKOFF_MAX
            }
            Ended::Version(e) => {
                tracing::warn!(error = %e, "link: the controller speaks another protocol");
                shared.link.set_status(|l| {
                    l.connected = false;
                    l.state = Some(LinkState::Refused);
                    l.error = Some(e.clone());
                });
                BACKOFF_MAX
            }
        };
        if wait_keys(&stop, &shared, keys_at, wait) {
            return;
        }
    }
}

/// This computer's end of the line, while the link's loop runs: a call in
/// the background whenever the link goes another way.
struct LineUp<'a> {
    shared: &'a Shared,
    stop: Shutdown,
    calls: Option<std::thread::JoinHandle<()>>,
}

impl<'a> LineUp<'a> {
    fn start(shared: &'a Arc<Shared>, id: &Identity, config: &Path, stop: &Shutdown) -> Self {
        let dir = config.parent().unwrap_or(Path::new("."));
        shared.link.line.open(dir.to_path_buf(), id.clone());
        shared.link.who.open(dir);
        let (calling, ends) = (Arc::clone(shared), stop.clone());
        let calls = std::thread::Builder::new()
            .name("line".into())
            .spawn(move || {
                let link = &calling.link;
                link.line.keep_trying(&ends, || {
                    let other_way = link.status().is_some_and(|l| l.way == Some(Way::Address));
                    let pin = link.keys().0.pin.filter(|_| other_way && link.linked())?;
                    parse_fingerprint(&pin).ok()
                });
            });
        if let Err(e) = &calls {
            tracing::warn!(error = %e, "line: no thread to call the home");
        }
        Self {
            shared,
            stop: stop.clone(),
            calls: calls.ok(),
        }
    }
}

impl Drop for LineUp<'_> {
    fn drop(&mut self) {
        // The loop returns on a stop alone, or without a TLS client.
        self.stop.stop();
        if let Some(calls) = self.calls.take() {
            let _ = calls.join();
        }
        self.shared.link.line.close();
    }
}

/// The way to the home: its line where that is up or answers, else its
/// address, direct or through this machine's tunnel alone (net.rs); then
/// both keys proved, hello and its answer.
fn reach(
    target: &Target,
    client: &tls::Client,
    hello: &Hello,
    shared: &Shared,
    config: &Path,
) -> Result<(daedalus_core::link::client::Opened, Option<Held>), Ended> {
    use daedalus_core::link::client::{open, open_on};
    let line = &shared.link.line;
    let talk = line.link(&target.pin);
    // Another key answers its line: the words say whether to follow it.
    if let Some((talk, key)) = line.other() {
        if let Some(ended) = led_on(Sock::Line(talk), client, target.pin, key, shared, config) {
            return Err(ended);
        }
    }
    if let Some(talk) = talk {
        let held = talk.held().clone();
        match open_on(Sock::Line(talk), client, target.pin, hello) {
            Ok(opened) => return Ok((opened, Some(held))),
            // The home's own word is the same whichever way it is asked.
            Err(ended @ (Ended::Revoked | Ended::Version(_))) => return Err(ended),
            Err(ended) => {
                tracing::info!(?ended, "line: the link did not come up over it");
                line.failed();
            }
        }
    }
    if target.address.is_empty() {
        return Err(Ended::Failed(NO_ADDRESS.into()));
    }
    let dialer = shared.link.dialer();
    match open(&dialer, client, &target.address, target.pin, hello) {
        Err(Ended::KeyChanged {
            presented_unproven,
            pinned,
        }) => {
            let sock = dialer.connect(&target.address, crate::link::HANDSHAKE_TIMEOUT);
            let led = sock.ok().and_then(|sock| {
                led_on(sock, client, target.pin, presented_unproven, shared, config)
            });
            Err(led.unwrap_or(Ended::KeyChanged {
                presented_unproven,
                pinned,
            }))
        }
        opened => opened.map(|opened| (opened, None)),
    }
}

/// Who answers has another `key` than the trusted one, and proves it here.
/// Its words are the only thing asked of it, and this machine's said: where
/// they lead from the trusted key to another, that one is trusted from now on.
fn led_on(
    sock: Sock,
    client: &tls::Client,
    pin: [u8; 32],
    key: [u8; 32],
    shared: &Shared,
    config: &Path,
) -> Option<Ended> {
    let who = &shared.link.who;
    let exchanged = client
        .connect(sock, digest(&key), crate::link::HANDSHAKE_TIMEOUT)
        .map_err(|e| anyhow::anyhow!("{e:?}"))
        .and_then(|mut tls| who.exchange(&pin, &mut tls));
    if let Err(e) = exchanged {
        tracing::info!(error = format!("{e:#}"), "link: no words from another key");
    }
    let new = who.moves(&pin)?;
    if let Err(e) = follow(shared, config, &new) {
        tracing::error!(error = %e, "link: the home's key of today was not kept");
    }
    Some(Ended::Rotated {
        from: pin,
        new: digest(&new),
    })
}

/// The home's key is `new` from now on: in config.toml, where the pin is
/// (module doc), and for its line.
fn follow(shared: &Shared, config: &Path, new: &[u8; 32]) -> Result<(), String> {
    shared.link.line.follow(new);
    let fp = format_fingerprint(&digest(new));
    crate::core::config::set_settings_key_at(config, &fp).map_err(|e| format!("{e:#}"))
}

/// How often a connection does what it does; `Default` is the module's
/// constants, the tests shorten them.
#[derive(Clone, Copy, Debug)]
pub struct Cadence {
    pub heartbeat: Duration,
    pub dead_after: Duration,
    pub push_every: Duration,
    pub push_check: Duration,
}

impl Default for Cadence {
    fn default() -> Self {
        Self {
            heartbeat: HEARTBEAT,
            dead_after: DEAD_AFTER,
            push_every: PUSH_EVERY,
            push_check: PUSH_CHECK,
        }
    }
}

/// One attempt: connect, prove both keys, hello, then the conversation
/// until it ends.
pub fn connect_once(
    target: &Target,
    client: &tls::Client,
    hello: Hello,
    shared: &Arc<Shared>,
    stop: &Shutdown,
    config: &Path,
    cadence: &Cadence,
) -> Ended {
    // The keys this attempt was made under: a pairing that moves them ends
    // it (module doc).
    let keys_at = shared.link.keys().1;
    let (opened, held) = match reach(target, client, &hello, shared, config) {
        Ok(o) => o,
        Err(e) => return e,
    };
    let way = |held: &Option<Held>| match held {
        Some(held) => crate::node::line::way(held),
        None => Some(Way::Address),
    };
    let code = opened.pairing_code(client.key());
    let daedalus_core::link::client::Opened {
        mut tls,
        welcome,
        controller_key,
    } = opened;
    // Every line from here on is counted for the window (traffic.rs); the
    // hello and its answer are not.
    tls.set_meter(shared.traffic.clone());
    shared.traffic.connected();
    let controller_fp = format_fingerprint(&digest(&controller_key));
    shared.link.set_status(|l| {
        l.fingerprint = client.fingerprint().to_string();
        l.controller_fingerprint = Some(controller_fp.clone());
    });
    tracing::info!(
        address = %target.address,
        state = welcome.state.as_str(),
        controller = %welcome.controller.hostname,
        "link: connected to the controller"
    );
    shared.link.set_status(|l| {
        l.connected = true;
        l.since = Some(now_rfc3339());
        l.state = Some(welcome.state.into());
        l.pairing_code = code;
        l.error = None;
        l.way = way(&held);
    });
    if !welcome.jobs.is_empty() && shared.link.status().is_none_or(|l| l.jobs != welcome.jobs) {
        crate::node::jobs::keep(config, &welcome.jobs);
        shared.link.set_status(|l| l.jobs = welcome.jobs.clone());
    }
    // The box this machine pins says where its pages are: what "Open
    // Daedalus" opens. Kept like the pin; https alone (`https_origin`).
    if let Some(app) = welcome.app_url.as_deref().and_then(https_origin) {
        let held = crate::core::config::load_at(config).ok();
        if held.is_some_and(|c| c.app_url.as_deref() != Some(&app)) {
            let cfg = Config {
                app_url: Some(app),
                ..Config::default()
            };
            if let Err(e) = crate::core::config::write_link_config_at(config, &cfg) {
                tracing::warn!(
                    error = format!("{e:#}"),
                    "link: the app's address was not kept"
                );
            }
        }
    }
    let repin = |new: &[u8; 32]| follow(shared, config, new);
    let ended = converse(
        &mut tls,
        welcome,
        shared,
        stop,
        cadence,
        shared.role.claude_update,
        (controller_key, &repin),
        keys_at,
        held.as_ref(),
    );
    if !matches!(ended, Ended::Stopped | Ended::Revoked) {
        tls.close();
    }
    shared.link.set_status(|l| {
        l.connected = false;
        l.since = None;
        l.pairing_code = None;
        l.way = None;
    });
    ended
}

/// `https://host[:port]` as the box says it, or None: what reaches a
/// browser is an https origin and nothing else.
fn https_origin(url: &str) -> Option<String> {
    let rest = url.strip_prefix("https://")?;
    let host = rest.split_once(':').map_or(rest, |(h, _)| h);
    let named = !host.is_empty()
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.');
    let whole = rest == host || crate::core::config::valid_host_port(rest);
    (named && whole && rest.len() <= 260).then(|| url.to_string())
}

/// What was pushed last, to push only what moved.
#[derive(Default)]
struct Pushed {
    checked: Option<Instant>,
    status: Option<(String, Instant)>,
    telemetry: Option<(u64, String, Instant)>,
    providers: Option<(String, Instant)>,
    runners: Option<(String, Instant)>,
    /// The report's generation and whether it was fresh
    /// (`ClaudeHub::report_generation`).
    claude: Option<((u64, bool), Instant)>,
    /// The roster's generation; None while there is none.
    roster: Option<(Option<u64>, Instant)>,
}

/// The status document without what moves by itself.
fn status_digest(v: &Value) -> String {
    let mut v = v.clone();
    if let Some(o) = v.as_object_mut() {
        for k in [
            "uptime_secs",
            "os_uptime_secs",
            "booted_at",
            "power_requests",
        ] {
            o.remove(k);
        }
        if let Some(t) = o.get_mut("tray").and_then(Value::as_object_mut) {
            t.remove("last_report");
        }
    }
    v.to_string()
}

impl Pushed {
    /// Push what is due; an error is the connection's.
    fn run(&mut self, tls: &mut Tls, shared: &Shared, cadence: &Cadence) -> std::io::Result<()> {
        if self
            .checked
            .is_some_and(|c| c.elapsed() < cadence.push_check)
        {
            return Ok(());
        }
        self.checked = Some(Instant::now());
        let due = |at: &Instant| at.elapsed() >= cadence.push_every;

        // Each document goes only while `allow` names what it tells of
        // (core/allow.rs). A change of the list starts the link over, and the
        // controller drops what the last connection said.
        let allow = shared.settings.allow();
        let status =
            serde_json::to_value(crate::core::status::for_box(shared, &allow)).unwrap_or_default();
        let d = status_digest(&status);
        if self
            .status
            .as_ref()
            .is_none_or(|(prev, at)| *prev != d || due(at))
        {
            tls.send(&wire::event(name::STATUS, &status))?;
            self.status = Some((d, Instant::now()));
        }

        if let Some((t, tier)) = shared
            .telemetry
            .with_tier()
            .filter(|_| allow.permits(Entry::State))
        {
            let moved = self
                .telemetry
                .as_ref()
                .is_none_or(|(prev_tier, prev_at, at)| {
                    *prev_tier != tier || (*prev_at != t.sampled_at && due(at))
                });
            if moved {
                let line = wire::event(name::TELEMETRY, &*t);
                if line.len() > crate::ipc::door::MAX_LINE {
                    tracing::warn!(bytes = line.len(), "link: the telemetry document is past the line limit; sent without the application list");
                    let mut slim = (*t).clone();
                    slim.apps.clear();
                    tls.send(&wire::event(name::TELEMETRY, &slim))?;
                } else {
                    tls.send(&line)?;
                }
                self.telemetry = Some((tier, t.sampled_at.clone(), Instant::now()));
            }
        }

        // The providers, on the same rule, their clocks aside
        // (`providers::digest`); read whatever the telemetry level.
        if let Some(list) = shared
            .providers
            .get()
            .filter(|_| allow.permits(Entry::Providers))
        {
            let d = crate::node::providers::digest(&list);
            if self
                .providers
                .as_ref()
                .is_none_or(|(prev, at)| *prev != d || due(at))
            {
                tls.send(&wire::event(name::PROVIDERS, &list))?;
                self.providers = Some((d, Instant::now()));
            }
        }

        // The runners, when the document changes and on the clock.
        if let Some(report) = shared
            .runners
            .get()
            .filter(|_| allow.permits(Entry::Runners))
        {
            let d = crate::node::runners::digest(&report);
            if self
                .runners
                .as_ref()
                .is_none_or(|(prev, at)| *prev != d || due(at))
            {
                tls.send(&wire::event(name::RUNNERS, &report))?;
                self.runners = Some((d, Instant::now()));
            }
        }

        let claude = allow.permits(Entry::ClaudeSessions);
        if !claude && !allow.permits(Entry::RemoteControl) {
            return Ok(());
        }
        // The report when it says something new (its generation, which its
        // clock does not move), or stops being fresh: copied only then.
        let g = shared.claude.report_generation();
        if self
            .claude
            .as_ref()
            .is_none_or(|(prev, at)| *prev != g || due(at))
        {
            tls.send(&wire::event(name::CLAUDE, &shared.claude.report()))?;
            self.claude = Some((g, Instant::now()));
        }

        if !claude {
            return Ok(());
        }
        // The roster, on the same rule: its generation moves when it says
        // something new, its clock and the costs that tick by themselves
        // aside (`Roster::moved`). Shared, not copied; the session keeps it
        // within `roster::MAX_BYTES`, well inside a line.
        let roster = shared.claude.roster_shared();
        let g = roster.as_ref().map(|(_, g)| *g);
        if self
            .roster
            .as_ref()
            .is_none_or(|(prev, at)| *prev != g || due(at))
        {
            let r = roster.as_ref().map(|(r, _)| &**r);
            tls.send(&wire::event(name::CLAUDE_ROSTER, &r))?;
            self.roster = Some((g, Instant::now()));
        }
        Ok(())
    }
}

/// Take one verb on a Claude session from the controller: checked here
/// (the selector, the policy, a session to hand it to) and again by the
/// session, which runs it and reports the outcome in its roster under the
/// controller's request id.
fn take_claude_session(shared: &Shared, p: Value) -> Result<Accepted, ApiError> {
    let params: ClaudeSessionParams = serde_json::from_value(p)
        .map_err(|e| ApiError::new(ErrorCode::BadRequest, format!("claude_session: {e}")))?;
    crate::claude::sessions::check_selector(params.action, &params.id)
        .map_err(|e| ApiError::new(ErrorCode::BadRequest, e))?;
    if params.request.len() != 16 || !params.request.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(ApiError::new(
            ErrorCode::BadRequest,
            "claude_session: the request id is sixteen hex characters",
        ));
    }
    if !shared.settings.policy().claude_remote_control {
        return Err(ApiError::new(
            ErrorCode::Unavailable,
            "Claude is off on this computer (your home's policy)",
        ));
    }
    if shared.claude.report().is_none() {
        return Err(ApiError::new(
            ErrorCode::Unavailable,
            "no session is reporting on this computer",
        ));
    }
    if !shared
        .claude
        .queue_session_as(params.request.clone(), params.action, params.id.clone())
    {
        return Err(ApiError::new(
            ErrorCode::Busy,
            "the session has requests waiting that it has not taken",
        ));
    }
    tracing::info!(
        request = %params.request,
        action = params.action.as_str(),
        id = %params.id,
        "your home asked for a Claude session verb"
    );
    Ok(Accepted { accepted: true })
}

/// Take one residency verb from the controller: checked here, run on a
/// thread of its own (a load takes tens of seconds, and the link must keep
/// its heartbeats), acknowledged at once. The outcome rides the next
/// `providers` document under the controller's request id; the reader
/// reads again as soon as the verb ends, so the document shows the slot as
/// it now is.
fn take_provider_model(shared: &Arc<Shared>, p: Value) -> Result<Accepted, ApiError> {
    let params: crate::node::providers::ProviderModelParams = serde_json::from_value(p)
        .map_err(|e| ApiError::new(ErrorCode::BadRequest, format!("provider_model: {e}")))?;
    params
        .check()
        .map_err(|e| ApiError::new(ErrorCode::BadRequest, format!("provider_model: {e}")))?;
    let port = shared
        .settings
        .policy()
        .providers
        .lemonade
        .and_then(|l| l.port)
        .unwrap_or(crate::node::providers::LEMONADE_DEFAULT_PORT);
    if !shared.providers.begin_action() {
        return Err(ApiError::new(
            ErrorCode::Busy,
            "a residency verb is still running on this computer",
        ));
    }
    tracing::info!(
        request = %params.request,
        action = ?params.action,
        model = %params.model,
        "your home asked for a residency verb"
    );
    let shared2 = Arc::clone(shared);
    let (request, model) = (params.request.clone(), params.model.clone());
    let spawned = std::thread::Builder::new()
        .name("provider-model".into())
        .spawn(move || {
            let result = crate::node::providers::residency(port, &params);
            let (ok, message) = match result {
                Ok(m) => (true, m),
                Err(m) => (false, m),
            };
            tracing::info!(request = %params.request, ok, message = %message, "residency verb ended");
            shared2.providers.finish_action(crate::node::providers::ProviderAction {
                request: params.request,
                verb: crate::node::providers::ProviderVerb::Model,
                model: crate::node::providers::clip(&params.model, crate::node::providers::MAX_TEXT),
                ok,
                message: crate::node::providers::clip(&message, crate::node::providers::MAX_TEXT),
                at: crate::core::state::now_rfc3339(),
            });
        });
    if spawned.is_err() {
        shared
            .providers
            .finish_action(crate::node::providers::ProviderAction {
                request,
                verb: crate::node::providers::ProviderVerb::Model,
                model: crate::node::providers::clip(&model, crate::node::providers::MAX_TEXT),
                ok: false,
                message: "could not start the residency verb".into(),
                at: crate::core::state::now_rfc3339(),
            });
        return Err(ApiError::new(
            ErrorCode::Unavailable,
            "could not start the residency verb",
        ));
    }
    Ok(Accepted { accepted: true })
}

/// Take an install or update from the controller: checked here — the
/// release where the agent downloads from (`check`), the policy's pin, an
/// install the agent may touch (`install::refusal`) — then journalled and
/// run on a thread of its own for as long as it takes, the slot held
/// throughout; acknowledged at once. Its phases ride the `providers`
/// documents that follow (`lifecycle`), its outcome `actions`.
fn take_provider_install(shared: &Arc<Shared>, p: Value) -> Result<Accepted, ApiError> {
    use crate::node::providers::{install, lemonade_port, ProviderInstallParams};
    let bad = |e: String| ApiError::new(ErrorCode::BadRequest, format!("provider_install: {e}"));
    let params: ProviderInstallParams =
        serde_json::from_value(p).map_err(|e| bad(e.to_string()))?;
    params.check().map_err(bad)?;
    let policy = shared.settings.policy();
    let found = crate::os::lemonade::find();
    let running =
        crate::node::providers::health_version(lemonade_port(&policy.providers)).is_some();
    let pin = policy
        .providers
        .lemonade
        .as_ref()
        .and_then(|l| l.pin.as_ref());
    // An update of one that is here is not a new thing asked of the computer.
    let new = || {
        let first = found.install.is_none();
        first.then(|| crate::node::checks::stops(Entry::Providers))?
    };
    if let Some(why) = install::refusal(&params, &found, running, pin).or_else(new) {
        return Err(ApiError::new(ErrorCode::Unavailable, why));
    }
    if !shared.providers.begin_action() {
        return Err(ApiError::new(
            ErrorCode::Busy,
            "a provider verb or install is still running on this computer",
        ));
    }
    tracing::info!(
        request = %params.request,
        version = %params.version,
        url = %params.url,
        "your home asked for a provider install"
    );
    if let Err(e) = install::begin(shared, &params) {
        shared
            .providers
            .finish_action(crate::node::providers::ProviderAction {
                request: params.request,
                verb: crate::node::providers::ProviderVerb::Install,
                model: params.version,
                ok: false,
                message: crate::node::providers::clip(&e, crate::node::providers::MAX_TEXT),
                at: crate::core::state::now_rfc3339(),
            });
        return Err(ApiError::new(ErrorCode::Unavailable, e));
    }
    Ok(Accepted { accepted: true })
}

/// A runner verb's refusal, as the link answers it.
fn runner_refused(r: crate::node::runners::Refused) -> ApiError {
    match r {
        crate::node::runners::Refused::Unavailable(why) => {
            ApiError::new(ErrorCode::Unavailable, why)
        }
        crate::node::runners::Refused::Busy(why) => ApiError::new(ErrorCode::Busy, why),
    }
}

/// Take one just-in-time runner from the controller: checked here and
/// against the policy, the account and the slots (runners/ `start`), then
/// unpacked and started on a thread of its own; acknowledged at once. Its
/// phases ride the `runners` documents that follow. The config in it is a
/// credential: nothing here logs the parameters.
fn take_runner_start(shared: &Arc<Shared>, p: Value) -> Result<Accepted, ApiError> {
    let bad = |e: String| ApiError::new(ErrorCode::BadRequest, format!("runner_start: {e}"));
    let params: crate::node::runners::RunnerStartParams =
        serde_json::from_value(p).map_err(|_| bad("not its parameters".into()))?;
    params.check().map_err(bad)?;
    crate::node::runners::start(shared, params).map_err(runner_refused)?;
    Ok(Accepted { accepted: true })
}

/// Take a runner's stop from the controller; the runners' loop ends it at
/// its next look, and the outcome rides the next `runners` document.
fn take_runner_stop(shared: &Arc<Shared>, p: Value) -> Result<Accepted, ApiError> {
    let bad = |e: String| ApiError::new(ErrorCode::BadRequest, format!("runner_stop: {e}"));
    let params: crate::node::runners::RunnerStopParams =
        serde_json::from_value(p).map_err(|e| bad(e.to_string()))?;
    params.check().map_err(bad)?;
    crate::node::runners::stop(shared, &params).map_err(runner_refused)?;
    Ok(Accepted { accepted: true })
}

/// Take a start or a stop from the controller: the operator's word, which
/// stands over the policy's `wanted` until the policy moves (power.rs), run
/// on a thread of its own and acknowledged at once; the outcome rides the
/// next `providers` document.
fn take_provider_power(shared: &Arc<Shared>, p: Value) -> Result<Accepted, ApiError> {
    use crate::node::providers::{lemonade_port, power, PowerWanted, ProviderPowerParams};
    let bad = |e: String| ApiError::new(ErrorCode::BadRequest, format!("provider_power: {e}"));
    let params: ProviderPowerParams = serde_json::from_value(p).map_err(|e| bad(e.to_string()))?;
    params.check().map_err(bad)?;
    let policy = shared.settings.policy();
    let found = crate::os::lemonade::find();
    if found.install.is_none() {
        return Err(ApiError::new(
            ErrorCode::Unavailable,
            "no install of it on this computer",
        ));
    }
    if params.wanted == PowerWanted::Start && found.console.is_none() {
        return Err(ApiError::new(
            ErrorCode::Unavailable,
            "no user session: it runs in a logged-on user's tray",
        ));
    }
    if !shared.providers.begin_action() {
        return Err(ApiError::new(
            ErrorCode::Busy,
            "a provider verb or install is still running on this computer",
        ));
    }
    tracing::info!(request = %params.request, wanted = %params.wanted, "your home asked for a provider power verb");
    let lemonade = policy.providers.lemonade.clone().unwrap_or_default();
    shared
        .providers
        .set_operator(params.wanted, lemonade.wanted);
    let port = lemonade_port(&policy.providers);
    let shared2 = Arc::clone(shared);
    let request = params.request.clone();
    let spawned = std::thread::Builder::new()
        .name("provider-power".into())
        .spawn(move || {
            let result = match params.wanted {
                PowerWanted::Start => power::start(&found, port),
                PowerWanted::Stop => power::stop(&found, port),
            };
            let (ok, message) = match result {
                Ok(m) => (true, m),
                Err(m) => (false, m),
            };
            tracing::info!(request = %params.request, ok, message = %message, "provider power verb ended");
            shared2.providers.finish_action(crate::node::providers::ProviderAction {
                request: params.request,
                verb: crate::node::providers::ProviderVerb::Power,
                model: params.wanted.to_string(),
                ok,
                message: crate::node::providers::clip(&message, crate::node::providers::MAX_TEXT),
                at: crate::core::state::now_rfc3339(),
            });
        });
    if spawned.is_err() {
        shared
            .providers
            .finish_action(crate::node::providers::ProviderAction {
                request,
                verb: crate::node::providers::ProviderVerb::Power,
                ok: false,
                message: "could not start the power verb".into(),
                at: crate::core::state::now_rfc3339(),
                ..Default::default()
            });
        return Err(ApiError::new(
            ErrorCode::Unavailable,
            "could not start the power verb",
        ));
    }
    Ok(Accepted { accepted: true })
}

/// What a request needs of the machine's `allow` (core/allow.rs).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Needs {
    /// The entry, and the name a refusal is noted under: the method, or
    /// `command`'s instruction.
    Entry(Entry, String),
    /// Nothing: it uses nothing here. The key the machine trusts hands over
    /// to the next, signed by itself.
    Nothing,
    /// It names nothing this agent has: refused, whatever `allow` says.
    Unknown(String),
}

impl Asked {
    pub(crate) fn needs(self, p: &Value) -> Needs {
        let entry = match self {
            Asked::Rotate => return Needs::Nothing,
            Asked::ClaudeSession => Entry::ClaudeSessions,
            Asked::ProviderModel | Asked::ProviderInstall | Asked::ProviderPower => {
                Entry::Providers
            }
            Asked::RunnerStart | Asked::RunnerStop => Entry::Runners,
            Asked::Inventory => Entry::Inventory,
            Asked::Command => {
                let c = match serde_json::from_value::<CommandParams>(p.clone()) {
                    Ok(p) => p.command,
                    Err(e) => return Needs::Unknown(format!("command: {e}")),
                };
                let (entry, what) = match c {
                    Command::CheckUpdate => (Entry::Updates, "check_update"),
                    Command::ClaudeUpdate => (Entry::ClaudeSessions, "claude_update"),
                    Command::ClaudeRestart => (Entry::RemoteControl, "claude_restart"),
                };
                return Needs::Entry(entry, what.into());
            }
            Asked::Integration => {
                let id = p["integration"].as_str().unwrap_or_default();
                match crate::integrations::find(id) {
                    Some(i) => Entry::Integration(i.id),
                    None => {
                        return Needs::Unknown("an integration this agent does not know".into())
                    }
                }
            }
        };
        Needs::Entry(entry, self.name().into())
    }
}

/// The refusal to answer a request from the server with, when this machine's
/// `allow` does not name what it needs; noted for the status page.
fn refused_here(shared: &Shared, asked: Asked, p: &Value) -> Option<ApiError> {
    match asked.needs(p) {
        Needs::Nothing => None,
        Needs::Unknown(why) => Some(ApiError::new(ErrorCode::BadRequest, why)),
        Needs::Entry(entry, what) => shared.settings.check_allowed(entry, &what).err(),
    }
}

/// What this computer has, looked at beside the link. Nothing comes when the
/// look failed.
fn look_here() -> mpsc::Receiver<Inventory> {
    let (tx, rx) = mpsc::sync_channel(1);
    let look = move || {
        let _ = tx.send(inventory::look(&inventory::Known::here()));
    };
    let _ = std::thread::Builder::new().name("look".into()).spawn(look);
    rx
}

/// A request for one integration's reader (integrations/machine.rs).
fn take_integration(shared: &Shared, p: Value) -> Result<Value, ApiError> {
    let m = serde_json::from_value(p)
        .map_err(|e| ApiError::new(ErrorCode::BadRequest, format!("integration: {e}")))?;
    crate::integrations::machine::answer(shared, &m)
        .map_err(|why| ApiError::new(ErrorCode::Refused, why))
}

/// Apply one command from the controller; the answer's body or an error.
fn take_command(shared: &Shared, p: Value, claude_update: bool) -> Result<Accepted, ApiError> {
    let params: CommandParams = serde_json::from_value(p)
        .map_err(|e| ApiError::new(ErrorCode::BadRequest, format!("command: {e}")))?;
    match params.command {
        Command::CheckUpdate => {
            tracing::info!("your home asked for an update check");
            shared.update.request_check();
        }
        Command::ClaudeUpdate if !claude_update => {
            return Err(ApiError::new(
                ErrorCode::Unsupported,
                "this agent does not update Claude Code",
            ))
        }
        Command::ClaudeUpdate => {
            tracing::info!("your home asked for a Claude Code update");
            shared.claude.request_update();
        }
        Command::ClaudeRestart => {
            tracing::info!("your home asked for a Claude remote-control restart");
            shared.claude.request_restart();
        }
    }
    Ok(Accepted { accepted: true })
}

/// How a connection re-pins to the key a rotation hands over to.
type Repin<'a> = &'a dyn Fn(&[u8; 32]) -> Result<(), String>;

/// The conversation after `hello` (module doc).
#[allow(clippy::too_many_arguments)]
fn converse(
    tls: &mut Tls,
    welcome: Welcome,
    shared: &Arc<Shared>,
    stop: &Shutdown,
    cadence: &Cadence,
    claude_update: bool,
    // The key the handshake proved, and how to re-pin to its successor.
    peer: ([u8; 32], Repin<'_>),
    // The link keys' count when the attempt began (`LinkHub::keys`).
    keys_at: u64,
    // The line this link goes over, if it does.
    over: Option<&Held>,
) -> Ended {
    let mut state = welcome.state;
    if let (NodeState::Approved, Some(p)) = (state, welcome.policy) {
        apply_policy(shared, p);
    }
    let mut pushed = Pushed::default();
    // A look at what this computer has, and the requests that wait for it.
    let mut look: Option<(mpsc::Receiver<Inventory>, Vec<u64>)> = None;
    let mut integrations_synced = false;
    let mut heard = Instant::now();
    let mut said = Instant::now();
    // A log-out told to the controller, until it acknowledges.
    let mut leaving: Option<crate::core::shared::LeaveAnswer> = None;
    // A tunnel asked for, until the box answers.
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    let mut asking = None;
    // The home's code, asked for, until it answers.
    let mut meeting = None;
    let line = &shared.link.line;
    let mut line_asked = false;
    let mut who_said = None;
    let mut way = None;
    loop {
        if stop.is_stopped() {
            tls.close();
            return Ended::Stopped;
        }
        if state == NodeState::Approved && leaving.is_none() {
            if let Some(tx) = shared.link.take_leave() {
                if let Err(e) = tls.send(&wire::request(
                    LEAVE_ID,
                    name::LEAVE,
                    &serde_json::json!({}),
                )) {
                    return Ended::Dropped(format!("a write failed: {e}"));
                }
                said = Instant::now();
                leaving = Some(tx);
            }
        }
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        if state == NodeState::Approved && leaving.is_none() {
            if let Some((public_key, tx)) = shared.link.take_tunnel() {
                let ask = wire::TunnelRequest { public_key };
                if let Err(e) = tls.send(&wire::request(TUNNEL_ID, name::TUNNEL, &ask)) {
                    return Ended::Dropped(format!("a write failed: {e}"));
                }
                said = Instant::now();
                asking = Some(tx);
            }
        }
        if state == NodeState::Approved && leaving.is_none() {
            if let Some((ask, tx)) = shared.link.take_meeting() {
                if let Err(e) = tls.send(&wire::request(MEETING_ID, name::MEETING, &ask)) {
                    return Ended::Dropped(format!("a write failed: {e}"));
                }
                said = Instant::now();
                meeting = Some(tx);
            }
        }
        // The line (node/line.rs): how it goes now, what the home says of
        // it, and a link the way of before moves over to it.
        match over {
            Some(held) => {
                let now = crate::node::line::way(held);
                if now.is_some() && now != way {
                    way = now;
                    shared.link.set_status(|l| l.way = way);
                }
            }
            None if leaving.is_none() && line.better(&digest(&peer.0)) => {
                return Ended::Dropped(MOVED.into());
            }
            None => {}
        }
        if state == NodeState::Approved && leaving.is_none() {
            if let Some(ask) = line.ask(!line_asked) {
                line_asked = true;
                if let Err(e) = tls.send(&wire::request(LINE_ID, name::LINE, &ask)) {
                    return Ended::Dropped(format!("a write failed: {e}"));
                }
                said = Instant::now();
            }
            if let Some(ask) = shared.link.who.ask(&mut who_said) {
                if let Err(e) = tls.send(&wire::request(WHO_ID, name::WHO, &ask)) {
                    return Ended::Dropped(format!("a write failed: {e}"));
                }
                said = Instant::now();
            }
        }
        // The settings this machine's user asked for (settings.rs), as one
        // request of absolute values; its answer is routed by its id.
        if state == NodeState::Approved && leaving.is_none() {
            if let Some((rid, req)) = shared.settings.take_request() {
                tracing::info!(?req, "link: asking the box for this machine's settings");
                if let Err(e) = tls.send(&wire::request(rid, name::POLICY_REQUEST, &req)) {
                    return Ended::Dropped(format!("a write failed: {e}"));
                }
                said = Instant::now();
            }
        }
        if shared.link.keys().1 != keys_at {
            return Ended::Dropped(
                "what this computer trusts or allows changed; connecting again".into(),
            );
        }
        if let Some((seen, asked)) = look.take() {
            match seen.try_recv() {
                Err(mpsc::TryRecvError::Empty) => look = Some((seen, asked)),
                all => {
                    for id in asked {
                        let answer = match &all {
                            Ok(all) => Response::ok(id, all),
                            Err(_) => Response::err(
                                Some(id),
                                ApiError::new(ErrorCode::Internal, "it could not be looked at"),
                            ),
                        };
                        let line = serde_json::to_string(&answer).unwrap_or_default();
                        if let Err(e) = tls.send(&line) {
                            return Ended::Dropped(format!("a write failed: {e}"));
                        }
                    }
                    said = Instant::now();
                }
            }
        }
        if state == NodeState::Approved {
            if let Err(e) = pushed.run(tls, shared, cadence) {
                return Ended::Dropped(format!("a write failed: {e}"));
            }
            // Each integration's messages (integrations/) as they come; the
            // whole picture again the first time on each connection.
            let allow = shared.settings.allow();
            for hub in shared.integrations.iter() {
                if !allow.permits(Entry::Integration(hub.id)) {
                    continue;
                }
                if !integrations_synced {
                    hub.request_resync();
                }
                for line in hub.drain(crate::integrations::machine::DRAIN) {
                    if let Err(e) = tls.send(&line) {
                        return Ended::Dropped(format!("a write failed: {e}"));
                    }
                    said = Instant::now();
                }
            }
            integrations_synced = true;
            // The newest picture of a window, its parts together (integrations/screen/).
            for part in shared.screen.take().unwrap_or_default() {
                if !allow.permits(Entry::Screenshots) {
                    continue;
                }
                let Some(hub) = shared.integrations.get(&part.window) else {
                    continue;
                };
                let line = hub.line(&serde_json::json!({ "picture": part }));
                if let Err(e) = tls.send(&line) {
                    return Ended::Dropped(format!("a write failed: {e}"));
                }
                said = Instant::now();
            }
        }
        if said.elapsed() >= cadence.heartbeat {
            if let Err(e) = tls.send(wire::HB_LINE) {
                return Ended::Dropped(format!("a write failed: {e}"));
            }
            said = Instant::now();
        }
        let line = match tls.recv() {
            Ok(Recv::Line(l)) => l,
            Ok(Recv::Idle) => {
                if heard.elapsed() > cadence.dead_after {
                    return Ended::Dropped(format!(
                        "no word from your home for {} s",
                        cadence.dead_after.as_secs()
                    ));
                }
                continue;
            }
            Ok(Recv::Closed) => return Ended::Dropped("closed by your home".into()),
            Err(e) => return Ended::Dropped(format!("the connection failed: {e}")),
        };
        heard = Instant::now();
        match Incoming::parse(&line) {
            Ok(Incoming::Event { e, p }) => match e.as_str() {
                name::STATE => {
                    let Ok(s) = serde_json::from_value::<StateEvent>(p) else {
                        continue;
                    };
                    tracing::info!(
                        state = s.state.as_str(),
                        "link: the controller says where this machine stands"
                    );
                    state = s.state;
                    shared.link.set_status(|l| {
                        l.state = Some(state.into());
                        l.pairing_code = None;
                    });
                    match state {
                        NodeState::Approved => pushed = Pushed::default(),
                        NodeState::Revoked => {
                            tls.close();
                            return Ended::Revoked;
                        }
                        _ => {}
                    }
                }
                name::POLICY if state == NodeState::Approved => {
                    if let Ok(p) = serde_json::from_value::<Policy>(p) {
                        apply_policy(shared, p);
                    }
                }
                name::WHO if state == NodeState::Approved => {
                    if let Some(ended) = heard_who(shared, &peer, p) {
                        tls.close();
                        return ended;
                    }
                }
                _ => {}
            },
            Ok(Incoming::Request(Request { id, m, p })) => {
                let mut rotated = None;
                let said_by = |r: Result<Accepted, ApiError>| match r {
                    Ok(a) => Response::ok(id, &a),
                    Err(e) => Response::err(Some(id), e),
                };
                let asked = Asked::parse(&m);
                let refused = asked
                    .filter(|_| state == NodeState::Approved)
                    .and_then(|a| refused_here(shared, a, &p));

                let answer = match (asked, refused) {
                    (None, _) => Response::err(
                        Some(id),
                        ApiError::new(
                            ErrorCode::UnknownMethod,
                            format!("no method `{m}` on a machine"),
                        ),
                    ),
                    (_, Some(e)) => Response::err(Some(id), e),
                    // Its words say who follows whom, and a statement alone
                    // may be a thief's (node/who.rs).
                    (Some(Asked::Rotate), _) if shared.link.who.holds() => Response::err(
                        Some(id),
                        ApiError::new(ErrorCode::Forbidden, "this computer goes by the list"),
                    ),
                    // Whatever the machine's standing: the key it trusts
                    // hands over to another (module doc).
                    (Some(Asked::Rotate), _) => {
                        match take_rotate(&peer.0, p).and_then(|new| {
                            (peer.1)(&new).map(|()| new).map_err(|e| {
                                ApiError::new(ErrorCode::Internal, format!("re-pinning: {e}"))
                            })
                        }) {
                            Ok(new) => {
                                rotated = Some((digest(&peer.0), digest(&new)));
                                Response::ok(id, &Accepted { accepted: true })
                            }
                            Err(e) => {
                                tracing::warn!(error = %e.msg, "link: refused a controller key rotation");
                                Response::err(Some(id), e)
                            }
                        }
                    }
                    _ if state != NodeState::Approved => Response::err(
                        Some(id),
                        ApiError::new(ErrorCode::Unavailable, "this computer is not approved"),
                    ),
                    (Some(Asked::Command), _) => said_by(take_command(shared, p, claude_update)),
                    (Some(Asked::ClaudeSession), _) => said_by(take_claude_session(shared, p)),
                    (Some(Asked::ProviderModel), _) => said_by(take_provider_model(shared, p)),
                    (Some(Asked::ProviderInstall), _) => said_by(take_provider_install(shared, p)),
                    (Some(Asked::ProviderPower), _) => said_by(take_provider_power(shared, p)),
                    (Some(Asked::RunnerStart), _) => said_by(take_runner_start(shared, p)),
                    (Some(Asked::RunnerStop), _) => said_by(take_runner_stop(shared, p)),
                    // Answered when the look is over (the loop's top): it
                    // takes longer than a word on this link may.
                    (Some(Asked::Inventory), _) => {
                        let looking = look.get_or_insert_with(|| (look_here(), Vec::new()));
                        looking.1.push(id);
                        continue;
                    }
                    (Some(Asked::Integration), _) => match take_integration(shared, p) {
                        Ok(a) => Response::ok(id, &a),
                        Err(e) => Response::err(Some(id), e),
                    },
                };
                let line = serde_json::to_string(&answer).unwrap_or_default();
                if let Err(e) = tls.send(&line) {
                    return Ended::Dropped(format!("a write failed: {e}"));
                }
                said = Instant::now();
                if let Some((from, new)) = rotated {
                    tls.close();
                    return Ended::Rotated { from, new };
                }
            }
            Ok(Incoming::Answer {
                id: Some(LEAVE_ID),
                result,
            }) => {
                if let Some(tx) = leaving.take() {
                    match result {
                        // Acknowledged: the leaver closes, and the log-out
                        // that asked moves the keys (enroll.rs).
                        Ok(_) => {
                            let _ = tx.try_send(Ok(()));
                            tls.close();
                            return Ended::Dropped("logged out: your home heard it".into());
                        }
                        // Nobody at the box heard it: the link stays, and
                        // the log-out that asked keeps the pairing.
                        Err(e) => {
                            tracing::warn!(error = %e.msg, "link: the box did not take the log-out");
                            let _ = tx.try_send(Err(e.msg));
                        }
                    }
                }
            }
            #[cfg(any(target_os = "macos", target_os = "linux"))]
            Ok(Incoming::Answer {
                id: Some(TUNNEL_ID),
                result,
            }) => {
                if let Some(tx) = asking.take() {
                    let _ = tx.try_send(result.map_err(|e| e.msg).and_then(|v| {
                        serde_json::from_value(v)
                            .map_err(|_| "your home's answer is not a tunnel".to_string())
                    }));
                }
            }
            // A home from before the list knows no such request: no list.
            Ok(Incoming::Answer {
                id: Some(WHO_ID),
                result: Ok(told),
            }) => {
                if let Some(ended) = heard_who(shared, &peer, told) {
                    tls.close();
                    return ended;
                }
            }
            // A home from before the line knows no such request: no line.
            Ok(Incoming::Answer {
                id: Some(LINE_ID),
                result: Ok(told),
            }) => match serde_json::from_value(told) {
                Ok(told) => shared.link.line.told(&peer.0, told),
                Err(e) => tracing::warn!(error = %e, "line: the home's answer"),
            },
            Ok(Incoming::Answer {
                id: Some(MEETING_ID),
                result,
            }) => {
                if let Some(tx) = meeting.take() {
                    let _ = tx.try_send(result.map_err(|e| e.msg).and_then(|v| {
                        serde_json::from_value(v)
                            .map_err(|_| "your home's answer is not a code".to_string())
                    }));
                }
            }
            Ok(Incoming::Answer {
                id: Some(rid),
                result,
            }) if crate::node::settings::Book::is_request(rid) => {
                if let Err(e) = &result {
                    tracing::info!(error = %e.msg, "link: the box refused this machine's settings request");
                }
                shared
                    .settings
                    .answered(rid, result.map(|_| ()).map_err(|e| e.msg));
            }
            Ok(Incoming::Answer { .. }) => {}
            Err(e) => tracing::debug!(error = %e, "link: a line that is not a message"),
        }
    }
}

/// What the home says of who belongs. Some: the words name another key, this
/// machine trusts it now, and the link starts over under it.
fn heard_who(shared: &Shared, (key, repin): &([u8; 32], Repin<'_>), told: Value) -> Option<Ended> {
    let pin = digest(key);
    if let Err(e) = shared.link.who.told(&pin, told) {
        tracing::warn!(error = format!("{e:#}"), "who belongs: the home's answer");
    }
    let new = shared.link.who.moves(&pin)?;
    if let Err(e) = repin(&new) {
        tracing::error!(error = %e, "link: the home's key of today was not kept");
    }
    Some(Ended::Rotated {
        from: pin,
        new: digest(&new),
    })
}

/// The computer that said where the jobs live is not trusted any more.
fn forget_jobs(shared: &Shared, config: &Path) {
    crate::node::jobs::keep(config, &[]);
    shared.link.set_status(|l| l.jobs.clear());
}

/// Withdraw the box's santree grant from the policy held and kept: a machine
/// the box revoked, or one paired with another box, must not reach the
/// session host it was told of (santree.rs refuses at once, rather than
/// dialling a host that will turn it away — or the other box's). The rest
/// of the policy stands as it was.
pub fn drop_santree(shared: &Shared) {
    let mut p = shared.settings.raw_policy();
    if !p.santree && p.session_host.is_none() {
        return;
    }
    p.santree = false;
    p.session_host = None;
    tracing::info!("santree: your home's grant withdrawn from the kept policy");
    apply_policy(shared, p);
}

/// The box's decision: into the shared state, and — when it moved — kept on
/// disk, so the next start begins from it (config.rs `last_policy`).
/// Kept as the box sent it: `allow` masks it again at every start. A moved
/// `agent_pin` asks the updater to look now (node/update/).
fn apply_policy(shared: &Shared, p: Policy) {
    let pin_moved = shared.settings.raw_policy().agent_pin != p.agent_pin;
    let changed = shared.settings.set_policy(p.clone());
    if pin_moved && shared.settings.allow().permits(Entry::Updates) {
        tracing::info!(
            pin = p.agent_pin.as_deref().unwrap_or("none"),
            "your home's agent pin moved; checking the release feed"
        );
        shared.update.request_check();
    }
    if changed || !crate::core::paths::policy_path().exists() {
        crate::core::paths::save_policy(&p);
    }
    if changed {
        tracing::info!(
            awake_hold = p.awake_hold,
            claude_remote_control = p.claude_remote_control,
            claude_workdir = p.claude_workdir.as_deref().unwrap_or(""),
            "policy from your home"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fp(n: u8) -> String {
        format_fingerprint(&[n; 32])
    }

    #[test]
    fn the_target_is_config_s_pin_at_config_s_address_or_dns() {
        let no_dns = || -> Option<(String, String)> { panic!("DNS asked") };
        // No pin: no controller is trusted, whatever answers where (T1).
        assert_eq!(
            resolve_target(Some("box.lan:7788"), None, no_dns),
            Err(NO_PIN.to_string())
        );
        assert!(resolve_target(None, Some(" "), || None).is_err());
        // A pin, and nothing names an address: DNS is asked; nothing found
        // is no target.
        assert_eq!(resolve_target(None, Some(&fp(1)), || None), Ok(None));
        let t = resolve_target(None, Some(&fp(1)), || {
            Some(("box.lan:7788".into(), "lan".into()))
        })
        .unwrap()
        .unwrap();
        assert_eq!((t.found_via, t.pin), (FoundVia::Dns, [1; 32]));
        // Config address and pin: DNS is never asked.
        let t = resolve_target(Some("box.lan:7788"), Some(&fp(1)), no_dns)
            .unwrap()
            .unwrap();
        assert_eq!((t.address.as_str(), t.pin), ("box.lan:7788", [1; 32]));
        // A config pin that is not a fingerprint is said, never trusted past.
        assert!(resolve_target(Some("box.lan:7788"), Some("nope"), no_dns)
            .unwrap_err()
            .contains("settings_key"));
        assert!(resolve_target(Some("box.lan"), Some(&fp(1)), no_dns).is_err());
    }

    #[test]
    fn the_status_digest_ignores_what_moves_by_itself() {
        let a = serde_json::json!({"uptime_secs": 1, "awake_hold": true, "tray": {"reporting": true, "last_report": "t1"}});
        let b = serde_json::json!({"uptime_secs": 9, "awake_hold": true, "tray": {"reporting": true, "last_report": "t2"}});
        let c = serde_json::json!({"uptime_secs": 9, "awake_hold": false, "tray": {"reporting": true, "last_report": "t2"}});
        assert_eq!(status_digest(&a), status_digest(&b));
        assert_ne!(status_digest(&b), status_digest(&c));
    }

    #[test]
    fn a_revoked_or_re_paired_machine_drops_the_santree_grant_alone() {
        use crate::link::wire::SessionHost;
        let granted = Policy {
            awake_hold: false,
            santree: true,
            session_host: Some(SessionHost {
                address: "box.example.org:7789".into(),
                public_key: "ab".repeat(32),
            }),
            ..Policy::default()
        };
        let shared = Shared::new(
            crate::core::role::Role::plain(),
            crate::core::facts::Facts::default(),
            crate::core::state::State::default(),
            granted.clone(),
            crate::util::Shutdown::new(),
        );
        drop_santree(&shared);
        assert_eq!(
            shared.settings.policy(),
            Policy {
                santree: false,
                session_host: None,
                runners: Default::default(),
                ..granted
            },
            "the rest of the policy stands"
        );
    }
}
