//! No network. The publication boundary records only synthetic managed
//! files. Two independent connections exercise the durable ownership fence.
use daedalus_deploy::{
    desired::{export, import, PublicClientSettings},
    exporter::{Evidence, Export, Kind, Registry, FAMILY},
    mirror::Checkpoint,
};
use daedalus_store::{
    ownership::{Executor, Fence},
    Store,
};
use std::path::PathBuf;

const FILE: &[u8] = include_bytes!("../fixtures/desired.json");
const LEGACY: Fence<'static> = Fence {
    family: FAMILY,
    epoch: "test-epoch",
    generation: 1,
    executor: Executor::Legacy,
};
const AT: Checkpoint = Checkpoint {
    epoch: [2; 16],
    position: 13,
};

struct Temp(PathBuf);
impl Temp {
    fn open() -> Self {
        let path = std::env::temp_dir().join(format!(
            "exporter-{}-{}",
            std::process::id(),
            std::thread::current().name().unwrap()
        ));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn store(&self) -> Store {
        Store::open(&self.0.join("test.sqlite")).unwrap()
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn lost_publish_reply_never_replays_or_permits_a_second_exporter() {
    let tmp = Temp::open();
    let mut store = tmp.store();
    store.enroll_family(LEGACY).unwrap();
    let policy = PublicClientSettings::default();
    let mut rows = import(FILE).unwrap();
    let mut waiting = rows[0].clone();
    waiting.name = "another".into();
    waiting.awaiting_image = true;
    rows.push(waiting);
    let expected = export(&rows).unwrap();
    rows[0].build_publish = "live".into();
    let before = Registry {
        head: "base",
        file: FILE,
        at: AT,
        rows: &rows,
        policy: &policy,
    };
    let register = Export::preview(LEGACY, Kind::Register, "setup", "one", before).unwrap();
    let apply = Export::preview(LEGACY, Kind::Apply, "owner", "two", before).unwrap();
    let mut observer = tmp.store();
    let mut calls = 0;
    let result = register.submit(&mut store, LEGACY, before, true, |_, _, _, file| {
        calls += 1;
        assert!(file == expected); // the unrelated edit did not ride along
        assert!(apply
            .submit(&mut observer, LEGACY, before, true, |_, _, _, _| panic!())
            .is_err());
        anyhow::bail!("reply lost")
    });
    assert!(result.is_err());
    drop(store);
    let mut store = tmp.store();
    assert!(register
        .submit(&mut store, LEGACY, before, true, |_, _, _, _| panic!())
        .is_err());
    assert_eq!(calls, 1);
    let id = store.uncertain(LEGACY, 0).unwrap()[0].0;
    store.pause(LEGACY).unwrap();
    assert!(apply
        .observe(
            &mut store,
            LEGACY,
            id,
            before,
            Evidence::RefusedBeforeCommit { run: id }
        )
        .is_err());
    for (run, parent, file) in [
        (id + 1, "base", expected.as_slice()),
        (id, "other", &expected),
        (id, "base", FILE),
    ] {
        assert!(register
            .observe(
                &mut store,
                LEGACY,
                id,
                before,
                Evidence::Committed {
                    run,
                    parent,
                    revision: "new",
                    file
                }
            )
            .is_err());
    }
    register
        .observe(
            &mut store,
            LEGACY,
            id,
            before,
            Evidence::Committed {
                run: id,
                parent: "base",
                revision: "new",
                file: &expected,
            },
        )
        .unwrap();
    assert!(store.uncertain(LEGACY, 0).unwrap().is_empty());
}
