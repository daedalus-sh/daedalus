use super::*;
use crate::node::enroll::invited::{exchange, Remote};
use daedalus_core::{
    invitation::Receipt,
    tunnel::{enrollment::PeerConfig, parse_wg_key, testbox::*, wg_key},
};
use daedalus_store::ownership::{
    enrollment::{Snapshot, FAMILY},
    Executor,
};
use std::{cell::RefCell, path::PathBuf, time::Duration};

const OWNER: [u8; 32] = [4; 32];
const F: Fence = Fence {
    family: FAMILY,
    generation: 2,
    epoch: "outside-1",
    executor: Executor::Rust,
};
const SITE: &str = "fixture";
struct Db(PathBuf);
impl Drop for Db {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
impl Db {
    fn open(&self) -> Result<Store> {
        Store::open(&self.0.join("db"))
    }
    fn new() -> Result<Self> {
        let db =
            Self(std::env::temp_dir().join(format!("enroll-{}", Identity::generate().node_id())));
        std::fs::create_dir(&db.0)?;
        let mut s = db.open()?;
        s.people_enable()?;
        s.setup_code_mint(&[2; 32], 10, 600)?;
        s.setup_first_owner(&[2; 32], "fixture", "$argon2id$fixture", &OWNER, 11, TIMING)?;
        let legacy = Fence {
            executor: Executor::Legacy,
            generation: 1,
            ..F
        };
        s.enroll_family(legacy)?;
        s.pause(legacy)?;
        let snap = Snapshot::parse(
            br#"{"node_tokens":[],"node_pair_tickets":[],"enroll_codes":[],"node_tunnels":[]}"#,
        )?;
        let ck = snap.checkpoint()?;
        s.import_enrollment(legacy, &snap, &ck)?;
        let rust = s.transfer(legacy, Executor::Rust, &ck, &ck)?;
        s.resume(rust, &ck)?;
        s.enable_invitations(rust)?;
        Ok(db)
    }
}
fn approval(id: &Identity, purpose: Purpose, remote: bool) -> Approval {
    Approval {
        person: 1,
        role: Role::Owner,
        purpose,
        key: id.public_key().to_bytes(),
        remote,
    }
}
fn ctrl<'a>(s: &'a mut Store, id: &'a Identity) -> Controller<'a> {
    Controller {
        store: s,
        identity: id,
        site: SITE,
        fence: F,
    }
}
fn copy<T: serde::Serialize + serde::de::DeserializeOwned>(v: &T) -> T {
    serde_json::from_slice(&serde_json::to_vec(v).unwrap()).unwrap()
}

#[test]
fn mac_exchange_and_tunnel_with_controller_knowing_only_public_peer() -> Result<()> {
    let db = Db::new()?;
    use crate::node::enroll::{
        invited::{finish, Login},
        Files,
    };
    use std::os::unix::fs::PermissionsExt;
    let files = Files {
        identity: db.0.join("identity"),
        tunnel: db.0.join("tunnel.toml"),
        config: db.0.join("config.toml"),
        policy: db.0.join("policy.json"),
    };
    let shared = crate::core::shared::Shared::new(
        crate::core::role::Role::of(crate::core::config::Mode::Node),
        crate::core::facts::Facts::default(),
        crate::core::state::State::default(),
        crate::link::wire::Policy::default(),
        crate::util::Shutdown::new(),
    );
    let id = crate::identity::load_or_create_at(&files.identity)?;
    let server = Identity::generate();
    let mut store = db.open()?;
    let c = RefCell::new(ctrl(&mut store, &server));
    let invite = c
        .borrow_mut()
        .issue(&OWNER, approval(&id, Purpose::Machine, true), 12)?;
    let mut responder = None;
    let login = || Login {
        caller: Some(&crate::ipc::door::Peer::Uid(0)),
        site: SITE,
        app: "https://example.invalid",
        invite: serde_json::from_str(&invite.encode().unwrap()).unwrap(),
    };
    let pin_config = |id: &Identity| format!("controller_pin = \"{}\"\n", id.fingerprint());
    let other = pin_config(&Identity::generate());
    std::fs::write(&files.config, &other)?;
    assert!(finish(
        &shared,
        &files,
        login(),
        || 13,
        |_| panic!("contacted with changed pin"),
        |_| panic!()
    )
    .is_err());
    assert!(!files.tunnel.exists() && std::fs::read_to_string(&files.config)? == other);
    std::fs::write(&files.config, pin_config(&server))?;
    assert!(finish(
        &shared,
        &files,
        Login {
            caller: None,
            ..login()
        },
        || 13,
        |_| panic!("anonymous local login"),
        |_| panic!()
    )
    .is_err());
    let result = finish(
        &shared,
        &files,
        login(),
        || 13,
        |hello| c.borrow_mut().challenge(copy(&hello), Purpose::Machine, 13),
        |proof| {
            let p = c.borrow_mut().redeem(copy(&proof), Purpose::Machine, 13)?;
            assert!(p.subject().key == id.public_key().to_bytes());
            let key = parse_wg_key(p.tunnel_peer().unwrap()).unwrap();
            let b = spawn_for_peer(key.into(), 7788, 0);
            let remote = Remote {
                address: std::net::SocketAddrV4::new(BOX, 7788),
                peer: PeerConfig {
                    client_public_key: wg_key(&key),
                    address: MACHINE.into(),
                    server_public_key: wg_key(&b.public),
                    preshared_key: Some(wg_key(&b.psk)),
                    endpoint: b.addr.to_string(),
                    allowed_ips: vec![format!("{BOX}/32")],
                },
            };
            responder = Some(b);
            Ok(copy(&p.receipt(&server, remote)?))
        },
    );
    assert!(result.is_ok());
    assert!(
        crate::core::config::load_at(&files.config)?.controller_pin == Some(server.fingerprint())
    );
    assert_eq!(
        std::fs::metadata(&files.tunnel)?.permissions().mode() & 0o777,
        0o600
    );
    let crate::net::Dialer::Tunnel(t) = shared.link.dialer() else {
        panic!("missing tunnel")
    };
    let stream = t.connect(7788, Duration::from_secs(10)).unwrap();
    assert!(echo(&stream, b"joined") == b"joined");
    Ok(())
}

#[test]
fn one_claim_even_across_reopen_failure_expiry_and_revocation() -> Result<()> {
    for case in [
        "valid",
        "bad-signature",
        "logout",
        "cancel",
        "expired",
        "restore",
        "paused",
    ] {
        let db = Db::new()?;
        let (id, server) = (Identity::generate(), Identity::generate());
        let mut store = db.open()?;
        let mut c = ctrl(&mut store, &server);
        let i = c.issue(&OWNER, approval(&id, Purpose::Device, false), 12)?;
        let locator = i.locator();
        let a = i.begin(&id, Purpose::Device, SITE, None, None, 13)?;
        assert!(c.challenge(a.hello(), Purpose::Machine, 13).is_err());
        let ch = c.challenge(a.hello(), Purpose::Device, 13)?;
        assert!(c.challenge(a.hello(), Purpose::Device, 13).is_err());
        let (proof, pending) = a.prove(&id, ch, 14)?;
        drop(store);
        let mut store = db.open()?;
        let mut c = ctrl(&mut store, &server);
        let mut request = serde_json::to_value(&proof)?;
        match case {
            "bad-signature" => request["signature"] = serde_json::json!([]),
            "logout" => {
                c.store.session_revoke(&OWNER, 15, "test")?;
            }
            "cancel" => c.store.cancel_invitation(F, &locator, &OWNER, 15, TIMING)?,
            "restore" => c.fence.epoch = "outside-2",
            "paused" => c.store.pause(F)?,
            _ => {}
        }
        let now = if case == "expired" { 612 } else { 16 };
        let accepted = c.redeem(serde_json::from_value(request)?, Purpose::Device, now);
        assert_eq!(accepted.is_ok(), case == "valid", "{case}");
        if let Ok(p) = accepted {
            let reply: Receipt<String> = p.receipt(&server, "accepted".into())?;
            let mut tampered = serde_json::to_value(reply)?;
            tampered["body"] = serde_json::json!("different");
            assert!(pending
                .accept(serde_json::from_value::<Receipt<String>>(tampered)?, 17)
                .is_err());
        }
        assert!(c.redeem(proof, Purpose::Device, now).is_err());
    }
    Ok(())
}

#[test]
fn wrong_site_key_purpose_pin_or_signed_challenge_never_sends_proof() -> Result<()> {
    let db = Db::new()?;
    let (id, server, other) = (
        Identity::generate(),
        Identity::generate(),
        Identity::generate(),
    );
    let mut store = db.open()?;
    let mut c = ctrl(&mut store, &server);
    assert!(c
        .issue(&[7; 32], approval(&id, Purpose::Machine, false), 12)
        .is_err());
    let i = c.issue(&OWNER, approval(&id, Purpose::Machine, false), 12)?;
    for (key, site, purpose, pin) in [
        (&other, SITE, Purpose::Machine, None),
        (&id, "wrong", Purpose::Machine, None),
        (&id, SITE, Purpose::Device, None),
        (&id, SITE, Purpose::Machine, Some([9; 32])),
    ] {
        assert!(copy(&i)
            .begin(key, purpose, site, pin.as_ref(), None, 13)
            .is_err());
    }
    let a = i.begin(&id, Purpose::Machine, SITE, None, None, 13)?;
    let forged = a.hello().challenge(&other)?;
    assert!(a.prove(&id, forged, 13).is_err());
    let i = c.issue(&OWNER, approval(&id, Purpose::Machine, true), 12)?;
    let result = exchange(
        &id,
        i,
        SITE,
        None,
        || 13,
        |hello| {
            let mut ch = c.challenge(hello, Purpose::Machine, 13)?;
            ch.hello.peer = None;
            Ok(ch)
        },
        |_| panic!("untrusted challenge released proof"),
    );
    assert!(result.is_err());
    Ok(())
}

#[test]
fn concurrent_claims_have_one_winner() -> Result<()> {
    let db = Db::new()?;
    let (id, server) = (Identity::generate(), Identity::generate());
    let mut store = db.open()?;
    let mut c = ctrl(&mut store, &server);
    let i = c.issue(&OWNER, approval(&id, Purpose::Machine, false), 12)?;
    let a = i.begin(&id, Purpose::Machine, SITE, None, None, 13)?;
    let ch = c.challenge(a.hello(), Purpose::Machine, 13)?;
    let (proof, _) = a.prove(&id, ch, 14)?;
    let barrier = std::sync::Barrier::new(2);
    let mut stores = [db.open()?, db.open()?];
    let wins = std::thread::scope(|scope| {
        let workers: Vec<_> = stores
            .iter_mut()
            .map(|s| {
                scope.spawn(|| {
                    let mut c = ctrl(s, &server);
                    barrier.wait();
                    c.redeem(copy(&proof), Purpose::Machine, 15).is_ok()
                })
            })
            .collect();
        workers
            .into_iter()
            .filter_map(|w| w.join().unwrap().then_some(()))
            .count()
    });
    assert_eq!(wins, 1);
    Ok(())
}

#[test]
fn changed_recipient_role_invalidates_pending_consent() -> Result<()> {
    let db = Db::new()?;
    let (id, server) = (Identity::generate(), Identity::generate());
    let mut store = db.open()?;
    store.person_add("fixture", "member", Role::Member, "$argon2id$fixture", 11)?;
    let mut c = ctrl(&mut store, &server);
    let mut request = approval(&id, Purpose::Device, false);
    request.person = 2;
    request.role = Role::Member;
    let i = c.issue(&OWNER, request, 12)?;
    let a = i.begin(&id, Purpose::Device, SITE, None, None, 13)?;
    let ch = c.challenge(a.hello(), Purpose::Device, 13)?;
    let (proof, _) = a.prove(&id, ch, 14)?;
    c.store
        .person_set_role("fixture", "member", Role::Guest, 15)?;
    c.store
        .person_set_role("fixture", "member", Role::Member, 16)?;
    assert!(c.redeem(proof, Purpose::Device, 17).is_err());
    Ok(())
}
