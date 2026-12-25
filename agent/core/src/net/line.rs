//! The direct line between two computers, over iroh: hole punching where the
//! routers allow it, our own relay where not. The only file of the agent that
//! knows iroh; the rest sees a `Held` and its `Stream`s.
//!
//! **Whose servers.** Only the relays the host names. iroh's defaults (its
//! maker's relays and address book) are never on: the endpoint starts from
//! the preset without them.
//!
//! **Who is who.** iroh has a key of its own, which is only an address here
//! and may change with any start or any version (iroh 2.0 changes its kind).
//! After iroh's own handshake each side signs, with its computer's key, a
//! value both derive from that very connection. So a note with somebody
//! else's address leads nowhere, and a relay that lies has no line.
//!
//! **Who may speak.** The answering side asks one question, `Speaks`, as soon
//! as a caller has proved its key and before it reads anything else, and asks
//! it again for as long as the line is open. A computer that may no longer
//! speak is not heard from that moment, and its line is closed.
//!
//! **One line, many talks.** Two computers hold one line. Everything they say
//! goes over it, each talk in a `Stream` of its own that begins with a short
//! name of what it is for. A slow one does not hold up the others.
//!
//! Blocking, like the rest of the agent; iroh's async runtime stays inside,
//! one for the process, made at the first line and never without one.

use std::collections::HashMap;
use std::future::Future;
use std::io::{self, Read, Write};
use std::net::Shutdown;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex, OnceLock};
use std::time::Duration;

use anyhow::{ensure, Context, Result};
use iroh::{
    endpoint::{
        presets, Connection, Incoming, IncomingAddr, QuicTransportConfig, RecvStream, SendStream,
    },
    tls::CaTlsConfig,
    Endpoint, EndpointAddr, EndpointId, RelayConfig, RelayMap, RelayMode, RelayProtocolVersion,
    RelayUrl, SecretKey, TransportAddr, Watcher,
};
use serde::{Deserialize, Serialize};
use tokio::{
    runtime::Runtime,
    sync::{watch, Semaphore},
    time::{sleep, timeout},
};

use crate::identity::Identity;
use crate::meeting::{
    address::{Address, Reach},
    join,
    signed::{self, Bytes32},
};
use crate::util::LockExt;

/// The kind of address this transport writes (`Reach::kind`).
pub const KIND: &str = "iroh/1";
/// What the two agree to speak, and what their proofs are for.
const LINE: &[u8] = b"line/1";
const DIALS: &[u8] = b"dials";
const ANSWERS: &[u8] = b"answers";
/// The longest proof, in bytes.
const MAX: usize = 1024;
/// The longest name of a talk.
const NAME: usize = 32;
/// The most addresses of its own a computer writes in its note.
const DIRECT: usize = 16;

/// Each side says at least this often that it is there, and a line that
/// heard nothing for `GONE` is over. QUIC counts from its own next beat, so a
/// computer that sleeps is off within the sum of the two.
const BEAT: Duration = Duration::from_secs(3);
pub const GONE: Duration = Duration::from_secs(8);
/// How long a caller has to prove its key, and a talk to say its name.
const PROVE: Duration = Duration::from_secs(10);
/// The callers that are proving themselves at once: in all, and from one
/// address.
const PROVING: usize = 32;
const PROVING_EACH: usize = 4;
/// How often a held line's computer is asked about again.
const RECHECK: Duration = Duration::from_millis(500);
/// What this side may still say to a computer that may no longer speak: that
/// it was removed.
const LAST_WORD: Duration = Duration::from_secs(1);
/// The talks the other side may have open at once.
const TALKS: u32 = 64;

fn runtime() -> Result<&'static Runtime> {
    static ONE: OnceLock<Runtime> = OnceLock::new();
    if let Some(one) = ONE.get() {
        return Ok(one);
    }
    let made = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("line")
        .enable_all()
        .build()?;
    // Two first lines at once: the loser's is dropped here, on no thread of
    // its own.
    Ok(ONE.get_or_init(|| made))
}

