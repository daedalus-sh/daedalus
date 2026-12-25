//! The joining side's whole conversation, one step at a time (the messages:
//! this module's parent, then `crate::invitation`). Its holder, the phone's
//! app or a computer's, posts each body to its path and hands the answer
//! back; it never sees the ticket's secret, the tunnel's key or the
//! invitation apart.
use super::{device_name, Answer, Asking, Claiming, PickUp, Ticket};
use super::{ASK, CHALLENGE, CLAIM, PICK_UP, REDEEM};
use crate::{
    identity::Identity,
    invitation::{Attempt, Challenge, Invitation, Pending, Purpose, Receipt},
    wireguard::WireguardConfig,
};
use anyhow::{Context, Result};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use rand_core::{OsRng, RngCore};
use serde::{de::DeserializeOwned, Serialize};
use sha2::{Digest, Sha256};
use std::net::SocketAddrV4;
use std::time::{SystemTime, UNIX_EPOCH};
use zeroize::Zeroizing;

/// What to post, and where at the box.
pub struct Send {
    pub path: &'static str,
    pub body: String,
}
pub enum Next {
    Send {
        send: Send,
        /// The six digits both sides show, once there are any.
        digits: Option<String>,
        /// The owner has not answered: post it after a pause.
        wait: bool,
    },
    Declined,
    Done(Box<Joined>),
}
/// A device the box let in.
pub struct Joined {
    pub site: String,
    /// The box's key, as identity.rs writes a fingerprint.
    pub pin: String,
    pub exchange: [u8; 32],
    /// This device's bearer token. The box holds its hash alone.
    pub token: Zeroizing<String>,
    pub id: Identity,
    /// The controller's link inside the tunnel, and the tunnel; None for a
    /// device that joined for the box's own network.
    pub tunnel: Option<(SocketAddrV4, WireguardConfig)>,
}

/// One join, with a key made for it alone.
pub struct Talk {
    /// The box's key, from the link: every later message is held to it.
    pin: [u8; 32],
    id: Identity,
    tunnel: tunnel::Key,
    step: Step,
}
enum Step {
    Asked(Asking, String),
    Claimed(Claiming),
    Waiting(PickUp),
    Offered(Box<Attempt>, String, Zeroizing<String>),
    Proved(Box<Pending>, [u8; 32], String, Zeroizing<String>),
}

fn now() -> Result<i64> {
    let at = SystemTime::now().duration_since(UNIX_EPOCH)?;
    Ok(at.as_secs().try_into()?)
}
fn send(path: &'static str, body: &impl Serialize) -> Result<Send> {
    let body = serde_json::to_string(body)?;
    Ok(Send { path, body })
}
fn read<T: DeserializeOwned>(answer: &str) -> Result<T> {
    // Never the text: it may hold the invitation.
    serde_json::from_str(answer).map_err(|_| anyhow::anyhow!("an unexpected answer"))
}

impl Talk {
    /// Start joining the box `link` names: its address, and what to post.
    /// `tunnel` asks for a way in from any network, where this OS builds one.
    pub fn begin(link: &str, name: &str, tunnel: bool) -> Result<(Self, String, Send)> {
        Self::with(Ticket::parse(link)?, Identity::generate(), name, tunnel)
    }

    /// The same with a ticket and a key that exist already.
    pub fn with(
        ticket: Ticket,
        id: Identity,
        name: &str,
        tunnel: bool,
    ) -> Result<(Self, String, Send)> {
        let name = device_name(name).context("this device has no name")?;
        let (app, pin) = (ticket.app.clone(), ticket.pin);
        let (ask, asking) = ticket.ask();
        let talk = Self {
            pin,
            id,
            tunnel: tunnel::key(tunnel)?,
            step: Step::Asked(asking, name),
        };
        Ok((talk, app, send(ASK, &ask)?))
    }

