//! The deploy history copy's protocol (mirror.rs): a snapshot first, then
//! exactly the next transaction of the epoch held; a gap or new epoch only
//! on the source's word; and failed or racing reads never move the cursor.
use daedalus_deploy::mirror::{
    digest, Batch, Change, Checkpoint, Mirror, Next, Progress, Snapshot, Source, Table,
};
use rusqlite::Connection;
use std::path::PathBuf;

/// A file made as the controller's store makes one (daedalus-store `create`).
fn store(name: &str) -> PathBuf {
    let dir = std::env::temp_dir()
        .canonicalize()
        .unwrap()
        .join(format!("deploy-mirror-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir(&dir).unwrap();
    let file = dir.join("core.sqlite");
    let db = Connection::open(&file).unwrap();
    db.pragma_update(None, "application_id", 0x44414544)
        .unwrap();
    db.execute_batch(
        "CREATE TABLE migrations (
            area TEXT NOT NULL, version INTEGER NOT NULL CHECK(version > 0),
            applied_at INTEGER NOT NULL DEFAULT(unixepoch()),
            PRIMARY KEY(area,version)) STRICT;
         INSERT INTO migrations(area,version) VALUES('core',1);
         PRAGMA user_version=1;",
    )
    .unwrap();
    file
}

const A: Checkpoint = Checkpoint {
    epoch: [1; 16],
    position: 3,
};
const B: Checkpoint = Checkpoint { position: 4, ..A };
const C: Checkpoint = Checkpoint {
    epoch: [2; 16],
    position: 0,
};
const APP: &str = r#"{"id":"5c0e0b5e-0000-4000-8000-000000000001","name":"iris","stage":"live"}"#;
const APP2: &str = r#"{"id":"5c0e0b5e-0000-4000-8000-000000000001","name":"iris","stage":"lab"}"#;
const BUILD: &str = r#"{"id":"5c0e0b5e-0000-4000-8000-0000000000b1","state":"queued","size_bytes":9007199254740993}"#;
const DELIVERY: &str = r#"{"id":"72d3162e-cc78-11e3-81ab-4c9367dc0958","event":"push"}"#;

fn page(at: Checkpoint, rows: &[(Table, bool, &str)]) -> Batch {
    let bytes = rows.iter().map(|r| r.2.len()).sum();
    let mut b = Batch::new(at, rows.len(), bytes).unwrap();
    for (i, (t, d, j)) in rows.iter().enumerate() {
        b.push(i, *t, *d, (*j).into()).unwrap();
    }
    b
}

/// A source that answers once per call from what it was given.
struct Stub {
    next: Option<Next>,
    snap: Option<(Checkpoint, Vec<(Table, &'static str)>)>,
}
impl Source for Stub {
    fn next(&mut self, _: Checkpoint) -> daedalus_deploy::mirror::Result<Next> {
        match self.next.take() {
            Some(n) => Ok(n),
            None => Err(daedalus_deploy::mirror::Error::from(
                rusqlite::Error::InvalidQuery,
            )),
        }
    }
    fn snapshot(&mut self, sink: &mut Snapshot<'_>) -> daedalus_deploy::mirror::Result<()> {
        let (at, rows) = self.snap.take().expect("unexpected snapshot request");
        sink.begin(at, rows.len(), rows.iter().map(|r| r.1.len()).sum())?;
        for (i, (t, j)) in rows.iter().enumerate() {
            sink.push(i, *t, j)?;
        }
        Ok(())
    }
}
fn snap(at: Checkpoint, rows: Vec<(Table, &'static str)>) -> Stub {
    Stub {
        next: None,
        snap: Some((at, rows)),
    }
}
fn next(n: Next) -> Stub {
    Stub {
        next: Some(n),
        snap: None,
    }
}

#[test]
fn it_follows_one_transaction_at_a_time_and_never_skips() {
    let file = store("follow");
    let mut m = Mirror::open(&file).unwrap();
    assert_eq!(m.checkpoint().unwrap(), None);
    let seed = vec![(Table::Apps, APP), (Table::Builds, BUILD)];
    assert_eq!(
        m.follow(&mut snap(A, seed.clone())).unwrap(),
        Progress::Seeded(A)
    );
    // Failed, stale, skipped, foreign or incomplete reads leave it at A.
    for mut bad in [
        Stub {
            next: None,
            snap: None,
        },
        next(Next::Current(B)),
        next(Next::Transaction(page(A, &[(Table::Apps, false, APP2)]))),
        next(Next::Transaction(page(
            Checkpoint { position: 5, ..A },
            &[(Table::Apps, false, APP2)],
        ))),
        next(Next::Transaction(page(C, &[(Table::Apps, false, APP2)]))),
        next(Next::Transaction(Batch::new(B, 1, APP2.len()).unwrap())),
        next(Next::Transaction(page(
            B,
            &[(Table::GithubDeliveries, true, DELIVERY)],
        ))),
        next(Next::Gap(A)),
    ] {
        assert!(m.follow(&mut bad).is_err());
        assert_eq!(m.checkpoint().unwrap(), Some(A));
        assert!(m.verify(&mut snap(A, seed.clone())).unwrap());
    }
    // The next one advances, and a deletion takes its row away.
    let advance = page(
        B,
        &[
            (Table::Apps, false, APP2),
            (Table::GithubDeliveries, false, DELIVERY),
            (
                Table::Builds,
                true,
                r#"{"id":"5c0e0b5e-0000-4000-8000-0000000000b1"}"#,
            ),
        ],
    );
    assert_eq!(
        m.follow(&mut next(Next::Transaction(advance))).unwrap(),
        Progress::Advanced(B)
    );
    let after = vec![(Table::Apps, APP2), (Table::GithubDeliveries, DELIVERY)];
    assert!(m.verify(&mut snap(B, after.clone())).unwrap());
    // Content is compared byte for byte, and counts too.
    assert!(!m
        .verify(&mut snap(
            B,
            vec![(Table::Apps, APP), (Table::GithubDeliveries, DELIVERY)]
        ))
        .unwrap());
    assert!(!m.verify(&mut snap(B, vec![(Table::Apps, APP2)])).unwrap());
    // A verify at another checkpoint is inconclusive, never a verdict.
    assert!(m.verify(&mut snap(A, after.clone())).is_err());
    assert_eq!(
        m.follow(&mut next(Next::Current(B))).unwrap(),
        Progress::Current(B)
    );
    // A new epoch takes a fresh snapshot, replacing the copy whole.
    let mut gap = next(Next::Gap(C));
    gap.snap = Some((C, vec![(Table::Apps, APP)]));
    assert_eq!(m.follow(&mut gap).unwrap(), Progress::Replaced(C));
    assert!(m.verify(&mut snap(C, vec![(Table::Apps, APP)])).unwrap());
    let (at, rows) = m.rows(Table::Apps).unwrap().unwrap();
    assert_eq!((at, rows), (C, vec![APP.to_string()]));
    // The copy survives a reopen at its checkpoint.
    drop(m);
    let mut m = Mirror::open(&file).unwrap();
    assert_eq!(m.checkpoint().unwrap(), Some(C));
    std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
}

#[test]
fn snapshots_refuse_duplicates_short_reads_and_unknown_rows() {
    let file = store("snap");
    let mut m = Mirror::open(&file).unwrap();
    let mut dup = snap(A, vec![(Table::Apps, APP), (Table::Apps, APP2)]);
    assert!(m.follow(&mut dup).is_err());
    assert_eq!(m.checkpoint().unwrap(), None);
    for bad in [
        r#"{"name":"x"}"#,
        r#"{"id":""}"#,
        r#"{"id":7}"#,
        "[]",
        "not json",
    ] {
        assert!(m.follow(&mut snap(A, vec![(Table::Apps, bad)])).is_err());
        assert_eq!(m.checkpoint().unwrap(), None);
    }
    struct Short;
    impl Source for Short {
        fn next(&mut self, _: Checkpoint) -> daedalus_deploy::mirror::Result<Next> {
            unreachable!()
        }
        fn snapshot(&mut self, sink: &mut Snapshot<'_>) -> daedalus_deploy::mirror::Result<()> {
            sink.begin(A, 2, APP.len() + BUILD.len())?;
            sink.push(0, Table::Apps, APP)
        }
    }
    assert!(m.follow(&mut Short).is_err());
    assert_eq!(m.checkpoint().unwrap(), None);
    assert_eq!(m.follow(&mut snap(A, vec![])).unwrap(), Progress::Seeded(A));
    std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
}

#[test]
fn only_the_controllers_store_is_opened() {
    let dir = std::env::temp_dir().join(format!("deploy-mirror-foreign-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir(&dir).unwrap();
    let foreign = dir.join("foreign.sqlite");
    Connection::open(&foreign)
        .unwrap()
        .execute("CREATE TABLE x(y)", [])
        .unwrap();
    assert!(Mirror::open(&foreign).is_err());
    assert!(Mirror::open(&dir.join("absent.sqlite")).is_err());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_digest_is_free_of_order() {
    let one = digest([(Table::Apps, APP.into()), (Table::Builds, BUILD.into())]);
    let two = digest([(Table::Builds, BUILD.into()), (Table::Apps, APP.into())]);
    assert_eq!(one, two);
    assert_eq!(one.len(), Table::ALL.len());
    assert!(one.iter().any(|(t, n, _)| *t == Table::Apps && *n == 1));
    let _ = Change {
        table: Table::Apps,
        json: APP,
        delete: false,
    };
}

#[test]
fn of_settings_the_copy_takes_the_deploy_keys_only() {
    let mut m = Mirror::open(&store("settings")).unwrap();
    let ok = r#"{"key":"builds.lastSweep","value":{},"updated_at":"2026-12-01T00:00:00+00:00"}"#;
    let secret =
        r#"{"key":"auth.localSessionSecret","value":"x","updated_at":"2026-12-01T00:00:00+00:00"}"#;
    assert!(m
        .follow(&mut snap(A, vec![(Table::Settings, secret)]))
        .is_err());
    m.follow(&mut snap(A, vec![(Table::Settings, ok)])).unwrap();
    let (_, rows) = m.rows(Table::Settings).unwrap().unwrap();
    assert_eq!(rows, [ok]);
}