/// Whether the computer with this key may speak. It may block.
pub type Speaks = Arc<dyn Fn(&[u8; 32]) -> bool + Send + Sync>;

/// How a line goes now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum How {
    /// From one computer to the other, no relay between.
    Direct,
    /// Through the home's relay, which cannot read it.
    Relay,
}

/// One of the home's relays, and this computer's pass to it.
#[derive(Clone, PartialEq, Eq)]
pub struct Relay {
    pub url: String,
    pub pass: Option<String>,
}
impl Relay {
    fn config(&self) -> Result<RelayConfig> {
        let mut config = RelayConfig::from(self.url.parse::<RelayUrl>()?);
        config.auth_token = self.pass.clone();
        Ok(config)
    }
}

pub struct Setup {
    /// iroh's key: 32 random bytes, never the computer's own.
    pub address_key: [u8; 32],
    /// The UDP port to be called at without a relay; any free one for 0, or
    /// when this one is taken. `None` is by the relay alone.
    pub port: Option<u16>,
    pub relays: Vec<Relay>,
    /// Certificates (DER) to trust besides the public ones, for a relay on a
    /// private name.
    pub roots: Vec<Vec<u8>>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Proof {
    key: Bytes32,
}

/// This computer's end of all its lines.
pub struct Line {
    endpoint: Endpoint,
    id: Identity,
    /// The relays it was given, with the pass of now, whether it is at them
    /// this minute or not.
    relays: Mutex<Vec<Relay>>,
    old_pass: AtomicBool,
}

impl Line {
    pub fn start(id: &Identity, setup: Setup) -> Result<Self> {
        let endpoint = match bind(&setup, setup.port) {
            Err(e) if setup.port.is_some_and(|port| port != 0) => {
                tracing::warn!(
                    port = setup.port,
                    error = format!("{e:#}"),
                    "line: its port is not free, so it takes another"
                );
                bind(&setup, Some(0))?
            }
            bound => bound?,
        };
        let line = Self {
            endpoint,
            id: id.clone(),
            relays: Mutex::default(),
            old_pass: AtomicBool::new(false),
        };
        for relay in &setup.relays {
            line.keep(relay.url.parse()?, &relay.pass);
        }
        Ok(line)
    }
    fn keep(&self, url: RelayUrl, pass: &Option<String>) {
        let new = Relay {
            url: url.to_string(),
            pass: pass.clone(),
        };
        let mut relays = self.relays.lock_ok();
        match relays.iter_mut().find(|known| known.url == new.url) {
            Some(known) if known.pass != new.pass => {
                *known = new;
                self.old_pass.store(true, Ordering::Relaxed);
            }
            Some(_) => {}
            None => relays.push(new),
        }
    }

    /// What a pass to a relay names (`pass::For::Line`).
    pub fn address(&self) -> String {
        self.endpoint.id().to_string()
    }

    /// Waits until a relay has let this computer in.
    pub fn online(&self, wait: Duration) -> bool {
        let online = async { timeout(wait, self.endpoint.online()).await };
        runtime().is_ok_and(|r| r.block_on(online).is_ok())
    }

    /// Where it is reached, for `Address::sign`: its relays, and its own
    /// addresses of now.
    pub fn reach(&self) -> Reach {
        let at = self.endpoint.addr();
        let direct = at.addrs.iter().filter_map(|one| match one {
            TransportAddr::Ip(ip) => Some(ip.to_string()),
            _ => None,
        });
        Reach {
            kind: KIND.into(),
            address: at.id.to_string(),
            relays: self
                .relays
                .lock_ok()
                .iter()
                .map(|r| r.url.clone())
                .collect(),
            direct: direct.take(DIRECT).collect(),
        }
    }

    /// Adds a relay, or a newer pass to one (`old_pass`).
    pub fn set_relay(&self, relay: &Relay) -> Result<()> {
        let config = Arc::new(relay.config()?);
        self.keep(config.url.clone(), &relay.pass);
        runtime()?.block_on(self.endpoint.insert_relay(config.url.clone(), config));
        Ok(())
    }

