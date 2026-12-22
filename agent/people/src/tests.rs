use super::*;

fn people(name: &str) -> (People, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("people-crate-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir(&dir).unwrap();
    let dir = dir.canonicalize().unwrap();
    (People::open(&dir.join("core.sqlite")).unwrap(), dir)
}
const PW: &str = "correct horse battery";

#[test]
fn hashes_are_argon2id_and_salted() {
    let a = hash_password(PW).unwrap();
    let b = hash_password(PW).unwrap();
    assert!(a.starts_with("$argon2id$"));
    assert_ne!(a, b);
    assert!(verify_password(&a, PW));
    assert!(!verify_password(&a, "correct horse battery!"));
    assert!(!verify_password("not a hash", PW));
}

#[test]
fn tokens_and_codes_have_one_shape() {
    let t = Token::mint();
    assert_eq!(Token::parse(t.as_str()), Some(t.clone()));
    assert_eq!(format!("{t:?}"), "Token(..)");
    for bad in [
        "",
        "short",
        &"a".repeat(44),
        &format!("{}=", &t.as_str()[..42]),
    ] {
        assert_eq!(Token::parse(bad), None, "{bad}");
    }
    let code = setup_code();
    assert_eq!(code.len(), 35);
    let typed = format!("  {} ", code.to_uppercase().replace('-', " "));
    assert_eq!(setup_digest(&typed), setup_digest(&code));
    assert_eq!(setup_digest("1234"), None);
}

/// The first owner on an empty site, then a fresh browser signing in with
/// no outside provider at all: no OIDC issuer, no Node, no paired device.
#[test]
fn first_owner_then_a_fresh_browser() {
    let (p, dir) = people("first");
    assert!(!p.owner_exists().unwrap());
    // Nothing but a code minted on the host makes an owner.
    for code in [
        "",
        "localhost",
        "127.0.0.1",
        "00000000-00000000-00000000-00000000",
    ] {
        assert_eq!(
            p.setup(code, "ana", PW, 0).unwrap().unwrap_err(),
            Refusal::Code
        );
    }
    let code = p.mint_setup_code(0).unwrap().unwrap();
    assert_eq!(
        p.setup(&code, "Ana!", PW, 1).unwrap().unwrap_err(),
        Refusal::InvalidUsername
    );
    assert_eq!(
        p.setup(&code, "ana", "short", 1).unwrap().unwrap_err(),
        Refusal::WeakPassword
    );
    // Expired codes are refused like wrong ones; the refusals spent nothing.
    assert_eq!(
        p.setup(&code, "ana", PW, SETUP_TTL).unwrap().unwrap_err(),
        Refusal::Code
    );
    let code = p.mint_setup_code(100).unwrap().unwrap();
    let (token, owner) = p.setup(&code, "ana", PW, 101).unwrap().unwrap();
    assert_eq!(owner.person.role, Role::Owner);
    assert_eq!(owner.expires_at, 101 + TIMING.max);
    assert_eq!(p.check(&token, 102).unwrap().unwrap().person, owner.person);
    // Once, and never again: the code is spent and the host mints no more.
    assert_eq!(
        p.setup(&code, "ben", PW, 103).unwrap().unwrap_err(),
        Refusal::OwnerExists
    );
    assert_eq!(p.mint_setup_code(104).unwrap(), None);
    // A fresh browser: a password, nothing else.
    assert_eq!(
        p.sign_in("ana", "wrong password!", 105)
            .unwrap()
            .unwrap_err(),
        Refusal::Credentials
    );
    assert_eq!(
        p.sign_in("nobody", PW, 105).unwrap().unwrap_err(),
        Refusal::Credentials
    );
    assert_eq!(
        p.sign_in("../ana", PW, 105).unwrap().unwrap_err(),
        Refusal::Credentials
    );
    let (fresh, who) = p.sign_in("ana", PW, 106).unwrap().unwrap();
    assert_ne!(fresh, token);
    assert_eq!(who.person.role, Role::Owner);
    assert!(p.check(&fresh, 107).unwrap().is_some());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn expiry_logout_role_reduction_and_revocation() {
    let (p, dir) = people("life");
    let code = p.mint_setup_code(0).unwrap().unwrap();
    let (owner_token, owner) = p.setup(&code, "ana", PW, 0).unwrap().unwrap();
    // Idle: seven days unused ends it.
    assert!(p.check(&owner_token, TIMING.idle).unwrap().is_some());
    assert!(p
        .check(&owner_token, 2 * TIMING.idle + 1)
        .unwrap()
        .is_none());
    // Logout ends that session only.
    let (a, owner_now) = p.sign_in("ana", PW, 10).unwrap().unwrap();
    let (b, _) = p.sign_in("ana", PW, 10).unwrap().unwrap();
    p.sign_out(&a, 11).unwrap();
    assert!(p.check(&a, 12).unwrap().is_none());
    assert!(p.check(&b, 12).unwrap().is_some());
    // An owner adds a member; the member signs in and holds self, not owner.
    assert_eq!(
        p.add(&owner_now, "ben", Role::Member, PW, 13).unwrap(),
        Ok(())
    );
    assert_eq!(
        p.add(&owner_now, "ben", Role::Member, PW, 13).unwrap(),
        Err(Refusal::UsernameTaken)
    );
    let (ben_token, ben) = p.sign_in("ben", PW, 14).unwrap().unwrap();
    assert!(permits(ben.person.role, Access::OwnProfile));
    assert!(!permits(ben.person.role, Access::Owner));
    // A member manages nobody.
    assert_eq!(p.list(&ben, 15).unwrap().unwrap_err(), Refusal::Forbidden);
    assert_eq!(
        p.set_role(&ben, "ana", Role::Guest, 15).unwrap(),
        Err(Refusal::Forbidden)
    );
    // Role reduction reaches the open session at its next check.
    assert_eq!(
        p.set_role(&owner_now, "ben", Role::Guest, 16).unwrap(),
        Ok(())
    );
    let now_ben = p.check(&ben_token, 17).unwrap().unwrap();
    assert_eq!(now_ben.person.role, Role::Guest);
    assert!(!permits(now_ben.person.role, Access::OwnProfile));
    assert!(permits(now_ben.person.role, Access::SignIn));
    // The last owner cannot reduce themself.
    assert_eq!(
        p.set_role(&owner_now, "ana", Role::Member, 18).unwrap(),
        Err(Refusal::LastOwner)
    );
    // Revocation ends every session of one person, and only theirs.
    assert_eq!(p.revoke_sessions(&owner_now, "ben", 19).unwrap(), Ok(1));
    assert!(p.check(&ben_token, 20).unwrap().is_none());
    assert!(p.check(&b, 20).unwrap().is_some());
    assert_eq!(
        p.revoke_sessions(&owner_now, "carl", 21).unwrap(),
        Err(Refusal::NotFound)
    );
    let listed = p.list(&owner_now, 21).unwrap().unwrap();
    assert_eq!(
        listed
            .iter()
            .map(|(p, n)| (p.username.as_str(), p.role, *n))
            .collect::<Vec<_>>(),
        [("ana", Role::Owner, 1), ("ben", Role::Guest, 0)]
    );
    let _ = owner;
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn thirty_days_however_busy() {
    let (p, dir) = people("busy");
    let code = p.mint_setup_code(0).unwrap().unwrap();
    let (busy, owner) = p.setup(&code, "ana", PW, 0).unwrap().unwrap();
    let mut now = 0;
    while now + 6 * 3600 < TIMING.max {
        now += 6 * 3600;
        assert!(p.check(&busy, now).unwrap().is_some());
    }
    assert_eq!(p.list(&owner, now).unwrap().unwrap()[0].1, 1);
    assert!(p.check(&busy, TIMING.max).unwrap().is_none());
    assert_eq!(p.list(&owner, TIMING.max).unwrap().unwrap()[0].1, 0);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_switch_opens_an_existing_store_once() {
    let (p, dir) = people("reopen");
    let code = p.mint_setup_code(0).unwrap().unwrap();
    let (token, _) = p.setup(&code, "ana", PW, 0).unwrap().unwrap();
    drop(p);
    // A restart keeps people and sessions.
    let again = People::open(&dir.join("core.sqlite")).unwrap();
    assert!(again.owner_exists().unwrap());
    assert!(again.check(&token, 1).unwrap().is_some());
    std::fs::remove_dir_all(dir).unwrap();
}

#[cfg(target_os = "linux")]
struct Host(std::path::PathBuf);
#[cfg(target_os = "linux")]
impl EnrollmentAuthority for Host {
    fn fence(&self) -> daedalus_store::ownership::Fence<'_> {
        daedalus_store::ownership::Fence {
            family: daedalus_store::ownership::enrollment::FAMILY,
            epoch: "test-authority",
            executor: daedalus_store::ownership::Executor::Rust,
            generation: 2,
        }
    }
    fn witness(&self) -> &Path {
        &self.0
    }
}
/// `file`'s enrollment is the controller's from here, its witness at `path`.
#[cfg(target_os = "linux")]
fn enroll(file: &Path, path: &Path) {
    use daedalus_store::ownership::{enrollment::Snapshot, Executor, Fence};
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new().mode(0o700).create(path).unwrap();
    let host = Host(path.into());
    let mut store = Store::open(file).unwrap();
    let f = Fence {
        executor: Executor::Legacy,
        generation: 1,
        ..host.fence()
    };
    store.enroll_family(f).unwrap();
    store.pause(f).unwrap();
    let snapshot = Snapshot::parse(
        br#"{"node_tokens":[],"node_pair_tickets":[],"enroll_codes":[],"node_tunnels":[]}"#,
    )
    .unwrap();
    let hash = snapshot.checkpoint().unwrap();
    store.import_enrollment(f, &snapshot, &hash).unwrap();
    let rust = store.transfer(f, Executor::Rust, &hash, &hash).unwrap();
    store.resume(rust, &hash).unwrap();
    store.initialize_enrollment_witness(path, rust).unwrap();
}

/// Someone else's hold on the witness (a machine's report) is waited out,
/// and one that lasts is an error, never "nobody".
#[cfg(target_os = "linux")]
#[test]
fn a_busy_witness_is_waited_for_and_never_reads_as_signed_out() {
    let (p, dir) = people("busy-witness");
    let code = p.mint_setup_code(1).unwrap().unwrap();
    let (token, _) = p.setup(&code, "ana", PW, 2).unwrap().unwrap();
    drop(p);
    let (file, path) = (dir.join("core.sqlite"), dir.join("outside"));
    enroll(&file, &path);
    let p = People::open_guarded(&file, Box::new(Host(path.clone()))).unwrap();
    let hold = std::fs::File::open(&path).unwrap();
    hold.lock().unwrap();
    std::thread::scope(|s| {
        let checked = s.spawn(|| p.check(&token, 5));
        std::thread::sleep(std::time::Duration::from_millis(500));
        hold.unlock().unwrap();
        assert!(checked.join().unwrap().unwrap().is_some());
    });
    hold.lock().unwrap();
    assert!(p.check(&token, 6).is_err());
    std::fs::remove_dir_all(dir).unwrap();
}

#[cfg(target_os = "linux")]
#[test]
fn restoring_before_a_role_change_or_signout_is_quarantined() {
    use std::fs;
    let (p, dir) = people("restore");
    let file = dir.join("core.sqlite");
    let code = p.mint_setup_code(1).unwrap().unwrap();
    let (token, actor) = p.setup(&code, "ana", PW, 2).unwrap().unwrap();
    p.add(&actor, "bob", Role::Member, PW, 3).unwrap().unwrap();
    drop(p);
    let path = dir.join("outside");
    enroll(&file, &path);
    assert!(People::open(&file).is_err());
    let guarded = |file: &Path| People::open_guarded(file, Box::new(Host(path.clone())));
    let backup = dir.join("backup.sqlite");
    for n in 0..3 {
        fs::copy(&file, &backup).unwrap();
        let p = guarded(&file).unwrap();
        assert!(p.check(&token, 5 + n).unwrap().is_some());
        match n {
            0 => p.set_role(&actor, "bob", Role::Guest, 5).unwrap().unwrap(),
            1 => {
                p.revoke_sessions(&actor, "bob", 6).unwrap().unwrap();
            }
            _ => p.sign_out(&token, 7).unwrap(),
        }
        drop(p);
        assert!(guarded(&backup).is_err());
    }
    assert!(guarded(&file).unwrap().check(&token, 8).unwrap().is_none());
    fs::remove_dir_all(dir).unwrap();
}

/// Only an owner links, by an account id of the right shape; anyone may
/// drop their own link; a person with none is unchanged.
#[test]
fn pocket_id_links_are_an_owners_explicit_act() {
    let (p, dir) = people("links");
    let code = p.mint_setup_code(0).unwrap().unwrap();
    let (_, ana) = p.setup(&code, "ana", PW, 0).unwrap().unwrap();
    let ben = |p: &People| p.sign_in("ben", PW, 1).unwrap().unwrap().1;
    p.add(&ana, "ben", Role::Member, PW, 1).unwrap().unwrap();
    let ben = ben(&p);
    assert_eq!(p.link_of(&ben.person).unwrap(), None);
    let id = "3f1c2b9e-0d4a-4c8e-9b1f-6a7d5e2c4b10";
    // A member cannot claim an account, their own or the owner's.
    assert_eq!(
        p.link(&ben, "ben", id, 2).unwrap().unwrap_err(),
        Refusal::Forbidden
    );
    assert_eq!(p.links(&ben).unwrap().unwrap_err(), Refusal::Forbidden);
    for bad in ["", "a/b", "../x", "id with space", &"a".repeat(65), "a%2Fb"] {
        assert_eq!(
            p.link(&ana, "ana", bad, 2).unwrap().unwrap_err(),
            Refusal::InvalidSubject,
            "{bad}"
        );
    }
    p.link(&ana, "ana", id, 2).unwrap().unwrap();
    assert_eq!(
        p.link(&ana, "ben", id, 3).unwrap().unwrap_err(),
        Refusal::SubjectTaken
    );
    p.link(&ana, "ben", "ben-account", 3).unwrap().unwrap();
    assert_eq!(p.link_of(&ana.person).unwrap().unwrap().subject, id);
    assert_eq!(p.links(&ana).unwrap().unwrap().len(), 2);
    // Ben drops his own, never Ana's.
    assert_eq!(
        p.unlink(&ben, "ana", 4).unwrap().unwrap_err(),
        Refusal::Forbidden
    );
    p.unlink(&ben, "ben", 4).unwrap().unwrap();
    assert_eq!(p.link_of(&ben.person).unwrap(), None);
    assert_eq!(
        p.unlink(&ana, "nobody", 5).unwrap().unwrap_err(),
        Refusal::NotFound
    );
    // Signing in never needed it.
    assert!(p.sign_in("ben", PW, 6).unwrap().is_ok());
    std::fs::remove_dir_all(dir).unwrap();
}

/// Off means now: the open session, the password and the recovery key all
/// stop; on again, the password works and nothing else came back.
#[test]
fn a_person_is_switched_off_and_on_and_the_last_owner_never() {
    let (p, dir) = people("disable");
    let code = p.mint_setup_code(0).unwrap().unwrap();
    let (_, ana) = p.setup(&code, "ana", PW, 0).unwrap().unwrap();
    p.add(&ana, "ben", Role::Owner, PW, 1).unwrap().unwrap();
    let (session, ben) = p.sign_in("ben", PW, 2).unwrap().unwrap();
    let key = p.rotate_recovery_key(&ben, PW, 2).unwrap().unwrap();
    p.set_disabled(&ana, "ben", true, 3).unwrap().unwrap();
    assert!(p.check(&session, 4).unwrap().is_none());
    assert_eq!(
        p.sign_in("ben", PW, 4).unwrap().unwrap_err(),
        Refusal::Credentials
    );
    assert!(p.recover_with_key(&key, PW, 4).unwrap().is_err());
    // Ana is the only one left, whoever asks.
    assert_eq!(
        p.set_disabled(&ana, "ana", true, 5).unwrap().unwrap_err(),
        Refusal::LastOwner
    );
    assert_eq!(
        p.set_disabled(&ana, "zed", true, 5).unwrap().unwrap_err(),
        Refusal::NotFound
    );
    p.set_disabled(&ana, "ben", false, 6).unwrap().unwrap();
    assert!(p.check(&session, 7).unwrap().is_none());
    assert!(p.recover_with_key(&key, PW, 7).unwrap().is_err());
    assert!(p.sign_in("ben", PW, 7).unwrap().is_ok());
    // Only an owner does either.
    p.add(&ana, "cat", Role::Member, PW, 8).unwrap().unwrap();
    let (_, cat) = p.sign_in("cat", PW, 8).unwrap().unwrap();
    for off in [true, false] {
        assert_eq!(
            p.set_disabled(&cat, "ben", off, 9).unwrap().unwrap_err(),
            Refusal::Forbidden
        );
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_member_changes_their_own_password() {
    let (p, dir) = people("password");
    let code = p.mint_setup_code(0).unwrap().unwrap();
    let (_, ana) = p.setup(&code, "ana", PW, 0).unwrap().unwrap();
    p.add(&ana, "ben", Role::Member, PW, 1).unwrap().unwrap();
    let (here, ben) = p.sign_in("ben", PW, 2).unwrap().unwrap();
    let (elsewhere, _) = p.sign_in("ben", PW, 2).unwrap().unwrap();
    let next = "a brand new passphrase";
    assert_eq!(
        p.change_password(&ben, &here, "not the password", next, 3)
            .unwrap(),
        Err(RecoveryRefusal::Password)
    );
    assert_eq!(
        p.change_password(&ben, &here, PW, "short", 3).unwrap(),
        Err(RecoveryRefusal::WeakPassword)
    );
    p.change_password(&ben, &here, PW, next, 3)
        .unwrap()
        .unwrap();
    assert!(p.check(&here, 4).unwrap().is_some());
    assert!(p.check(&elsewhere, 4).unwrap().is_none());
    assert!(p.sign_in("ben", PW, 5).unwrap().is_err());
    assert!(p.sign_in("ben", next, 5).unwrap().is_ok());
    assert!(p.sign_in("ana", PW, 5).unwrap().is_ok());
    std::fs::remove_dir_all(dir).unwrap();
}
