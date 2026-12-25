use super::*;

fn people(name: &str) -> (People, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("people-recovery-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir(&dir).unwrap();
    let dir = dir.canonicalize().unwrap();
    (People::open(&dir.join("core.sqlite")).unwrap(), dir)
}
const PW: &str = "correct horse battery";
const NEW: &str = "a brand new passphrase";

fn first_owner(p: &People) -> (Token, Principal) {
    let code = p.mint_setup_code(0).unwrap().unwrap();
    p.setup(&code, "ana", PW, 1).unwrap().unwrap()
}

#[test]
fn keys_and_codes_have_one_shape() {
    let key = recovery_key();
    assert_eq!(key.len(), 47);
    assert_eq!(key.split('-').count(), 8);
    assert!(key.split('-').all(|g| g.len() == 5));
    assert_ne!(recovery_key(), key);
    // As retyped: lower case, spaces, Crockford's look-alikes.
    let typed = format!(" {} ", key.to_lowercase().replace('-', " "));
    assert_eq!(key_digest(&typed), key_digest(&key));
    let looks = key.replace('0', "O").replace('1', "l");
    assert_eq!(key_digest(&looks), key_digest(&key));
    for bad in [
        "",
        "short",
        &key[..46],
        &format!("{key}0"),
        &key.replace('A', "U"),
    ] {
        if bad.contains('U') || bad.len() != key.len() {
            assert_eq!(key_digest(bad), None, "{bad}");
        }
    }
    // A console code is not a setup code, nor a key.
    let code = setup_code();
    assert!(console_digest(&code).is_some());
    assert_ne!(console_digest(&code), setup_digest(&code));
    assert_eq!(key_digest(&code), None);
}

/// Every device lost: no session, no paired machine, no Pocket ID, no Node.
/// The key alone restores the owner, and works once.
#[test]
fn the_recovery_key_in_a_fresh_browser() {
    let (p, dir) = people("key");
    let (lost, ana) = first_owner(&p);
    let key = p.rotate_recovery_key(&ana, PW, 2).unwrap().unwrap();
    assert!(p.check(&lost, 4).unwrap().is_some());

    assert_eq!(
        p.recover_with_key(&key, "short", 5).unwrap().unwrap_err(),
        RecoveryRefusal::WeakPassword
    );
    assert_eq!(
        p.recover_with_key("00000-00000-00000-00000-00000-00000-00000-00000", NEW, 5)
            .unwrap()
            .unwrap_err(),
        RecoveryRefusal::Key
    );
    let back = p.recover_with_key(&key, NEW, 10).unwrap().unwrap();
    assert_eq!(back.principal.person.username, "ana");
    assert_ne!(back.next_key, key);
    // The lost devices' session is over; the new one works.
    assert!(p.check(&lost, 11).unwrap().is_none());
    assert!(p.check(&back.token, 11).unwrap().is_some());
    // The new password signs in, the old one does not.
    assert!(p.sign_in("ana", PW, 12).unwrap().is_err());
    assert!(p.sign_in("ana", NEW, 12).unwrap().is_ok());
    // Used once.
    assert_eq!(
        p.recover_with_key(&key, PW, 13).unwrap().unwrap_err(),
        RecoveryRefusal::Key
    );
    // The next key works in turn.
    let again = p.recover_with_key(&back.next_key, PW, 14).unwrap().unwrap();
    assert!(p.check(&back.token, 15).unwrap().is_none());
    assert!(p.check(&again.token, 15).unwrap().is_some());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn rotation_and_revocation_ask_for_the_password() {
    let (p, dir) = people("rotate");
    let (_, ana) = first_owner(&p);
    let first = p.rotate_recovery_key(&ana, PW, 2).unwrap().unwrap();
    assert_eq!(
        p.rotate_recovery_key(&ana, "not my password", 3)
            .unwrap()
            .unwrap_err(),
        RecoveryRefusal::Password
    );
    let second = p.rotate_recovery_key(&ana, PW, 4).unwrap().unwrap();
    assert_eq!(
        p.recover_with_key(&first, NEW, 5).unwrap().unwrap_err(),
        RecoveryRefusal::Key,
        "rotated away"
    );
    let status = p.recovery_status(&ana, 5).unwrap().unwrap();
    assert_eq!(status.key_made_at, Some(4));
    assert_eq!(
        p.revoke_recovery_key(&ana, "nope", 6).unwrap().unwrap_err(),
        RecoveryRefusal::Password
    );
    assert!(p.revoke_recovery_key(&ana, PW, 6).unwrap().unwrap());
    assert!(!p.revoke_recovery_key(&ana, PW, 7).unwrap().unwrap());
    assert_eq!(
        p.recover_with_key(&second, NEW, 8).unwrap().unwrap_err(),
        RecoveryRefusal::Key,
        "revoked"
    );
    assert_eq!(
        p.recovery_status(&ana, 8).unwrap().unwrap().key_made_at,
        None
    );
    // Members hold none and see none.
    let ana_token = p.sign_in("ana", PW, 9).unwrap().unwrap().1;
    p.add(&ana_token, "ben", Role::Member, PW, 9)
        .unwrap()
        .unwrap();
    let (_, ben) = p.sign_in("ben", PW, 10).unwrap().unwrap();
    for refusal in [
        p.rotate_recovery_key(&ben, PW, 10).unwrap().unwrap_err(),
        p.recovery_status(&ben, 10).unwrap().unwrap_err(),
        p.cancel_console_code(&ben, 10).unwrap().unwrap_err(),
    ] {
        assert_eq!(refusal, RecoveryRefusal::Forbidden);
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// The one key does both: what the store knows it by is not what signs, and
/// only its owner, with their password, is told that it is theirs.
#[test]
fn the_key_an_owner_has_signs_for_the_computers_too() {
    let (p, dir) = people("signer");
    let (_, ana) = first_owner(&p);
    let own = |pw: &str, key: &str| p.own_recovery_key(&ana, pw, key, 5).unwrap();
    assert_eq!(p.recovery_key_of(ana.person.id).unwrap(), None);
    let old = p.rotate_recovery_key(&ana, PW, 2).unwrap().unwrap();
    let key = p.rotate_recovery_key(&ana, PW, 3).unwrap().unwrap();
    let typed = own(PW, &key.to_lowercase().replace('-', " ")).ok().unwrap();
    assert_eq!(
        p.recovery_key_of(ana.person.id).unwrap(),
        Some(typed.digest())
    );
    let same = TypedKey::read(&key).unwrap().signer();
    assert_eq!(typed.signer().public_key(), same.public_key());
    let other = TypedKey::read(&old).unwrap().signer();
    assert_ne!(typed.signer().public_key(), other.public_key());
    assert_ne!(*typed.signer().seed(), typed.digest());
    for (pw, key, no) in [
        ("not my password", &key[..], RecoveryRefusal::Password),
        (PW, &old, RecoveryRefusal::Key),
        (PW, "half a key", RecoveryRefusal::Key),
    ] {
        assert_eq!(own(pw, key).err(), Some(no));
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// The key lost too: the code the box's console prints.
#[test]
fn the_console_code_in_a_fresh_browser() {
    let (p, dir) = people("console");
    assert_eq!(p.mint_console_code(0).unwrap(), None, "no owner yet");
    let (lost, ana) = first_owner(&p);
    let key = p.rotate_recovery_key(&ana, PW, 2).unwrap().unwrap();
    let (code, owners) = p.mint_console_code(3).unwrap().unwrap();
    assert_eq!(owners, ["ana"]);
    // A setup code's shape, but a setup code it is not.
    assert_eq!(
        p.setup(&code, "eve", PW, 4).unwrap().unwrap_err(),
        Refusal::OwnerExists
    );
    assert_eq!(
        p.recover_with_console(&code, "eve", NEW, 4)
            .unwrap()
            .unwrap_err(),
        RecoveryRefusal::NotOwner
    );
    let back = p
        .recover_with_console(&code, "ana", NEW, 5)
        .unwrap()
        .unwrap();
    assert!(p.check(&lost, 6).unwrap().is_none());
    assert!(p.check(&back.token, 6).unwrap().is_some());
    assert_eq!(
        p.recover_with_console(&code, "ana", PW, 7)
            .unwrap()
            .unwrap_err(),
        RecoveryRefusal::Code,
        "once"
    );
    // The old key was replaced by the one this answer shows.
    assert_eq!(
        p.recover_with_key(&key, PW, 8).unwrap().unwrap_err(),
        RecoveryRefusal::Key
    );
    assert!(p.recover_with_key(&back.next_key, PW, 9).unwrap().is_ok());
    // Ten minutes, and an owner's cancel.
    let (late, _) = p.mint_console_code(100).unwrap().unwrap();
    assert_eq!(
        p.recover_with_console(&late, "ana", NEW, 100 + CONSOLE_TTL)
            .unwrap()
            .unwrap_err(),
        RecoveryRefusal::Code
    );
    let (cancelled, _) = p.mint_console_code(1000).unwrap().unwrap();
    let (_, ana) = p.sign_in("ana", PW, 1001).unwrap().unwrap();
    assert_eq!(
        p.recovery_status(&ana, 1001)
            .unwrap()
            .unwrap()
            .console_until,
        Some(1000 + CONSOLE_TTL)
    );
    assert!(p.cancel_console_code(&ana, 1002).unwrap().unwrap());
    assert_eq!(
        p.recover_with_console(&cancelled, "ana", NEW, 1003)
            .unwrap()
            .unwrap_err(),
        RecoveryRefusal::Code
    );
    let _ = std::fs::remove_dir_all(dir);
}
