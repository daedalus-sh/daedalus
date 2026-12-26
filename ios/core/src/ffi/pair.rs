//! Joining a box: the shared conversation (daedalus_core::joining::talk), for
//! an app that only carries it. Swift posts the body it is given to the path
//! it is given and hands the answer back. Nothing here starts or replaces a
//! running node.
use super::*;
use daedalus_core::joining::device_name;
use daedalus_core::joining::talk::{Joined, Next, Send, Talk};
use daedalus_core::tunnel::WireguardConfig;
use rand_core::{OsRng, RngCore};
use serde::Deserialize;

const REFUSED: &str = "device pairing refused";
const MAX_INPUT: usize = 32 * 1024;
static SESSION: Mutex<Option<(String, Talk)>> = Mutex::new(None);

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

/// The body is a string: the app sends its bytes and reads nothing in it.
fn send(s: &Send) -> Value {
    json!({"path": s.path, "body": s.body})
}

fn begin(input: &str) -> Option<Value> {
    let data: Begin = serde_json::from_str(input).ok()?;
    let name = device_name(&data.name).unwrap_or_else(|| "Phone".into());
    Some(start(Talk::begin(&data.link, &name, true).ok()?))
}

/// What the app keeps: `address` is the home's link, inside the tunnel where
/// there is one.
pub(super) fn done(joined: &Joined, address: &str, wireguard: Option<&WireguardConfig>) -> Value {
    json!({
        "site": joined.site,
        "pin": joined.pin,
        "exchange": hex::encode(joined.exchange),
        "token": joined.token.as_str(),
        "address": address,
        "wireguard": wireguard,
        "identity": identity(&joined.id),
    })
}

/// An opaque name for one conversation.
pub(super) fn handle() -> String {
    let mut nonce = [0; 16];
    OsRng.fill_bytes(&mut nonce);
    hex::encode(nonce)
}

/// The conversation from here on, from a link or from a meeting (meet.rs).
pub(super) fn start((talk, app, first): (Talk, String, Send)) -> Value {
    let handle = handle();
    let reply = json!({"handle": handle, "app": app, "send": send(&first)});
    // A new valid code cancels its predecessor. A bad one cannot.
    *SESSION.lock_ok() = Some((handle, talk));
    reply
}

fn take(slot: &mut Option<(String, Talk)>, handle: &str) -> Option<Talk> {
    if slot.as_ref()?.0 != handle {
        return None;
    }
    slot.take().map(|(_, talk)| talk)
}

/// The box's answer to what was last sent. Anything but the expected message
/// ends the join.
fn next(handle: &str, input: &str) -> Option<Value> {
    let mut slot = SESSION.lock_ok();
    let (next, talk) = take(&mut slot, handle)?.next(input).ok()?;
    *slot = talk.map(|talk| (handle.to_owned(), talk));
    Some(match next {
        Next::Send {
            send: s,
            digits,
            wait,
        } => {
            let mut reply = json!({"send": send(&s)});
            if let Some(digits) = digits {
                reply["digits"] = digits.into();
            }
            if wait {
                reply["wait"] = true.into();
            }
            reply
        }
        Next::Declined => json!({"declined": true}),
        Next::Done(joined) => {
            let (address, wireguard) = joined.tunnel.as_ref()?;
            json!({"done": done(&joined, &address.to_string(), Some(wireguard))})
        }
    })
}

// SAFETY: all callers require a valid C string or null for this call.
pub(super) unsafe fn input<'a>(p: *const c_char) -> Option<&'a str> {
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
pub(super) mod tests;
