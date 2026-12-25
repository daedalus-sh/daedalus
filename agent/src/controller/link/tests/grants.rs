use super::*;
use crate::controller::{
    authority::Authority,
    enrollment::{host::Host, Approval},
    link::grants::HostConfig,
};
use anyhow::{ensure, Result};
use daedalus_core::invitation::Purpose;
use daedalus_people::TIMING;
use daedalus_store::{
    ownership::{
        enrollment::Snapshot,
        machines::{Image, Settled, FAMILY},
        Admission, Request,
    },
    people::Role as PersonRole,
    Store,
};
use sha2::{Digest, Sha256};
use std::{
    fs,
    os::unix::fs::{MetadataExt, PermissionsExt},
    time::{SystemTime, UNIX_EPOCH},
};

pub(super) const OWNER: [u8; 32] = [7; 32];
pub(super) struct Dir(PathBuf);
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn image(node: &Identity, state: &str) -> Image {
    serde_json::json!({"id":node.node_id(),"public_key":node.public_key_hex(),"state":state,"hostname":"test","os":"macos"}).as_object().unwrap().clone()
}
fn write(
    cfg: &HostConfig,
    db: &mut Store,
    node: &Identity,
    key: &str,
    image: Option<Image>,
) -> Result<()> {
    let id = node.node_id();
    let r = Request {
        principal: "fixture",
        operation: "machine.write",
        target: &id,
        key,
        intent: &[5; 32],
    };
    let Admission::New(run) = db.admit(FAMILY, r, true)? else {
        unreachable!()
    };
    db.begin_effect(FAMILY, run, r, true)?;
    let rows = [(id, image)];
    assert!(db.write_machines(run, &rows).is_err());
    cfg.write(db, run, &rows)?;
    db.settle(run, Settled::Applied)
}
fn journal_head(db: &Store) -> Result<i64> {
    Ok(db
        .machine_journal(0, 512)?
        .last()
        .map_or(0, |(seq, ..)| *seq))
}
fn join(cfg: &HostConfig, db: &mut Store, client: &Identity, purpose: Purpose) -> Result<[u8; 32]> {
    let mut host = Host {
        authority: &cfg.authority,
        witness: &cfg.witness,
        identity: &cfg.identity,
        store: db,
    };
    let key = client.public_key().to_bytes();
    let invite = host.issue(
        &OWNER,
        Approval {
            person: 1,
            role: PersonRole::Owner,
            purpose,
            key,
            remote: false,
        },
    )?;
    let at = i64::try_from(SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs())?;
    let attempt = invite.begin(client, purpose, &"a".repeat(32), None, None, at)?;
    let ch = host.challenge(attempt.hello(), purpose)?;
    let (proof, pending) = attempt.prove(client, ch, at)?;
    pending.accept(host.redeem_local(proof, purpose)?, at)?;
    Ok(host.open_link(key, purpose)?.exchange())
}