    /// Whether a pass it was given later may not be the one it shows: iroh
    /// comes back to a relay with the pass it first went there with, for as
    /// long as it runs. Only a new start takes the new one.
    pub fn old_pass(&self) -> bool {
        self.old_pass.load(Ordering::Relaxed)
    }

    /// Whether the relay turned this computer away.
    pub fn refused(&self) -> bool {
        let now = self.endpoint.home_relay_status().get();
        now.iter().any(|relay| relay.auth_denied_reason().is_some())
    }

    /// Calls the computer at `to`. Who answers is in `Held::peer`, proved: the
    /// one that signed the note, or whoever has its address since.
    pub fn dial(&self, to: &Address, wait: Duration) -> Result<Held> {
        ensure!(to.reach.kind == KIND, "a line this version cannot make");
        let id: EndpointId = to.reach.address.parse()?;
        let mut at = EndpointAddr::new(id);
        for url in &to.reach.relays {
            at = at.with_relay_url(url.parse()?);
        }
        for ip in &to.reach.direct {
            at = at.with_ip_addr(ip.parse()?);
        }
        let call = async {
            let connection = self.endpoint.connect(at, LINE).await?;
            let (mut tx, mut rx) = connection.open_bi().await?;
            prove(&self.id, &connection, DIALS, &mut tx).await?;
            let key = peer(&connection, ANSWERS, &mut rx).await?;
            anyhow::Ok((connection, key))
        };
        let runtime = runtime()?;
        let _in = runtime.enter();
        let (connection, key) = runtime
            .block_on(async { timeout(wait, call).await })
            .context("the other computer does not answer")??;
        Ok(Held::new(connection, key))
    }

    /// Answers callers until the line is closed. Each that proves a key which
    /// `speaks` is handed to `on_line`, which must not block. A stranger is
    /// told nothing, not even whose computer this is.
    pub fn answer(
        &self,
        speaks: Speaks,
        on_line: impl Fn(Held) + Send + Sync + 'static,
    ) -> Result<()> {
        let (endpoint, id) = (self.endpoint.clone(), self.id.clone());
        let on_line = Arc::new(on_line);
        runtime()?.spawn(async move {
            let door = Door::default();
            while let Some(calling) = endpoint.accept().await {
                let Some(place) = door.place(&calling) else {
                    calling.ignore();
                    continue;
                };
                let (id, speaks, on_line) = (id.clone(), speaks.clone(), on_line.clone());
                tokio::spawn(async move {
                    let met = timeout(PROVE, met(&id, calling, &speaks)).await;
                    drop(place);
                    match met {
                        Ok(Ok(held)) => {
                            tokio::spawn(held.clone().keep_asking(speaks));
                            on_line(held);
                        }
                        Ok(Err(e)) => tracing::debug!(error = format!("{e:#}"), "line: refused"),
                        Err(_) => tracing::debug!("line: a caller that said nothing"),
                    }
                });
            }
        });
        Ok(())
    }

