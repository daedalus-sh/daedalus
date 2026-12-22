use super::*;
use daedalus_core::invitation::{Hello, Proof, Scope};
use daedalus_core::tunnel::{parse_wg_key, testbox::*, wg_key, Tunnel, WireguardConfig};
use std::time::Duration;

// The app has one pairing slot, shared across calls and test threads.
static SERIAL: Mutex<()> = Mutex::new(());

fn input_for(controller: &Identity, purpose: Purpose, remote: bool, expires: i64) -> Value {
    let device = Identity::generate();
    let invite = Invitation::new(
        controller,
        Scope {
            site: "site".into(),
            epoch: "epoch".into(),
            generation: 1,
            person: 1,
            role: "member".into(),
            purpose,
            key: device.public_key().to_bytes(),
            remote,
            expires,
        },
    );
    json!({"seed": hex::encode(*device.seed()), "invitation":invite.encode().unwrap().as_str(),
        "site":"site", "pin":controller.fingerprint(), "remote":remote})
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

fn start(controller: &Identity, remote: bool) -> (CString, Hello) {
    let input = c(input_for(
        controller,
        Purpose::Device,
        remote,
        now().unwrap() + 600,
    ));
    // SAFETY: the input is a valid C string until the call returns.
    let mut reply = unsafe { read(daedalus_pair_begin(input.as_ptr())) };
    let ok = &mut reply["ok"];
    assert!(ok.get("token").is_none());
    let handle = c(ok["handle"].as_str().unwrap());
    let hello = ok["hello"].take();
    assert!(hello.get("secret").is_none() && hello.get("private_key").is_none());
    (handle, serde_json::from_value(hello).unwrap())
}

fn exchange(controller: &Identity, remote: bool) -> (CString, Proof) {
    let (handle, hello) = start(controller, remote);
    let challenge = c(serde_json::to_string(&hello.challenge(controller).unwrap()).unwrap());
    // SAFETY: both arguments are valid C strings.
    let mut reply = unsafe { read(daedalus_pair_prove(handle.as_ptr(), challenge.as_ptr())) };
    assert!(reply["ok"].get("token").is_none());
    let proof: Proof = serde_json::from_value(reply["ok"]["proof"].take()).unwrap();
    proof.verify(controller, now().unwrap()).unwrap();
    assert!(proof.challenge.hello.scope.purpose == Purpose::Device);
    (handle, proof)
}

#[test]
fn invited_phone_keeps_the_private_key_and_reaches_the_box() {
    let _guard = SERIAL.lock_ok();
    let controller = Identity::generate();
    for port in [443, 7788] {
        let (handle, proof) = exchange(&controller, true);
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
        let receipt = c(serde_json::to_string(&signed).unwrap());
        // SAFETY: arguments stay alive through both calls.
        let mut result = unsafe {
            let result = read(daedalus_pair_finish(handle.as_ptr(), receipt.as_ptr()));
            assert!(
                read(daedalus_pair_finish(handle.as_ptr(), receipt.as_ptr()))["error"].is_string()
            );
            result
        };
        let profile = &mut result["ok"];
        assert!(profile["pin"] == controller.fingerprint() && profile["site"] == "site");
        assert!(profile["address"] == format!("{BOX}:7788"));
        assert!(profile["exchange"] == hex::encode(proof.challenge.exchange().unwrap()));
        let wg: WireguardConfig = serde_json::from_value(profile["wireguard"].take()).unwrap();
        let tunnel = Tunnel::start(wg.checked().unwrap()).unwrap();
        let stream = tunnel.connect(port, Duration::from_secs(10)).unwrap();
        assert!(echo(&stream, b"paired") == b"paired");
        tunnel.stop();
    }
}

#[test]
fn local_pairing_checks_the_signed_receipt_and_cannot_replay() {
    let _guard = SERIAL.lock_ok();
    let controller = Identity::generate();
    let (handle, proof) = exchange(&controller, false);
    assert!(proof.challenge.hello.peer.is_none());
    let receipt = serde_json::to_string(&proof.receipt(&controller, ()).unwrap()).unwrap();
    let result = finish(handle.to_str().unwrap(), &receipt).unwrap();
    assert!(result["wireguard"].is_null() && result["address"].is_null());
    assert!(result["pin"] == controller.fingerprint());
    let token = result["token"].as_str().unwrap();
    let encoded = token.strip_prefix("ddevice_").unwrap();
    assert!(URL_SAFE_NO_PAD.decode(encoded).unwrap().len() == 32);
    let digest = Sha256::digest(token.as_bytes()).into();
    assert!(proof.challenge.hello.device_token_digest() == Some(digest));
    assert!(!serde_json::to_string(&proof).unwrap().contains(token));
    let (later, _) = exchange(&controller, false);
    assert!(finish(later.to_str().unwrap(), &receipt).is_none());
}

#[test]
fn refuses_wrong_scope_pin_challenge_and_cancelled_attempts() {
    let _guard = SERIAL.lock_ok();
    let controller = Identity::generate();
    let other = Identity::generate();
    let expiry = now().unwrap() + 600;
    assert!(begin(&input_for(&controller, Purpose::Machine, true, expiry).to_string()).is_none());
    assert!(
        begin(&input_for(&controller, Purpose::Device, true, now().unwrap()).to_string()).is_none()
    );
    for (field, value) in [
        ("seed", json!(hex::encode(*other.seed()))),
        ("site", json!("other")),
        ("remote", json!(false)),
        ("pin", json!(other.fingerprint())),
    ] {
        let mut input = input_for(&controller, Purpose::Device, true, expiry);
        input[field] = value;
        assert!(begin(&input.to_string()).is_none());
    }
    let (handle, hello) = start(&controller, true);
    let bad = serde_json::to_string(&hello.clone().challenge(&other).unwrap()).unwrap();
    let good = serde_json::to_string(&hello.challenge(&controller).unwrap()).unwrap();
    assert!(prove(handle.to_str().unwrap(), &bad).is_none());
    assert!(prove(handle.to_str().unwrap(), &good).is_none());
    let (handle, _) = start(&controller, true);
    // SAFETY: null and valid NUL-terminated string inputs per FFI contract.
    unsafe {
        assert!(read(daedalus_pair_begin(std::ptr::null()))["error"].is_string());
        assert!(read(daedalus_pair_cancel(handle.as_ptr()))["ok"] == true);
        assert!(read(daedalus_pair_cancel(handle.as_ptr()))["error"].is_string());
    }
}

#[test]
fn even_a_signed_receipt_must_match_the_phone_key_and_single_target() {
    let _guard = SERIAL.lock_ok();
    let controller = Identity::generate();
    for variant in 0..4 {
        let (handle, proof) = exchange(&controller, true);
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
        let receipt = proof.receipt(&controller, remote).unwrap();
        let encoded = c(serde_json::to_string(&receipt).unwrap());
        // SAFETY: both inputs are valid C strings.
        let result = unsafe { read(daedalus_pair_finish(handle.as_ptr(), encoded.as_ptr())) };
        assert!(result["error"] == REFUSED && result.get("ok").is_none());
    }
}