    /// The box's answer to what was last sent. Anything but the expected
    /// message, signed by the box the link named, ends the join.
    pub fn next(self, answer: &str) -> Result<(Next, Option<Self>)> {
        let Self {
            pin,
            id,
            tunnel,
            step,
        } = self;
        let plain = |send| Next::Send {
            send,
            digits: None,
            wait: false,
        };
        let (step, next) = match step {
            Step::Asked(asking, name) => {
                let peer = tunnel::peer(&tunnel);
                let (claim, claiming) = asking.claim(&id, &read(answer)?, peer, name)?;
                (Step::Claimed(claiming), plain(send(CLAIM, &claim)?))
            }
            Step::Claimed(claiming) => {
                let waiting = claiming.wait(&id, &read(answer)?)?;
                let next = Next::Send {
                    send: send(PICK_UP, &waiting.pick_up)?,
                    digits: Some(waiting.digits),
                    wait: true,
                };
                (Step::Waiting(waiting.pick_up), next)
            }
            Step::Waiting(pick_up) => match read(answer)? {
                Answer::Waiting => {
                    let next = Next::Send {
                        send: send(PICK_UP, &pick_up)?,
                        digits: None,
                        wait: true,
                    };
                    (Step::Waiting(pick_up), next)
                }
                Answer::Declined => return Ok((Next::Declined, None)),
                Answer::Approved { invitation } => {
                    let (step, send) = offer(&id, tunnel::peer(&tunnel), &pin, &invitation)?;
                    (step, plain(send))
                }
            },
            Step::Offered(attempt, site, token) => {
                let challenge: Challenge = read(answer)?;
                let exchange = challenge.exchange()?;
                let (proof, pending) = attempt.prove(&id, challenge, now()?)?;
                let step = Step::Proved(Box::new(pending), exchange, site, token);
                (step, plain(send(REDEEM, &proof)?))
            }
            Step::Proved(pending, exchange, site, token) => {
                let (pin, tunnel) = tunnel::accept(tunnel, *pending, answer)?;
                let joined = Joined {
                    site,
                    pin,
                    exchange,
                    token,
                    id,
                    tunnel,
                };
                return Ok((Next::Done(Box::new(joined)), None));
            }
        };
        let talk = Self {
            pin,
            id,
            tunnel,
            step,
        };
        Ok((next, Some(talk)))
    }
}

/// The owner said yes: the invitation must be for this key, by the box the
/// link named, with a tunnel if one was asked for. This device makes its own
/// token and sends only its hash.
fn offer(
    id: &Identity,
    peer: Option<String>,
    pin: &[u8; 32],
    invitation: &str,
) -> Result<(Step, Send)> {
    let invite: Invitation = read(invitation)?;
    let site = invite.site().to_owned();
    let mut attempt = invite.begin(id, Purpose::Device, &site, Some(pin), peer, now()?)?;
    let mut random = Zeroizing::new([0u8; 32]);
    OsRng.fill_bytes(&mut *random);
    let mut token = Zeroizing::new(String::with_capacity(51));
    token.push_str("ddevice_");
    URL_SAFE_NO_PAD.encode_string(random.as_slice(), &mut token);
    attempt.bind_device_token(Sha256::digest(token.as_bytes()).into())?;
    let send = send(CHALLENGE, &attempt.hello())?;
    Ok((Step::Offered(Box::new(attempt), site, token), send))
}

type Accepted = (String, Option<(SocketAddrV4, WireguardConfig)>);

fn local(pending: Pending, answer: &str) -> Result<Accepted> {
    let (pin, ()) = pending.accept(read::<Receipt<()>>(answer)?, now()?)?;
    Ok((pin, None))
}

#[cfg(any(target_os = "macos", target_os = "linux", target_os = "ios"))]
mod tunnel {
    use super::*;
    use crate::tunnel::enrollment::{LocalKey, PeerConfig};
    use anyhow::ensure;
    use serde::Deserialize;

    pub type Key = Option<LocalKey>;

    // In the order of the controller's signed Remote.
    #[derive(Deserialize, Serialize)]
    #[serde(deny_unknown_fields)]
    struct Remote {
        address: SocketAddrV4,
        peer: PeerConfig,
    }

    pub fn key(wanted: bool) -> Result<Key> {
        Ok(wanted.then(LocalKey::generate))
    }
    pub fn peer(key: &Key) -> Option<String> {
        key.as_ref().map(LocalKey::public_key)
    }
    pub fn accept(key: Key, pending: Pending, answer: &str) -> Result<Accepted> {
        let Some(key) = key else {
            return local(pending, answer);
        };
        let (pin, remote) = pending.accept(read::<Receipt<Remote>>(answer)?, now()?)?;
        let wireguard = key.finish(remote.peer).map_err(anyhow::Error::msg)?;
        let target = wireguard.checked().map_err(anyhow::Error::msg)?.target;
        ensure!(
            remote.address.port() != 0 && *remote.address.ip() == target,
            "the tunnel leads elsewhere"
        );
        Ok((pin, Some((remote.address, wireguard))))
    }
}
#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "ios")))]
mod tunnel {
    use super::*;

    pub type Key = ();

    pub fn key(wanted: bool) -> Result<Key> {
        anyhow::ensure!(!wanted, "this OS has no tunnel of its own");
        Ok(())
    }
    pub fn peer((): &Key) -> Option<String> {
        None
    }
    pub fn accept((): Key, pending: Pending, answer: &str) -> Result<Accepted> {
        local(pending, answer)
    }
}
