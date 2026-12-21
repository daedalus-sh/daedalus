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

#[test]
fn the_schema_waits_for_the_switch() {
    let (mut db, dir) = store("schema");
    // Opening never creates it, and nothing answers before it exists.
    assert_eq!(schema(&db.0).unwrap(), None);
    assert!(db.people_owner_exists().is_err());
    assert!(db.setup_code_mint(&[1; 32], 0, 600).is_err());
    db.people_enable().unwrap();
    db.people_enable().unwrap();
    assert!(!db.people_owner_exists().unwrap());
    db.0.execute(
        "INSERT INTO migrations(area,version) VALUES('people',3)",
        [],
    )
    .unwrap();
    assert!(db.people_enable().is_err());
    assert!(db.people_owner_exists().is_err());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn first_owner_once_and_the_last_owner_stays() {
    let (mut db, dir) = store("owner");
    db.people_enable().unwrap();
    assert!(db.setup_code_mint(&[1; 32], 100, 600).unwrap());
    // A second mint replaces the first.
    assert!(db.setup_code_mint(&[2; 32], 100, 600).unwrap());
    let first = |db: &mut Store, code: u8, now| {
        db.setup_first_owner(&[code; 32], "ana", HASH, &[9; 32], now, T)
            .unwrap()
    };
    assert_eq!(first(&mut db, 1, 101), Setup::NoCode);
    assert_eq!(first(&mut db, 2, 700), Setup::NoCode, "expired");
    assert!(matches!(first(&mut db, 2, 200), Setup::Created(p) if p.role == Role::Owner));
    assert_eq!(first(&mut db, 2, 201), Setup::OwnerExists);
    assert!(!db.setup_code_mint(&[3; 32], 202, 600).unwrap());
    assert_eq!(
        db.person_set_role("ana", "ana", Role::Member, 203).unwrap(),
        Change::LastOwner
    );
    assert_eq!(
        db.person_add("ana", "ben", Role::Owner, HASH, 204).unwrap(),
        Change::Done
    );
    assert_eq!(
        db.person_set_role("ana", "ana", Role::Member, 205).unwrap(),
        Change::Done
    );
    assert_eq!(
        db.person_set_role("ben", "ben", Role::Guest, 206).unwrap(),
        Change::LastOwner
    );
    let kinds: Vec<_> = db
        .access_events(10)
        .unwrap()
        .into_iter()
        .map(|e| e.kind)
        .collect();
    assert_eq!(
        kinds,
        [
            "role-member",
            "added-owner",
            "first-owner",
            "setup-code-minted",
            "setup-code-minted"
        ]
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn sessions_end_by_time_idleness_revocation_and_role() {
    let (mut db, dir) = store("sessions");
    db.people_enable().unwrap();
    db.setup_code_mint(&[1; 32], 0, 600).unwrap();
    db.setup_first_owner(&[1; 32], "ana", HASH, &[7; 32], 0, T)
        .unwrap();
    let check = |db: &mut Store, d: u8, now| db.session_check(&[d; 32], now, T).unwrap();
    assert_eq!(
        check(&mut db, 7, 30).unwrap().last_seen,
        0,
        "not touched yet"
    );
    assert_eq!(check(&mut db, 7, 60).unwrap().last_seen, 60);
    assert!(check(&mut db, 7, 60 + T.idle + 1).is_none(), "idle");
    assert!(
        check(&mut db, 7, 61).is_none(),
        "an idle session stays ended"
    );
    // Absolute end, even when used every minute.
    let ana = db.person_credential("ana").unwrap().unwrap().person.id;
    assert!(db.session_open(ana, &[8; 32], 0, T).unwrap());
    let mut now = 0;
    while now + 600 < T.max {
        now += 600;
        assert!(check(&mut db, 8, now).is_some(), "{now}");
    }
    assert!(check(&mut db, 8, T.max).is_none());
    // Sign-out and revocation.
    assert!(db.session_open(ana, &[5; 32], 0, T).unwrap());
    assert!(db.session_revoke(&[5; 32], 1, "sign-out").unwrap());
    assert!(!db.session_revoke(&[5; 32], 2, "sign-out").unwrap());
    assert!(check(&mut db, 5, 2).is_none());
    db.person_add("ana", "ben", Role::Member, HASH, 3).unwrap();
    let ben = db.person_credential("ben").unwrap().unwrap().person.id;
    assert!(db.session_open(ben, &[6; 32], 3, T).unwrap());
    assert_eq!(check(&mut db, 6, 4).unwrap().person.role, Role::Member);
    db.person_set_role("ana", "ben", Role::Guest, 5).unwrap();
    assert_eq!(check(&mut db, 6, 6).unwrap().person.role, Role::Guest);
    assert_eq!(db.person_revoke_sessions("ana", "ben", 7).unwrap(), Some(1));
    assert!(check(&mut db, 6, 8).is_none());
    assert_eq!(db.person_revoke_sessions("ana", "nobody", 9).unwrap(), None);
    // A disabled person opens nothing and keeps nothing.
    assert!(db.session_open(ben, &[4; 32], 10, T).unwrap());
    db.0.execute("UPDATE people SET disabled_at=11 WHERE id=?", [ben])
        .unwrap();
    assert!(check(&mut db, 4, 12).is_none());
    assert!(!db.session_open(ben, &[3; 32], 12, T).unwrap());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_version_one_store_gains_the_links_and_keeps_its_people() {
    let (mut db, dir) = store("v1");
    db.0.execute_batch(include_str!("../people.sql")).unwrap();
    db.0.execute(
        "INSERT INTO people(username,role,password,created_at) VALUES('ana','owner',?,1)",
        [HASH],
    )
    .unwrap();
    db.people_enable().unwrap();
    assert_eq!(schema(&db.0).unwrap(), Some(2));
    assert!(db.people_owner_exists().unwrap());
    assert!(db.pocket_id_links().unwrap().is_empty());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_pocket_id_account_links_one_person_by_its_id() {
    let (mut db, dir) = store("links");
    db.people_enable().unwrap();
    db.setup_code_mint(&[1; 32], 0, 600).unwrap();
    db.setup_first_owner(&[1; 32], "ana", HASH, &[7; 32], 0, T)
        .unwrap();
    db.person_add("ana", "ben", Role::Member, HASH, 1).unwrap();
    let ana = db.person_credential("ana").unwrap().unwrap().person.id;
    assert_eq!(db.pocket_id_link(ana).unwrap(), None, "none by default");
    assert_eq!(
        db.pocket_id_set("ana", "ana", "sub-a", 2).unwrap(),
        Linking::Done
    );
    // One account, one person.
    assert_eq!(
        db.pocket_id_set("ana", "ben", "sub-a", 3).unwrap(),
        Linking::SubjectTaken
    );
    assert_eq!(
        db.pocket_id_set("ana", "nobody", "sub-b", 3).unwrap(),
        Linking::NotFound
    );
    // Relinking replaces, and the same account again is no conflict.
    assert_eq!(
        db.pocket_id_set("ana", "ana", "sub-c", 4).unwrap(),
        Linking::Done
    );
    assert_eq!(
        db.pocket_id_set("ana", "ana", "sub-c", 5).unwrap(),
        Linking::Done
    );
    assert_eq!(
        db.pocket_id_link(ana).unwrap(),
        Some(Link {
            subject: "sub-c".into(),
            linked_at: 5,
            linked_by: "ana".into()
        })
    );
    assert_eq!(
        db.pocket_id_set("ana", "ben", "sub-a", 6).unwrap(),
        Linking::Done,
        "freed by the relink"
    );
    let listed: Vec<_> = db
        .pocket_id_links()
        .unwrap()
        .into_iter()
        .map(|(u, l)| (u, l.subject))
        .collect();
    assert_eq!(
        listed,
        [
            ("ana".into(), "sub-c".into()),
            ("ben".into(), "sub-a".into())
        ]
    );
    assert_eq!(db.pocket_id_unset("ana", "ana", 7).unwrap(), Linking::Done);
    assert_eq!(db.pocket_id_unset("ana", "ana", 8).unwrap(), Linking::Done);
    assert_eq!(
        db.pocket_id_unset("ana", "nobody", 8).unwrap(),
        Linking::NotFound
    );
    assert_eq!(db.pocket_id_link(ana).unwrap(), None);
    let kinds: Vec<_> = db
        .access_events(4)
        .unwrap()
        .into_iter()
        .map(|e| e.kind)
        .collect();
    assert_eq!(
        kinds,
        [
            "pocket-id-unlinked",
            "pocket-id-linked",
            "pocket-id-linked",
            "pocket-id-linked"
        ]
    );
    std::fs::remove_dir_all(dir).unwrap();
}
