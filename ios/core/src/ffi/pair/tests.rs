use super::*;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use daedalus_core::identity::Identity;
use daedalus_core::invitation::{Hello, Invitation, Proof, Purpose, Scope};
use daedalus_core::joining::{self, Answer, Ask, Claim, Claimed, PickUp, Shown, Ticket};
use daedalus_core::pairing_code::pairing_code;
use daedalus_core::tunnel::enrollment::{LocalKey, PeerConfig};
use daedalus_core::tunnel::{parse_wg_key, testbox::*, wg_key, Tunnel, WireguardConfig};
use serde::{de::DeserializeOwned, Serialize};
use sha2::{Digest, Sha256};
use std::net::SocketAddrV4;
use std::time::Duration;

// The app has one pairing slot, shared across calls and test threads.
pub(in crate::ffi) static SERIAL: Mutex<()> = Mutex::new(());

fn now() -> i64 {
    let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    at.unwrap().as_secs() as i64
}
/// In the order of the controller's signed Remote.
#[derive(Serialize)]
struct Remote {
    address: SocketAddrV4,
    peer: PeerConfig,
}

fn c(value: impl ToString) -> CString {
    CString::new(value.to_string()).unwrap()
}

fn read(ptr: *mut c_char) -> Value {
    assert!(!ptr.is_null());
    // SAFETY: only receives fresh strings from the library.
    unsafe {
        let result = serde_json::from_slice(CStr::from_ptr(ptr).to_bytes()).unwrap();
        daedalus_free(ptr);
        result
    }
}

/// A join as the app drives it, and what the box would read of it.
struct Phone {
    handle: CString,
    last: Value,
}

impl Phone {
    fn scan(controller: &Identity) -> Self {
        let link = Ticket::new("https://box.example.org", controller)
            .unwrap()
            .link()
            .unwrap();
        let input = c(json!({"link": link.as_str(), "name": "Ana’s iPhone"}));
        // SAFETY: a valid C string until the call returns.
        let last = unsafe { read(daedalus_pair_begin(input.as_ptr())) };
        assert_eq!(last["ok"]["app"], "https://box.example.org");
        Self {
            handle: c(last["ok"]["handle"].as_str().unwrap()),
            last,
        }
    }
    /// What it sends now, and that it goes where it should.
    fn sent<T: DeserializeOwned>(&self, path: &str) -> T {
        let send = &self.last["ok"]["send"];
        assert_eq!(send["path"], path);
        serde_json::from_str(send["body"].as_str().unwrap()).unwrap()
    }
    fn hear<T: Serialize>(&mut self, reply: &T) -> bool {
        let reply = c(serde_json::to_string(reply).unwrap());
        // SAFETY: both are valid C strings until the call returns.
        self.last = unsafe { read(daedalus_pair_next(self.handle.as_ptr(), reply.as_ptr())) };
        self.last.get("ok").is_some()
    }
    /// Scanned, claimed, and waiting with its digits on the screen.
    fn waiting(controller: &Identity) -> (Self, Claim) {
        let mut phone = Self::scan(controller);
        let ask: Ask = phone.sent(joining::ASK);
        assert!(phone.hear(&ask.answer(controller).unwrap()));
        let claim: Claim = phone.sent(joining::CLAIM);
        claim.verify(controller).unwrap();
        assert!(claim.name == "Ana’s iPhone");
        let (claimed, nonce) = claim.accept(controller).unwrap();
        assert!(phone.hear(&claimed));
        let digits = pairing_code(&controller.public_key().to_bytes(), &claim.key, &nonce);
        assert!(phone.last["ok"]["digits"] == digits && phone.last["ok"]["wait"] == true);
        let pick_up: PickUp = phone.sent(joining::PICK_UP);
        pick_up.verify(controller, &claim.key, &nonce).unwrap();
        (phone, claim)
    }
    /// Approved, and its proof made.
    fn proved(controller: &Identity) -> (Self, Proof) {
        let (mut phone, claim) = Self::waiting(controller);
        assert!(phone.hear(&approval(controller, claim.key, |_| ())));
        let hello: Hello = phone.sent(joining::CHALLENGE);
        assert!(hello.peer.is_some() && hello.peer.as_deref() == claim.peer.as_deref());
        assert!(phone.hear(&hello.challenge(controller).unwrap()));
        let proof: Proof = phone.sent(joining::REDEEM);
        proof.verify(controller, now()).unwrap();
        assert!(!phone.last.to_string().contains("ddevice_"));
        (phone, proof)
    }
}

