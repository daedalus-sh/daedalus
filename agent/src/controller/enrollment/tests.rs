use super::*;
use crate::node::enroll::Remote;
use daedalus_core::{
    identity::parse_fingerprint,
    invitation::{Challenge, Hello, Proof, Receipt},
    tunnel::{
        enrollment::{LocalKey, PeerConfig},
        parse_wg_key,
        testbox::*,
        wg_key,
    },
    wireguard::WireguardConfig,
};
use daedalus_store::ownership::{
    enrollment::{Snapshot, FAMILY},
    Executor,
};
use std::{path::PathBuf, time::Duration};

/// The client's half of a machine invitation, for the box's half
/// (service/web/access/enrollment.rs): the pin it proved, where its link is,
/// and the tunnel.
pub(super) fn exchange(
    id: &Identity,
    invite: Invitation,
    site: &str,
    installed_pin: Option<&str>,
    mut clock: impl FnMut() -> i64,
    challenge: impl FnOnce(Hello) -> Result<Challenge>,
    redeem: impl FnOnce(Proof) -> Result<Receipt<Remote>>,
) -> Result<(String, std::net::SocketAddrV4, WireguardConfig)> {
    let pin = installed_pin.map(parse_fingerprint).transpose()?;
    let key = LocalKey::generate();
    let peer = Some(key.public_key());
    let attempt = invite.begin(id, Purpose::Machine, site, pin.as_ref(), peer, clock())?;
    let offered = challenge(attempt.hello())?;
    let (proof, pending) = attempt.prove(id, offered, clock())?;
    let (pin, remote) = pending.accept(redeem(proof)?, clock())?;
    let wireguard = key.finish(remote.peer).map_err(anyhow::Error::msg)?;
    Ok((pin, remote.address, wireguard))
}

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
fn an_approved_machine_gets_its_tunnel_over_the_link_and_revoking_takes_it() -> Result<()> {
    let db = Db::new()?;
    let (id, server) = (Identity::generate(), Identity::generate());
    let mut store = db.open()?;
    let mut c = ctrl(&mut store, &server);
    let key = id.public_key().to_bytes();
    let invite = c.issue(&OWNER, approval(&id, Purpose::Machine, false), 12)?;
    let attempt = invite.begin(&id, Purpose::Machine, SITE, None, None, 13)?;
    let ch = c.challenge(attempt.hello(), Purpose::Machine, 13)?;
    let (proof, _) = attempt.prove(&id, ch, 13)?;
    let proven = c.redeem(proof, Purpose::Machine, 13)?;
    c.enroll_local(proven, || 13)?;
    let link = c.open_link(key, Purpose::Machine, 14)?;
    let peer_of = |db: &Db| -> Option<String> {
        rusqlite::Connection::open(db.0.join("db"))
            .unwrap()
            .query_row("SELECT peer FROM enrollment_grants", [], |r| r.get(0))
            .unwrap()
    };
    assert_eq!(peer_of(&db), None);

    // A key that is none, or the machine's own: nothing is written or asked.
    let own = wg_key(&key);
    for bad in ["x", &"é".repeat(22), &wg_key(&[0; 32]), &own] {
        let asked = c.machine_tunnel(
            &link,
            bad,
            15,
            |_, _| panic!("nothing to remove"),
            |_, _| panic!("no such key"),
        );
        assert!(asked.is_err());
        assert_eq!(peer_of(&db), None);
    }

    // The provider fails: what it was asked for is on the grant already, so
    // a revocation would remove it.
    let lost = LocalKey::generate().public_key();
    assert!(c
        .machine_tunnel(
            &link,
            &lost,
            15,
            |_, _| panic!("nothing to remove"),
            |exchange, peer| {
                assert!(*exchange == link.exchange() && peer == lost);
                assert_eq!(peer_of(&db).as_deref(), Some(lost.as_str()));
                anyhow::bail!("lost")
            },
        )
        .is_err());
    assert_eq!(peer_of(&db).as_deref(), Some(lost.as_str()));

    // Asked again with a new key: the old peer goes first, confirmed.
    let mine = LocalKey::generate();
    let wanted = mine.public_key();
    assert!(c
        .machine_tunnel(
            &link,
            &wanted,
            16,
            |_, _| anyhow::bail!("not confirmed"),
            |_, _| panic!("made beside an old one"),
        )
        .is_err());
    assert_eq!(peer_of(&db).as_deref(), Some(lost.as_str()));
    let mut removed = None;
    let mut responder = None;
    let remote = c.machine_tunnel(
        &link,
        &wanted,
        17,
        |_, old| {
            removed = Some(old.to_owned());
            Ok(())
        },
        |_, peer| {
            let key = parse_wg_key(peer).unwrap();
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
            Ok(remote)
        },
    )?;
    assert_eq!(removed, Some(lost));
    assert_eq!(peer_of(&db), Some(wanted.clone()));
    // The machine finishes it with the key only it holds, and it carries.
    let wireguard = mine.finish(remote.peer).map_err(anyhow::Error::msg)?;
    let settings = wireguard.checked().map_err(anyhow::Error::msg)?;
    let t = crate::node::tunnel::Tunnel::start(settings).unwrap();
    let stream = t.connect(7788, Duration::from_secs(10)).unwrap();
    assert!(echo(&stream, b"joined") == b"joined");

    // Revoked: nothing more is made for it, and its peer is taken down.
    c.revoke_enrollment(&OWNER, &link.exchange(), 18)?;
    let more = LocalKey::generate().public_key();
    assert!(c
        .machine_tunnel(
            &link,
            &more,
            19,
            |_, _| panic!("revoked, and removed here"),
            |_, _| panic!("revoked, and made"),
        )
        .is_err());
    let mut taken = Vec::new();
    assert_eq!(
        c.reconcile_enrollments(|exchange, peer| {
            taken.push((*exchange, peer.to_owned()));
            drop(responder.take());
            Ok(())
        })?,
        1
    );
    assert_eq!(taken, [(link.exchange(), wanted)]);
    Ok(())
}

