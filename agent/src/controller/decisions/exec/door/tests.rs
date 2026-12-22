//! Each write as Node's repository makes it, on a registry Rust owns.
use super::*;

const A: &str = "0123456789abcdef";
const B: &str = "fedcba9876543210";
const LEGACY: Fence = Fence {
    family: FAMILY,
    epoch: "external-1",
    executor: Executor::Legacy,
    generation: 1,
};
const NOW: &str = "2026-12-18T10:00:00.000000+00:00";

fn image(id: &str, state: &str) -> Image {
    json!({"id": id, "public_key": format!("key-{id}"), "state": state, "hostname": "pc",
           "os": "windows", "arch": "x86_64", "agent_version": "1", "mac": null,
           "lan_ip": null, "last_seen_at": "2026-12-18T09:00:00.000000+00:00",
           "approved_at": "2026-12-01T00:00:00.000000+00:00", "approved_by": "admin",
           "revoked_at": null, "policy": {"awakeHold": false}, "device": null})
    .as_object()
    .unwrap()
    .clone()
}

struct Dir(std::path::PathBuf);
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn owned(name: &str, rows: &[Image]) -> (Dir, Store, Fence<'static>) {
    let dir = std::env::temp_dir().join(format!("door-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut store = Store::open(&dir.join("core.sqlite")).unwrap();
    store.enroll_family(LEGACY).unwrap();
    store.pause(LEGACY).unwrap();
    let sum = store.import_machines(LEGACY, rows).unwrap();
    let rust = store.transfer(LEGACY, Executor::Rust, &sum, &sum).unwrap();
    store.resume(rust, &sum).unwrap();
    (Dir(dir), store, rust)
}
fn call<'a>(fence: Fence<'a>, key: &'a str) -> Call<'a> {
    Call {
        fence,
        principal: "node",
        key,
        now: NOW,
    }
}

#[test]
fn a_sighting_moves_only_its_columns_and_never_back_in_time() -> Result<()> {
    let (_d, mut store, rust) = owned("observed", &[image(A, "approved")]);
    let rows = json!({"rows": [
        {"id": A, "facts": {"lan_ip": "192.168.0.9", "last_seen_at": "2026-12-18T09:30:00.123Z"}},
        {"id": B, "facts": {"hostname": "gone"}},
    ]});
    assert_eq!(
        write(&mut store, &call(rust, "k1"), "observed", &rows)?,
        Value::Null
    );
    let a = store.machine(A)?.unwrap();
    assert_eq!(a["lan_ip"], "192.168.0.9");
    assert_eq!(a["last_seen_at"], "2026-12-18T09:30:00.123000+00:00");
    assert_eq!(store.machine_journal(0, 8)?.len(), 1);
    // An older sighting moves nothing; a column it may not move is refused.
    let old = json!({"rows": [{"id": A, "facts": {"last_seen_at": "2026-12-18T08:00:00Z"}}]});
    write(&mut store, &call(rust, "k2"), "observed", &old)?;
    assert_eq!(store.machine_journal(0, 8)?.len(), 1);
    let bad = json!({"rows": [{"id": A, "facts": {"state": "approved"}}]});
    assert!(write(&mut store, &call(rust, "k3"), "observed", &bad).is_err());
    assert!(store.uncertain(rust, 0)?.is_empty());
    Ok(())
}

#[test]
fn a_policy_request_writes_an_approved_row_once_as_the_machine() -> Result<()> {
    let (_d, mut store, rust) = owned("request", &[image(A, "approved"), image(B, "revoked")]);
    let set = json!({"id": A, "set": {"awakeHold": true}});
    let row = write(&mut store, &call(rust, "k1"), "policy_request", &set)?;
    assert_eq!(
        row,
        json!({"id": A, "hostname": "pc", "policy": {"awakeHold": true}})
    );
    let a = store.machine(A)?.unwrap();
    assert_eq!(a["policy_changed_by"], format!("node:{A}"));
    assert_eq!(a["policy_changed_at"], NOW);
    // Held already, or not approved: nothing written, undefined to Node.
    assert_eq!(
        write(&mut store, &call(rust, "k2"), "policy_request", &set)?,
        Value::Null
    );
    let revoked = json!({"id": B, "set": {"awakeHold": true}});
    assert_eq!(
        write(&mut store, &call(rust, "k3"), "policy_request", &revoked)?,
        Value::Null
    );
    assert_eq!(store.machine_journal(0, 8)?.len(), 1);
    Ok(())
}

#[test]
fn a_log_in_approves_then_restores_the_standing_before() -> Result<()> {
    let (_d, mut store, rust) = owned("enroll", &[image(A, "revoked")]);
    let mac = json!({"id": A, "by": "admin", "public_key": format!("key-{A}"),
                     "hostname": "mac", "os": "macos", "arch": "arm64", "agent_version": "2"});
    let prior = write(&mut store, &call(rust, "k1"), "approve", &mac)?;
    assert_eq!(prior["state"], "revoked");
    assert_eq!(store.machine(A)?.unwrap()["state"], "approved");
    write(
        &mut store,
        &call(rust, "k2"),
        "restore",
        &json!({"id": A, "prior": prior}),
    )?;
    assert_eq!(store.machine(A)?.unwrap(), image(A, "revoked"));
    // A new machine: a row of its own, gone again on restore.
    let new = json!({"id": B, "by": "admin", "public_key": "key-new",
                     "hostname": "mac", "os": "macos", "arch": "arm64", "agent_version": "2"});
    assert_eq!(
        write(&mut store, &call(rust, "k3"), "approve", &new)?,
        Value::Null
    );
    let b = store.machine(B)?.unwrap();
    assert_eq!(b["approved_by"], "admin");
    assert_eq!(b["first_seen_at"], NOW);
    write(
        &mut store,
        &call(rust, "k4"),
        "restore",
        &json!({"id": B, "prior": null}),
    )?;
    assert!(store.machine(B)?.is_none());
    // A key another machine holds is Node's failed insert.
    let taken = json!({"id": B, "by": "admin", "public_key": format!("key-{A}"),
                       "hostname": "mac", "os": "macos", "arch": "arm64", "agent_version": "2"});
    assert!(write(&mut store, &call(rust, "k5"), "approve", &taken).is_err());
    assert!(store.uncertain(rust, 0)?.is_empty());
    Ok(())
}

#[test]
fn a_pairing_and_a_phone_keep_their_facts() -> Result<()> {
    let (_d, mut store, rust) = owned("pair", &[image(A, "approved")]);
    let device = json!({"model": "iPhone17,1"});
    let facts = json!({"id": A, "hostname": "phone", "os": "ios", "arch": "arm64",
                       "version": "3", "device": device});
    write(&mut store, &call(rust, "k1"), "pair_facts", &facts)?;
    let a = store.machine(A)?.unwrap();
    assert_eq!(
        (a["os"].clone(), a["agent_version"].clone()),
        (json!("ios"), json!("3"))
    );
    let later = json!({"id": A, "device": {"model": "iPhone17,2"}});
    write(&mut store, &call(rust, "k2"), "device", &later)?;
    assert_eq!(store.machine(A)?.unwrap()["device"]["model"], "iPhone17,2");
    Ok(())
}

#[test]
fn only_the_rust_owner_writes_and_a_key_runs_once() -> Result<()> {
    let (_d, mut store, rust) = owned("fence", &[image(A, "approved")]);
    let device = json!({"id": A, "device": {}});
    assert!(write(&mut store, &call(LEGACY, "k1"), "device", &device).is_err());
    write(&mut store, &call(rust, "k1"), "device", &device)?;
    assert!(write(&mut store, &call(rust, "k1"), "device", &device).is_err());
    assert!(write(&mut store, &call(rust, "k2"), "nothing", &device).is_err());
    store.pause(rust)?;
    assert!(write(&mut store, &call(rust, "k3"), "device", &device).is_err());
    Ok(())
}

#[test]
fn runner_archive_tracks_platform_and_never_reactivates_a_node() -> Result<()> {
    let mut row = image(A, "approved");
    row.insert(
        "policy".into(),
        json!({"runners":true,"alertLinkDown":false,"claudeRemoteControl":false}),
    );
    let mut revoked = row.clone();
    revoked.insert("state".into(), json!("revoked"));
    let pin = json!({"version":"v2.338.2","url":"https://github.com/actions/runner/releases/download/v2.338.2/actions-runner-win-x64-2.338.2.zip","sha256":"a".repeat(64),"size":45000000});
    let input = json!({"id":A,"pin":pin});
    for other in [revoked, image(A, "approved")] {
        let (writes, answer) = plan("runner_pin", input.as_object().unwrap(), &[other], NOW)?;
        assert!(writes.is_empty());
        assert_eq!(answer, false);
    }
    let (_d, mut store, rust) = owned("runner-pin", &[row]);
    let mut wrong = input.clone();
    wrong["pin"]["url"]=json!("https://github.com/actions/runner/releases/download/v2.338.2/actions-runner-osx-arm64-2.338.2.tar.gz");
    assert!(write(&mut store, &call(rust, "wrong"), "runner_pin", &wrong).is_err());
    assert_eq!(
        write(&mut store, &call(rust, "one"), "runner_pin", &input)?,
        true
    );
    assert_eq!(
        write(&mut store, &call(rust, "two"), "runner_pin", &input)?,
        false
    );
    assert_eq!(
        store.machine(A)?.unwrap()["policy"],
        json!({"runners":true,"runnersPin":pin,"alertLinkDown":false,"claudeRemoteControl":false})
    );
    assert_eq!(store.machine_journal(0, 8)?.len(), 1);
    Ok(())
}

/// The three writes of 2026-12-21 the owner's loop judged crashed while they
/// ran: each caller was told its row was not written, and it was.
#[test]
fn a_write_beside_the_reconciler_is_never_judged_crashed() -> Result<()> {
    struct Nothing;
    impl super::super::Inspect for Nothing {
        fn inspect(&mut self, _: &Value, _: &str) -> Result<Option<bool>> {
            Ok(None)
        }
    }
    let (dir, mut store, rust) = owned("beside", &[image(A, "approved")]);
    let mut second = Store::open(&dir.0.join("core.sqlite"))?;
    let done = std::sync::atomic::AtomicBool::new(false);
    let (written, judged) = std::thread::scope(|s| {
        let owner = s.spawn(|| {
            let mut judged = 0;
            while !done.load(std::sync::atomic::Ordering::Relaxed) {
                judged += super::super::reconcile(&mut second, rust, &mut Nothing).unwrap();
            }
            judged
        });
        let written = (0..200).try_for_each(|n| {
            let device = json!({"id": A, "device": {"n": n}});
            write(&mut store, &call(rust, &format!("k{n}")), "device", &device).map(drop)
        });
        done.store(true, std::sync::atomic::Ordering::Relaxed);
        (written, owner.join().unwrap())
    });
    written?;
    assert_eq!(judged, 0);
    assert_eq!(store.machine(A)?.unwrap()["device"]["n"], 199);
    Ok(())
}
