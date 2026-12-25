//! The listener and one connection: pre-auth, admission, the conversation
//! (the module doc of `link::controller`).

use std::net::{Ipv6Addr, SocketAddr, TcpListener};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use serde_json::Value;

use crate::controller::rotation::{ConnResolver, Keys, Served};
use crate::identity::{node_id_of, Identity};
use crate::ipc::door::MAX_LINE;
use crate::ipc::rpc::{ApiError, ErrorCode, Request, Response};
use crate::link::asked::Asked;
use crate::link::stream::Stream;
use crate::link::tls::{Recv, Tls};
use crate::link::wire::{
    self, name, Command, CommandParams, Hello, Incoming, NodeState, MAX_HELLO_LINE, PROTO,
};
use crate::net::Sock;
use crate::util::Shutdown;

use super::registry::{busy, ip_bucket, Admission, Out, PreauthSlot, Registry};

/// Why a connection the registry closed ended.
const CLOSED_BY_CONTROLLER: &str = "closed by your home";
/// How long such a connection waits for the machine to close its side.
const CLOSE_LINGER: Duration = Duration::from_secs(1);
/// How often a waiting link's key is looked up. It has no right to lose, and
/// a stranger holds it: what it sends must not choose how often the box reads
/// its enrollment. Every other link is checked for each message.
const WAITING_CHECK: Duration = Duration::from_secs(1);
/// Lines a waiting link may send in `WAITING_WINDOW`: a machine's heartbeats
/// and one answer, several times over.
const WAITING_LINES: u32 = 20;
const WAITING_WINDOW: Duration = Duration::from_secs(10);
/// How often the digits are drawn again when another waiting machine shows
/// the same ones.
const CODE_DRAWS: usize = 8;
/// How long a computer has to ask for the list of who belongs before it is
/// told of a new key the old way (rotation.rs): the list carries that too.
const WHO_FIRST: Duration = Duration::from_secs(2);
/// How often a phone that only says it is there is written down as heard.
const KEEP_EVERY: Duration = Duration::from_secs(60);

/// The listener: accepting until dropped.
pub struct Listener {
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
    pub local_addr: SocketAddr,
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Accept the machines' links on `addr` for `registry`, presenting
/// `identity` alone, until the returned listener is dropped.
pub fn listen(addr: SocketAddr, identity: &Identity, registry: Arc<Registry>) -> Result<Listener> {
    listen_with(addr, Arc::new(Keys::fixed(identity)?), registry)
}

/// Accept the machines' links on `addr` for `registry`, presenting each the
/// controller key it pins (`keys`, rotation.rs), until the returned
/// listener is dropped (which also closes every connection within a
/// `TICK`).
pub fn listen_with(addr: SocketAddr, keys: Arc<Keys>, registry: Arc<Registry>) -> Result<Listener> {
    let listener =
        TcpListener::bind(addr).with_context(|| format!("binding the link listener on {addr}"))?;
    listener
        .set_nonblocking(true)
        .context("making the link listener non-blocking")?;
    let local_addr = listener.local_addr()?;
    let stop = Arc::new(AtomicBool::new(false));
    let fingerprint = keys.forward().fingerprint();
    let thread = {
        let stop = Arc::clone(&stop);
        std::thread::Builder::new()
            .name("link-listener".into())
            .spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((sock, peer)) => {
                            // The pre-auth cap before a thread: past it, a
                            // socket costs a close, never a thread.
                            let Some(slot) = registry.preauth_slot(ip_bucket(peer.ip())) else {
                                tracing::debug!(%peer, "link: no pre-auth slot for this address; closed");
                                continue;
                            };
                            let (registry, keys, stop) =
                                (Arc::clone(&registry), Arc::clone(&keys), Arc::clone(&stop));
                            let spawned =
                                std::thread::Builder::new().name("link-conn".into()).spawn(
                                    move || {
                                        if sock.set_nonblocking(false).is_err() {
                                            return;
                                        }
                                        let stopped = || stop.load(Ordering::Relaxed);
                                        let from = From::Tcp(peer);
                                        serve_connection(
                                            sock.into(),
                                            from,
                                            slot,
                                            &registry,
                                            &keys,
                                            &stopped,
                                        )
                                    },
                                );
                            if let Err(e) = spawned {
                                tracing::warn!(error = %e, "link: no thread for a connection");
                            }
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            std::thread::sleep(Duration::from_millis(100));
                        }
                        Err(e) => {
                            tracing::warn!(error = %e, "link: accept failed");
                            std::thread::sleep(Duration::from_millis(500));
                        }
                    }
                }
            })
            .context("spawning the link listener")?
    };
    tracing::info!(address = %local_addr, %fingerprint, "link: listening for machines");
    Ok(Listener {
        stop,
        thread: Some(thread),
        local_addr,
    })
}

