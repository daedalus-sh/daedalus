//! No network. The publication boundary records only synthetic managed
//! files. Two independent connections exercise the durable ownership fence.
use daedalus_deploy::{
    desired::{export, import, PublicClientSettings},
    exporter::{history, Drain, Evidence, Export, Handoff, Kind, Registry, FAMILY},
    ledger::Ledger,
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

fn idle<'a>(registry: Registry<'a>, ledger: &'a Ledger) -> Drain<'a> {
    Drain {
        registry,
        ledger,
        history: history(&Default::default()).unwrap(),
        registry_writes_stopped: true,
        queue_empty: true,
        scheduler_stopped: true,
        webhook_stopped: true,
        exporters_stopped: true,
        build_running: Some(false),
        deploy_running: Some(false),
        register_running: Some(false),
        apply_running: Some(false),
    }
}

#[test]
fn transfer_rechecks_both_copies_and_each_writer_before_and_after() {
    let tmp = Temp::open();
    let mut store = tmp.store();
    store.enroll_family(LEGACY).unwrap();
    let policy = PublicClientSettings::default();
    let rows = import(FILE).unwrap();
    let mut changed = rows.clone();
    changed[0].build_publish = "live".into();
    let registry = Registry {
        head: "first",
        file: FILE,
        at: AT,
        rows: &rows,
        policy: &policy,
    };
    let ledger = Ledger::in_memory().unwrap();
    let clean = idle(registry, &ledger);
    let review = Handoff::review(LEGACY, &clean).unwrap();
    assert!(review.transfer(&mut store, LEGACY, &clean, &clean).is_err());
    store.pause(LEGACY).unwrap();
    daedalus_deploy::ledger::owned::transfer::prepare(&tmp.0.join("test.sqlite"), LEGACY).unwrap();
    let edited = Registry {
        rows: &changed,
        ..registry
    };
    let edited_file = export(&changed).unwrap();
    let changed_policy = serde_json::from_str(r#"{"demo":{"COLOR":"other"}}"#).unwrap();
    let mut history_rows: [Vec<String>; 7] = Default::default();
    history_rows[5].push(r#"{"id":"delivery"}"#.into());
    let mut busy = Ledger::in_memory().unwrap();
    let data: serde_json::Value =
        serde_json::from_str(include_str!("../fixtures/scheduler.json")).unwrap();
    let mut row = data
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["case"] == "running: succeeded live")
        .unwrap()["input"]["rows"][0]
        .clone();
    busy.import_row(&serde_json::from_value(row.clone()).unwrap())
        .unwrap();
    let mut queue = Ledger::in_memory().unwrap();
    row["state"] = "queued".into();
    queue
        .import_row(&serde_json::from_value(row).unwrap())
        .unwrap();
    for bad in [
        Drain {
            ledger: &busy,
            ..clean
        },
        Drain {
            ledger: &queue,
            ..clean
        },
        Drain {
            registry_writes_stopped: false,
            ..clean
        },
        Drain {
            queue_empty: false,
            ..clean
        },
        Drain {
            scheduler_stopped: false,
            ..clean
        },
        Drain {
            webhook_stopped: false,
            ..clean
        },
        Drain {
            exporters_stopped: false,
            ..clean
        },
        Drain {
            build_running: None,
            ..clean
        },
        Drain {
            deploy_running: Some(true),
            ..clean
        },
        Drain {
            register_running: Some(true),
            ..clean
        },
        Drain {
            apply_running: None,
            ..clean
        },
        Drain {
            registry: edited,
            ..clean
        },
        Drain {
            registry: Registry {
                policy: &changed_policy,
                ..registry
            },
            ..clean
        },
        Drain {
            registry: Registry {
                head: "other",
                ..registry
            },
            ..clean
        },
        Drain {
            registry: Registry {
                file: &edited_file,
                ..edited
            },
            ..clean
        },
        Drain {
            registry: Registry {
                at: Checkpoint { position: 14, ..AT },
                ..registry
            },
            ..clean
        },
        Drain {
            history: history(&history_rows).unwrap(),
            ..clean
        },
    ] {
        assert!(review.transfer(&mut store, LEGACY, &bad, &clean).is_err());
        assert!(review.transfer(&mut store, LEGACY, &clean, &bad).is_err());
    }
    let retry = review.abort(&mut store, LEGACY, &clean).unwrap();
    assert_ne!(retry, LEGACY);
    store.pause(retry).unwrap();
    assert!(review.transfer(&mut store, retry, &clean, &clean).is_err());
    let review = Handoff::review(retry, &clean).unwrap();
    let rust = review.transfer(&mut store, retry, &clean, &clean).unwrap();
    assert_eq!(rust.executor, Executor::Rust);
    let request = Export::preview(rust, Kind::Apply, "owner", "change", edited).unwrap();
    assert!(request
        .submit(&mut store, rust, edited, true, |_, _, _, _| panic!())
        .is_err());
    assert!(review
        .resume(
            &mut store,
            rust,
            &Drain {
                registry: edited,
                ..clean
            }
        )
        .is_err());
    review.resume(&mut store, rust, &clean).unwrap();
    assert!(request
        .submit(&mut store, LEGACY, edited, true, |_, _, _, _| panic!())
        .is_err());
    assert!(request
        .submit(&mut store, rust, edited, false, |_, _, _, _| panic!())
        .is_err());
    assert!(request
        .submit(&mut store, rust, registry, true, |_, _, _, _| panic!())
        .is_err());
    let id = request
        .submit(&mut store, rust, edited, true, |_, parent, base, next| {
            assert!(parent == "first" && base == FILE && next == edited_file);
            Ok(())
        })
        .unwrap();
    request
        .observe(
            &mut store,
            rust,
            id,
            edited,
            Evidence::Committed {
                run: id,
                parent: "first",
                revision: "second",
                file: &edited_file,
            },
        )
        .unwrap();
    // Fresh reverse synchronization includes the write. A stale original
    // source and an unsynchronized replica are both refused.
    let current = Drain {
        registry: Registry {
            file: &edited_file,
            head: "second",
            at: Checkpoint { position: 14, ..AT },
            ..edited
        },
        history: history(&history_rows).unwrap(),
        ..clean
    };
    store.pause(rust).unwrap();
    let reverse = Handoff::review(rust, &current).unwrap();
    assert!(review
        .transfer(&mut store, rust, &current, &current)
        .is_err());
    assert!(reverse
        .transfer(&mut store, rust, &current, &clean)
        .is_err());
    let legacy = reverse
        .transfer(&mut store, rust, &current, &current)
        .unwrap();
    reverse.resume(&mut store, legacy, &current).unwrap();
    assert_eq!(legacy.executor, Executor::Legacy);
    assert!(request
        .submit(&mut store, rust, edited, true, |_, _, _, _| panic!())
        .is_err());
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
    let ledger = Ledger::in_memory().unwrap();
    let original = import(FILE).unwrap();
    let old = idle(
        Registry {
            rows: &original,
            ..before
        },
        &ledger,
    );
    let review = Handoff::review(LEGACY, &old).unwrap();
    assert!(review.transfer(&mut store, LEGACY, &old, &old).is_err());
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