/// A controller with one owner signed in (`OWNER`), and `kept` approved
/// before enrollment existed. None when
/// not root: the authority record must be root's.
pub(super) struct Site {
    pub(super) ctl: Ctl,
    db: Store,
    record: PathBuf,
    allow: PathBuf,
    dir: Dir,
}
impl Site {
    fn cfg(&self) -> &HostConfig {
        self.ctl.registry.grants.host.as_ref().unwrap()
    }
}
fn site(name: &str, kept: &[&Identity]) -> Result<Option<Site>> {
    site_with(name, kept, |registry, _| registry)
}
pub(super) fn site_with(
    name: &str,
    kept: &[&Identity],
    more: impl FnOnce(Registry, &Identity) -> Registry,
) -> Result<Option<Site>> {
    let dir = Dir(scratch(name));
    let config = HostConfig {
        authority: dir.0.join("authority"),
        file: dir.0.join("controller"),
        witness: dir.0.join("witness"),
        identity: Identity::generate(),
    };
    fs::create_dir(&config.authority)?;
    fs::create_dir(&config.witness)?;
    for (path, mode) in [
        (&dir.0, 0o755),
        (&config.authority, 0o755),
        (&config.witness, 0o700),
    ] {
        fs::set_permissions(path, fs::Permissions::from_mode(mode))?;
    }
    let record = config.authority.join("record");
    let body = format!(
        r#"{{"controller":"{}","generation":1,"nonce":"{}","site":"{}","version":1}}"#,
        config.identity.public_key_hex(),
        "b".repeat(32),
        "a".repeat(32)
    );
    fs::write(
        &record,
        format!("{body}\n{}\n", hex::encode(Sha256::digest(body.as_bytes()))),
    )?;
    fs::set_permissions(&record, fs::Permissions::from_mode(0o644))?;
    if fs::metadata(&dir.0)?.uid() != 0 {
        assert!(Authority::load(&config.authority, &config.identity).is_err());
        return Ok(None);
    }
    let a = Authority::load(&config.authority, &config.identity)?;
    let mut db = Store::open(&config.file)?;
    let at = i64::try_from(SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs())?;
    db.people_enable()?;
    db.setup_code_mint(&[2; 32], at, 600)?;
    db.setup_first_owner(&[2; 32], "fixture", "$argon2id$fixture", &OWNER, at, TIMING)?;
    let initial: Vec<_> = kept.iter().map(|n| image(n, "approved")).collect();
    db.stage_machines(&initial)?;
    db.stage_enrollment(
        a.epoch(),
        &Snapshot::parse(br#"{"node_tokens":[],"node_tunnels":[]}"#)?,
    )?;
    db.initialize_enrollment_witness(&config.witness, a.epoch())?;
    assert!(db
        .initialize_enrollment_witness(&config.witness, a.epoch())
        .is_err());
    drop(a);
    let events = events();
    let mut limits = fast();
    if name == "flood" {
        // One address stands in for the eight a real flood would need.
        limits.pending_per_ip = limits.max_pending;
        limits.unknown_per_minute = 1000;
    }
    let mut registry = Registry::new(events.clone(), limits);
    let server = config.identity.clone();
    registry.grants.host = Some(config);
    let allow = dir.0.join("allow");
    let registry = Arc::new(more(registry.with_allow_list(allow.clone()), &server));
    let ctl = Ctl {
        listener: listen("127.0.0.1:0".parse()?, &server, registry.clone())?,
        registry,
        id: server,
        events,
    };
    Ok(Some(Site {
        ctl,
        db,
        record,
        allow,
        dir,
    }))
}

#[test]
fn live_links_follow_witnessed_revocations_and_never_replay_old_approvals() -> Result<()> {
    let (old, other, phone, new) = (id(31), id(32), id(33), id(34));
    let Some(Site {
        ctl,
        mut db,
        record,
        allow,
        dir,
    }) = site("wit", &[&old, &other])?
    else {
        return Ok(());
    };
    let registry = ctl.registry.clone();
    let cfg = registry.grants.host.as_ref().unwrap();
    let desired = || {
        vec![&old, &other, &phone, &new]
            .into_iter()
            .map(|n| {
                entry(
                    n,
                    DesiredState::Approved,
                    wire::Policy {
                        santree: true,
                        ..Default::default()
                    },
                )
            })
            .collect()
    };
    registry.set_desired(desired());
    assert!(fs::read_to_string(&allow)?.contains(&old.node_id()));
    let stamp = || fs::read(cfg.witness.join("current")).unwrap();
    let prior = stamp();
    let (_old, reply) = raw(&ctl, &old)?;
    assert!(reply.contains(r#""state":"approved""#));
    let (_second, reply) = raw(&ctl, &other)?;
    assert!(reply.contains(r#""state":"approved""#));
    // The set names it, and nothing was ever decided in the store: neither
    // approved nor waiting.
    assert!(raw(&ctl, &new)?.1.contains("just decided"));
    assert!(prior == stamp());
    assert!(join(cfg, &mut db, &old, Purpose::Device).is_err());
    let pid = phone.node_id();
    let key = phone.public_key().to_bytes();
    let device = join(cfg, &mut db, &phone, Purpose::Device)?;
    assert!(raw(&ctl, &phone)?.1.contains("enrollment unavailable"));
    let light = |h: &mut Hello| {
        h.os = "ios".into();
        h.kind = Some(wire::NodeKind::Light);
    };
    assert!(raw_hello(&ctl, &old, light)?
        .1
        .contains("enrollment unavailable"));
    assert!(registry.grants.binding(&key).is_err());
    // Even a stale machine assignment must not grant a shell or commands.
    registry.set_desired(desired());
    assert!(!fs::read_to_string(&allow)?.contains(&pid));
    let (mut peer, reply) = raw_hello(&ctl, &phone, light)?;
    assert!(reply.contains(r#""state":"approved""#) && !reply.contains("santree"));
    assert!(registry.command(&pid, Command::CheckUpdate).is_err());
    peer.send(&wire::request(
        2,
        name::POLICY_REQUEST,
        &serde_json::json!({}),
    ))?;
    wait_for("device policy request rejected", 3, || {
        !summary(&ctl, &phone).unwrap().connected
    });
    registry.set_desired(desired().into_iter().filter(|d| d.id != pid).collect());
    let (mut idle, reply) = raw_hello(&ctl, &phone, light)?;
    assert!(reply.contains(r#""state":"approved""#));
    assert!(db.machine(&pid)?.is_none());
    Host {
        authority: &cfg.authority,
        witness: &cfg.witness,
        identity: &cfg.identity,
        store: &mut db,
    }
    .revoke(&OWNER, &device)?;
    wait_for("idle device revoked", 3, || {
        registry.get(&pid, true).is_err()
    });
    assert!(raw_hello(&ctl, &phone, light)?
        .1
        .contains("enrollment unavailable"));
    let replacement = join(cfg, &mut db, &phone, Purpose::Device)?;
    assert_ne!(device, replacement);
    let _ = idle.send(&wire::request(3, name::LEAVE, &serde_json::json!({})));
    assert!(registry
        .grants
        .device_report(&key, &device, || panic!("stale report"))
        .is_err());
    assert!(registry.grants.leave_device(&key, &device).is_err());
    assert!(registry
        .grants
        .leave_device(&other.public_key().to_bytes(), &replacement)
        .is_err());
    // The same client as the iOS app, with no machine assignment.
    let (link, stop, thread) = spawn_light(&ctl, &phone);
    link.report(&phone_telemetry()).unwrap();
    wait_for("signed light status and telemetry", 5, || {
        registry
            .get(&pid, true)
            .is_ok_and(|d| d.telemetry.is_some() && d.node.status.is_some())
    });
    assert_eq!(summary(&ctl, &phone).unwrap().kind, wire::NodeKind::Light);
    let app = ctl.events.subscribe();
    link.leave(Duration::from_secs(5)).unwrap();
    thread.join().unwrap();
    drop(stop);
    assert!(!app.try_iter().any(|l| l.contains("nodes.left")));
    wait_for("device reports forgotten", 3, || {
        registry.get(&pid, true).is_err()
    });
    assert!(raw_hello(&ctl, &phone, light)?
        .1
        .contains("enrollment unavailable"));
    assert!(db.machine(&pid)?.is_none());
    assert!(registry.grants.leave_device(&key, &replacement).is_err());
    let stale = dir.0.join("prior");
    // With its write-ahead log: the last commits may be there alone.
    for part in ["", "-wal"] {
        fs::copy(
            format!("{}{part}", cfg.file.display()),
            format!("{}{part}", stale.display()),
        )?;
    }
    write(cfg, &mut db, &old, "revoke", Some(image(&old, "revoked")))?;
    // A new invitation must not silently undo an explicit revocation.
    assert!(join(cfg, &mut db, &old, Purpose::Machine).is_err());
    registry.retry_allow_list();
    assert!(!fs::read_to_string(&allow)?.contains(&old.node_id()));
    assert!(fs::read_to_string(&allow)?.contains(&other.node_id()));
    wait_for("legacy link to expire", 3, || {
        !summary(&ctl, &old).unwrap().connected
    });
    assert!(summary(&ctl, &other).unwrap().connected);
    assert!(registry
        .command(&old.node_id(), Command::CheckUpdate)
        .is_err());
    write(cfg, &mut db, &old, "restore", Some(image(&old, "approved")))?;
    registry.set_desired(desired());
    assert!(raw(&ctl, &old)?.1.contains("enrollment unavailable"));
    assert!(!fs::read_to_string(&allow)?.contains(&old.node_id()));
    let mut prior = Store::enrollment_reader(&stale)?;
    let a = Authority::load(&cfg.authority, &cfg.identity)?;
    ensure!(
        prior.preserved_link(a.epoch(), &old.node_id(), old.public_key().as_bytes())?,
        "expected stale approval"
    );
    assert!(prior
        .with_current_sessions(&cfg.witness, a.epoch(), |_| Ok(()))
        .is_err());

    // A queued command belongs to this exact grant. It cannot follow the
    // same application key onto a later signed enrollment.
    let grant = join(cfg, &mut db, &old, Purpose::Machine)?;
    assert!(
        registry
            .command(&old.node_id(), Command::CheckUpdate)
            .map_err(|_| anyhow::anyhow!("queue rejected"))?
            .queued
    );
    Host {
        authority: &cfg.authority,
        witness: &cfg.witness,
        identity: &cfg.identity,
        store: &mut db,
    }
    .revoke(&OWNER, &grant)?;
    assert!(raw(&ctl, &old)?.1.contains("enrollment unavailable"));
    join(cfg, &mut db, &old, Purpose::Machine)?;
    let (mut fresh, reply) = raw(&ctl, &old)?;
    assert!(reply.contains(r#""state":"approved""#));
    assert!(matches!(fresh.recv()?, ltls::Recv::Idle));
    write(cfg, &mut db, &old, "delete", None)?;
    let _ = fresh.send(wire::HB_LINE);
    wait_for("signed link to expire", 3, || {
        !summary(&ctl, &old).unwrap().connected
    });
    // Forgotten here, still in the last set: not approved from it.
    assert!(raw(&ctl, &old)?.1.contains("enrollment unavailable"));
    assert!(summary(&ctl, &other).unwrap().connected);
    // Forget preserves the machine's application identity on the Mac.
    // The new grant authorizes only that TLS client, for a fresh policy.
    let before = journal_head(&db)?;
    let exchanged = join(cfg, &mut db, &old, Purpose::Machine)?;
    ensure!(exchanged != grant);
    let key = old.public_key().to_bytes();
    assert!(registry.grants.binding(&key).is_err());
    assert!(raw_hello(&ctl, &old, |h| h.node_id = other.node_id())?
        .1
        .contains("enrollment unavailable"));
    assert!(
        raw_hello(&ctl, &old, |h| h.kind = Some(wire::NodeKind::Light))?
            .1
            .contains("enrollment unavailable")
    );
    assert!(db.machine(&old.node_id())?.is_none());
    let (_mac, answer) = raw_hello(&ctl, &old, |h| {
        h.hostname = "fixture-mac".into();
        h.os = "macos".into();
        h.arch = "aarch64".into();
    })?;
    assert!(answer.contains(r#""state":"approved""#));
    assert!(answer.contains(r#""claude_remote_control":false"#));
    assert!(registry.metrics().contains(&format!(
        "daedalus_agent_link_alert{{node=\"{}\"}} 0\n",
        old.node_id()
    )));
    let saved = db.machine(&old.node_id())?.unwrap();
    ensure!(
        saved["public_key"] == old.public_key_hex()
            && saved["approved_by"] == "fixture"
            && saved["hostname"] == "fixture-mac"
            && saved["os"] == "macos"
            && saved["arch"] == "aarch64"
            && saved["policy"]
                == serde_json::json!({
                    "claudeRemoteControl": false,
                    "alertLinkDown": false
                })
    );
    assert!(!fs::read_to_string(&allow)?.contains(&old.node_id()));
    assert!(fs::read_to_string(&allow)?.contains(&other.node_id()));
    let after = journal_head(&db)?;
    assert_eq!(after, before + 1);
    assert_eq!(db.journalled_join(0)?, (after, true));
    assert_eq!(db.journalled_join(after)?, (after, false));
    // Reconnects neither reset an existing row nor emit another journal entry.
    let (_again, answer) = raw(&ctl, &old)?;
    assert!(answer.contains(r#""state":"approved""#));
    assert!(db.machine(&old.node_id())?.is_some_and(|r| r == saved));
    assert_eq!(journal_head(&db)?, after);
    assert!(summary(&ctl, &other).unwrap().connected);
    // The store held whole by another connection for longer than any one
    // read waits: the links ask again and stay.
    drop(db);
    let holder = rusqlite::Connection::open(&cfg.file)?;
    holder.busy_timeout(Duration::from_secs(5))?;
    // The rollback journal, where a holder shuts readers out; the change waits
    // for a moment between the links' own reads.
    wait_for("the store to be the holder's alone", 5, || {
        holder.pragma_update(None, "journal_mode", "delete").is_ok()
    });
    holder.execute_batch("BEGIN EXCLUSIVE")?;
    std::thread::sleep(Duration::from_millis(1500));
    holder.execute_batch("COMMIT")?;
    std::thread::sleep(Duration::from_millis(300));
    assert!(summary(&ctl, &other).unwrap().connected);
    fs::write(&record, b"corrupt")?;
    wait_for("idle link to lose authority", 3, || {
        !summary(&ctl, &other).unwrap().connected
    });
    assert!(registry
        .command(&other.node_id(), Command::CheckUpdate)
        .is_err());
    Ok(())
}

/// The digits as the machine makes them, from the answer to its hello.
fn digits(ctl: &Ctl, node: &Identity, answer: &str) -> Result<String> {
    let v: serde_json::Value = serde_json::from_str(answer)?;
    ensure!(v["ok"]["state"] == "pending", "{answer}");
    let mut nonce = [0; 32];
    hex::decode_to_slice(v["ok"]["pairing"].as_str().unwrap_or_default(), &mut nonce)?;
    Ok(daedalus_core::pairing_code::pairing_code(
        &ctl.id.public_key().to_bytes(),
        &node.public_key().to_bytes(),
        &nonce,
    ))
}

fn gone(ctl: &Ctl, node: &Identity) {
    wait_for("the waiting link to end", 3, || {
        !summary(ctl, node).unwrap().connected
    });
}

#[test]
fn an_unknown_machine_waits_with_no_right_until_its_key_is_approved() -> Result<()> {
    let (kept, new, other) = (id(41), id(42), id(43));
    let Some(mut s) = site("wait", &[&kept])? else {
        return Ok(());
    };
    let registry = s.ctl.registry.clone();
    let stamp = |s: &Site| fs::read(s.cfg().witness.join("current")).unwrap();
    let before = (stamp(&s), journal_head(&s.db)?);
    let (nid, key) = (new.node_id(), new.public_key().to_bytes());

    // It waits; both sides show the same digits, other ones each time.
    let (first, answer) = raw(&s.ctl, &new)?;
    let code = digits(&s.ctl, &new, &answer)?;
    let row = summary(&s.ctl, &new).unwrap();
    assert_eq!(row.state, NodeState::Pending);
    assert_eq!(row.pairing_code.as_deref(), Some(code.as_str()));
    drop(first);
    // Whatever it says but a heartbeat ends the link, and none is kept.
    for line in [
        wire::event(name::STATUS, &serde_json::json!({})),
        wire::event(name::TELEMETRY, &Telemetry::default()),
        wire::event(name::CLAUDE_ROSTER, &serde_json::json!(null)),
        wire::request(2, name::LEAVE, &serde_json::json!({})),
        wire::request(2, name::POLICY_REQUEST, &serde_json::json!({})),
    ] {
        let (mut peer, _) = raw(&s.ctl, &new)?;
        peer.send(wire::HB_LINE)?;
        peer.send(&line)?;
        gone(&s.ctl, &new);
        let d = registry.get(&nid, true).unwrap();
        assert!(d.telemetry.is_none() && d.node.status.is_none(), "{line}");
    }
    let (_peer, answer) = raw(&s.ctl, &new)?;
    assert_ne!(digits(&s.ctl, &new, &answer)?, code);
    assert!(registry.command(&nid, Command::CheckUpdate).is_err());
    assert_eq!(registry.queued_commands(), 0);
    assert!(registry.grants.binding(&key).is_err());
    assert!(!registry.metrics().contains(&nid));
    // A phone's key does not wait here.
    assert!(raw_hello(&s.ctl, &other, |h| {
        h.os = "ios".into();
        h.kind = Some(wire::NodeKind::Light);
    })?
    .1
    .contains("enrollment unavailable"));
    // None of it was written anywhere.
    assert!(s.db.machine(&nid)?.is_none());
    assert!(before == (stamp(&s), journal_head(&s.db)?));

    // The page named another key than the one that waits under this id, or a
    // machine that does not wait: nothing is approved.
    let wrong = other.public_key().to_bytes();
    assert!(!registry.approve(&nid, &wrong, &OWNER)?);
    assert!(!registry.approve(&other.node_id(), &wrong, &OWNER)?);
    assert!(!registry.approve(&kept.node_id(), kept.public_key().as_bytes(), &OWNER)?);
    // Nor by a session that is not an owner's.
    assert!(registry.approve(&nid, &key, &[8; 32]).is_err());
    assert!(s.db.machine(&nid)?.is_none());
    assert!(summary(&s.ctl, &new).unwrap().connected);

    // Approved: the waiting link ends, and the next is under the grant.
    assert!(registry.approve(&nid, &key, &OWNER)?);
    gone(&s.ctl, &new);
    let saved = s.db.machine(&nid)?.unwrap();
    assert_eq!(saved["public_key"], new.public_key_hex());
    assert_eq!(
        (&saved["state"], &saved["approved_by"]),
        (&"approved".into(), &"fixture".into())
    );
    let (mut linked, answer) = raw(&s.ctl, &new)?;
    assert!(answer.contains(r#""state":"approved""#) && !answer.contains("pairing"));
    assert_eq!(summary(&s.ctl, &new).unwrap().pairing_code, None);
    assert!(!registry.approve(&nid, &key, &OWNER)?);
    linked.send(&wire::event(name::TELEMETRY, &Telemetry::default()))?;
    wait_for("the approved machine's telemetry", 3, || {
        registry
            .get(&nid, true)
            .is_ok_and(|d| d.telemetry.is_some())
    });

    // Revoked: turned away, never back to waiting.
    let cfg = s.ctl.registry.grants.host.as_ref().unwrap();
    write(cfg, &mut s.db, &new, "revoke", Some(image(&new, "revoked")))?;
    gone(&s.ctl, &new);
    assert!(raw(&s.ctl, &new)?.1.contains("enrollment unavailable"));
    assert!(registry.approve(&nid, &key, &OWNER).is_ok_and(|done| !done));
    // Forgotten: it may ask again, and the old grant does not come back.
    write(cfg, &mut s.db, &new, "forget", None)?;
    registry.set_desired(vec![]);
    let (_again, answer) = raw(&s.ctl, &new)?;
    digits(&s.ctl, &new, &answer)?;
    assert!(registry.approve(&nid, &key, &OWNER)?);
    gone(&s.ctl, &new);
    let (_linked, answer) = raw(&s.ctl, &new)?;
    assert!(answer.contains(r#""state":"approved""#));

    // The approver loses the role: the machine's grant ends with it.
    rusqlite::Connection::open(&cfg.file)?
        .execute("UPDATE people SET disabled_at=1 WHERE id=1", [])?;
    gone(&s.ctl, &new);
    assert!(raw(&s.ctl, &new)?.1.contains("enrollment unavailable"));
    Ok(())
}

#[test]
fn a_waiting_link_is_never_approved_by_the_set_and_no_failure_reads_as_unknown() -> Result<()> {
    let (new, withdrawn) = (id(44), id(45));
    let Some(mut s) = site("wait2", &[])? else {
        return Ok(());
    };
    let registry = s.ctl.registry.clone();
    let (_peer, answer) = raw(&s.ctl, &new)?;
    digits(&s.ctl, &new, &answer)?;
    // The set approves its key while it waits: no state, no policy, no
    // command on that link. It ends.
    let ok = approve(&registry, &new, claude_policy());
    assert!(ok.approved.is_empty() && ok.policy.is_empty());
    assert!(registry
        .command(&new.node_id(), Command::CheckUpdate)
        .is_err());
    gone(&s.ctl, &new);
    registry.set_desired(vec![]);

    // A grant withdrawn before its machine ever connected is a decision.
    let cfg = registry.grants.host.as_ref().unwrap();
    let exchange = join(cfg, &mut s.db, &withdrawn, Purpose::Machine)?;
    Host {
        authority: &cfg.authority,
        witness: &cfg.witness,
        identity: &cfg.identity,
        store: &mut s.db,
    }
    .revoke(&OWNER, &exchange)?;
    assert!(raw(&s.ctl, &withdrawn)?
        .1
        .contains("enrollment unavailable"));

    // A record that does not read: refused, and the waiting link ends.
    let (_peer, answer) = raw(&s.ctl, &new)?;
    digits(&s.ctl, &new, &answer)?;
    fs::write(&s.record, b"corrupt")?;
    gone(&s.ctl, &new);
    assert!(raw(&s.ctl, &new)?.1.contains("enrollment unavailable"));
    Ok(())
}

/// Sixteen strangers wait and talk as fast as they can: each is cut off, and
/// the owner's writes get in all along.
#[test]
fn waiting_links_that_flood_are_cut_and_hold_no_write() -> Result<()> {
    let Some(mut s) = site("flood", &[])? else {
        return Ok(());
    };
    let witness = s.cfg().witness.clone();
    let a = Authority::load(&s.cfg().authority, &s.cfg().identity)?;
    let mut loud = vec![];
    for n in 0..16 {
        let mut t = raw(&s.ctl, &id(100 + n))?.0;
        loud.push(std::thread::spawn(move || {
            let until = std::time::Instant::now() + Duration::from_secs(8);
            while std::time::Instant::now() < until {
                if t.send(wire::HB_LINE).is_err() {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(2));
            }
            false
        }));
    }
    for n in 0..60 {
        s.db.witnessed_enrollment(&witness, a.epoch(), |_| Ok(()))
            .unwrap_or_else(|e| panic!("write {n}: {e:#}"));
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(loud.into_iter().all(|h| h.join().unwrap()));
    // One that only beats, a few times over what a machine does, stays.
    let calm = id(120);
    let (mut t, _) = raw(&s.ctl, &calm)?;
    for _ in 0..10 {
        t.send(wire::HB_LINE)?;
    }
    std::thread::sleep(Duration::from_millis(1500));
    assert!(summary(&s.ctl, &calm).unwrap().connected);
    Ok(())
}

#[test]
fn not_mine_ends_the_wait_and_keeps_its_address_quiet() -> Result<()> {
    let (kept, new, next) = (id(51), id(52), id(53));
    let Some(s) = site("notmine", &[&kept])? else {
        return Ok(());
    };
    let registry = s.ctl.registry.clone();
    approve(&registry, &kept, claude_policy());
    let (_kept, _) = raw(&s.ctl, &kept)?;
    let (_new, answer) = raw(&s.ctl, &new)?;
    let code = digits(&s.ctl, &new, &answer)?;
    let key = new.public_key().to_bytes();
    // Two waiting rows never show the same digits.
    let (_next, answer) = raw(&s.ctl, &next)?;
    let own = digits(&s.ctl, &next, &answer)?;
    assert!(!registry.show_code(&next.node_id(), 0, code));
    let row = summary(&s.ctl, &next).unwrap();
    assert_eq!(row.pairing_code, Some(own));
    // Another key under that id, or a machine already in: nothing.
    assert!(!registry.turn_away(&new.node_id(), &[9; 32]));
    assert!(!registry.turn_away(&kept.node_id(), kept.public_key().as_bytes()));
    assert!(summary(&s.ctl, &new).unwrap().connected);

    assert!(registry.turn_away(&new.node_id(), &key));
    gone(&s.ctl, &new);
    assert!(!registry.turn_away(&new.node_id(), &key));
    for stranger in [&new, &id(54)] {
        assert!(raw(&s.ctl, stranger)?.1.contains("no more unknown"));
    }
    // The approved machine at that address comes and goes as before.
    assert!(raw(&s.ctl, &kept)?.1.contains(r#""state":"approved""#));
    assert!(s.db.machine(&new.node_id())?.is_none());
    Ok(())
}

#[test]
fn a_name_that_hides_text_is_shown_plain() -> Result<()> {
    let Some(s) = site("plain", &[])? else {
        return Ok(());
    };
    let (new, blank) = (id(55), id(56));
    let named = |name: &'static str| move |h: &mut Hello| h.hostname = name.into();
    let (_t, answer) = raw_hello(&s.ctl, &new, named("Ana’s\u{202e}\u{200b} Mac"))?;
    digits(&s.ctl, &new, &answer)?;
    let row = summary(&s.ctl, &new).unwrap();
    assert_eq!(row.hostname.as_deref(), Some("Ana’s Mac"));
    let answer = raw_hello(&s.ctl, &blank, named("\u{200b}\u{2060}"))?.1;
    assert!(answer.contains("hostname is empty"), "{answer}");
    Ok(())
}

/// What the box answers to a request on an open link.
fn ask(t: &mut ltls::Tls, id: u64, m: &str, p: &serde_json::Value) -> Result<String> {
    t.send(&wire::request(id, m, p))?;
    for _ in 0..100 {
        match t.recv()? {
            ltls::Recv::Line(l) => {
                let l = String::from_utf8(l)?;
                let v: serde_json::Value = serde_json::from_str(&l)?;
                if v["id"] == id {
                    return Ok(l);
                }
            }
            ltls::Recv::Idle => {}
            ltls::Recv::Closed => anyhow::bail!("closed"),
        }
    }
    anyhow::bail!("no answer")
}

#[test]
fn a_tunnel_is_only_for_a_machine_under_its_own_grant() -> Result<()> {
    let (kept, new, waiting) = (id(46), id(47), id(48));
    let Some(s) = site("tunnel", &[&kept])? else {
        return Ok(());
    };
    let registry = s.ctl.registry.clone();
    let peer = serde_json::json!({"public_key": "A".repeat(43) + "="});

    // One that waits is cut off, like for anything else it says.
    let (mut t, answer) = raw(&s.ctl, &waiting)?;
    digits(&s.ctl, &waiting, &answer)?;
    assert!(ask(&mut t, 2, name::TUNNEL, &peer).is_err());

    // One kept from before the grants has none to hang a tunnel on.
    approve(&registry, &kept, claude_policy());
    let (mut t, answer) = raw(&s.ctl, &kept)?;
    assert!(answer.contains(r#""state":"approved""#), "{answer}");
    assert!(ask(&mut t, 2, name::TUNNEL, &peer)?.contains("could not make a tunnel"));

    // An approved one: a bad question is said so; with no VPN on this box
    // there is no tunnel, nothing is kept for it, and the link lives on.
    let (_w, answer) = raw(&s.ctl, &new)?;
    digits(&s.ctl, &new, &answer)?;
    let key = new.public_key().to_bytes();
    assert!(registry.approve(&new.node_id(), &key, &OWNER)?);
    gone(&s.ctl, &new);
    let (mut t, _) = raw(&s.ctl, &new)?;
    let bad = serde_json::json!({"public_key": 7});
    assert!(ask(&mut t, 2, name::TUNNEL, &bad)?.contains("bad_request"));
    assert!(ask(&mut t, 3, name::TUNNEL, &peer)?.contains("could not make a tunnel"));
    assert!(ask(&mut t, 4, name::TUNNEL, &peer)?.contains("try again in a minute"));
    let peers: i64 = rusqlite::Connection::open(&s.cfg().file)?.query_row(
        "SELECT count(*) FROM enrollment_grants WHERE peer IS NOT NULL",
        [],
        |r| r.get(0),
    )?;
    assert_eq!(peers, 0);
    assert!(summary(&s.ctl, &new).unwrap().connected);
    // A revocation asks for the old tunnels to take away: this box, like
    // every new one, never had any.
    let a = Authority::load(&s.cfg().authority, &s.cfg().identity)?;
    assert!(s.db.withdrawn_tunnels(a.epoch())?.is_empty());
    Ok(())
}

/// A controller whose host names no authority answers its machines, and
/// lets none in.
#[test]
fn without_an_authority_nobody_links() -> Result<()> {
    let events = events();
    let server = id(200);
    let registry =
        Arc::new(Registry::new(Arc::clone(&events), fast()).with_enrollment_guard(server.clone())?);
    let ctl = Ctl {
        listener: listen("127.0.0.1:0".parse()?, &server, registry.clone())?,
        registry: registry.clone(),
        id: server,
        events,
    };
    let node = id(35);
    // Not even one the desired set approves.
    registry.set_desired(vec![entry(
        &node,
        DesiredState::Approved,
        wire::Policy::default(),
    )]);
    assert!(raw(&ctl, &node)?.1.contains("enrollment unavailable"));
    assert!(registry
        .grants
        .binding(&node.public_key().to_bytes())
        .is_err());
    Ok(())
}

/// A phone paired with a code, from its recorded report on: its row for the
/// pages, while it is away and after the controller started again, until its
/// grant ends. The web's own test reads the same file (service/web/nodes.rs).
#[test]
fn a_paired_phone_is_kept_for_its_page_until_its_grant_ends() -> Result<()> {
    let phone = id(41);
    let Some(Site {
        ctl, mut db, dir, ..
    }) = site("kept", &[])?
    else {
        return Ok(());
    };
    let registry = ctl.registry.clone();
    let cfg = registry.grants.host.as_ref().unwrap();
    let key = phone.public_key().to_bytes();
    let pid = phone.node_id();
    join(cfg, &mut db, &phone, Purpose::Device)?;
    assert!(registry.phones()?.is_empty(), "it has said nothing yet");
    let battery = |r: &Registry| -> Option<serde_json::Value> {
        Some(r.phones().ok()?.first()?["device"]["battery"]["percent"].clone())
    };

    let (link, stop, thread) = spawn_light(&ctl, &phone);
    link.report(&phone_telemetry()).unwrap();
    wait_for("the report kept", 5, || {
        battery(&registry).is_some_and(|b| b == 82.0)
            && !registry.phones().unwrap()[0]["device"]["osVersion"].is_null()
    });
    let row = registry.phones()?.remove(0);
    let mut want: serde_json::Value = serde_json::from_str(include_str!(
        "../../../service/web/fixtures/paired-phone.json"
    ))?;
    for time in ["first_seen_at", "last_seen_at", "approved_at"] {
        assert!(chrono::DateTime::parse_from_rfc3339(row[time].as_str().unwrap()).is_ok());
        want[time] = row[time].clone();
    }
    want["device"]["at"] = row["device"]["at"].clone();
    want["lan_ip"] = row["lan_ip"].clone();
    assert_eq!(row, want, "{row:#}");

    // Away: the link holds nothing of it, and its page still does.
    stop.stop();
    thread.join().unwrap();
    wait_for("the phone gone", 5, || registry.get(&pid, true).is_err());
    assert_eq!(registry.phones()?[0]["device"], row["device"]);
    // The controller started again, over the same store.
    let mut fresh = Registry::new(events(), fast());
    fresh.grants.host = Some(HostConfig {
        authority: cfg.authority.clone(),
        witness: cfg.witness.clone(),
        file: cfg.file.clone(),
        identity: cfg.identity.clone(),
    });
    assert_eq!(fresh.phones()?[0]["device"], row["device"]);
    // No machine: no row, no place in the desired set, no command.
    assert!(db.machines()?.is_empty());
    assert!(fresh.list().is_empty());
    assert!(registry.command(&pid, Command::CheckUpdate).is_err());

    let exchange = cfg
        .session(&mut db)
        .open_link(key, Purpose::Device)?
        .exchange();
    cfg.session(&mut db).revoke(&OWNER, &exchange)?;
    assert!(registry.phones()?.is_empty());
    assert_eq!(db.phone_facts(&exchange)?, None);
    // A report on its way when it was revoked brings nothing back.
    let late = serde_json::json!({"os": "ios", "status": {"os_version": "27.0"}});
    assert!(registry.grants.keep_phone(&exchange, &late).is_err());
    assert_eq!(db.phone_facts(&exchange)?, None);

    // Paired again, then it leaves by itself.
    let again = join(cfg, &mut db, &phone, Purpose::Device)?;
    registry.grants.keep_phone(&again, &late)?;
    assert_eq!(registry.phones()?.len(), 1);
    registry.grants.leave_device(&key, &again)?;
    assert!(registry.phones()?.is_empty());
    assert_eq!(db.phone_facts(&again)?, None);
    drop(dir);
    Ok(())
}
