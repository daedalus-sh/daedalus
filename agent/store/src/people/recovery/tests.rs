use super::*;

const T: Timing = Timing {
    max: 8 * 3600,
    idle: 30 * 60,
    touch: 60,
};
const HASH: &str = "$argon2id$v=19$m=19456,t=2,p=1$c2FsdA$aGFzaA";

fn store(name: &str) -> (Store, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("people-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir(&dir).unwrap();
    let dir = dir.canonicalize().unwrap();
    (Store::open(&dir.join("core.sqlite")).unwrap(), dir)
}

fn owner(db: &mut Store, name: &str) -> Person {
    db.setup_code_mint(&[9; 32], 0, 600).unwrap();
    match db
        .setup_first_owner(&[9; 32], name, HASH, &[8; 32], 1, T)
        .unwrap()
    {
        Setup::Created(p) => p,
        other => panic!("{other:?}"),
    }
}
fn password_of(db: &mut Store, name: &str) -> String {
    db.person_credential(name).unwrap().unwrap().password
}
const NEW: &str = "$argon2id$v=19$m=19456,t=2,p=1$c2FsdA$bmV3";

#[test]
fn a_version_one_store_upgrades_and_an_empty_one_stays_empty() {
    let (mut db, dir) = store("recovery-upgrade");
    db.people_upgrade().unwrap();
    assert_eq!(schema(&db.0).unwrap(), None);
    db.0.execute_batch(include_str!("../../people.sql"))
        .unwrap();
    db.0.execute(
        "INSERT INTO people(username,role,password,created_at) VALUES('ana','owner',?,0)",
        [HASH],
    )
    .unwrap();
    assert!(db.people_owner_exists().is_err(), "no recovery area yet");
    db.people_upgrade().unwrap();
    db.people_upgrade().unwrap();
    assert_eq!(schema(&db.0).unwrap(), Some(2), "people 1 gains the links");
    assert_eq!(version(&db.0, "recovery").unwrap(), Some(1));
    assert!(db.people_owner_exists().unwrap());
    assert_eq!(db.recovery_status("ana", 0).unwrap().key_made_at, None);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_key_is_made_rotated_revoked_and_used_once() {
    let (mut db, dir) = store("recovery-key");
    db.people_enable().unwrap();
    owner(&mut db, "ana");
    // The first key once, and only for an owner who never had one.
    assert!(db.recovery_key_make("ana", &[1; 32], true, 10).unwrap());
    assert!(!db.recovery_key_make("ana", &[2; 32], true, 11).unwrap());
    assert!(!db.recovery_key_make("nobody", &[2; 32], false, 11).unwrap());
    assert_eq!(db.recovery_status("ana", 12).unwrap().key_made_at, Some(10));
    // Rotation: the old key stops working.
    assert!(db.recovery_key_make("ana", &[2; 32], false, 20).unwrap());
    assert_eq!(
        db.recover_with_key(&[1; 32], NEW, &[3; 32], &[4; 32], 21, T)
            .unwrap(),
        Recovered::NoSecret
    );
    assert_eq!(password_of(&mut db, "ana"), HASH, "nothing changed");
    // Use: new password, old sessions gone, a new key and a session.
    assert!(db.session_check(&[8; 32], 22, T).unwrap().is_some());
    let got = db
        .recover_with_key(&[2; 32], NEW, &[3; 32], &[4; 32], 30, T)
        .unwrap();
    assert!(matches!(got, Recovered::Owner(ref p) if p.username == "ana"));
    assert_eq!(password_of(&mut db, "ana"), NEW);
    assert!(db.session_check(&[8; 32], 31, T).unwrap().is_none());
    assert!(db.session_check(&[4; 32], 31, T).unwrap().is_some());
    assert_eq!(db.recovery_status("ana", 31).unwrap().key_made_at, Some(30));
    // Single use.
    assert_eq!(
        db.recover_with_key(&[2; 32], HASH, &[5; 32], &[6; 32], 32, T)
            .unwrap(),
        Recovered::NoSecret
    );
    // Revocation: the new key ends, and works no more.
    assert!(db.recovery_key_revoke("ana", 40).unwrap());
    assert!(!db.recovery_key_revoke("ana", 41).unwrap());
    assert_eq!(db.recovery_status("ana", 41).unwrap().key_made_at, None);
    assert_eq!(
        db.recover_with_key(&[3; 32], HASH, &[5; 32], &[6; 32], 42, T)
            .unwrap(),
        Recovered::NoSecret
    );
    let kinds: Vec<String> = db
        .access_events(20)
        .unwrap()
        .into_iter()
        .map(|e| e.kind)
        .filter(|k| k.contains("recover"))
        .collect();
    assert_eq!(
        kinds,
        [
            "recovery-key-revoked",
            "recovered-with-key",
            "recovery-key-made",
            "recovery-key-rotated",
            "recovery-key-made"
        ]
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_key_needs_its_person_still_an_owner() {
    let (mut db, dir) = store("recovery-role");
    db.people_enable().unwrap();
    owner(&mut db, "ana");
    db.person_add("ana", "ben", Role::Owner, HASH, 2).unwrap();
    assert!(db.recovery_key_make("ben", &[1; 32], false, 3).unwrap());
    assert_eq!(
        db.person_set_role("ana", "ben", Role::Member, 4).unwrap(),
        Change::Done
    );
    assert_eq!(db.recovery_status("ben", 5).unwrap().key_made_at, None);
    // Back to owner: the old key does not come back with the role.
    db.person_set_role("ana", "ben", Role::Owner, 6).unwrap();
    assert_eq!(
        db.recover_with_key(&[1; 32], NEW, &[3; 32], &[4; 32], 7, T)
            .unwrap(),
        Recovered::NoSecret
    );
    assert!(
        !db.recovery_key_make("ben", &[2; 32], true, 8).unwrap(),
        "had one"
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_console_code_restores_a_named_owner_once() {
    let (mut db, dir) = store("recovery-console");
    db.people_enable().unwrap();
    // No owner yet: the first-owner code is for that.
    assert_eq!(db.console_code_mint(&[1; 32], 0, 600).unwrap(), None);
    owner(&mut db, "ana");
    db.person_add("ana", "ben", Role::Member, HASH, 2).unwrap();
    db.recovery_key_make("ana", &[5; 32], true, 3).unwrap();
    assert_eq!(
        db.console_code_mint(&[1; 32], 10, 600).unwrap(),
        Some(vec!["ana".to_string()])
    );
    // A second mint replaces the first.
    db.console_code_mint(&[2; 32], 11, 600).unwrap();
    assert_eq!(
        db.recovery_status("ana", 12).unwrap().console_until,
        Some(611)
    );
    assert_eq!(
        db.recover_with_console(&[1; 32], "ana", NEW, &[3; 32], &[4; 32], 12, T)
            .unwrap(),
        Recovered::NoSecret
    );
    // A member, or nobody, is not restored, and the code is not spent.
    for name in ["ben", "zed"] {
        assert_eq!(
            db.recover_with_console(&[2; 32], name, NEW, &[3; 32], &[4; 32], 13, T)
                .unwrap(),
            Recovered::NotOwner
        );
    }
    let got = db
        .recover_with_console(&[2; 32], "ana", NEW, &[3; 32], &[4; 32], 14, T)
        .unwrap();
    assert!(matches!(got, Recovered::Owner(ref p) if p.username == "ana"));
    assert_eq!(password_of(&mut db, "ana"), NEW);
    assert!(db.session_check(&[8; 32], 15, T).unwrap().is_none());
    // The old key was replaced; the new one is live.
    assert_eq!(
        db.recover_with_key(&[5; 32], HASH, &[6; 32], &[7; 32], 15, T)
            .unwrap(),
        Recovered::NoSecret
    );
    assert_eq!(db.recovery_status("ana", 15).unwrap().key_made_at, Some(14));
    assert_eq!(db.recovery_status("ana", 15).unwrap().console_until, None);
    // Spent once.
    assert_eq!(
        db.recover_with_console(&[2; 32], "ana", HASH, &[6; 32], &[7; 32], 16, T)
            .unwrap(),
        Recovered::NoSecret
    );
    // Expiry, and an owner's cancel.
    db.console_code_mint(&[3; 32], 20, 600).unwrap();
    assert_eq!(
        db.recover_with_console(&[3; 32], "ana", NEW, &[6; 32], &[7; 32], 620, T)
            .unwrap(),
        Recovered::NoSecret
    );
    db.console_code_mint(&[4; 32], 700, 600).unwrap();
    assert!(db.console_code_cancel("ana", 701).unwrap());
    assert!(!db.console_code_cancel("ana", 702).unwrap());
    assert_eq!(
        db.recover_with_console(&[4; 32], "ana", NEW, &[6; 32], &[7; 32], 703, T)
            .unwrap(),
        Recovered::NoSecret
    );
    std::fs::remove_dir_all(dir).unwrap();
}