/// A peer the provider cannot take away keeps its own record open; the ones
/// after it are taken away all the same.
#[test]
fn one_peer_that_stays_does_not_hold_the_others() -> Result<()> {
    let db = Db::new()?;
    let server = Identity::generate();
    let mut store = db.open()?;
    let mut c = ctrl(&mut store, &server);
    let mut peers = vec![];
    for at in [12, 22, 32] {
        let id = Identity::generate();
        let i = c.issue(&OWNER, approval(&id, Purpose::Machine, false), at)?;
        let p = prove(&mut c, &id, i, Purpose::Machine, None, at + 1)?;
        c.enroll_local(p, || at + 1)?;
        let link = c.open_link(id.public_key().to_bytes(), Purpose::Machine, at + 2)?;
        let peer = LocalKey::generate().public_key();
        let made = c.machine_tunnel(
            &link,
            &peer,
            at + 3,
            |_, _| panic!("none yet"),
            |_, _| anyhow::bail!("lost"),
        );
        assert!(made.is_err());
        c.revoke_enrollment(&OWNER, &link.exchange(), at + 4)?;
        peers.push(peer);
    }
    for stuck in &peers {
        let mut taken = vec![];
        let done = c.reconcile_enrollments(|_, peer| {
            ensure!(peer != stuck, "still there");
            taken.push(peer.to_owned());
            Ok(())
        });
        // Whatever is left open is the stuck one, or nothing.
        let left = c.store.outstanding_enrollments(&c.authority())?;
        assert_eq!(done.is_err(), !left.is_empty());
        assert!(left.iter().all(|r| r.peer.as_deref() == Some(stuck)));
        if stuck == &peers[0] {
            assert_eq!((taken.len(), left.len()), (2, 1));
        }
    }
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

fn prove(
    c: &mut Controller,
    id: &Identity,
    invite: Invitation,
    purpose: Purpose,
    peer: Option<String>,
    now: i64,
) -> Result<Proven> {
    let a = invite.begin(id, purpose, SITE, None, peer, now)?;
    let ch = c.challenge(a.hello(), purpose, now)?;
    let (proof, _) = a.prove(id, ch, now)?;
    c.redeem(proof, purpose, now)
}

#[test]
fn grants_require_current_full_keys_and_fresh_consent_to_rejoin() -> Result<()> {
    use grants::MachineMessage::*;
    let db = Db::new()?;
    let (id, server) = (Identity::generate(), Identity::generate());
    let key = id.public_key().to_bytes();
    let mut store = db.open()?;
    let mut c = ctrl(&mut store, &server);
    let invitation = c.issue(&OWNER, approval(&id, Purpose::Machine, false), 12)?;
    let other = c.issue(&OWNER, approval(&id, Purpose::Device, false), 12)?;
    let stale = prove(&mut c, &id, other, Purpose::Device, None, 13)?;
    let proven = prove(&mut c, &id, invitation, Purpose::Machine, None, 13)?;
    assert!(c.open_link(key, Purpose::Machine, 14).is_err());
    c.enroll_local(proven, || 14)?;
    let link = c.open_link(key, Purpose::Machine, 15)?;
    assert!(c.open_link(key, Purpose::Device, 15).is_err());
    assert!(c
        .issue(&OWNER, approval(&id, Purpose::Device, false), 15)
        .is_err());
    assert!(c.store.pause(F).is_err());
    let mut other_key = key;
    other_key[31] ^= 1;
    assert!(c.open_link(other_key, Purpose::Machine, 15).is_err());
    assert!(c.machine_message(&link, &other_key, Report, 15).is_err());
    for m in [
        Report,
        AcknowledgePolicy,
        AcceptAssignment,
        DeclineAssignment,
    ] {
        c.machine_message(&link, &key, m, 15)?;
    }
    drop(store);
    let mut store = db.open()?;
    let mut c = ctrl(&mut store, &server);
    c.site = "other";
    assert!(c.machine_message(&link, &key, Report, 16).is_err());
    c.site = SITE;
    c.fence.epoch = "outside-2";
    assert!(c.machine_message(&link, &key, Report, 16).is_err());
    c.fence = F;
    assert!(c.revoke_enrollment(&[0; 32], &link.exchange(), 16).is_err());
    c.machine_message(&link, &key, Report, 16)?;
    c.revoke_enrollment(&OWNER, &link.exchange(), 16)?;
    assert!(c.enroll_local(stale, || 16).is_err());
    let invitation = c.issue(&OWNER, approval(&id, Purpose::Machine, false), 17)?;
    let p = prove(&mut c, &id, invitation, Purpose::Machine, None, 17)?;
    c.enroll_local(p, || 17)?;
    let replacement = c.open_link(key, Purpose::Machine, 18)?;
    assert!(c.machine_message(&link, &key, Report, 18).is_err());
    assert!(c.revoke_enrollment(&OWNER, &link.exchange(), 18).is_err());
    c.machine_message(&replacement, &key, Report, 18)?;
    Ok(())
}

#[test]
fn a_phone_does_what_its_level_and_its_person_allow_now() -> Result<()> {
    use daedalus_controller_core::operations::{Catalog, Endpoint, Mode};
    let db = Db::new()?;
    let (id, server) = (Identity::generate(), Identity::generate());
    let key = id.public_key().to_bytes();
    let mut store = db.open()?;
    store.person_add("fixture", "other", Role::Owner, "$argon2id$fixture", 12)?;
    let mut c = ctrl(&mut store, &server);
    let request = || Approval {
        person: 2,
        ..approval(&id, Purpose::Device, false)
    };
    let machine = approval(&id, Purpose::Machine, false);
    assert!(c
        .issue_device(&OWNER, machine, Level::Act, "x", 13)
        .is_err());
    assert!(c
        .issue_device(&OWNER, request(), Level::Act, "", 13)
        .is_err());
    let invitation = c.issue_device(&OWNER, request(), Level::Look, "Phone", 13)?;
    let p = prove(&mut c, &id, invitation, Purpose::Device, None, 14)?;
    let digest = p.proof.challenge.hello.device_token_digest().unwrap();
    // The level is written with the invitation and gives nothing before the grant.
    let catalog = Catalog::load().map_err(anyhow::Error::msg)?;
    let me = Endpoint::Phone {
        method: "GET".into(),
        route: "/api/v1/me".into(),
    };
    let ask =
        |c: &mut Controller, now| c.device_operation(&digest, &catalog, &me, "identity.me", now);
    assert!(ask(&mut c, 14).is_err());
    c.enroll_local(p, || 14)?;
    let phone = c.open_link(key, Purpose::Device, 15)?;
    assert!(ask(&mut c, 15)? == (key, phone.exchange()));
    assert!(c
        .machine_message(&phone, &key, grants::MachineMessage::Report, 15)
        .is_err());
    assert!(c
        .device_operation(&[0; 32], &catalog, &me, "identity.me", 15)
        .is_err());

    // "Look" is every read of the phone's catalog and no write, "act" is all
    // of it, whatever the catalog says today.
    let allowed = |c: &mut Controller, now| -> Vec<Mode> {
        catalog
            .phone_operations()
            .filter(|(e, op)| c.phone_operation(&phone, &catalog, e, op, now).is_ok())
            .map(|(e, op)| catalog.lookup(e, op).unwrap().mode)
            .collect()
    };
    let all = catalog.phone_operations().count();
    let reads = allowed(&mut c, 16);
    assert!(!reads.is_empty() && reads.len() < all && reads.iter().all(|m| *m == Mode::Read));
    assert!(c
        .set_level(&[0; 32], &phone.exchange(), Level::Act, 16)
        .is_err());
    assert!(c.set_level(&OWNER, &[0; 32], Level::Act, 16).is_err());
    assert_eq!(allowed(&mut c, 16).len(), reads.len());
    c.set_level(&OWNER, &phone.exchange(), Level::Act, 16)?;
    assert_eq!(allowed(&mut c, 17).len(), all);
    c.set_level(&OWNER, &phone.exchange(), Level::Look, 17)?;
    assert_eq!(allowed(&mut c, 18).len(), reads.len());
    // Never past the phone's own door.
    for (endpoint, op) in [
        (&Endpoint::Browser, "identity.me"),
        (&me, "apply"),
        (&me, "not.an.operation"),
    ] {
        assert!(c
            .phone_operation(&phone, &catalog, endpoint, op, 18)
            .is_err());
    }

    assert!(c.store.device_seen(&phone.exchange())? == Some(("Phone".into(), None)));
    for (at, seen) in [(20, 20), (70, 20), (80, 80), (30, 80)] {
        c.store.touch_device(&phone.exchange(), at)?;
        assert!(c.store.device_seen(&phone.exchange())? == Some(("Phone".into(), Some(seen))));
    }

    // The approver's sign-out ends nothing; the person's role does, for good.
    c.store.session_revoke(&OWNER, 19, "logout")?;
    assert!(ask(&mut c, 20).is_ok());
    c.store
        .person_set_role("fixture", "other", Role::Guest, 21)?;
    c.store
        .person_set_role("fixture", "other", Role::Owner, 22)?;
    assert!(ask(&mut c, 23).is_err());
    assert!(c.open_link(key, Purpose::Device, 23).is_err());
    assert!(c.store.device_subject(c.fence, &digest).is_err());
    Ok(())
}

#[test]
fn a_phone_with_no_level_may_do_nothing_until_an_owner_chooses() -> Result<()> {
    use daedalus_controller_core::operations::Catalog;
    let db = Db::new()?;
    let (id, server) = (Identity::generate(), Identity::generate());
    let mut store = db.open()?;
    let mut c = ctrl(&mut store, &server);
    let invitation = c.issue(&OWNER, approval(&id, Purpose::Device, false), 12)?;
    let p = prove(&mut c, &id, invitation, Purpose::Device, None, 13)?;
    c.enroll_local(p, || 13)?;
    let phone = c.open_link(id.public_key().to_bytes(), Purpose::Device, 14)?;
    let catalog = Catalog::load().map_err(anyhow::Error::msg)?;
    let allowed = |c: &mut Controller| {
        catalog
            .phone_operations()
            .filter(|(e, op)| c.phone_operation(&phone, &catalog, e, op, 15).is_ok())
            .count()
    };
    assert_eq!(allowed(&mut c), 0);
    c.set_level(&OWNER, &phone.exchange(), Level::Look, 15)?;
    assert!(allowed(&mut c) > 0);
    // Gone with the grant, whatever the row still says.
    c.revoke_enrollment(&OWNER, &phone.exchange(), 15)?;
    assert_eq!(allowed(&mut c), 0);
    assert!(c
        .set_level(&OWNER, &phone.exchange(), Level::Act, 15)
        .is_err());
    Ok(())
}

#[test]
fn interrupted_provider_or_withdrawn_consent_never_authorizes_a_link() -> Result<()> {
    use daedalus_core::tunnel::enrollment::LocalKey;
    for case in ["timeout", "mismatch", "logout", "expiry"] {
        let db = Db::new()?;
        let (id, server) = (Identity::generate(), Identity::generate());
        let key = id.public_key().to_bytes();
        let mut store = db.open()?;
        let mut c = ctrl(&mut store, &server);
        let invitation = c.issue(&OWNER, approval(&id, Purpose::Machine, true), 12)?;
        let peer = LocalKey::generate().public_key();
        let p = prove(
            &mut c,
            &id,
            invitation,
            Purpose::Machine,
            Some(peer.clone()),
            13,
        )?;
        let mut times = [14, if case == "expiry" { 612 } else { 16 }].into_iter();
        let answer = c.enroll_remote(
            p,
            || times.next().unwrap(),
            |_, requested| {
                assert!(requested == peer);
                if case == "timeout" {
                    anyhow::bail!("provider unavailable")
                }
                if case == "logout" {
                    db.open()?.session_revoke(&OWNER, 15, "logout")?;
                }
                Ok(Remote {
                    address: std::net::SocketAddrV4::new(BOX, 7788),
                    peer: PeerConfig {
                        client_public_key: if case == "mismatch" {
                            LocalKey::generate().public_key()
                        } else {
                            requested.into()
                        },
                        address: MACHINE.into(),
                        server_public_key: LocalKey::generate().public_key(),
                        preshared_key: None,
                        endpoint: "127.0.0.1:12345".into(),
                        allowed_ips: vec![format!("{BOX}/32")],
                    },
                })
            },
        );
        assert!(answer.is_err());
        drop(store);
        let mut store = db.open()?;
        let mut c = ctrl(&mut store, &server);
        assert!(c.open_link(key, Purpose::Machine, 613).is_err());
        assert!(c.store.pause(F).is_err());
        assert!(c
            .reconcile_enrollments(|_, _| anyhow::bail!("unknown"))
            .is_err());
        assert_eq!(
            c.reconcile_enrollments(|_, expected| {
                assert!(expected == peer);
                Ok(())
            })?,
            1
        );
        assert_eq!(c.reconcile_enrollments(|_, _| panic!())?, 0);
        c.store.pause(F)?;
    }
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn outside_witness_blocks_restoring_live_grants_after_revocation() -> Result<()> {
    use crate::controller::authority::Authority;
    use sha2::{Digest, Sha256};
    use std::{
        fs,
        os::unix::fs::{MetadataExt, PermissionsExt},
        time::{SystemTime, UNIX_EPOCH},
    };
    let db =
        Db(std::env::temp_dir().join(format!("enroll-host-{}", Identity::generate().node_id())));
    fs::create_dir(&db.0)?;
    let authority = db.0.join("authority");
    let witness = db.0.join("witness");
    fs::create_dir(&authority)?;
    fs::create_dir(&witness)?;
    for (path, mode) in [(&db.0, 0o755), (&authority, 0o755), (&witness, 0o700)] {
        fs::set_permissions(path, fs::Permissions::from_mode(mode))?;
    }
    let (id, server) = (Identity::generate(), Identity::generate());
    let site = "a".repeat(32);
    let body = format!(
        r#"{{"controller":"{}","generation":1,"nonce":"{}","site":"{}","version":1}}"#,
        server.public_key_hex(),
        "b".repeat(32),
        site
    );
    let record = authority.join("record");
    fs::write(
        &record,
        format!("{body}\n{}\n", hex::encode(Sha256::digest(body.as_bytes()))),
    )?;
    fs::set_permissions(&record, fs::Permissions::from_mode(0o644))?;
    if fs::metadata(&db.0)?.uid() != 0 {
        // The full test runs as namespace root in the offline container.
        assert!(Authority::load(&authority, &server).is_err());
        return Ok(());
    }
    let a = Authority::load(&authority, &server)?;
    let mut store = db.open()?;
    let now = i64::try_from(SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs())?;
    store.people_enable()?;
    store.setup_code_mint(&[2; 32], now, 600)?;
    store.setup_first_owner(
        &[2; 32],
        "fixture",
        "$argon2id$fixture",
        &OWNER,
        now,
        TIMING,
    )?;
    let f = a.fence(Executor::Legacy, 1);
    store.enroll_family(f)?;
    store.pause(f)?;
    let snap = Snapshot::parse(
        br#"{"node_tokens":[],"node_tunnels":[],"node_pair_tickets":[],"enroll_codes":[]}"#,
    )?;
    let ck = snap.checkpoint()?;
    store.import_enrollment(f, &snap, &ck)?;
    let rust = store.transfer(f, Executor::Rust, &ck, &ck)?;
    store.resume(rust, &ck)?;
    store.enable_invitations(rust)?;
    store.initialize_enrollment_witness(&witness, rust)?;
    drop(a);
    let key = id.public_key().to_bytes();
    let mut h = host::Host {
        authority: &authority,
        witness: &witness,
        identity: &server,
        generation: 2,
        store: &mut store,
    };
    let invite = h.issue(&OWNER, approval(&id, Purpose::Machine, false))?;
    let attempt = invite.begin(&id, Purpose::Machine, &site, None, None, now)?;
    let challenge = h.challenge(attempt.hello(), Purpose::Machine)?;
    let (proof, pending) = attempt.prove(&id, challenge, now)?;
    let receipt = h.redeem_local(copy(&proof), Purpose::Machine)?;
    pending.accept(receipt, now)?;
    assert!(h.redeem_local(proof, Purpose::Machine).is_err());
    let link = h.open_link(key, Purpose::Machine)?;
    h.machine_message(&link, &key, grants::MachineMessage::Report)?;
    drop(store);
    let backup = db.0.join("before-revoke");
    fs::copy(db.0.join("db"), &backup)?;
    let mut current = db.open()?;
    let mut h = host::Host {
        authority: &authority,
        witness: &witness,
        identity: &server,
        generation: 2,
        store: &mut current,
    };
    h.revoke(&OWNER, &link.exchange())?;
    assert!(h
        .machine_message(&link, &key, grants::MachineMessage::Report)
        .is_err());
    let mut old = Store::open(&backup)?;
    // Negative control. A bare store check on the old copy still grants access.
    let a = Authority::load(&authority, &server)?;
    let mut c = Controller {
        store: &mut old,
        identity: &server,
        site: &a.site,
        fence: a.fence(Executor::Rust, 2),
    };
    c.machine_message(&link, &key, grants::MachineMessage::Report, now + 60)?;
    let mut stale = host::Host {
        authority: &authority,
        witness: &witness,
        identity: &server,
        generation: 2,
        store: &mut old,
    };
    assert!(stale
        .machine_message(&link, &key, grants::MachineMessage::Report)
        .is_err());
    assert!(stale.open_link(key, Purpose::Machine).is_err());
    Ok(())
}

#[test]
fn signed_device_leave_holds_tunnel_until_exact_cleanup_is_confirmed() -> Result<()> {
    use daedalus_core::tunnel::enrollment::LocalKey;
    let db = Db::new()?;
    let (phone, server) = (Identity::generate(), Identity::generate());
    let key = phone.public_key().to_bytes();
    let mut store = db.open()?;
    let mut c = ctrl(&mut store, &server);
    let invite = c.issue(&OWNER, approval(&phone, Purpose::Device, true), 12)?;
    let peer = LocalKey::generate().public_key();
    let proof = prove(
        &mut c,
        &phone,
        invite,
        Purpose::Device,
        Some(peer.clone()),
        13,
    )?;
    c.enroll_remote(
        proof,
        || 14,
        |_, requested| {
            Ok(Remote {
                address: std::net::SocketAddrV4::new(BOX, 7788),
                peer: PeerConfig {
                    client_public_key: requested.into(),
                    address: MACHINE.into(),
                    server_public_key: LocalKey::generate().public_key(),
                    preshared_key: None,
                    endpoint: "127.0.0.1:12345".into(),
                    allowed_ips: vec![format!("{BOX}/32")],
                },
            })
        },
    )?;
    let exchange = c.open_link(key, Purpose::Device, 15)?.exchange();
    c.store.leave_device(&c.authority(), &key, &exchange, 16)?;
    assert!(c.open_link(key, Purpose::Device, 16).is_err());
    assert!(c.open_link(key, Purpose::Machine, 16).is_err());
    assert!(c
        .reconcile_enrollments(|_, _| anyhow::bail!("absence not confirmed"))
        .is_err());
    assert_eq!(
        c.reconcile_enrollments(|id, expected| {
            ensure!(id == &exchange && expected == peer);
            Ok(())
        })?,
        1
    );
    assert_eq!(c.reconcile_enrollments(|_, _| panic!())?, 0);
    Ok(())
}
