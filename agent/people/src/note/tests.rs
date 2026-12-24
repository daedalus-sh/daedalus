use super::*;
use crate::tests::{people, PW};
use daedalus_core::note::{Ended, Refused, Trust};

const HOUR: i64 = 3600;
const DAY: i64 = 24 * HOUR;

/// A home with an owner and Ben signed in, and what an app's computer knows:
/// the public key and the lists it has heard. It never gets the store.
struct Home {
    p: People,
    dir: std::path::PathBuf,
    signer: Identity,
    owner: Principal,
    ben: Token,
}
impl Home {
    fn new(name: &str) -> Self {
        let (p, dir) = people(name);
        let code = p.mint_setup_code(0).unwrap().unwrap();
        let (_, owner) = p.setup(&code, "ana", PW, 0).unwrap().unwrap();
        p.add(&owner, "ben", Role::Member, PW, 0).unwrap().unwrap();
        let (ben, _) = p.sign_in("ben", PW, 0).unwrap().unwrap();
        let signer = Identity::from_seed([7; 32]);
        Self {
            p,
            dir,
            signer,
            owner,
            ben,
        }
    }
    fn note(&self, token: &Token, now: i64) -> Result<String, NoNote> {
        self.p
            .note(&self.signer, "casa", "photos", token, now, |_| true)
            .unwrap()
    }
    fn hear(&self, there: &mut Ended, now: i64) {
        let list = self.p.ended(&self.signer, "casa", now).unwrap();
        there.hear(self.trust(&self.key()), &list).unwrap();
    }
    fn key(&self) -> [u8; 32] {
        self.signer.public_key().to_bytes()
    }
    fn trust<'a>(&self, key: &'a [u8; 32]) -> Trust<'a> {
        Trust { home: "casa", key }
    }
    fn check(&self, there: &Ended, text: &str, now: i64) -> Result<String, Refused> {
        there
            .check(self.trust(&self.key()), "photos", text, now)
            .map(|n| n.name)
    }
}
impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn it_works_while_the_sign_in_computer_is_off() {
    let (key, text, person) = {
        let h = Home::new("off");
        let text = h.note(&h.ben, 100).unwrap();
        let person = h.p.check(&h.ben, 100).unwrap().unwrap().person.id;
        (h.key(), text, person)
    };
    // The store and the private key are gone; the public key is enough.
    let trust = Trust {
        home: "casa",
        key: &key,
    };
    let there = Ended::default();
    let note = there.check(trust, "photos", &text, 11 * HOUR).unwrap();
    assert_eq!((note.name.as_str(), note.person), ("ben", person));
    assert_eq!(
        there.check(trust, "photos", &text, 100 + LIFE),
        Err(Refused::Expired)
    );
}

#[test]
fn a_removed_person_loses_entry() {
    let h = Home::new("removed");
    let (mut near, far) = (Ended::default(), Ended::default());
    let text = h.note(&h.ben, 100).unwrap();
    h.hear(&mut near, 100);
    assert_eq!(h.check(&near, &text, 101), Ok("ben".into()));
    h.p.set_disabled(&h.owner, "ben", true, 200)
        .unwrap()
        .unwrap();
    assert_eq!(h.note(&h.ben, 201), Err(NoNote::SignedOut));
    // At once where the list arrives, within the note's life where it does not.
    h.hear(&mut near, 200);
    assert_eq!(h.check(&near, &text, 200), Err(Refused::Ended));
    assert_eq!(h.check(&far, &text, 99 + LIFE), Ok("ben".into()));
    assert_eq!(h.check(&far, &text, 100 + LIFE), Err(Refused::Expired));
    // Let back in, Ben signs in again; the old note stays refused.
    h.p.set_disabled(&h.owner, "ben", false, 300)
        .unwrap()
        .unwrap();
    let (again, _) = h.p.sign_in("ben", PW, 301).unwrap().unwrap();
    let new = h.note(&again, 301).unwrap();
    h.hear(&mut near, 302);
    assert_eq!(h.check(&near, &new, 302), Ok("ben".into()));
    assert_eq!(h.check(&near, &text, 302), Err(Refused::Ended));
}

