//! One in-memory device invitation. Swift owns the HTTPS transport, never
//! the ephemeral WireGuard secret. Nothing here starts or replaces a node.
use super::*;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use daedalus_core::identity::parse_fingerprint;
use daedalus_core::invitation::{Attempt, Challenge, Invitation, Pending, Purpose, Receipt};
use daedalus_core::tunnel::enrollment::{LocalKey, PeerConfig};
use rand_core::{OsRng, RngCore};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::net::SocketAddrV4;
use std::time::{SystemTime, UNIX_EPOCH};
use zeroize::{Zeroize, Zeroizing};

const REFUSED: &str = "device pairing refused";
const MAX_INPUT: usize = 32 * 1024;
static SESSION: Mutex<Option<Session>> = Mutex::new(None);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Begin {
    seed: String,
    invitation: String,
    site: Option<String>,
    pin: Option<String>,
    remote: bool,
}

impl Drop for Begin {
    fn drop(&mut self) {
        self.seed.zeroize();
        self.invitation.zeroize();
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
    site: String,
    key: Option<LocalKey>,
    token: Zeroizing<String>,
    step: Step,
}

enum Step {
    Offered(Identity, Box<Attempt>),
    Proved(Pending, [u8; 32]),
}

fn now() -> Option<i64> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_secs()
        .try_into()
        .ok()
}

fn begin(input: &str) -> Option<Value> {
    let data: Begin = serde_json::from_str(input).ok()?;
    let id = identity_of(&data.seed).ok()?;
    let invite: Invitation = serde_json::from_str(&data.invitation).ok()?;
    let site = data
        .site
        .as_deref()
        .unwrap_or_else(|| invite.site())
        .to_owned();
    let pin = data
        .pin
        .as_deref()
        .map(parse_fingerprint)
        .transpose()
        .ok()?;
    let key = data.remote.then(LocalKey::generate);
    let mut attempt = invite
        .begin(
            &id,
            Purpose::Device,
            &site,
            pin.as_ref(),
            key.as_ref().map(LocalKey::public_key),
            now()?,
        )
        .ok()?;
    let mut random = Zeroizing::new([0u8; 32]);
    OsRng.fill_bytes(&mut *random);
    let mut token = Zeroizing::new(String::with_capacity(51));
    token.push_str("ddevice_");
    URL_SAFE_NO_PAD.encode_string(random.as_slice(), &mut token);
    attempt
        .bind_device_token(Sha256::digest(token.as_bytes()).into())
        .ok()?;
    let mut nonce = [0; 16];
    OsRng.fill_bytes(&mut nonce);
    let handle = hex::encode(nonce);
    let reply = json!({"handle":handle, "hello":attempt.hello()});
    // A new valid attempt cancels its predecessor. Invalid input cannot
    // cancel an existing exchange.
    *SESSION.lock_ok() = Some(Session {
        handle,
        site,
        key,
        token,
        step: Step::Offered(id, Box::new(attempt)),
    });
    Some(reply)
}

fn take(slot: &mut Option<Session>, handle: &str) -> Option<Session> {
    if slot.as_ref()?.handle != handle {
        return None;
    }
    slot.take()
}

fn prove(handle: &str, input: &str) -> Option<Value> {
    let mut slot = SESSION.lock_ok();
    let mut session = take(&mut slot, handle)?;
    let Step::Offered(id, attempt) = session.step else {
        return None;
    };
    let challenge: Challenge = serde_json::from_str(input).ok()?;
    let exchange = challenge.exchange().ok()?;
    let (proof, pending) = attempt.prove(&id, challenge, now()?).ok()?;
    session.step = Step::Proved(pending, exchange);
    *slot = Some(session);
    Some(json!({"proof":proof}))
}

fn finish(handle: &str, input: &str) -> Option<Value> {
    let session = take(&mut SESSION.lock_ok(), handle)?;
    let Step::Proved(pending, exchange) = session.step else {
        return None;
    };
    let (pin, address, wireguard) = if let Some(key) = session.key {
        let signed: Receipt<Remote> = serde_json::from_str(input).ok()?;
        let (pin, remote) = pending.accept(signed, now()?).ok()?;
        let config = key.finish(remote.peer).ok()?;
        if remote.address.port() == 0 || *remote.address.ip() != config.checked().ok()?.target {
            return None;
        }
        (pin, Some(remote.address), Some(config))
    } else {
        let signed: Receipt<()> = serde_json::from_str(input).ok()?;
        let (pin, ()) = pending.accept(signed, now()?).ok()?;
        (pin, None, None)
    };
    Some(
        json!({"site": session.site, "pin":pin, "exchange":hex::encode(exchange),
                "address":address, "wireguard":wireguard, "token":session.token.as_str()}),
    )
}

// SAFETY: all callers require a valid C string or null for this call.
unsafe fn input<'a>(p: *const c_char) -> Option<&'a str> {
    // SAFETY: forwarded from the C interface.
    unsafe { text(p, "pairing input") }
        .ok()
        .filter(|s| s.len() <= MAX_INPUT)
}

fn pairing(f: impl FnOnce() -> Option<Value>) -> *mut c_char {
    guarded(|| {
        f().map_or_else(
            || error(REFUSED),
            |v| {
                let mut answer = serde_json::Map::new();
                answer.insert("ok".into(), v);
                Value::Object(answer)
            },
        )
    })
}

/// Start device pairing using the phone's own identity.
///
/// # Safety
/// The argument is null or a valid C string for the call.
#[no_mangle]
pub unsafe extern "C" fn daedalus_pair_begin(data: *const c_char) -> *mut c_char {
    // SAFETY: the caller supplies a valid string or null.
    pairing(|| begin(unsafe { input(data) }?))
}

/// Verify the challenge and release a single proof.
///
/// # Safety
/// Both arguments are null or valid C strings for the call.
#[no_mangle]
pub unsafe extern "C" fn daedalus_pair_prove(
    handle: *const c_char,
    challenge: *const c_char,
) -> *mut c_char {
    // SAFETY: the caller supplies valid strings or null.
    pairing(|| unsafe { prove(input(handle)?, input(challenge)?) })
}

/// Accept the signed receipt before returning the local profile.
///
/// # Safety
/// Both arguments are null or valid C strings for the call.
#[no_mangle]
pub unsafe extern "C" fn daedalus_pair_finish(
    handle: *const c_char,
    receipt: *const c_char,
) -> *mut c_char {
    // SAFETY: the caller supplies valid strings or null.
    pairing(|| unsafe { finish(input(handle)?, input(receipt)?) })
}

/// Drop one abandoned exchange without affecting an installed profile.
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
