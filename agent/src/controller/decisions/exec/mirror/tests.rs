//! The handoff both ways against a simulated `nodes` table: the copy fed
//! in order, a lost answer sent again, the way back at the checkpoint, and
//! a copy that drifted refusing it.
use super::*;
use daedalus_store::ownership::{Admission, Observation, Request};
use serde_json::json;
use std::collections::BTreeMap;

const A: &str = "0123456789abcdef";
const B: &str = "fedcba9876543210";
const LEGACY: Fence = Fence {
    family: FAMILY,
    epoch: "external-1",
    executor: Executor::Legacy,
    generation: 1,
};

/// `nodes` as a map, driven by the scripts this module writes.
#[derive(Default)]
struct Table {
    rows: BTreeMap<String, Image>,
    /// The next batch commits, then its answer is lost.
    lose_answer: bool,
    batches: usize,
}

fn unquote(s: &str) -> String {
    s.replace("''", "'")
}
/// The text between `start` and the next `end`, after `from`.
fn between<'s>(s: &'s str, start: &str, end: &str) -> &'s str {
    let i = s.find(start).unwrap() + start.len();
    &s[i..i + s[i..].find(end).unwrap()]
}

impl Sql for Table {
    fn run(&mut self, script: &str) -> Result<Vec<String>> {
        // No game rows on either side here.
        if script == games::DIGESTS {
            return Ok(vec![]);
        }
        if script == READ {
            return Ok(self
                .rows
                .values()
                .map(|r| serde_json::to_string(r).unwrap())
                .collect());
        }
        if script.contains("jsonb_array_elements") {
            let all: Vec<Image> = serde_json::from_str(&unquote(between(
                script,
                "jsonb_array_elements('",
                "'::jsonb",
            )))?;
            let mine: BTreeMap<String, Image> = all
                .into_iter()
                .map(|i| (i["id"].as_str().unwrap().to_owned(), i))
                .collect();
            let differ = self
                .rows
                .keys()
                .chain(mine.keys())
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .filter(|id| self.rows.get(*id) != mine.get(*id))
                .count();
            return Ok(vec![differ.to_string()]);
        }
        for line in script.lines() {
            if line.starts_with("INSERT INTO nodes") {
                let image: Image =
                    serde_json::from_str(&unquote(between(line, "NULL::nodes,'", "'::jsonb")))?;
                self.rows
                    .insert(image["id"].as_str().unwrap().to_owned(), image);
            } else if line.starts_with("DELETE FROM nodes") {
                self.rows.remove(&unquote(between(line, "id='", "';")));
            }
        }
        self.batches += 1;
        if std::mem::take(&mut self.lose_answer) {
            anyhow::bail!("connection reset")
        }
        Ok(vec![])
    }
}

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
    let mut store = Store::open(&dir.join("core.sqlite")).unwrap();
    store.enroll_family(LEGACY).unwrap();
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
fn there_and_back_with_a_lost_answer() -> Result<()> {
    let (_d, mut store) = store("both");
    let mut pg = Table::default();
    for i in [image(A, "pc"), image(B, "o'brien's mac")] {
        pg.rows.insert(i["id"].as_str().unwrap().into(), i);
    }
    let rust = to_rust(&mut store, LEGACY, &mut pg)?;
    assert_eq!(rust.generation, 2);
    assert_eq!(store.machines()?.len(), 2);
    // Node's writes are fenced off from here.
    assert!(store
        .write_machines(LEGACY, 1, &[(A.into(), Some(image(A, "x")))])
        .is_err());
    let mut a = image(A, "pc");
    a.insert("policy".into(), json!({"awakeHold": true}));
    write(&mut store, rust, "k1", &[(A.into(), Some(a.clone()))]);
    write(&mut store, rust, "k2", &[(B.into(), None)]);
    // The batch commits, its answer is lost: the checkpoint stays, and the
    // same batch goes again, harmlessly.
    pg.lose_answer = true;
    assert!(push(&mut store, &mut pg, 1).is_err());
    assert_eq!(store.mirror_position()?, (0, 2));
    assert_eq!(push(&mut store, &mut pg, 1)?, 1);
    assert_eq!(store.mirror_position()?, (1, 2));
    assert_eq!(pg.rows[A], a);
    // The way back catches up first.
    let legacy = to_node(&mut store, rust, &mut pg)?;
    assert_eq!(legacy.generation, 3);
    assert_eq!(store.mirror_position()?, (2, 2));
    assert_eq!(pg.rows.len(), 1);
    assert_eq!(pg.batches, 3);
    // The Rust generation that owned it writes nothing now.
    assert!(store
        .write_machines(rust, 1, &[(A.into(), Some(image(A, "late")))])
        .is_err());
    Ok(())
}