fn refuse(tls: &mut Tls, id: Option<u64>, e: ApiError) {
    let _ = tls.send(&serde_json::to_string(&Response::err(id, e)).unwrap_or_default());
    tls.close();
}

/// What a connection says first, which is what it is for.
enum First {
    Hello(Box<Hello>),
    /// Which list of who belongs a computer holds, and nothing else: it
    /// trusts another key than this home's (node/who.rs).
    Who(Value),
    /// One request to an app (visits.rs).
    Visit,
}

/// Everything before admission (module doc): the first request's id and what
/// it says, checked, or the refusal already sent. A key that is `known` may
/// say a long one.
fn pre_admission(tls: &mut Tls, deadline: Instant, known: bool) -> Option<(u64, First)> {
    tls.set_max_line(if known { MAX_LINE } else { MAX_HELLO_LINE });
    let first = loop {
        match tls.recv() {
            Ok(Recv::Line(l)) => break l,
            Ok(Recv::Idle) if Instant::now() < deadline => continue,
            // Silent past the budget, closed, or a line past the limit.
            _ => {
                tls.close();
                return None;
            }
        }
    };
    let (req_id, p) = match Incoming::parse(&first) {
        Ok(Incoming::Request(Request { id, m, p })) if m == name::HELLO => (id, p),
        Ok(Incoming::Request(Request { id, m, p })) if known && m == name::WHO => {
            return Some((id, First::Who(p)))
        }
        Ok(Incoming::Request(Request { id, m, .. })) if m == name::VISIT => {
            return Some((id, First::Visit));
        }
        Ok(Incoming::Request(Request { id, .. })) => {
            refuse(
                tls,
                Some(id),
                ApiError::new(ErrorCode::BadRequest, "the first request must be `hello`"),
            );
            return None;
        }
        _ => {
            refuse(
                tls,
                None,
                ApiError::new(
                    ErrorCode::BadRequest,
                    "the first line must be a `hello` request",
                ),
            );
            return None;
        }
    };
    if let Some(v) = p
        .get("proto")
        .and_then(Value::as_u64)
        .filter(|v| *v != u64::from(PROTO))
    {
        let e = ApiError {
            supported: Some(PROTO),
            ..ApiError::new(
                ErrorCode::Version,
                format!(
                    "your home speaks link protocol {PROTO}, not {v}; it is daedalus-agent {}",
                    crate::VERSION
                ),
            )
        };
        refuse(tls, Some(req_id), e);
        return None;
    }
    let hello = serde_json::from_value::<Hello>(p)
        .map_err(|e| e.to_string())
        .and_then(|mut h| {
            // The name is read by whoever approves it: what hides or reorders
            // text goes, for a machine already in too, never the link.
            h.hostname = daedalus_core::joining::visible(&h.hostname);
            h.check().map(|()| h)
        });
    match hello {
        Ok(h) => Some((req_id, First::Hello(Box::new(h)))),
        Err(e) => {
            refuse(
                tls,
                Some(req_id),
                ApiError::new(ErrorCode::BadRequest, format!("hello: {e}")),
            );
            None
        }
    }
}