fn approval(controller: &Identity, key: [u8; 32], change: impl FnOnce(&mut Scope)) -> Answer {
    let mut scope = Scope {
        site: "site".into(),
        epoch: "epoch".into(),
        generation: 1,
        person: 1,
        role: "owner".into(),
        purpose: Purpose::Device,
        key,
        remote: true,
        expires: now() + 600,
    };
    change(&mut scope);
    let invitation = Invitation::new(controller, scope).encode().unwrap();
    Answer::Approved {
        invitation: invitation.as_str().into(),
    }
}

#[test]
fn a_scanned_phone_waits_joins_and_reaches_the_box() {
    let _guard = SERIAL.lock_ok();
    let controller = Identity::generate();
    for port in [443, 7788] {
        let (mut phone, proof) = Phone::proved(&controller);
        let peer = proof.challenge.hello.peer.as_deref().unwrap();
        let b = spawn_for_peer(parse_wg_key(peer).unwrap().into(), port, 0);
        let signed = proof
            .receipt(
                &controller,
                Remote {
                    address: SocketAddrV4::new(BOX, 7788),
                    peer: PeerConfig {
                        client_public_key: peer.into(),
                        address: MACHINE.into(),
                        server_public_key: wg_key(&b.public),
                        preshared_key: Some(wg_key(&b.psk)),
                        endpoint: b.addr.to_string(),
                        allowed_ips: vec![format!("{BOX}/32")],
                    },
                },
            )
            .unwrap();
        assert!(phone.hear(&signed));
        let mut done = phone.last["ok"]["done"].take();
        assert!(done["pin"] == controller.fingerprint() && done["site"] == "site");
        assert!(done["address"] == format!("{BOX}:7788"));
        assert!(done["exchange"] == hex::encode(proof.challenge.exchange().unwrap()));
        let token = done["token"].as_str().unwrap();
        let encoded = token.strip_prefix("ddevice_").unwrap();
        assert!(URL_SAFE_NO_PAD.decode(encoded).unwrap().len() == 32);
        let digest = Sha256::digest(token.as_bytes()).into();
        assert!(proof.challenge.hello.device_token_digest() == Some(digest));
        let id = identity_of(done["identity"]["seed"].as_str().unwrap()).unwrap();
        assert!(id.public_key().to_bytes() == proof.challenge.hello.scope.key);
        // The join is over: its handle does nothing more.
        assert!(!phone.hear(&signed));
        let wg: WireguardConfig = serde_json::from_value(done["wireguard"].take()).unwrap();
        let tunnel = Tunnel::start(wg.checked().unwrap()).unwrap();
        let stream = tunnel.connect(port, Duration::from_secs(10)).unwrap();
        assert!(echo(&stream, b"paired") == b"paired");
        tunnel.stop();
    }
}

#[test]
fn it_waits_as_long_as_the_owner_takes_and_hears_a_no() {
    let _guard = SERIAL.lock_ok();
    let controller = Identity::generate();
    let (mut phone, _) = Phone::waiting(&controller);
    let first = phone.last["ok"]["send"].clone();
    for _ in 0..3 {
        assert!(phone.hear(&Answer::Waiting));
        assert!(phone.last["ok"]["send"] == first && phone.last["ok"]["wait"] == true);
    }
    assert!(phone.hear(&Answer::Declined));
    assert_eq!(phone.last["ok"], json!({"declined": true}));
    assert!(!phone.hear(&Answer::Waiting));
}