    pub fn close(&self) {
        if let Ok(runtime) = runtime() {
            runtime.block_on(self.endpoint.close());
        }
    }
}

fn bind(setup: &Setup, port: Option<u16>) -> Result<Endpoint> {
    let relays = setup.relays.iter().map(Relay::config);
    let relays = relays.collect::<Result<RelayMap>>()?;
    let roots = setup.roots.iter().cloned().map(Into::into);
    let transport = QuicTransportConfig::builder()
        .keep_alive_interval(BEAT)
        .default_path_keep_alive_interval(BEAT)
        .default_path_max_idle_timeout(GONE)
        .max_idle_timeout(Some(GONE.try_into()?))
        .max_concurrent_bidi_streams(TALKS.into())
        .max_concurrent_uni_streams(0u32.into())
        .datagram_receive_buffer_size(None)
        .build();
    let builder = Endpoint::builder(presets::Minimal)
        .secret_key(SecretKey::from_bytes(&setup.address_key))
        .alpns(vec![LINE.to_vec()])
        .transport_config(transport)
        .ca_tls_config(CaTlsConfig::default().with_extra_roots(roots))
        .relay_mode(RelayMode::Custom(relays))
        // Before it, a relay could use this computer's signature at another
        // relay.
        .min_relay_protocol_version(RelayProtocolVersion::V3);
    let builder = match port {
        Some(port) => builder.bind_addr(("0.0.0.0", port))?,
        None => builder.clear_ip_transports(),
    };
    Ok(runtime()?.block_on(builder.bind())?)
}

/// The callers that are proving themselves.
struct Door {
    all: Arc<Semaphore>,
    each: Arc<Mutex<HashMap<String, usize>>>,
}
impl Default for Door {
    fn default() -> Self {
        Self {
            all: Arc::new(Semaphore::new(PROVING)),
            each: Arc::default(),
        }
    }
}
struct Place {
    from: String,
    each: Arc<Mutex<HashMap<String, usize>>>,
    _one: tokio::sync::OwnedSemaphorePermit,
}
impl Drop for Place {
    fn drop(&mut self) {
        let mut each = self.each.lock_ok();
        if let Some(n) = each.get_mut(&self.from) {
            *n -= 1;
            if *n == 0 {
                each.remove(&self.from);
            }
        }
    }
}
impl Door {
    fn place(&self, calling: &Incoming) -> Option<Place> {
        let from = match calling.remote_addr() {
            IncomingAddr::Ip(at) => at.ip().to_string(),
            IncomingAddr::Relay { endpoint_id, .. } => endpoint_id.to_string(),
            _ => return None,
        };
        let one = self.all.clone().try_acquire_owned().ok()?;
        let mut each = self.each.lock_ok();
        let n = each.entry(from.clone()).or_default();
        if *n >= PROVING_EACH {
            return None;
        }
        *n += 1;
        drop(each);
        Some(Place {
            from,
            each: self.each.clone(),
            _one: one,
        })
    }
}

/// A caller, once it proved its key and `speaks` knows it.
async fn met(id: &Identity, calling: Incoming, speaks: &Speaks) -> Result<Held> {
    let connection = calling.await?;
    let (mut tx, mut rx) = connection.accept_bi().await?;
    let key = peer(&connection, DIALS, &mut rx).await?;
    if !asked(speaks, key).await {
        connection.close(1u32.into(), b"");
        anyhow::bail!("a computer that may not speak here");
    }
    prove(id, &connection, ANSWERS, &mut tx).await?;
    Ok(Held::new(connection, key))
}

/// The question, off the runtime's own threads. No answer is a no.
async fn asked(speaks: &Speaks, key: [u8; 32]) -> bool {
    let speaks = speaks.clone();
    let asked = tokio::task::spawn_blocking(move || speaks(&key)).await;
    asked.unwrap_or(false)
}

async fn prove(id: &Identity, on: &Connection, part: &[u8], tx: &mut SendStream) -> Result<()> {
    let key = Bytes32(id.public_key().to_bytes());
    let text = signed::sign(id, LINE, &bound(on, part)?, &Proof { key })?;
    tx.write_all(&u16::try_from(text.len())?.to_be_bytes())
        .await?;
    tx.write_all(text.as_bytes()).await?;
    Ok(())
}

/// A value of this connection alone, and the part its signer has in it.
fn bound(on: &Connection, part: &[u8]) -> Result<Vec<u8>> {
    let mut value = [0; 32];
    on.export_keying_material(&mut value, LINE, b"")
        .ok()
        .context("no value of this connection")?;
    let mut out = vec![];
    join(&mut out, &[part, &value]);
    Ok(out)
}

async fn peer(on: &Connection, part: &[u8], rx: &mut RecvStream) -> Result<[u8; 32]> {
    let mut length = [0; 2];
    rx.read_exact(&mut length).await?;
    let length = usize::from(u16::from_be_bytes(length));
    ensure!(length <= MAX, "not a proof");
    let mut text = vec![0; length];
    rx.read_exact(&mut text).await?;
    let text = std::str::from_utf8(&text)?;
    let proof: Proof = signed::open(text, MAX, LINE, &bound(on, part)?, |p: &Proof| p.key.0)?;
    Ok(proof.key.0)
}

type Talks = mpsc::Receiver<(String, Stream)>;

/// The line with one computer, held open. Clones are the same line. It ends by
/// `end`, or when nobody holds it, a stream of it or its `talks` any more.
#[derive(Clone)]
pub struct Held {
    connection: Connection,
    /// The key of the computer at the other end, proved.
    pub peer: [u8; 32],
    /// The other side may no longer speak: nothing of it is read.
    cut: Arc<watch::Sender<bool>>,
}
impl Held {
    fn new(connection: Connection, peer: [u8; 32]) -> Self {
        let cut = Arc::new(watch::Sender::new(false));
        Self {
            connection,
            peer,
            cut,
        }
    }