/// The same conversation as a talk over a computer's direct line
/// (controller/line.rs), under the same limits.
pub(crate) fn serve_line(
    talk: daedalus_core::net::line::Stream,
    registry: &Arc<Registry>,
    keys: &Arc<Keys>,
    stop: &Shutdown,
) {
    let from = From::Line(talk.held().peer);
    let Some(slot) = registry.preauth_slot(from.bucket()) else {
        return;
    };
    let stopped = || stop.is_stopped();
    serve_connection(Sock::Line(talk), from, slot, registry, keys, &stopped);
}

/// Where a connection comes from: an address, or the line of the computer
/// with this key.
#[derive(Clone, Copy)]
enum From {
    Tcp(SocketAddr),
    Line([u8; 32]),
}
impl From {
    /// What its limits are counted by. A line has no address: its key makes
    /// one out of a range that is nobody's (RFC 4193), so each computer
    /// counts for itself.
    fn bucket(self) -> std::net::IpAddr {
        match self {
            Self::Tcp(at) => ip_bucket(at.ip()),
            Self::Line(key) => {
                let mut made = [0; 16];
                made[0] = 0xfd;
                made[1..8].copy_from_slice(&key[..7]);
                Ipv6Addr::from(made).into()
            }
        }
    }
}
impl std::fmt::Display for From {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Tcp(at) => at.fmt(f),
            Self::Line(_) => f.write_str("its line"),
        }
    }
}

