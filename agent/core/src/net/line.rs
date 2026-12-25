//! The direct line between two computers, over iroh: hole punching where the
//! routers allow it, our own relay where not. The only file of the agent that
//! knows iroh; net.rs's `Dialer` is where the rest will meet it.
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
//! Blocking, like the rest of the agent; iroh's async runtime stays inside.

use std::io::{self, Read, Write};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{ensure, Context, Result};
use iroh::{
    endpoint::{presets, Connection, RecvStream, SendStream},
    tls::CaTlsConfig,
    Endpoint, EndpointAddr, EndpointId, RelayConfig, RelayMap, RelayMode, RelayProtocolVersion,
    RelayUrl, SecretKey, TransportAddr,
};
use serde::{Deserialize, Serialize};
use tokio::{runtime::Runtime, time::timeout};

use crate::identity::Identity;
use crate::meeting::{
    address::{Address, Reach},
    join,
    signed::{self, Bytes32},
};

/// The kind of address this transport writes (`Reach::kind`).
pub const KIND: &str = "iroh/1";
/// What the two agree to speak, and what their proofs are for.
const LINE: &[u8] = b"line/1";
const DIALS: &[u8] = b"dials";
const ANSWERS: &[u8] = b"answers";
/// The longest proof, in bytes.
const MAX: usize = 1024;

/// One of the home's relays, and this computer's pass to it.
#[derive(Clone)]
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
    runtime: Arc<Runtime>,
    endpoint: Endpoint,
    id: Identity,
}

impl Line {
    pub fn start(id: &Identity, setup: Setup) -> Result<Self> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("line")
            .enable_all()
            .build()?;
        let relays = setup.relays.iter().map(Relay::config);
        let relays = relays.collect::<Result<RelayMap>>()?;
        let roots = setup.roots.into_iter().map(Into::into);
        let endpoint = runtime.block_on(
            Endpoint::builder(presets::Minimal)
                .secret_key(SecretKey::from_bytes(&setup.address_key))
                .alpns(vec![LINE.to_vec()])
                .ca_tls_config(CaTlsConfig::default().with_extra_roots(roots))
                .relay_mode(RelayMode::Custom(relays))
                // Before it, a relay could use this computer's signature at
                // another relay.
                .min_relay_protocol_version(RelayProtocolVersion::V3)
                .bind(),
        )?;
        Ok(Self {
            runtime: Arc::new(runtime),
            endpoint,
            id: id.clone(),
        })
    }

    /// What a pass to a relay names (`pass::For::Line`).
    pub fn address(&self) -> String {
        self.endpoint.id().to_string()
    }

    /// Waits until a relay has let this computer in.
    pub fn online(&self, wait: Duration) -> bool {
        self.runtime
            .block_on(async { timeout(wait, self.endpoint.online()).await })
            .is_ok()
    }

    /// Where it is reached now, for `Address::sign`.
    pub fn reach(&self) -> Reach {
        let at = self.endpoint.addr();
        let mut reach = Reach {
            kind: KIND.into(),
            address: at.id.to_string(),
            relays: vec![],
            direct: vec![],
        };
        for one in at.addrs {
            match one {
                TransportAddr::Relay(url) => reach.relays.push(url.to_string()),
                TransportAddr::Ip(ip) => reach.direct.push(ip.to_string()),
                _ => {}
            }
        }
        reach
    }

    /// Adds a relay, or a newer pass to one.
    pub fn set_relay(&self, relay: &Relay) -> Result<()> {
        let config = Arc::new(relay.config()?);
        self.runtime
            .block_on(self.endpoint.insert_relay(config.url.clone(), config));
        Ok(())
    }

    /// Calls the computer that signed `to`.
    pub fn dial(&self, to: &Address, wait: Duration) -> Result<Stream> {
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
            self.prove(&connection, DIALS, &mut tx).await?;
            let key = peer(&connection, ANSWERS, &mut rx).await?;
            ensure!(key == to.key.0, "another computer answered");
            Ok((connection, tx, rx))
        };
        let made = self
            .runtime
            .block_on(async { timeout(wait, call).await })
            .context("the other computer does not answer")??;
        Ok(self.stream(made, to.key.0))
    }

    /// The next caller whose key `known` accepts. A stranger is told nothing,
    /// not even whose computer this is, and costs an error: call it again.
    pub fn accept(&self, known: impl Fn(&[u8; 32]) -> bool) -> Result<Stream> {
        self.runtime.block_on(async {
            let calling = self.endpoint.accept().await.context("the line is closed")?;
            let answer = async {
                let connection = calling.await?;
                let (mut tx, mut rx) = connection.accept_bi().await?;
                let key = peer(&connection, DIALS, &mut rx).await?;
                if !known(&key) {
                    connection.close(1u32.into(), b"");
                    anyhow::bail!("a computer that is not known here");
                }
                self.prove(&connection, ANSWERS, &mut tx).await?;
                Ok(((connection, tx, rx), key))
            };
            let (made, key) = timeout(Duration::from_secs(10), answer)
                .await
                .context("a caller that said nothing")??;
            Ok(self.stream(made, key))
        })
    }

    async fn prove(&self, on: &Connection, part: &[u8], tx: &mut SendStream) -> Result<()> {
        let key = Bytes32(self.id.public_key().to_bytes());
        let text = signed::sign(&self.id, LINE, &bound(on, part)?, &Proof { key })?;
        tx.write_all(&u16::try_from(text.len())?.to_be_bytes())
            .await?;
        tx.write_all(text.as_bytes()).await?;
        Ok(())
    }

    fn stream(&self, made: (Connection, SendStream, RecvStream), peer: [u8; 32]) -> Stream {
        let (connection, tx, rx) = made;
        Stream {
            runtime: self.runtime.clone(),
            connection,
            tx,
            rx,
            peer,
        }
    }

    pub fn close(self) {
        self.runtime.block_on(self.endpoint.close());
    }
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

/// One line, with the computer that holds `peer` at the other end.
pub struct Stream {
    runtime: Arc<Runtime>,
    connection: Connection,
    tx: SendStream,
    rx: RecvStream,
    pub peer: [u8; 32],
}
impl Stream {
    /// `Some(true)` when no relay is in the way, `None` between two paths.
    pub fn direct(&self) -> Option<bool> {
        let paths = self.connection.paths();
        let used = paths.iter().find(|p| p.is_selected())?;
        Some(!used.is_relay())
    }
    /// No more will be written; waits until the other side has it all.
    pub fn finish(&mut self) -> io::Result<()> {
        self.tx.finish()?;
        let _ = self.runtime.block_on(self.tx.stopped());
        Ok(())
    }
}
impl Read for Stream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let read = self.runtime.block_on(self.rx.read(buf))?;
        Ok(read.unwrap_or(0))
    }
}
impl Write for Stream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        Ok(self.runtime.block_on(self.tx.write(buf))?)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