/// Every other way a session ends, and nobody else's with it.
#[test]
fn whatever_ends_a_session_ends_its_notes() {
    let h = Home::new("ends");
    let (other, ben) = h.p.sign_in("ben", PW, 0).unwrap().unwrap();
    let (third, _) = h.p.sign_in("ben", PW, 0).unwrap().unwrap();
    let [a, b, c] = [&h.ben, &other, &third].map(|t| h.note(t, 10).unwrap());
    let mut there = Ended::default();
    h.p.sign_out(&h.ben, 20).unwrap();
    h.hear(&mut there, 20);
    assert_eq!(h.check(&there, &a, 20), Err(Refused::Ended));
    assert_eq!(h.check(&there, &b, 20), Ok("ben".into()));
    h.p.change_password(&ben, &other, PW, "a whole new password", 30)
        .unwrap()
        .unwrap();
    h.hear(&mut there, 30);
    assert_eq!(h.check(&there, &c, 30), Err(Refused::Ended));
    assert_eq!(h.check(&there, &b, 30), Ok("ben".into()));
    h.p.revoke_sessions(&h.owner, "ben", 40).unwrap().unwrap();
    h.hear(&mut there, 40);
    assert_eq!(h.check(&there, &b, 40), Err(Refused::Ended));
}

/// The end of a session is written with this clock. A wrong one must not keep
/// it off the list.
#[test]
fn a_removal_counts_even_when_this_clock_was_wrong() {
    let h = Home::new("clock");
    let mut there = Ended::default();
    let text = h.note(&h.ben, 10 * DAY).unwrap_err();
    assert_eq!(text, NoNote::SignedOut, "seven days unused");
    let (ben, _) = h.p.sign_in("ben", PW, 10 * DAY).unwrap().unwrap();
    let text = h.note(&ben, 10 * DAY).unwrap();
    // The computer started with its clock back at the beginning.
    h.p.revoke_sessions(&h.owner, "ben", 5).unwrap().unwrap();
    h.hear(&mut there, 10 * DAY + 60);
    assert_eq!(h.check(&there, &text, 10 * DAY + 60), Err(Refused::Ended));
}

#[test]
fn a_new_role_asks_for_a_new_note() {
    let h = Home::new("role");
    let mut there = Ended::default();
    let text = h.note(&h.ben, 10).unwrap();
    h.p.set_role(&h.owner, "ben", Role::Guest, 20)
        .unwrap()
        .unwrap();
    h.hear(&mut there, 21);
    assert_eq!(h.check(&there, &text, 21), Err(Refused::Ended));
    // The session goes on, and the question is asked with the new role.
    let made = |may: fn(&Person) -> bool| {
        h.p.note(&h.signer, "casa", "photos", &h.ben, 22, may)
            .unwrap()
    };
    assert_eq!(made(|p| p.role >= Role::Member), Err(NoNote::NotAllowed));
    let new = made(|p| p.role == Role::Guest).unwrap();
    h.hear(&mut there, 23);
    assert_eq!(h.check(&there, &new, 23), Ok("ben".into()));
    // Long past, it is off the list.
    assert!(!h.p.store().sessions_cut(0).unwrap().is_empty());
    h.p.check(&h.ben, 2 * DAY).unwrap().unwrap();
    assert!(h.p.store().sessions_cut(DAY).unwrap().is_empty());
}

/// Thirty days at most and seven unused, with notes of twelve hours.
#[test]
fn the_sessions_own_limits_hold() {
    let h = Home::new("limits");
    // A visit every five days keeps it, to the thirtieth day and no further.
    for day in [5, 10, 15, 20, 25] {
        h.note(&h.ben, day * DAY).unwrap();
    }
    let last = 30 * DAY - HOUR;
    let text = h.note(&h.ben, last).unwrap();
    let there = Ended::default();
    assert_eq!(h.check(&there, &text, 30 * DAY - 1), Ok("ben".into()));
    assert_eq!(h.check(&there, &text, 30 * DAY), Err(Refused::Expired));
    assert_eq!(h.note(&h.ben, 30 * DAY), Err(NoNote::SignedOut));
    // Seven days without a note end it too.
    let (idle, _) = h.p.sign_in("ben", PW, 40 * DAY).unwrap().unwrap();
    h.note(&idle, 41 * DAY).unwrap();
    assert_eq!(h.note(&idle, 48 * DAY + 1), Err(NoNote::SignedOut));
}

#[test]
fn a_note_and_a_list_give_nothing_away_that_signs_in() {
    let h = Home::new("reveals");
    let text = h.note(&h.ben, 10).unwrap();
    h.p.sign_out(&h.ben, 20).unwrap();
    let list = h.p.ended(&h.signer, "casa", 20).unwrap();
    let digest: String = h.ben.digest().iter().map(|b| format!("{b:02x}")).collect();
    for sealed in [text, list] {
        let body = URL_SAFE_NO_PAD
            .decode(sealed.split_once('.').unwrap().0)
            .unwrap();
        let body = String::from_utf8(body).unwrap();
        assert!(body.contains(&session_name(&h.ben.digest())));
        assert!(!body.contains(h.ben.as_str()));
        assert!(!body.contains(&digest[..16]));
    }
}