/// One machine's connection (module doc), holding the pre-auth `slot` taken
/// for it until it is admitted.
fn serve_connection(
    sock: Sock,
    peer: From,
    slot: PreauthSlot,
    registry: &Arc<Registry>,
    keys: &Arc<Keys>,
    stop: &dyn Fn() -> bool,
) {
    let bucket = peer.bucket();
    let limits = registry.limits;
    let deadline = Instant::now() + limits.preauth_budget;
    // The keys as this connection is served them, fixed now: its handshake
    // chooses among them, and what it chose is its key for good
    // (rotation.rs).
    let resolver = Arc::new(ConnResolver::new(keys.snapshot()));
    let config = match crate::link::tls::server_config_resolving(Arc::clone(&resolver) as _) {
        Ok(c) => c,
        Err(e) => {
            tracing::warn!(error = %e, "link: no TLS config for a connection");
            return;
        }
    };
    let mut tls = match Tls::server(sock, config, limits.preauth_budget) {
        Ok(t) => t,
        Err(e) => {
            tracing::debug!(%peer, error = %e, "link: handshake failed");
            return;
        }
    };
    let Some(key) = tls.peer_key() else {
        return;
    };
    let Some(served) = resolver.served() else {
        return;
    };
    // A line speaks for the computer that holds it and for no other.
    if matches!(peer, From::Line(held) if held != key) {
        tracing::warn!(node = %node_id_of(&key), "link: another computer's key over a line");
        return;
    }

    let known = registry.decided_key(&key);
    let hello = match pre_admission(&mut tls, deadline, known) {
        None => return,
        Some((id, First::Visit)) => return visit(tls, id, slot, registry, &key),
        Some((req_id, First::Hello(hello))) => (req_id, *hello),
        Some((req_id, First::Who(p))) => {
            let node = node_id_of(&key);
            tracing::info!(%peer, %node, "link: a computer asks who belongs");
            if !registry.may_speak(&key) {
                let e = ApiError::new(ErrorCode::Forbidden, "not a computer of this home");
                return refuse(&mut tls, Some(req_id), e);
            }
            let answer = match registry.answer_who(&key, p) {
                Ok((told, _)) => Response::ok(req_id, &told),
                Err(e) => Response::err(Some(req_id), e),
            };
            let _ = tls.send(&serde_json::to_string(&answer).unwrap_or_default());
            return tls.close_gracefully(CLOSE_LINGER);
        }
    };
    let (req_id, hello) = hello;
    // Unknown keys count against their address; a decided key never does.
    if !known && !registry.allow_unknown(bucket) {
        tracing::info!(%peer, node = %node_id_of(&key), "link: too many unknown keys from this address");
        return refuse(
            &mut tls,
            Some(req_id),
            busy("no more unknown computers from this address for now; try again in a few minutes"),
        );
    }
    let Ok(grant) = registry.opening(&key, &hello) else {
        // A temporary loss of authority is not a revocation notice. The
        // agent must not erase a valid installed profile on this refusal.
        return refuse(
            &mut tls,
            Some(req_id),
            busy("current machine enrollment unavailable"),
        );
    };
    let current = || registry.grants.current(&key, grant);
    let admission = registry.admit(key, hello, bucket, grant);
    drop(slot);
    let (id, conn_id, rx, queued) = match admission {
        Admission::Refuse(e) => {
            tracing::info!(%peer, node = %node_id_of(&key), reason = %e.msg, "link: refused");
            return refuse(&mut tls, Some(req_id), e);
        }
        Admission::Welcome {
            id,
            conn_id,
            rx,
            mut welcome,
            queued,
        } => {
            tracing::info!(%peer, node = %id, state = welcome.state.as_str(), "link: machine connected");
            welcome.controller.fingerprint = served.fingerprint.clone();
            if welcome.state == NodeState::Approved {
                welcome.jobs = registry.jobs_at(&served.fingerprint);
            }
            // Where the home's pages are. Those of a home without a domain open
            // on each computer among its apps, under a name of its own there.
            let own =
                |h: &String| !h.ends_with(".localhost") && !crate::controller::home::no_domain();
            welcome.app_url = std::env::var("DAEDALUS_WEB_HOST")
                .ok()
                .filter(own)
                .map(|h| format!("https://{h}"));
            let ours = keys.served(&served.fingerprint);
            if let (true, Some(ours)) = (grant.waits(), ours) {
                let ours = ours.public_key().to_bytes();
                // Two rows never show the same digits: who tries keys until
                // theirs match a neighbour's is drawn new ones instead.
                for _ in 0..CODE_DRAWS {
                    let Some((nonce, code)) = registry.grants.pairing(&key, &ours) else {
                        break;
                    };
                    if registry.show_code(&id, conn_id, code) {
                        welcome.pairing = Some(nonce);
                        break;
                    }
                }
            }
            if !current()
                || tls
                    .send(
                        &serde_json::to_string(&Response::ok(req_id, &welcome)).unwrap_or_default(),
                    )
                    .is_err()
            {
                registry.detach(&id, conn_id);
                return;
            }
            (id, conn_id, rx, queued)
        }
    };
    tls.set_max_line(MAX_LINE);
    // Counted while it lives, by the key it was served (rotation.rs).
    let _counted = keys.connection(&served);

    let why = converse(
        &mut tls, registry, &id, conn_id, &rx, queued, keys, &served, stop, current, &key, grant,
    );
    // Cut by the controller (a revocation, a key decided for another): the
    // machine must read why before the connection goes (`close_gracefully`).
    if why == CLOSED_BY_CONTROLLER {
        tls.close_gracefully(CLOSE_LINGER);
    } else {
        tls.close();
    }
    registry.detach(&id, conn_id);
    crate::service::faults::link_closed(why);
    tracing::info!(%peer, node = %id, why, "link: machine left");
}

/// One request from a phone of the home to an app of it, or from one that is
/// about to join: its owner said yes, and it may ask for its way in alone.
fn visit(mut tls: Tls, id: u64, slot: PreauthSlot, registry: &Arc<Registry>, key: &[u8; 32]) {
    let member = |registry: &Registry| registry.may_speak(key) || registry.grants.phone(key);
    let joins = !member(registry);
    let may = |registry: &Registry| member(registry) || registry.phone_joins(key);
    if !may(registry) {
        let no = ApiError::new(ErrorCode::Forbidden, "this phone is not in your home");
        return refuse(&mut tls, Some(id), no);
    }
    let Some(line) = registry.line() else {
        let no = ApiError::new(ErrorCode::Unavailable, "your home opens no apps to phones");
        return refuse(&mut tls, Some(id), no);
    };
    drop(slot);
    let yes = serde_json::to_string(&Response::ok(id, &())).unwrap_or_default();
    let Ok(stream) = tls.send(&yes).and_then(|()| Stream::new(tls)) else {
        return;
    };
    let over = AtomicBool::new(false);
    std::thread::scope(|s| {
        // One that is removed loses what it has open, too.
        let watch = s.spawn(|| {
            while !over.load(Ordering::Acquire) {
                std::thread::park_timeout(WAITING_CHECK);
                if !may(registry) {
                    let _ = stream.shutdown(std::net::Shutdown::Both);
                    return;
                }
            }
        });
        line.phone(Sock::Tls(stream.clone()), joins);
        over.store(true, Ordering::Release);
        watch.thread().unpark();
    });
}