#[test]
fn a_copy_that_drifted_keeps_rust_paused() -> Result<()> {
    let (_d, mut store) = store("drift");
    let mut pg = Table::default();
    pg.rows.insert(A.into(), image(A, "pc"));
    let rust = to_rust(&mut store, LEGACY, &mut pg)?;
    // Someone wrote the table while Rust owned it.
    pg.rows.insert(B.into(), image(B, "stray"));
    let refused = to_node(&mut store, rust, &mut pg).unwrap_err();
    assert!(
        refused.to_string().contains("1 rows of nodes differ"),
        "{refused}"
    );
    // Still Rust's, paused: neither side writes until it is resolved.
    assert!(store.holds(rust).is_err());
    assert!(store.holds(LEGACY).is_err());
    assert_eq!(store.uncertain(rust, 0)?.len(), 0);
    Ok(())
}

#[test]
fn the_import_refuses_a_copy_that_is_not_the_snapshot() -> Result<()> {
    let (_d, mut store) = store("import");
    // A table whose read does not match what it then compares (a write
    // between the two): no transfer, Node keeps it, paused.
    struct Moving(Table);
    impl Sql for Moving {
        fn run(&mut self, script: &str) -> Result<Vec<String>> {
            let out = self.0.run(script)?;
            if script == READ {
                self.0.rows.insert(B.into(), image(B, "new"));
            }
            Ok(out)
        }
    }
    let mut pg = Moving(Table::default());
    pg.0.rows.insert(A.into(), image(A, "pc"));
    assert!(to_rust(&mut store, LEGACY, &mut pg).is_err());
    assert!(store.machines_handback(LEGACY).is_err());
    Ok(())
}

#[test]
fn converge_enrolls_finishes_a_crashed_handoff_and_comes_back() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("mirror-converge-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let _d = Dir(dir.clone());
    let mut store = Store::open(&dir.join("core.sqlite"))?;
    let mut pg = Table::default();
    pg.rows.insert(A.into(), image(A, "pc"));
    // Node keeps it: nothing is enrolled, nothing read.
    assert_eq!(converge(&mut store, Executor::Legacy, &mut pg, true)?, 0);
    assert!(store.machines_owner()?.is_none());
    // A crash between the transfer and the resume of the first handoff.
    store.enroll_family(Fence {
        epoch: EPOCH,
        ..LEGACY
    })?;
    let legacy = store.machines_owner()?.unwrap();
    store.pause(legacy.fence())?;
    let sum = store.import_machines(legacy.fence(), &rows(&pg.run(READ)?)?)?;
    store.transfer(legacy.fence(), Executor::Rust, &sum, &sum)?;
    let o = store.machines_owner()?.unwrap();
    assert!(o.paused && o.executor == Executor::Rust);
    // The next tick resumes it at the handed checkpoint.
    assert_eq!(converge(&mut store, Executor::Rust, &mut pg, true)?, 0);
    let rust = store.machines_owner()?.unwrap();
    assert!(!rust.paused && rust.generation == 2);
    write(
        &mut store,
        rust.fence(),
        "k1",
        &[(B.into(), Some(image(B, "mac")))],
    );
    assert_eq!(converge(&mut store, Executor::Rust, &mut pg, true)?, 1);
    assert_eq!(pg.rows[B], image(B, "mac"));
    // A way back paused before its transfer, then switched to Rust again:
    // the paused owner is handed to itself at its own digest.
    store.pause(rust.fence())?;
    assert_eq!(converge(&mut store, Executor::Rust, &mut pg, true)?, 0);
    let again = store.machines_owner()?.unwrap();
    assert!(!again.paused && again.executor == Executor::Rust && again.generation == 3);
    // The way back, then Node keeps it.
    write(&mut store, again.fence(), "k2", &[(A.into(), None)]);
    assert_eq!(converge(&mut store, Executor::Legacy, &mut pg, true)?, 0);
    let back = store.machines_owner()?.unwrap();
    assert!(!back.paused && back.executor == Executor::Legacy && back.generation == 4);
    assert!(!pg.rows.contains_key(A));
    assert_eq!(converge(&mut store, Executor::Legacy, &mut pg, true)?, 0);
    Ok(())
}

