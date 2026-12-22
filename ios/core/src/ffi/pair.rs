//! Joining a box, as one conversation the app only carries (the messages:
//! daedalus_core::joining, then daedalus_core::invitation). Swift posts the
//! body it is given to the path it is given and hands the answer back; it
//! never sees the ticket's secret, the tunnel's key or the invitation apart.
//! Nothing here starts or replaces a running node.
use super::*;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use daedalus_core::invitation::{Attempt, Challenge, Invitation, Pending, Purpose, Receipt};
use daedalus_core::joining::{self, device_name, Answer, Asking, Claiming, PickUp, Ticket};
use daedalus_core::tunnel::enrollment::{LocalKey, PeerConfig};
use rand_core::{OsRng, RngCore};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::net::SocketAddrV4;
use std::time::{SystemTime, UNIX_EPOCH};
use zeroize::Zeroizing;

const REFUSED: &str = "device pairing refused";
const MAX_INPUT: usize = 32 * 1024;
static SESSION: Mutex<Option<Session>> = Mutex::new(None);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Begin {
    link: String,
    name: String,
}
impl Drop for Begin {
    fn drop(&mut self) {
        self.link.zeroize();
    }
}

// Must serialize in the same order as the controller's signed Remote.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Remote {
    address: SocketAddrV4,
    peer: PeerConfig,
}

struct Session {
    handle: String,
    /// The box's key, from the code: every later message is held to it.
    pin: [u8; 32],
    /// Made for this join alone.
    id: Identity,
    key: LocalKey,
    step: Step,
}

enum Step {
    Asked(Asking, String),
    Claimed(Claiming),
    Waiting(PickUp),
    Offered(Box<Attempt>, String, Zeroizing<String>),
    Proved(Box<Pending>, [u8; 32], String, Zeroizing<String>),
}

fn now() -> Option<i64> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_secs()
        .try_into()
        .ok()
}

/// The body is a string: the app sends its bytes and reads nothing in it.
fn send<T: Serialize>(path: &str, body: &T) -> Option<Value> {
    Some(json!({"path": path, "body": serde_json::to_string(body).ok()?}))
}

fn begin(input: &str) -> Option<Value> {
    let data: Begin = serde_json::from_str(input).ok()?;
    let ticket = Ticket::parse(&data.link).ok()?;
    let name = device_name(&data.name).unwrap_or_else(|| "Phone".into());
    let (app, pin) = (ticket.app.clone(), ticket.pin);
    let (ask, asking) = ticket.ask();
    let mut nonce = [0; 16];
    OsRng.fill_bytes(&mut nonce);
    let handle = hex::encode(nonce);
    let reply = json!({"handle": handle, "app": app, "send": send(joining::ASK, &ask)?});
    // A new valid code cancels its predecessor. A bad one cannot.
    *SESSION.lock_ok() = Some(Session {
        handle,
        pin,
        id: Identity::generate(),
        key: LocalKey::generate(),
        step: Step::Asked(asking, name),
    });
    Some(reply)
}

fn take(slot: &mut Option<Session>, handle: &str) -> Option<Session> {
    if slot.as_ref()?.handle != handle {
        return None;
    }
    slot.take()
}

