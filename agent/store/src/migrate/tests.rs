use super::{compare::*, *};
use crate::{
    ownership::{
        enrollment::grants::Authority, machines, updates, Admission, Observation, Request,
    },
    people::Timing,
};
use std::{
    fs,
    os::unix::fs::{DirBuilderExt, PermissionsExt},
    path::PathBuf,
};

const EPOCH: &str =
    "enrollment-v1-2-eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee";

struct Dir(PathBuf);
impl Dir {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("migrate-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
        Self(dir)
    }
    fn file(&self) -> PathBuf {
        self.0.join("core.sqlite")
    }
    /// The version 1 store, with `change` made to it.
    fn v1(&self, change: &str) -> PathBuf {
        let db = Connection::open(self.file()).unwrap();
        db.execute_batch(V1).unwrap();
        db.pragma_update(None, "foreign_keys", false).unwrap();
        db.execute_batch(change).unwrap();
        self.file()
    }
    /// The witness as the box holds it beside that store.
    fn witness(&self) -> PathBuf {
        let at = self.0.join("witness");
        fs::DirBuilder::new().mode(0o700).create(&at).unwrap();
        let stamp: [u8; 32] = Connection::open(self.file())
            .unwrap()
            .query_row("SELECT stamp FROM enrollment_witness", [], |r| r.get(0))
            .unwrap();
        fs::write(at.join("current"), stamp).unwrap();
        fs::set_permissions(at.join("current"), fs::Permissions::from_mode(0o600)).unwrap();
        at
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn only_a_store_of_the_last_version_is_opened_for_writing() -> Result<()> {
    let d = Dir::new("upgrade");
    let file = d.v1("");
    Store::upgrade(&file)?;
    // A log left behind, as a stopped controller leaves one.
    let held = Store::open(&file)?;
    held.0.execute_batch("CREATE TABLE later(x);")?;
    let copy = d.0.join("copy.sqlite");
    fs::copy(&file, &copy)?;
    fs::copy(d.0.join("core.sqlite-wal"), d.0.join("copy.sqlite-wal"))?;
    let bytes = || {
        (
            fs::read(&copy).unwrap(),
            fs::read(d.0.join("copy.sqlite-wal")).unwrap(),
        )
    };
    let before = bytes();
    assert!(!before.1.is_empty());
    Store::upgrade(&copy)?;
    assert!(before == bytes());
    Ok(())
}

#[test]
fn every_row_and_trigger_that_stays_is_the_same() -> Result<()> {
    let d = Dir::new("compare");
    let file = d.v1("");
    let before = fs::read(&file)?;
    let scratch = d.0.join("scratch");
    fs::create_dir(&scratch)?;
    let found = compare(&file, &scratch)?;
    let all = |v: Verdict| -> Vec<&str> {
        found
            .iter()
            .filter(|f| f.1 == v)
            .map(|f| f.0.as_str())
            .collect()
    };
    assert_eq!(all(Verdict::Different), Vec::<&str>::new());
    assert_eq!(
        all(Verdict::Dropped),
        [
            "deploy_origin",
            "enrollment_codes",
            "enrollment_tickets",
            "machine_mirror",
            "owners",
            "preferences_carried",
            "drain_enrollment",
        ]
    );
    for name in [
        "runs",
        "sqlite_sequence",
        "enrollment_grants",
        "the enrollment's host record",
        "end_link",
        "end_changed_grants",
        "read: standing rights",
    ] {
        assert!(all(Verdict::Equal).contains(&name), "{name}");
    }
    assert_eq!(fs::read(&file)?, before, "the store given is only read");
    Ok(())
}

/// The comparison sees a value that changed, not only a missing row.
#[test]
fn a_changed_value_is_different() -> Result<()> {
    let d = Dir::new("different");
    let db = Connection::open(d.file())?;
    db.execute_batch(V1)?;
    db.execute_batch(
        "ATTACH ':memory:' AS old;
         CREATE TABLE old.mcp_tokens AS SELECT * FROM main.mcp_tokens;
         UPDATE old.mcp_tokens SET revoked_at=revoked_at+1 WHERE revoked_at IS NOT NULL;",
    )?;
    let t = |at: &str| format!("SELECT * FROM {at}.mcp_tokens");
    assert_eq!(same(&db, &t("main"), &t("main"))?, Verdict::Equal);
    assert_eq!(same(&db, &t("old"), &t("main"))?, Verdict::Different);
    Ok(())
}

#[test]
fn who_was_let_in_stays_and_who_was_revoked_stays_out() -> Result<()> {
    let d = Dir::new("rights");
    let file = d.v1("");
    let witness = d.witness();
    let mut s = Store::open(&file)?;
    assert_eq!(s.schema_version()?, 2);
    assert!(s
        .with_current_sessions(&witness, "another", |_| Ok(()))
        .is_err());
    let a = Authority {
        epoch: EPOCH,
        site: "site-one",
        controller: [9; 32],
    };
    let hex = |c: &str| c.repeat(64);
    s.with_current_sessions(&witness, EPOCH, |s| {
        // Links from before the grants: one stands, one was withdrawn.
        assert!(s.preserved_link(EPOCH, &"1".repeat(16), &[0x11; 32])?);
        assert!(!s.preserved_link(EPOCH, &"3".repeat(16), &[0x33; 32])?);
        assert!(s.preserved_phone(EPOCH, &"2".repeat(16), &hex("a"))?);
        assert!(!s.preserved_phone(EPOCH, &"3".repeat(16), &hex("b"))?);
        // A forgotten machine waits for a decision, a revoked one never.
        assert!(!s.unknown_machine(EPOCH, &"3".repeat(16), &[0x33; 32])?);
        assert_eq!(
            s.device_subject(EPOCH, &[0xff; 32])?,
            ([0xdd; 32], [0x99; 32])
        );
        assert_eq!(s.withdrawn_tunnels(EPOCH)?.len(), 1);
        assert_eq!(s.withdrawn_tunnels(EPOCH)?[0].binding.client_id, 8);
        // MCP tokens.
        assert_eq!(s.mcp_identify(&hex("5"))?.unwrap().label, "laptop");
        assert!(s.mcp_identify(&hex("6"))?.is_none());
        assert_eq!(s.mcp_revoked()?.len(), 1);
        // People: the disabled one's session is over.
        let t = Timing {
            max: i64::MAX / 4,
            idle: i64::MAX / 4,
            touch: 60,
        };
        assert!(s.session_check(&[0x55; 32], 1_790_000_600, t)?.is_some());
        assert!(s.session_check(&[0x66; 32], 1_790_000_600, t)?.is_none());
        Ok(())
    })?;
    // The site and controller of the fixture's grants, as they are stored.
    let (site, controller): (String, [u8; 32]) = s.0.query_row(
        "SELECT site,controller FROM enrollment_grants WHERE state='cleanup'",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let a = Authority {
        site: &site,
        controller,
        ..a
    };
    s.witnessed_enrollment(&witness, EPOCH, |s| {
        let open = s.outstanding_enrollments(&a)?;
        assert_eq!(open.len(), 1);
        assert_eq!(open[0].peer.as_deref(), Some("peer-e"));
        assert!(!open[0].preparing);
        // Revoking still ends the link through the triggers.
        s.0.execute(
            "UPDATE machines SET image=json_set(image,'$.state','revoked') WHERE id=?",
            ["2".repeat(16)],
        )?;
        assert!(!s.preserved_phone(EPOCH, &"2".repeat(16), &hex("a"))?);
        assert_eq!(s.withdrawn_tunnels(EPOCH)?.len(), 2);
        Ok(())
    })?;
    // It is an enrolled store: nothing starts it over.
    assert!(s.begin_machines().is_err());
    let stamp = fs::read(witness.join("current"))?;
    s.found_site(&witness, EPOCH, || anyhow::bail!("sealed again"))?;
    assert_eq!(fs::read(witness.join("current"))?, stamp);
    Ok(())
}

/// The copy taken before a later revocation, opened by this engine: it
/// migrates, and the witness still refuses it.
#[test]
fn an_older_copy_restored_is_still_refused() -> Result<()> {
    let d = Dir::new("restored");
    let file = d.v1("");
    let witness = d.witness();
    let copy = d.0.join("copy");
    fs::copy(&file, &copy)?;
    let mut s = Store::open(&file)?;
    s.witnessed_enrollment(&witness, EPOCH, |_| Ok(()))?;
    drop(s);
    let mut old = Store::open(&copy)?;
    let e = old
        .with_current_sessions(&witness, EPOCH, |_| Ok(()))
        .unwrap_err();
    assert_eq!(e.to_string(), "restored enrollment state");
    Ok(())
}

#[test]
fn open_work_is_found_and_settled_after_it() -> Result<()> {
    let d = Dir::new("work");
    let mut s = Store::open(&d.v1(""))?;
    let doubts = s.doubts()?;
    assert_eq!(doubts.len(), 1);
    assert_eq!((doubts[0].run, doubts[0].landed), (5, true));
    assert_eq!(doubts[0].step["verb"], "restart");
    // Of the runs without an outcome, the one a person asked for.
    let unknown = s.unknown_runs(9)?;
    assert_eq!(unknown.iter().map(|u| u.run).collect::<Vec<_>>(), [4]);
    s.settle(5, machines::Settled::Applied)?;
    assert_eq!(s.route_doubt("chat")?.unwrap().run, 9);
    let runs = s.last_update_runs("another life", 5)?;
    assert_eq!(
        runs.iter().map(|r| (r.id, r.state)).collect::<Vec<_>>(),
        [
            (10, updates::State::Applied),
            (11, updates::State::Uncertain)
        ]
    );
    assert_eq!(
        s.update_runs("life-1", 10, 5)?[0].state,
        updates::State::Running
    );
    let done = serde_json::json!({"state":"done"});
    s.reconcile_update(11, Observation::Applied, &done, true, "op")?;
    // A key already used is the run it was, and a new id is a new one.
    let request = |key| Request {
        principal: "owner",
        operation: "machines.revoke",
        target: "3333333333333333",
        key,
        intent: &[3; 32],
    };
    assert_eq!(
        s.admit(machines::FAMILY, request("k1"), true)?,
        Admission::Existing(1)
    );
    assert_eq!(
        s.admit(machines::FAMILY, request("later"), true)?,
        Admission::New(12)
    );
    assert_eq!(
        s.apply_op_last()?.unwrap().state,
        crate::apply_ops::State::Committed
    );
    let draft = s.draft_read()?;
    assert_eq!(draft.revision, 1);
    assert!(draft.document.is_some());
    Ok(())
}

/// Two openings at once: one migrates, the other finds it done.
#[test]
fn it_runs_once() -> Result<()> {
    let d = Dir::new("once");
    let file = d.v1("");
    let line = std::sync::Barrier::new(4);
    std::thread::scope(|t| {
        let all: Vec<_> = (0..4)
            .map(|_| {
                t.spawn(|| {
                    line.wait();
                    Store::open(&file).map(drop)
                })
            })
            .collect();
        for one in all {
            one.join().unwrap().unwrap();
        }
    });
    let s = Store::open(&file)?;
    let on: bool = s.0.pragma_query_value(None, "foreign_keys", |r| r.get(0))?;
    assert!(on);
    assert_eq!(version(&s.0, "core")?, Some(2));
    Ok(())
}

/// Every table, by its text without layout.
fn schema(s: &Store) -> Result<std::collections::BTreeMap<String, String>> {
    let mut stmt =
        s.0.prepare("SELECT name,sql FROM sqlite_schema WHERE sql IS NOT NULL AND name NOT LIKE 'deploy_%' AND tbl_name NOT LIKE 'deploy_%'")?;
    let rows = stmt.query_map([], |r| Ok((r.get(0)?, text(&r.get::<_, String>(1)?))))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

#[test]
fn a_migrated_store_and_a_new_one_have_the_same_tables() -> Result<()> {
    let d = Dir::new("schema");
    let mut old = Store::open(&d.v1(""))?;
    old.devices_upgrade()?;
    let witness = d.0.join("witness");
    fs::DirBuilder::new().mode(0o700).create(&witness)?;
    let mut new = Store::open(&d.0.join("new"))?;
    new.found_site(&witness, "epoch", || Ok(()))?;
    new.begin_updates()?;
    new.converge_history()?;
    new.apply_op_intent("0123456789abcdef", &[1; 32], "base", "op")?;
    new.draft_write(0, Some(b"{}"), "op")?;
    let (mut old, new) = (schema(&old)?, schema(&new)?);
    // Areas this start has not touched, and the peers only the box has.
    old.retain(|name, _| {
        new.contains_key(name)
            || !(name.starts_with("enrollment_legacy_peers")
                || name.ends_with("_peer")
                || name == "seal_peers"
                || name.starts_with("preferences")
                || name.starts_with("reporters")
                || name.starts_with("observations")
                || name.starts_with("module_action"))
    });
    assert_eq!(
        old.keys().collect::<Vec<_>>(),
        new.keys().collect::<Vec<_>>()
    );
    for (name, sql) in &old {
        assert_eq!(sql, &new[name], "{name}");
    }
    assert!(!new.contains_key("owners"));
    Ok(())
}

/// A store of the engine before the phones' facts (7.6): the table joins it
/// where it is, and the version stays, so that engine still opens it.
#[test]
fn the_phones_facts_join_a_store_that_is_there_and_go_with_the_grant() -> Result<()> {
    let d = Dir::new("facts");
    let file = d.v1("");
    let mut s = Store::open(&file)?;
    let before = schema(&s)?;
    assert!(!before.contains_key("enrollment_device_facts"));
    s.devices_upgrade()?;
    s.devices_upgrade()?;
    assert_eq!(s.schema_version()?, 2);
    let mut after = schema(&s)?;
    for new in ["enrollment_device_facts", "forget_device_facts"] {
        assert!(after.remove(new).is_some(), "{new}");
    }
    assert_eq!(after, before);

    let (exchange, now) = ([0x99; 32], 1_790_000_600);
    let (site, controller): (String, [u8; 32]) = s.0.query_row(
        "SELECT site,controller FROM enrollment_grants WHERE exchange=?",
        [exchange],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let a = Authority {
        epoch: EPOCH,
        site: &site,
        controller,
    };
    assert!(s.reported_phones(&a, now)?.is_empty());
    s.keep_phone_facts(&a, &exchange, r#"{"os":"ios"}"#, now)?;
    s.keep_phone_facts(&a, &exchange, r#"{"os":"ipados"}"#, now)?;
    assert!(s.keep_phone_facts(&a, &exchange, "not json", now).is_err());
    assert!(s.keep_phone_facts(&a, &[1; 32], "{}", now).is_err());
    drop(s);
    let mut s = Store::open(&file)?;
    let phones = s.reported_phones(&a, now)?;
    assert_eq!(phones.len(), 1);
    assert_eq!(phones[0].subject, [0xdd; 32]);
    assert_eq!(phones[0].name, "New phone");
    assert_eq!(phones[0].facts, r#"{"os":"ipados"}"#);
    let other = Authority {
        site: "another",
        ..a
    };
    assert!(s.reported_phones(&other, now)?.is_empty());

    // However it ends, by its owner, by itself or with its person.
    s.0.execute(
        "UPDATE people SET disabled_at=1 WHERE id=(SELECT person FROM invitations WHERE exchange=?)",
        [exchange],
    )?;
    assert!(s.reported_phones(&a, now)?.is_empty());
    assert_eq!(s.phone_facts(&exchange)?, None);
    // A report still on its way brings nothing back.
    assert!(s.keep_phone_facts(&a, &exchange, "{}", now).is_err());
    assert_eq!(s.phone_facts(&exchange)?, None);
    Ok(())
}

/// Each reason to refuse leaves the file as it was, still version 1.
#[test]
fn a_store_that_would_lose_something_is_left_alone() {
    for (name, change) in [
        ("paused", "UPDATE owners SET paused=1 WHERE family='updates'"),
        (
            "legacy",
            "UPDATE owners SET executor='legacy' WHERE family='machines'",
        ),
        ("stranger", "INSERT INTO owners SELECT 'x',epoch,executor,generation,paused,checkpoint FROM owners LIMIT 1"),
        ("no-owner", "DELETE FROM owners WHERE family='mcp_tokens'"),
        ("no-tokens", "DELETE FROM migrations WHERE area='mcp_tokens'; DELETE FROM owners WHERE family='mcp_tokens'"),
        ("earlier-run", "UPDATE runs SET generation=1 WHERE id=5"),
        (
            "earlier-grant",
            "UPDATE enrollment_grants SET generation=1 WHERE state='active'",
        ),
        (
            "other-epoch",
            "UPDATE enrollment_grants SET epoch='x' WHERE state='active'",
        ),
        (
            "moving-draft",
            "UPDATE site_draft SET owner='moving-out'",
        ),
        (
            "later",
            "INSERT INTO migrations(area,version) VALUES('machines',4)",
        ),
        ("dangling", "DELETE FROM runs WHERE id=4"),
    ] {
        let d = Dir::new(name);
        let file = d.v1(change);
        let before = fs::read(&file).unwrap();
        let e = Store::open(&file).map(drop).unwrap_err();
        assert!(
            format!("{e:#}").starts_with("the store was not migrated"),
            "{name}: {e:#}"
        );
        assert_eq!(fs::read(&file).unwrap(), before, "{name}");
    }
}
