//! The owner's tick without a copy: a fresh host handed to Rust from an
//! empty registry, a crashed handoff finished, the journals settled and
//! kept, and a family Node owns refused.
use super::*;
use daedalus_store::ownership::{machines::Image, Admission, Observation, Request};
use serde_json::json;

const A: &str = "0123456789abcdef";

fn image(id: &str, hostname: &str) -> Image {
    json!({"id": id, "public_key": format!("k{id}"), "state": "approved",
           "hostname": hostname, "os": "windows", "policy": {}})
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
fn store(name: &str) -> (Dir, Store) {
    let dir = std::env::temp_dir().join(format!("mirror-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open(&dir.join("core.sqlite")).unwrap();
    (Dir(dir), store)
}

/// One run of the Rust owner writing these images.
fn write(store: &mut Store, f: Fence, key: &str, writes: &[(String, Option<Image>)]) {
    let r = Request {
        principal: "admin",
        operation: "machine.policy",
        target: "t",
        key,
        intent: &[2; 32],
    };
    let Admission::New(run) = store.admit(f, r, true).unwrap() else {
        panic!()
    };
    store.begin_effect(f, run, r, true).unwrap();
    store.write_machines(f, run, writes).unwrap();
    store.observe(f, run, Observation::Applied).unwrap();
}

#[test]
fn a_fresh_host_is_handed_to_rust_and_its_journal_settled() -> Result<()> {
    let (_d, mut store) = store("fresh");
    assert_eq!(converge(&mut store)?, 0);
    let rust = store.machines_owner()?.unwrap();
    assert!(!rust.paused && rust.executor == Executor::Rust);
    assert!(store.machines()?.is_empty());
    write(
        &mut store,
        rust.fence(),
        "k1",
        &[(A.into(), Some(image(A, "pc")))],
    );
    assert_eq!(store.mirror_position()?, (0, 1));
    assert_eq!(converge(&mut store)?, 1);
    assert_eq!(store.mirror_position()?, (1, 1));
    // The journal stays: it is the evidence a run in doubt is settled by.
    assert_eq!(store.machine_journal(0, 10)?.len(), 1);
    assert_eq!(converge(&mut store)?, 0);
    assert_eq!(store.machines()?, vec![image(A, "pc")]);
    Ok(())
}

#[test]
fn a_crashed_handoff_is_finished() -> Result<()> {
    let (_d, mut store) = store("crash");
    let legacy = Fence {
        family: FAMILY,
        epoch: EPOCH,
        executor: Executor::Legacy,
        generation: 1,
    };
    store.enroll_family(legacy)?;
    store.pause(legacy)?;
    let sum = store.import_machines(legacy, &[image(A, "pc")])?;
    store.transfer(legacy, Executor::Rust, &sum, &sum)?;
    let o = store.machines_owner()?.unwrap();
    assert!(o.paused && o.executor == Executor::Rust);
    assert_eq!(converge(&mut store)?, 0);
    let rust = store.machines_owner()?.unwrap();
    assert!(!rust.paused && rust.generation == 2);
    // A pause without a checkpoint is handed to Rust again.
    store.pause(rust.fence())?;
    assert_eq!(converge(&mut store)?, 0);
    let again = store.machines_owner()?.unwrap();
    assert!(!again.paused && again.executor == Executor::Rust && again.generation == 3);
    assert_eq!(store.machines()?, vec![image(A, "pc")]);
    Ok(())
}

#[test]
fn a_family_node_owns_is_refused() -> Result<()> {
    let (_d, mut store) = store("legacy");
    store.enroll_family(Fence {
        family: FAMILY,
        epoch: "external-1",
        executor: Executor::Legacy,
        generation: 1,
    })?;
    let error = converge(&mut store).unwrap_err();
    assert!(format!("{error:#}").contains("Node owns the machines"));
    let o = store.machines_owner()?.unwrap();
    assert!(!o.paused && o.executor == Executor::Legacy);
    Ok(())
}