/// The box's answer to what was last sent. Anything but the expected message,
/// signed by the box the code named, ends the join.
fn next(handle: &str, input: &str) -> Option<Value> {
    let mut slot = SESSION.lock_ok();
    let Session {
        handle,
        pin,
        id,
        key,
        step,
    } = take(&mut slot, handle)?;
    let (step, reply) = match step {
        Step::Asked(asking, name) => {
            let shown = serde_json::from_str(input).ok()?;
            let (claim, claiming) = asking.claim(&id, &shown, key.public_key(), name).ok()?;
            let reply = json!({"send": send(joining::CLAIM, &claim)?});
            (Step::Claimed(claiming), reply)
        }
        Step::Claimed(claiming) => {
            let waiting = claiming
                .wait(&id, &serde_json::from_str(input).ok()?)
                .ok()?;
            let reply = json!({
                "send": send(joining::PICK_UP, &waiting.pick_up)?,
                "digits": waiting.digits,
                "wait": true,
            });
            (Step::Waiting(waiting.pick_up), reply)
        }
        Step::Waiting(pick_up) => match serde_json::from_str(input).ok()? {
            Answer::Waiting => {
                let reply = json!({"send": send(joining::PICK_UP, &pick_up)?, "wait": true});
                (Step::Waiting(pick_up), reply)
            }
            Answer::Declined => return Some(json!({"declined": true})),
            Answer::Approved { invitation } => offer(&id, &key, &pin, &invitation)?,
        },
        Step::Offered(attempt, site, token) => {
            let challenge: Challenge = serde_json::from_str(input).ok()?;
            let exchange = challenge.exchange().ok()?;
            let (proof, pending) = attempt.prove(&id, challenge, now()?).ok()?;
            let reply = json!({"send": send(joining::REDEEM, &proof)?});
            (
                Step::Proved(Box::new(pending), exchange, site, token),
                reply,
            )
        }
        Step::Proved(pending, exchange, site, token) => {
            let signed: Receipt<Remote> = serde_json::from_str(input).ok()?;
            let (pin, remote) = pending.accept(signed, now()?).ok()?;
            let wireguard = key.finish(remote.peer).ok()?;
            let target = wireguard.checked().ok()?.target;
            if remote.address.port() == 0 || *remote.address.ip() != target {
                return None;
            }
            return Some(json!({"done": {
                "site": site,
                "pin": pin,
                "exchange": hex::encode(exchange),
                "token": token.as_str(),
                "address": remote.address,
                "wireguard": wireguard,
                "identity": identity(&id),
            }}));
        }
    };
    *slot = Some(Session {
        handle,
        pin,
        id,
        key,
        step,
    });
    Some(reply)
}

/// The owner said yes: the invitation must be for this key, by the box the
/// code named, and bring a tunnel. This device makes its own API token and
/// sends only its hash.
fn offer(id: &Identity, key: &LocalKey, pin: &[u8; 32], invitation: &str) -> Option<(Step, Value)> {
    let invite: Invitation = serde_json::from_str(invitation).ok()?;
    let site = invite.site().to_owned();
    let peer = Some(key.public_key());
    let mut attempt = invite
        .begin(id, Purpose::Device, &site, Some(pin), peer, now()?)
        .ok()?;
    let mut random = Zeroizing::new([0u8; 32]);
    OsRng.fill_bytes(&mut *random);
    let mut token = Zeroizing::new(String::with_capacity(51));
    token.push_str("ddevice_");
    URL_SAFE_NO_PAD.encode_string(random.as_slice(), &mut token);
    attempt
        .bind_device_token(Sha256::digest(token.as_bytes()).into())
        .ok()?;
    let reply = json!({"send": send(joining::CHALLENGE, &attempt.hello())?});
    Some((Step::Offered(Box::new(attempt), site, token), reply))
}

// SAFETY: all callers require a valid C string or null for this call.
unsafe fn input<'a>(p: *const c_char) -> Option<&'a str> {
    // SAFETY: forwarded from the C interface.
    unsafe { text(p, "pairing input") }
        .ok()
        .filter(|s| s.len() <= MAX_INPUT)
}

fn pairing(f: impl FnOnce() -> Option<Value>) -> *mut c_char {
    guarded(|| f().map_or_else(|| error(REFUSED), |v| ok(&v)))
}

/// Start joining the box a scanned code or link names.
///
/// # Safety
/// The argument is null or a valid C string for the call.
#[no_mangle]
pub unsafe extern "C" fn daedalus_pair_begin(data: *const c_char) -> *mut c_char {
    // SAFETY: the caller supplies a valid string or null.
    pairing(|| begin(unsafe { input(data) }?))
}

/// Hand over the box's answer and learn what to do next.
///
/// # Safety
/// Both arguments are null or valid C strings for the call.
#[no_mangle]
pub unsafe extern "C" fn daedalus_pair_next(
    handle: *const c_char,
    reply: *const c_char,
) -> *mut c_char {
    // SAFETY: the caller supplies valid strings or null.
    pairing(|| unsafe { next(input(handle)?, input(reply)?) })
}

/// Drop one abandoned join without affecting an installed profile.
///
/// # Safety
/// The argument is null or a valid C string for the call.
#[no_mangle]
pub unsafe extern "C" fn daedalus_pair_cancel(handle: *const c_char) -> *mut c_char {
    // SAFETY: the caller supplies a valid string or null.
    pairing(|| take(&mut SESSION.lock_ok(), unsafe { input(handle) }?).map(|_| Value::Bool(true)))
}

#[cfg(test)]
mod tests;