    async fn keep_asking(self, speaks: Speaks) {
        // Its own handle, or the line would never end by itself.
        let (connection, peer, cut) = (self.connection.weak_handle(), self.peer, self.cut.clone());
        drop(self);
        loop {
            sleep(RECHECK).await;
            match connection.upgrade() {
                Some(c) if c.close_reason().is_none() => {}
                _ => return,
            }
            if !asked(&speaks, peer).await {
                break;
            }
        }
        cut.send_replace(true);
        sleep(LAST_WORD).await;
        if let Some(connection) = connection.upgrade() {
            connection.close(1u32.into(), b"");
        }
    }

    /// `None` between two paths.
    pub fn how(&self) -> Option<How> {
        let paths = self.connection.paths();
        let used = paths.iter().find(|p| p.is_selected())?;
        Some(if used.is_relay() {
            How::Relay
        } else {
            How::Direct
        })
    }

    pub fn ended(&self) -> bool {
        *self.cut.borrow() || self.connection.close_reason().is_some()
    }

    pub fn end(&self) {
        self.connection.close(0u32.into(), b"");
    }

    /// A new talk, for `what`. The other side hears of it with its first
    /// bytes.
    pub fn open(&self, what: &str, within: Duration) -> io::Result<Stream> {
        let name = u8::try_from(what.len()).ok().filter(|n| *n > 0);
        let name = name.filter(|n| usize::from(*n) <= NAME);
        let name = name.ok_or(io::ErrorKind::InvalidInput)?;
        let open = async {
            let (mut tx, rx) = self.connection.open_bi().await.map_err(gone)?;
            let mut head = vec![name];
            head.extend_from_slice(what.as_bytes());
            tx.write_all(&head).await.map_err(gone)?;
            Ok(Stream::new(self.clone(), tx, rx))
        };
        let runtime = runtime().map_err(io::Error::other)?;
        runtime.block_on(async {
            match timeout(within, open).await {
                Ok(opened) => opened,
                Err(_) => Err(io::ErrorKind::TimedOut.into()),
            }
        })
    }