#[test]
fn another_box_ends_it_at_every_step_and_never_sees_the_secret() {
    let _guard = SERIAL.lock_ok();
    let (controller, other) = (Identity::generate(), Identity::generate());

    let mut phone = Phone::scan(&controller);
    let ask: Ask = phone.sent(joining::ASK);
    let shown: Shown = ask.answer(&other).unwrap();
    assert!(!phone.hear(&shown) && phone.last["error"] == REFUSED);
    assert!(!phone.hear(&ask.answer(&controller).unwrap()));

    let mut phone = Phone::scan(&controller);
    let ask: Ask = phone.sent(joining::ASK);
    assert!(phone.hear(&ask.answer(&controller).unwrap()));
    let claim: Claim = phone.sent(joining::CLAIM);
    let (claimed, _): (Claimed, _) = claim.accept(&other).unwrap();
    assert!(!phone.hear(&claimed));

    let (mut phone, claim) = Phone::waiting(&controller);
    assert!(!phone.hear(&approval(&other, claim.key, |_| ())));

    let (mut phone, claim) = Phone::waiting(&controller);
    assert!(phone.hear(&approval(&controller, claim.key, |_| ())));
    let hello: Hello = phone.sent(joining::CHALLENGE);
    assert!(!phone.hear(&hello.challenge(&other).unwrap()));
}

#[test]
fn an_invitation_that_is_not_this_phones_is_refused() {
    let _guard = SERIAL.lock_ok();
    let controller = Identity::generate();
    let wrong: [fn(&mut Scope); 4] = [
        |s| s.key = Identity::generate().public_key().to_bytes(),
        |s| s.purpose = Purpose::Machine,
        |s| s.remote = false,
        |s| s.expires = 1,
    ];
    for change in wrong {
        let (mut phone, claim) = Phone::waiting(&controller);
        assert!(!phone.hear(&approval(&controller, claim.key, change)));
    }
}

#[test]
fn a_bad_code_changes_nothing_and_a_cancel_ends_it() {
    let _guard = SERIAL.lock_ok();
    let controller = Identity::generate();
    let mut phone = Phone::scan(&controller);
    let ask: Ask = phone.sent(joining::ASK);
    // SAFETY: null and valid NUL-terminated string inputs per FFI contract.
    unsafe {
        assert!(read(daedalus_pair_begin(std::ptr::null()))["error"].is_string());
        let bad = c(json!({"link": "daedalus://pair?p=e30", "name": "x"}));
        assert!(read(daedalus_pair_begin(bad.as_ptr()))["error"].is_string());
    }
    assert!(phone.hear(&ask.answer(&controller).unwrap()));
    // SAFETY: a valid C string.
    unsafe {
        assert!(read(daedalus_pair_cancel(phone.handle.as_ptr()))["ok"] == true);
        assert!(read(daedalus_pair_cancel(phone.handle.as_ptr()))["error"].is_string());
    }
    // A new code takes the place of the old one.
    let mut old = Phone::scan(&controller);
    let ask: Ask = old.sent(joining::ASK);
    let _new = Phone::scan(&controller);
    assert!(!old.hear(&ask.answer(&controller).unwrap()));
}

#[test]
fn even_a_signed_receipt_must_match_the_phone_key_and_single_target() {
    let _guard = SERIAL.lock_ok();
    let controller = Identity::generate();
    for variant in 0..4 {
        let (mut phone, proof) = Phone::proved(&controller);
        let mut remote = Remote {
            address: SocketAddrV4::new(BOX, 7788),
            peer: PeerConfig {
                client_public_key: proof.challenge.hello.peer.clone().unwrap(),
                address: MACHINE.into(),
                server_public_key: LocalKey::generate().public_key(),
                preshared_key: None,
                endpoint: "example.invalid:51820".into(),
                allowed_ips: vec![format!("{BOX}/32")],
            },
        };
        match variant {
            0 => remote.address.set_ip("192.0.2.3".parse().unwrap()),
            1 => remote.peer.client_public_key = LocalKey::generate().public_key(),
            2 => remote.peer.allowed_ips = vec!["0.0.0.0/0".into()],
            _ => remote.address.set_port(0),
        }
        assert!(!phone.hear(&proof.receipt(&controller, remote).unwrap()));
        assert!(phone.last["error"] == REFUSED);
    }
}
