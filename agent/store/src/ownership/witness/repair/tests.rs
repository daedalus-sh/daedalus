//! The three ways a witness and a store part, each refused before the
//! repair and accepted after it, on a store that writes ahead (`-wal`).
use super::*;
use crate::people::Timing;
use enrollment::Snapshot;
use std::{os::unix::fs::DirBuilderExt, path::PathBuf};

const T: Timing = Timing {
    max: 28800,
    idle: 1800,
    touch: 60,
};
const HASH: &str = "$argon2id$v=19$m=19456,t=2,p=1$c2FsdA$aGFzaA";
const KEY: [u8; 32] = [7; 32];
const SITE: &str = "site-one";

struct Fixture {
    dir: PathBuf,
    witness: PathBuf,
    file: PathBuf,
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}
fn fence(epoch: &str) -> Fence<'_> {
    Fence {
        family: enrollment::FAMILY,
        epoch,
        executor: Executor::Rust,
        generation: 2,
    }
}

/// An enrolled box: ana (owner, session 4) and ben, one phone's grant in
/// force, one invitation nobody used, a console code.
fn enrolled(name: &str) -> Result<Fixture> {
    let dir = std::env::temp_dir()
        .canonicalize()?
        .join(format!("repair-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::DirBuilder::new().mode(0o700).create(&dir)?;
    let b = Fixture {
        witness: dir.join("witness"),
        file: dir.join("core.sqlite"),
        dir,
    };
    fs::DirBuilder::new().mode(0o700).create(&b.witness)?;
    let mut s = Store::open(&b.file)?;
    s.0.pragma_update(None, "journal_mode", "wal")?;
    s.people_enable()?;
    s.setup_code_mint(&[2; 32], 1, 600)?;
    s.setup_first_owner(&[2; 32], "ana", HASH, &[4; 32], 2, T)?;
    s.person_add("ana", "ben", Role::Member, HASH, 3)?;
    let m = Fence {
        family: machines::FAMILY,
        executor: Executor::Legacy,
        generation: 1,
        epoch: "machines",
    };
    s.enroll_family(m)?;
    s.pause(m)?;
    let image = serde_json::json!({"id":"0123456789abcdef",
        "public_key":"11".repeat(32),"state":"approved","hostname":"pc","os":"windows"});
    let hash = s.import_machines(m, &[image.as_object().unwrap().clone()])?;
    let m = s.transfer(m, Executor::Rust, &hash, &hash)?;
    s.resume(m, &hash)?;
    let f = Fence {
        executor: Executor::Legacy,
        generation: 1,
        ..fence("one")
    };
    s.enroll_family(f)?;
    s.pause(f)?;
    let snap = Snapshot::parse(
        br#"{"node_tokens":[],"node_pair_tickets":[],"enroll_codes":[],"node_tunnels":[]}"#,
    )?;
    let hash = snap.checkpoint()?;
    s.import_enrollment(f, &snap, &hash)?;
    let rust = s.transfer(f, Executor::Rust, &hash, &hash)?;
    s.resume(rust, &hash)?;
    s.enable_invitations(rust)?;
    s.initialize_enrollment_witness(&b.witness, rust)?;
    s.console_code_mint(&[9; 32], 4, 600)?;
    s.0.execute_batch(&format!(
        "INSERT INTO invitations(locator,binding,issuer_session,person,role,issued,expires,exchange,spent)
           VALUES(zeroblob(32),zeroblob(32),zeroblob(32),1,'owner',4,600,zeroblob(32),5),
                 (x'{one}',zeroblob(32),zeroblob(32),1,'owner',4,600,NULL,NULL);
         INSERT INTO enrollment_grants VALUES(zeroblob(32),zeroblob(32),'device','{SITE}',x'{key}','one',2,
           NULL,'active',5,5);",
        one = "01".repeat(32),
        key = "07".repeat(32),
    ))?;
    Ok(b)
}
fn refused(b: &Fixture, epoch: &str) -> bool {
    let mut s = Store::open(&b.file).unwrap();
    s.with_current_sessions(&b.witness, fence(epoch), |_| Ok(()))
        .is_err()
}
fn count(s: &Store, sql: &str) -> i64 {
    s.0.query_row(sql, [], |r| r.get(0)).unwrap()
}
/// What every repair leaves: open to the controller, short-lived rights
/// gone, the standing ones as listed.
fn repaired(b: &Fixture, epoch: &str, site: &str) {
    let mut s = Store::open(&b.file).unwrap();
    s.repair_enrollment_witness(&b.witness, fence(epoch), site, &KEY, 100)
        .unwrap();
    drop(s);
    assert!(!refused(b, epoch));
    let mut s = Store::open(&b.file).unwrap();
    assert!(s.session_check(&[4; 32], 5, T).unwrap().is_none());
    assert_eq!(count(&s, "SELECT count(*) FROM console_codes"), 0);
    let open = "SELECT count(*) FROM invitations WHERE spent IS NULL AND invalidated=0";
    assert_eq!(count(&s, open), 0);
    let held = "SELECT count(*) FROM invitations WHERE spent IS NOT NULL AND invalidated=0";
    assert_eq!(count(&s, held), 1);
    let bound = format!(
        "SELECT count(*) FROM enrollment_grants
         WHERE state='active' AND epoch='{epoch}' AND site='{site}'"
    );
    assert_eq!(count(&s, &bound), 1);
    // And the next guarded write goes through.
    s.witnessed_enrollment(&b.witness, fence(epoch), |_| Ok(()))
        .unwrap();
}

#[test]
fn a_change_cut_off_half_way() {
    let b = enrolled("pending").unwrap();
    assert!(!refused(&b, "one"));
    fs::write(b.witness.join("pending"), b"half").unwrap();
    assert!(refused(&b, "one"));
    repaired(&b, "one", SITE);
}

#[test]
fn an_older_store_restored_shows_what_it_would_bring_back() {
    let b = enrolled("older").unwrap();
    // The whole database, log included, as a snapshot holds it.
    let s = Store::open(&b.file).unwrap();
    assert!(b.dir.join("core.sqlite-wal").exists());
    let names = ["core.sqlite", "core.sqlite-wal", "core.sqlite-shm"];
    for n in names {
        fs::copy(b.dir.join(n), b.dir.join(format!("old-{n}"))).unwrap();
    }
    drop(s);
    // Ben leaves after it was taken.
    let mut s = Store::open(&b.file).unwrap();
    s.witnessed_enrollment(&b.witness, fence("one"), |s| {
        s.person_set_role("ana", "ben", Role::Guest, 50)
    })
    .unwrap();
    drop(s);
    for n in names {
        fs::rename(b.dir.join(format!("old-{n}")), b.dir.join(n)).unwrap();
    }
    assert!(refused(&b, "one"));
    let shown = Store::open(&b.file).unwrap().standing_rights().unwrap();
    assert_eq!(shown.as_of, Some(4), "nothing after the snapshot");
    let ben = shown.people.iter().find(|p| p.username == "ben").unwrap();
    assert_eq!(ben.role, Role::Member, "shown with the right it regains");
    assert_eq!(shown.people.len(), 2);
    assert_eq!(
        shown.machines,
        [("pc".into(), "windows".into(), "approved".into())]
    );
    assert_eq!(shown.enrollments, [("ana".into(), true, 5)]);
    repaired(&b, "one", SITE);
}

#[test]
fn a_new_disk_without_witness_or_record() {
    let b = enrolled("disk").unwrap();
    fs::remove_dir_all(&b.witness).unwrap();
    fs::DirBuilder::new()
        .mode(0o700)
        .create(&b.witness)
        .unwrap();
    assert!(refused(&b, "one"));
    let s = Store::open(&b.file).unwrap();
    assert_eq!(
        s.enrollment_origin().unwrap(),
        ("one".into(), Some(SITE.into()))
    );
    drop(s);
    // The host's new record names a new epoch: the store follows it, and
    // the old one opens nothing any more.
    repaired(&b, "two", SITE);
    assert!(refused(&b, "one"));
}

#[test]
fn a_repair_that_stops_half_way_is_still_refused_and_runs_again() {
    let b = enrolled("again").unwrap();
    let mut s = Store::open(&b.file).unwrap();
    // Another generation than the store's: nothing is committed.
    let wrong = Fence {
        generation: 3,
        ..fence("one")
    };
    assert!(s
        .repair_enrollment_witness(&b.witness, wrong, SITE, &KEY, 100)
        .is_err());
    drop(s);
    assert!(refused(&b, "one"));
    repaired(&b, "one", SITE);
}