    /// The talks the other side opens, until the line ends. One that does not
    /// say what it is for is dropped.
    pub fn talks(&self) -> Result<Talks> {
        let (tx, rx) = mpsc::channel();
        let held = self.clone();
        runtime()?.spawn(async move {
            while let Ok((send, mut recv)) = held.connection.accept_bi().await {
                let (held, tx) = (held.clone(), tx.clone());
                tokio::spawn(async move {
                    let named = timeout(PROVE, name(&mut recv)).await;
                    if let (Ok(Some(name)), false) = (named, held.ended()) {
                        let _ = tx.send((name, Stream::new(held, send, recv)));
                    }
                });
            }
        });
        Ok(rx)
    }
}

async fn name(rx: &mut RecvStream) -> Option<String> {
    let mut length = [0];
    rx.read_exact(&mut length).await.ok()?;
    let length = usize::from(length[0]);
    if length == 0 || length > NAME {
        return None;
    }
    let mut name = vec![0; length];
    rx.read_exact(&mut name).await.ok()?;
    String::from_utf8(name).ok()
}

/// Every end of a line is the connection's, never a wait that ran out:
/// `TimedOut` is what a caller's own timeout says.
fn gone(e: impl std::fmt::Display) -> io::Error {
    io::Error::new(
        io::ErrorKind::ConnectionReset,
        format!("the line ended ({e})"),
    )
}

/// One talk over a line, with what the link and the pipes use of a
/// `TcpStream`: blocking reads and writes under the talk's timeouts (a
/// timeout is `WouldBlock`, as a socket's is), half-closes, and clones that
/// share it.
#[derive(Clone)]
pub struct Stream(Arc<Talk>);

struct Talk {
    held: Held,
    tx: Mutex<SendStream>,
    rx: Mutex<RecvStream>,
    read_timeout: Mutex<Option<Duration>>,
    write_timeout: Mutex<Option<Duration>>,
    /// `shutdown(Read)`: reads end, as a socket's do.
    deaf: watch::Sender<bool>,
    finished: AtomicBool,
}

/// `what`, unless `limit` passes first.
async fn within<T>(
    limit: Option<Duration>,
    what: impl Future<Output = io::Result<T>>,
) -> io::Result<T> {
    match limit {
        None => what.await,
        Some(limit) => match timeout(limit, what).await {
            Ok(done) => done,
            Err(_) => Err(io::ErrorKind::WouldBlock.into()),
        },
    }
}

impl Stream {
    fn new(held: Held, tx: SendStream, rx: RecvStream) -> Self {
        Self(Arc::new(Talk {
            held,
            tx: Mutex::new(tx),
            rx: Mutex::new(rx),
            read_timeout: Mutex::default(),
            write_timeout: Mutex::default(),
            deaf: watch::Sender::new(false),
            finished: AtomicBool::new(false),
        }))
    }

    pub fn held(&self) -> &Held {
        &self.0.held
    }

    pub fn set_read_timeout(&self, d: Option<Duration>) -> io::Result<()> {
        *self.0.read_timeout.lock_ok() = d;
        Ok(())
    }

    pub fn set_write_timeout(&self, d: Option<Duration>) -> io::Result<()> {
        *self.0.write_timeout.lock_ok() = d;
        Ok(())
    }

    /// `Write`: say goodbye, reads go on. `Read`: reads end, and any reader
    /// waiting returns. `Both`: both.
    pub fn shutdown(&self, how: Shutdown) -> io::Result<()> {
        if matches!(how, Shutdown::Read | Shutdown::Both) {
            self.0.deaf.send_replace(true);
        }
        if matches!(how, Shutdown::Write | Shutdown::Both)
            && !self.0.finished.swap(true, Ordering::SeqCst)
        {
            self.0.tx.lock_ok().finish().map_err(gone)?;
        }
        Ok(())
    }
}

impl Read for Stream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let talk = &*self.0;
        let limit = *talk.read_timeout.lock_ok();
        let mut rx = talk.rx.lock_ok();
        let (mut deaf, mut cut) = (talk.deaf.subscribe(), talk.held.cut.subscribe());
        let read = async {
            tokio::select! {
                // In this order: what a computer that may not speak sent is
                // not read, even when it is here already.
                biased;
                _ = cut.wait_for(|cut| *cut) => Err(gone("removed")),
                _ = deaf.wait_for(|deaf| *deaf) => Ok(0),
                read = rx.read(buf) => Ok(read.map_err(gone)?.unwrap_or(0)),
            }
        };
        runtime()
            .map_err(io::Error::other)?
            .block_on(within(limit, read))
    }
}

impl Write for Stream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let limit = *self.0.write_timeout.lock_ok();
        let mut tx = self.0.tx.lock_ok();
        let write = async { tx.write(buf).await.map_err(gone) };
        runtime()
            .map_err(io::Error::other)?
            .block_on(async { within(limit, write).await })
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
