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
        machines::{Image, Settled},
        Admission, Executor, Fence, Request,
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

const OWNER: [u8; 32] = [7; 32];
struct Dir(PathBuf);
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
    f: Fence,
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
    let Admission::New(run) = db.admit(f, r, true)? else {
        unreachable!()
    };
    db.begin_effect(f, run, r, true)?;
    let rows = [(id, image)];
    assert!(db.write_machines(f, run, &rows).is_err());
    cfg.write(db, f, run, &rows)?;
    db.settle(f, run, Settled::Applied)
}
fn join(cfg: &HostConfig, db: &mut Store, client: &Identity, purpose: Purpose) -> Result<[u8; 32]> {
    let mut host = Host {
        authority: &cfg.authority,
        witness: &cfg.witness,
        identity: &cfg.identity,
        generation: cfg.generation,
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

#[test]
fn live_links_follow_witnessed_revocations_and_never_replay_old_approvals() -> Result<()> {
    let dir = Dir(scratch("wit"));
    let config = HostConfig {
        authority: dir.0.join("authority"),
        file: dir.0.join("controller"),
        generation: 2,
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
        return Ok(());
    }
    let a = Authority::load(&config.authority, &config.identity)?;
    let mut db = Store::open(&config.file)?;
    let at = i64::try_from(SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs())?;
    db.people_enable()?;
    db.setup_code_mint(&[2; 32], at, 600)?;
    db.setup_first_owner(&[2; 32], "fixture", "$argon2id$fixture", &OWNER, at, TIMING)?;
    let (old, other, phone, new) = (id(31), id(32), id(33), id(34));
    let mf = Fence {
        family: "machines",
        executor: Executor::Legacy,
        generation: 1,
        epoch: "machines-1",
    };
    db.enroll_family(mf)?;
    db.pause(mf)?;
    let initial = [image(&old, "approved"), image(&other, "approved")];
    let hash = db.import_machines(mf, &initial)?;
    let machines = db.transfer(mf, Executor::Rust, &hash, &hash)?;
    db.resume(machines, &hash)?;
    let f = a.fence(Executor::Legacy, 1);
    db.enroll_family(f)?;
    db.pause(f)?;
    let snapshot = Snapshot::parse(
        br#"{"node_tokens":[],"node_tunnels":[],"node_pair_tickets":[],"enroll_codes":[]}"#,
    )?;
    let ck = snapshot.checkpoint()?;
    db.import_enrollment(f, &snapshot, &ck)?;
    let f = db.transfer(f, Executor::Rust, &ck, &ck)?;
    db.resume(f, &ck)?;
    db.enable_invitations(f)?;
    db.initialize_enrollment_witness(&config.witness, f)?;
    assert!(db
        .initialize_enrollment_witness(&config.witness, f)
        .is_err());
    drop(a);
    let events = events();
    let mut registry = Registry::new(events.clone(), fast());
    let server = config.identity.clone();
    registry.grants.host = Some(config);
    let allow = dir.0.join("allow");
    let registry = Arc::new(registry.with_allow_list(allow.clone()));
    let ctl = Ctl {
        listener: listen("127.0.0.1:0".parse()?, &server, registry.clone())?,
        registry: registry.clone(),
        id: server,
        events,
    };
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
    assert!(raw(&ctl, &new)?.1.contains("enrollment unavailable"));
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
        generation: cfg.generation,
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
    write(
        cfg,
        &mut db,
        machines,
        &old,
        "revoke",
        Some(image(&old, "revoked")),
    )?;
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
    write(
        cfg,
        &mut db,
        machines,
        &old,
        "restore",
        Some(image(&old, "approved")),
    )?;
    registry.set_desired(desired());
    assert!(raw(&ctl, &old)?.1.contains("enrollment unavailable"));
    assert!(!fs::read_to_string(&allow)?.contains(&old.node_id()));
    let mut prior = Store::enrollment_reader(&stale)?;
    let a = Authority::load(&cfg.authority, &cfg.identity)?;
    let fence = a.fence(Executor::Rust, 2);
    ensure!(
        prior.preserved_link(fence, &old.node_id(), old.public_key().as_bytes())?,
        "expected stale approval"
    );
    assert!(prior
        .with_current_sessions(&cfg.witness, fence, |_| Ok(()))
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
        generation: 2,
        identity: &cfg.identity,
        store: &mut db,
    }
    .revoke(&OWNER, &grant)?;
    assert!(raw(&ctl, &old)?.1.contains("enrollment unavailable"));
    join(cfg, &mut db, &old, Purpose::Machine)?;
    let (mut fresh, reply) = raw(&ctl, &old)?;
    assert!(reply.contains(r#""state":"approved""#));
    assert!(matches!(fresh.recv()?, ltls::Recv::Idle));
    write(cfg, &mut db, machines, &old, "delete", None)?;
    let _ = fresh.send(wire::HB_LINE);
    wait_for("signed link to expire", 3, || {
        !summary(&ctl, &old).unwrap().connected
    });
    assert!(raw(&ctl, &old)?.1.contains("enrollment unavailable"));
    assert!(summary(&ctl, &other).unwrap().connected);
    // Forget preserves the machine's application identity on the Mac.
    // The new grant authorizes only that TLS client, for a fresh policy.
    let before = db.mirror_position()?.1;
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
    let after = db.mirror_position()?.1;
    assert_eq!(after, before + 1);
    assert_eq!(db.journalled_join(0)?, (after, true));
    assert_eq!(db.journalled_join(after)?, (after, false));
    // Reconnects neither reset an existing row nor emit another journal entry.
    let (_again, answer) = raw(&ctl, &old)?;
    assert!(answer.contains(r#""state":"approved""#));
    assert!(db.machine(&old.node_id())?.is_some_and(|r| r == saved));
    assert_eq!(db.mirror_position()?.1, after);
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