/// The connection after `hello`, until it ends; says why it ended. While a
/// rotation runs that retires the key it was `served`, it is sent the
/// rotation's statement once (rotation.rs).
#[allow(clippy::too_many_arguments)]
fn converse(
    tls: &mut Tls,
    registry: &Registry,
    id: &str,
    conn_id: u64,
    rx: &Receiver<Out>,
    queued: Vec<Command>,
    keys: &Keys,
    served: &Served,
    stop: &dyn Fn() -> bool,
    current: impl Fn() -> bool,
    key: &[u8; 32],
    grant: super::grants::Binding,
) -> &'static str {
    const EXPIRED: &str = "machine enrollment no longer current";
    let waits = grant.waits();
    let mut checked: Option<Instant> = None;
    let mut current = || {
        if waits && checked.is_some_and(|at| at.elapsed() < WAITING_CHECK) {
            return true;
        }
        checked = Some(Instant::now());
        current()
    };
    let (mut window, mut lines) = (Instant::now(), 0);
    for c in queued {
        if !current() {
            return EXPIRED;
        }
        let rid = registry.next_request.fetch_add(1, Ordering::Relaxed);
        if tls
            .send(&Asked::Command.line(rid, &CommandParams { command: c }))
            .is_err()
        {
            return "a write failed";
        }
    }
    let limits = registry.limits;
    let opened = Instant::now();
    let mut heard = Instant::now();
    let mut said = Instant::now();
    let mut rotation_sent: Option<u64> = None;
    let mut asked_who = false;
    let mut kept: Option<Instant> = None;
    loop {
        if stop() {
            return "your home is stopping";
        }
        if !current() {
            return EXPIRED;
        }
        loop {
            match rx.try_recv() {
                Ok(Out::Line(l)) => {
                    if !current() {
                        return EXPIRED;
                    }
                    if tls.send(&l).is_err() {
                        return "a write failed";
                    }
                    said = Instant::now();
                }
                Ok(Out::Close) => return CLOSED_BY_CONTROLLER,
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => return "replaced",
            }
        }
        // A pending key pushes nothing it could need a long line for: it
        // gets the hello's limit until it is approved.
        let pending = registry.is_pending(id);
        tls.set_max_line(if pending { MAX_HELLO_LINE } else { MAX_LINE });
        if pending && opened.elapsed() > limits.pending_ttl {
            return "pending past its time; it may connect again";
        }
        // A rotation under way reaches a machine under the old key once, and
        // by the list where it keeps one.
        let by_word = asked_who || opened.elapsed() < WHO_FIRST;
        if let (false, None, Some(st)) = (
            by_word,
            rotation_sent,
            served
                .statement
                .clone()
                .or_else(|| keys.statement_for(&served.fingerprint)),
        ) {
            let rid = registry.next_request.fetch_add(1, Ordering::Relaxed);
            if !current() {
                return EXPIRED;
            }
            if tls.send(&Asked::Rotate.line(rid, &st)).is_err() {
                return "a write failed";
            }
            tracing::info!(node = id, "link: sent the controller key rotation");
            rotation_sent = Some(rid);
            said = Instant::now();
        }
        if said.elapsed() >= limits.heartbeat {
            if tls.send(wire::HB_LINE).is_err() {
                return "a write failed";
            }
            said = Instant::now();
        }
        match tls.recv() {
            Ok(Recv::Line(line)) => {
                if waits {
                    if window.elapsed() > WAITING_WINDOW {
                        (window, lines) = (Instant::now(), 0);
                    }
                    lines += 1;
                    if lines > WAITING_LINES {
                        return "a waiting machine sent too many messages";
                    }
                }
                if !current() {
                    return EXPIRED;
                }
                heard = Instant::now();
                let incoming = Incoming::parse(&line);
                if waits {
                    // It may show it is alive and answer the rotation of the
                    // key it pins. Nothing else it says is read.
                    match incoming {
                        Ok(Incoming::Event { e, .. }) if e == name::HB => {}
                        Ok(Incoming::Answer { id: Some(req), .. })
                            if rotation_sent == Some(req) => {}
                        _ => return "not a waiting machine's message",
                    }
                    registry.record(id, conn_id, name::HB, Value::Null);
                    continue;
                }
                if let super::grants::Binding::Device { key, exchange } = grant {
                    // The iOS light client reports its own documents and can
                    // leave. Never forward device traffic to machine handlers.
                    match incoming {
                        Ok(Incoming::Event { e, p })
                            if matches!(e.as_str(), name::STATUS | name::TELEMETRY | name::HB) =>
                        {
                            let said_more = e != name::HB;
                            if registry
                                .grants
                                .device_report(&key, &exchange, || {
                                    registry.record(id, conn_id, &e, p)
                                })
                                .is_err()
                            {
                                return EXPIRED;
                            }
                            if said_more || kept.is_none_or(|t| t.elapsed() >= KEEP_EVERY) {
                                kept = Some(Instant::now());
                                registry.keep_phone(id, &exchange);
                            }
                        }
                        Ok(Incoming::Request(Request { id: rid, m, .. })) if m == name::LEAVE => {
                            if registry.grants.leave_device(&key, &exchange).is_err() {
                                return EXPIRED;
                            }
                            let reply = Response::ok(rid, &serde_json::json!({}));
                            if tls
                                .send(&serde_json::to_string(&reply).unwrap_or_default())
                                .is_err()
                            {
                                return "a write failed";
                            }
                            return CLOSED_BY_CONTROLLER;
                        }
                        Ok(Incoming::Answer { id: Some(req), .. })
                            if rotation_sent == Some(req) => {}
                        _ => return "not a light link message",
                    }
                    continue;
                }
                match incoming {
                    Ok(Incoming::Event { e, p }) => registry.record(id, conn_id, &e, p),
                    Ok(Incoming::Answer {
                        id: Some(req),
                        result,
                    }) => {
                        registry.record(id, conn_id, name::HB, Value::Null);
                        if rotation_sent == Some(req) {
                            match &result {
                                Ok(_) => tracing::info!(
                                    node = id,
                                    "link: the machine re-pinned to the new controller key"
                                ),
                                Err(e) => {
                                    tracing::warn!(node = id, error = %e.msg, "link: the machine refused the key rotation")
                                }
                            }
                        }
                        registry.ack(id, conn_id, req, result.map(|_| ()));
                    }
                    Ok(Incoming::Request(Request { id: rid, m, .. }))
                        if m == name::LEAVE && registry.is_approved(id) =>
                    {
                        // Heard and acknowledged, and the machine closes once
                        // it has the answer; or nobody heard it, and the
                        // machine is told so.
                        let line = match registry.left(id) {
                            Ok(()) => Response::ok(rid, &serde_json::json!({})),
                            Err(e) => Response::err(Some(rid), e),
                        };
                        if tls
                            .send(&serde_json::to_string(&line).unwrap_or_default())
                            .is_err()
                        {
                            return "a write failed";
                        }
                        said = Instant::now();
                    }
                    Ok(Incoming::Request(Request { id: rid, m, p })) if m == name::TUNNEL => {
                        let line = match registry.tunnel(id, key, grant, p) {
                            Ok(remote) => Response::ok(rid, &remote),
                            Err(e) => Response::err(Some(rid), e),
                        };
                        if tls
                            .send(&serde_json::to_string(&line).unwrap_or_default())
                            .is_err()
                        {
                            return "a write failed";
                        }
                        // The VPN took its time; the machine was not silent.
                        said = Instant::now();
                        heard = said;
                    }
                    Ok(Incoming::Request(Request { id: rid, m, p })) if m == name::LINE => {
                        let line = match registry.tell_line(id, key, p) {
                            Ok(told) => Response::ok(rid, &told),
                            Err(e) => Response::err(Some(rid), e),
                        };
                        if tls
                            .send(&serde_json::to_string(&line).unwrap_or_default())
                            .is_err()
                        {
                            return "a write failed";
                        }
                        said = Instant::now();
                    }
                    Ok(Incoming::Request(Request { id: rid, m, p })) if m == name::WHO => {
                        let line = match registry.hear_who(id, conn_id, key, p) {
                            Ok(told) => {
                                asked_who = true;
                                Response::ok(rid, &told)
                            }
                            Err(e) => Response::err(Some(rid), e),
                        };
                        if tls
                            .send(&serde_json::to_string(&line).unwrap_or_default())
                            .is_err()
                        {
                            return "a write failed";
                        }
                        said = Instant::now();
                    }
                    Ok(Incoming::Request(Request { id: rid, m, p })) if m == name::MEETING => {
                        let line = match registry.show_meeting(id, p) {
                            Ok(shown) => Response::ok(rid, &shown),
                            Err(e) => Response::err(Some(rid), e),
                        };
                        if tls
                            .send(&serde_json::to_string(&line).unwrap_or_default())
                            .is_err()
                        {
                            return "a write failed";
                        }
                        // The meeting server took its time.
                        said = Instant::now();
                        heard = said;
                    }
                    Ok(Incoming::Request(Request { id: rid, m, p }))
                        if m == name::POLICY_REQUEST =>
                    {
                        // The machine's own settings, asked for: only an
                        // approved machine's, and only what `PolicyRequest`
                        // names (registry.rs `policy_request`).
                        registry.record(id, conn_id, name::HB, Value::Null);
                        let answer = if !registry.is_approved(id) {
                            Err(ApiError::new(
                                ErrorCode::Unavailable,
                                "this computer is not approved",
                            ))
                        } else {
                            serde_json::from_value::<wire::PolicyRequest>(p)
                                .map_err(|e| {
                                    ApiError::new(
                                        ErrorCode::BadRequest,
                                        format!("policy_request: {e}"),
                                    )
                                })
                                .and_then(|req| registry.policy_request(id, &req))
                        };
                        let line = match answer {
                            Ok(()) => Response::ok(rid, &wire::Accepted { accepted: true }),
                            Err(e) => Response::err(Some(rid), e),
                        };
                        if tls
                            .send(&serde_json::to_string(&line).unwrap_or_default())
                            .is_err()
                        {
                            return "a write failed";
                        }
                        said = Instant::now();
                    }
                    Ok(Incoming::Request(Request { id: rid, m, .. })) => {
                        registry.record(id, conn_id, name::HB, Value::Null);
                        let e = ApiError::new(
                            ErrorCode::UnknownMethod,
                            format!(
                                "no method `{}` on your home",
                                m.chars().take(64).collect::<String>()
                            ),
                        );
                        if tls
                            .send(
                                &serde_json::to_string(&Response::err(Some(rid), e))
                                    .unwrap_or_default(),
                            )
                            .is_err()
                        {
                            return "a write failed";
                        }
                    }
                    Ok(Incoming::Answer { id: None, .. }) => {}
                    Err(e) => {
                        tracing::debug!(node = id, error = %e, "link: a line that is not a message")
                    }
                }
            }
            Ok(Recv::Idle) => {}
            Ok(Recv::Closed) => return "closed by the computer",
            Err(_) => return "the connection failed",
        }
        if heard.elapsed() > limits.dead_after {
            return "silent past the dead line";
        }
    }
}