/// 6.3.5's rehearsal: replication stops (nothing pushes), the Rust owner
/// keeps writing for a while and the controller restarts, then the way back
/// hands Node the copy as it stood at the stop plus every change since,
/// in order, through a lost answer on the first batch.
#[test]
fn the_way_back_after_replication_stopped_is_the_snapshot_plus_every_change() -> Result<()> {
    let (dir, mut store) = store("stopped");
    let mut pg = Table::default();
    for i in [image(A, "pc"), image(B, "mac")] {
        pg.rows.insert(i["id"].as_str().unwrap().into(), i);
    }
    let rust = to_rust(&mut store, LEGACY, &mut pg)?;
    let mut a = image(A, "pc");
    a.insert("policy".into(), json!({"awakeHold": true}));
    write(&mut store, rust, "k0", &[(A.into(), Some(a))]);
    while push(&mut store, &mut pg, 256)? > 0 {}
    // The stop: Postgres holds this snapshot and nothing after it.
    let snapshot = pg.rows.clone();
    assert_eq!(store.mirror_position()?, (1, 1));
    let mut last = BTreeMap::new();
    for n in 0..300u32 {
        let id = if n % 2 == 0 { A } else { B };
        let mut i = image(id, &format!("host-{n}"));
        i.insert("policy".into(), json!({"n": n}));
        last.insert(id.to_owned(), i.clone());
        write(
            &mut store,
            rust,
            &format!("k{}", n + 1),
            &[(id.into(), Some(i))],
        );
    }
    // Retired, then forgotten: B leaves for good after the stop.
    write(&mut store, rust, "gone", &[(B.into(), None)]);
    last.remove(B);
    assert_eq!(pg.rows, snapshot);
    assert_eq!(store.mirror_position()?, (1, 302));
    // A restart keeps the journal: it lives in the store.
    drop(store);
    let mut store = Store::open(&dir.0.join("core.sqlite"))?;
    assert_eq!(store.mirror_position()?, (1, 302));
    // A lost answer in the catch-up refuses the way back and leaves Rust
    // the owner, paused; the next try finishes from the checkpoint.
    pg.lose_answer = true;
    assert!(to_node(&mut store, rust, &mut pg).is_err());
    let (acked, _) = store.mirror_position()?;
    assert_eq!(acked, 1);
    converge(&mut store, Executor::Legacy, &mut pg, true)?;
    let owner = store.machines_owner()?.unwrap();
    assert_eq!(owner.executor, Executor::Legacy);
    assert!(!owner.paused);
    assert_eq!(store.mirror_position()?, (302, 302));
    assert_eq!(pg.rows, last);
    Ok(())
}

#[test]
fn only_an_explicit_off_stops_the_copy() {
    use std::ffi::OsStr;
    assert!(passive_from(None));
    assert!(passive_from(Some(OsStr::new(""))));
    assert!(passive_from(Some(OsStr::new("on"))));
    assert!(passive_from(Some(OsStr::new("OFF"))));
    assert!(!passive_from(Some(OsStr::new("off"))));
}

/// 6.3.5: with replication stopped the owner's tick sends nothing and the
/// journal waits; turning it back on sends every change since, in order,
/// and a handoff back to Node sends it all even while stopped.
#[test]
fn a_stopped_copy_waits_and_the_way_back_sends_everything() -> Result<()> {
    let (_dir, mut store) = store("passive-off");
    let mut pg = Table::default();
    for i in [image(A, "pc"), image(B, "mac")] {
        pg.rows.insert(i["id"].as_str().unwrap().into(), i);
    }
    assert_eq!(converge(&mut store, Executor::Rust, &mut pg, false)?, 0);
    let handed = store.machines_owner()?.unwrap();
    let rust = handed.fence();
    assert_eq!(rust.executor, Executor::Rust);
    let snapshot = pg.rows.clone();
    let mut a = image(A, "pc");
    a.insert("policy".into(), json!({"awakeHold": true}));
    write(&mut store, rust, "k0", &[(A.into(), Some(a.clone()))]);
    for _ in 0..3 {
        assert_eq!(converge(&mut store, Executor::Rust, &mut pg, false)?, 0);
    }
    assert_eq!(pg.rows, snapshot);
    assert_eq!(store.mirror_position()?, (0, 1));
    // Back on: the journal goes, and the copy is the registry again.
    assert_eq!(converge(&mut store, Executor::Rust, &mut pg, true)?, 1);
    assert_eq!(pg.rows[A], a);
    // Stopped again, then handed back while stopped: everything goes.
    write(&mut store, rust, "k1", &[(B.into(), None)]);
    assert_eq!(converge(&mut store, Executor::Rust, &mut pg, false)?, 0);
    assert!(pg.rows.contains_key(B));
    converge(&mut store, Executor::Legacy, &mut pg, false)?;
    let owner = store.machines_owner()?.unwrap();
    assert_eq!(owner.executor, Executor::Legacy);
    assert!(!owner.paused);
    assert!(!pg.rows.contains_key(B));
    assert_eq!(store.mirror_position()?, (2, 2));
    Ok(())
}
