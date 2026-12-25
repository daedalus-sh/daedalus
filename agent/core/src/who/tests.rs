use super::*;

const NOW: u64 = 1_800_000_000;

fn key(n: u8) -> Identity {
    Identity::from_seed([n; 32])
}
fn public(id: &Identity) -> [u8; 32] {
    id.public_key().to_bytes()
}
fn members(of: &[u8]) -> Vec<Member> {
    of.iter()
        .map(|n| Member {
            key: Bytes32(public(&key(*n))),
            kind: Kind::Computer,
        })
        .collect()
}
/// Home 1 with computers 11 and 12, and its recovery key 100 named.
fn home() -> Who {
    let who = Who::begin(&key(1), members(&[11, 12]), NOW).unwrap();
    named(&who, 1, 100, NOW)
}
/// The holder names a recovery key.
fn named(who: &Who, holder: u8, recovery: u8, now: u64) -> Who {
    let recovery = Some(public(&key(recovery)));
    who.with_word(By::Holder, &key(holder), &key(holder), recovery, now)
        .unwrap()
}
/// The recovery key names a holder and the recovery key after it.
fn recovered(who: &Who, with: u8, holder: u8, next: u8, now: u64) -> Who {
    let next = Some(public(&key(next)));
    who.with_word(By::Recovery, &key(with), &key(holder), next, now)
        .unwrap()
}

#[test]
fn it_reads_back_and_says_who_belongs() {
    let who = home();
    let read = Who::read(&who.text()).unwrap();
    assert_eq!(read, who);
    assert_eq!(read.mark(), who.mark());
    assert_eq!(who.holder(), public(&key(1)));
    assert_eq!(who.recovery(), Some(public(&key(100))));
    assert!(who.has(&public(&key(11))) && who.has(&public(&key(12))));
    assert!(!who.has(&public(&key(13))));
    assert!(who.number() > NOW);
}

#[test]
fn a_newer_list_is_taken_and_an_older_or_the_same_one_is_not() {
    let old = home();
    // Whatever the clock says, the number rises.
    for now in [NOW + 60, NOW, 0] {
        let new = old.with_members(&key(1), members(&[12]), now).unwrap();
        assert!(new.beats(&old));
        assert!(!old.beats(&new), "an older list replayed");
        assert!(!new.beats(&new.clone()), "the same one replayed");
    }
    assert!(old.with_members(&key(2), members(&[12]), NOW).is_err());
}

/// A list of before a word is not one of after it, however high its number.
#[test]
fn a_list_stands_only_under_the_words_it_was_signed_under() {
    let before = Who::begin(&key(1), members(&[11, 12]), NOW + 1000).unwrap();
    let after = named(&before, 1, 100, NOW);
    let mut whole = after.whole.clone();
    whole.list = before.whole.list.clone();
    assert!(Who::read(&serde_json::to_string(&whole).unwrap()).is_err());
    assert!(after.beats(&before) && !before.beats(&after));
}

#[test]
fn nothing_altered_or_cut_is_read() {
    let who = recovered(&home(), 100, 2, 101, NOW + 5);
    let text = who.text();
    for at in 0..text.len() {
        assert!(Who::read(&text[..at]).is_err(), "cut at {at}");
        {
            let bit = [1, 4, 0x20][at % 3];
            let mut altered = text.clone().into_bytes();
            altered[at] ^= bit;
            if let Ok(altered) = String::from_utf8(altered) {
                assert!(Who::read(&altered).is_err(), "changed at {at}");
            }
        }
    }
    let raw: serde_json::Value = serde_json::from_str(&text).unwrap();
    let with = |f: &dyn Fn(&mut serde_json::Value)| {
        let mut other = raw.clone();
        f(&mut other);
        Who::read(&other.to_string())
    };
    assert!(with(&|_| {}).is_ok());
    assert!(with(&|w| w["more"] = 1.into()).is_err());
    // A word taken out, doubled, or in another place.
    let words = |f: &dyn Fn(&mut Vec<serde_json::Value>)| {
        with(&|w| f(w["words"].as_array_mut().unwrap())).is_err()
    };
    assert!(words(&|w| drop(w.pop())));
    assert!(words(&|w| drop(w.remove(0))));
    assert!(words(&|w| w.push(w[1].clone())));
    assert!(words(&|w| w.swap(0, 1)));
    assert!(with(&|w| w["origin"] = other_origin()).is_err());
    assert!(Who::read(&format!("{text} {{}}")).is_err());
    assert!(Who::read("").is_err() && Who::read("null").is_err());
}
fn other_origin() -> serde_json::Value {
    serde_json::to_value(Bytes32(public(&key(9)))).unwrap()
}

#[test]
fn nothing_too_large_is_read_or_made() {
    let who = home();
    let mut whole = who.whole.clone();
    whole.words = vec![whole.words[0].clone(); MAX_WORDS + 1];
    let read = Who::read(&serde_json::to_string(&whole).unwrap());
    assert!(format!("{:?}", read.unwrap_err()).contains("too many words"));
    assert!(Who::read(&" ".repeat(MAX + 1)).is_err());
    let many = |n: u32| -> Vec<Member> {
        let one = |n: u32| {
            let mut key = [0; 32];
            key[..4].copy_from_slice(&n.to_be_bytes());
            Member {
                key: Bytes32(key),
                kind: Kind::Computer,
            }
        };
        (0..n).map(one).collect()
    };
    let full = who.with_members(&key(1), many(MAX_MEMBERS as u32), NOW);
    let full = full.unwrap();
    assert_eq!(Who::read(&full.text()).unwrap(), full);
    assert!(who
        .with_members(&key(1), many(MAX_MEMBERS as u32 + 1), NOW)
        .is_err());
    // The holder's words end; the recovery key's still fit, up to the whole.
    let mut long = full;
    for _ in 1..MAX_HOLDERS_WORDS {
        long = named(&long, 1, 100, NOW);
    }
    let one_more = long.with_word(By::Holder, &key(1), &key(1), None, NOW);
    assert!(one_more.is_err());
    for _ in MAX_HOLDERS_WORDS..MAX_WORDS {
        long = recovered(&long, 100, 1, 100, NOW);
    }
    assert!(long.text().len() <= MAX, "{}", long.text().len());
    assert_eq!(Who::read(&long.text()).unwrap(), long);
}

#[test]
fn a_word_or_a_list_signed_by_another_key_is_no_word() {
    let who = home();
    let head = who.head().clone();
    let word = |by, holder: u8| Word {
        v: VERSION,
        number: head.number + 1,
        by,
        holder: Bytes32(public(&key(holder))),
        recovery: None,
    };
    let after = |w: &Word, signer: u8, mark: &[u8; 32]| {
        head.after(&signed::sign(&key(signer), WORD, mark, w).unwrap())
    };
    assert!(after(&word(By::Holder, 2), 1, &head.mark).is_ok());
    assert!(after(&word(By::Recovery, 2), 100, &head.mark).is_ok());
    // A wrong recovery key, and the holder passing for it.
    assert!(after(&word(By::Recovery, 2), 101, &head.mark).is_err());
    assert!(after(&word(By::Recovery, 2), 1, &head.mark).is_err());
    assert!(after(&word(By::Holder, 2), 100, &head.mark).is_err());
    // For another place in the chain, and so for another home.
    assert!(after(&word(By::Holder, 2), 1, &[0; 32]).is_err());
    let mut old = word(By::Holder, 2);
    old.number = head.number;
    assert!(after(&old, 1, &head.mark).is_err());
    let mut next = word(By::Holder, 2);
    next.v = 2;
    assert!(after(&next, 1, &head.mark).is_err());
    // No recovery key named: nobody has one.
    let first = Who::begin(&key(1), vec![], NOW).unwrap();
    let none = first.with_word(By::Recovery, &key(100), &key(2), None, NOW);
    assert!(none.is_err());
}

/// The computer that held the settings is stolen: the recovery key names
/// another. What the old one signs later loses, on every computer.
#[test]
fn the_recovery_key_wins_over_whoever_holds_the_settings() {
    let before = home();
    let real = recovered(&before, 100, 2, 101, NOW + 100);
    // The thief signs lists, a recovery key of its own, and with that one a
    // whole chain, all with higher numbers.
    let lists = before
        .with_members(&key(1), members(&[66]), NOW + 9000)
        .unwrap();
    let theirs = named(&before, 1, 200, NOW + 9000);
    let long = recovered(&theirs, 200, 66, 201, NOW + 9001);
    for stolen in [&lists, &theirs, &long] {
        assert!(!stolen.beats(&real));
        assert!(real.beats(stolen), "a computer that believed the thief");
    }
    let lists = lists.with_members(&key(1), vec![], NOW + 9002);
    assert!(real.beats(&lists.unwrap()));
    assert_eq!(real.holder(), public(&key(2)));
    // The new holder goes on; the old one cannot.
    let on = real.with_members(&key(2), members(&[12]), NOW + 101);
    assert!(on.unwrap().beats(&real));
    assert!(real.with_members(&key(1), vec![], NOW).is_err());
}

/// Two computers that both think they hold the settings.
#[test]
fn of_two_holders_every_computer_ends_with_the_same_one() {
    let before = home();
    // Named by the recovery key, twice: the same one wins whoever is first.
    let one = recovered(&before, 100, 2, 101, NOW + 10);
    let two = recovered(&before, 100, 3, 102, NOW + 20);
    assert!(two.beats(&one) && !one.beats(&two));
    let same = recovered(&before, 100, 3, 102, NOW + 10);
    assert_ne!(one.beats(&same), same.beats(&one));
    // Two of a holder's own words: neither replaces the other, until the
    // recovery key speaks.
    let (left, right) = (
        named(&before, 1, 110, NOW + 1),
        named(&before, 1, 111, NOW + 2),
    );
    assert!(!left.beats(&right) && !right.beats(&left));
    assert!(one.beats(&left) && one.beats(&right));
}

#[test]
fn another_homes_words_never_replace_ours() {
    let ours = home();
    let other = Who::begin(&key(2), members(&[11]), NOW + 1_000_000).unwrap();
    assert!(!named(&other, 2, 100, NOW).beats(&ours));
    assert!(!other.beats(&ours));
}

#[test]
fn a_computer_that_trusts_an_earlier_key_follows_the_words() {
    let moved = home().with_word(By::Holder, &key(1), &key(2), None, NOW);
    let moved = moved.unwrap();
    assert!(moved.beats(&home()));
    for (n, follows) in [(1, true), (2, true), (3, false), (100, false)] {
        assert_eq!(moved.follows(&digest(&public(&key(n)))), follows, "{n}");
    }
}

/// A stranger (3) begins a chain, names the trusted key (1) as its second
/// holder with a recovery key of its own (4), and lets that name a thief (5).
#[test]
fn a_chain_that_only_names_the_trusted_key_is_not_believed() {
    let trusts = digest(&public(&key(1)));
    let listed = |k: &[u8; 32]| *k == public(&key(1));
    let mut who = Who::begin(&key(3), vec![], NOW).unwrap();
    for (by, signer, holder) in [(By::Holder, 3, 1), (By::Recovery, 4, 5)] {
        let head = who.head();
        let word = Word {
            v: VERSION,
            number: head.number + 1,
            by,
            holder: Bytes32(public(&key(holder))),
            recovery: Some(Bytes32(public(&key(4)))),
        };
        let word = signed::sign(&key(signer), WORD, &head.mark, &word).unwrap();
        who.heads.push(who.head().after(&word).unwrap());
        who.whole.words.push(word);
        // Not a word of the trusted key either way.
        assert!(Words::read(who.words().unwrap().as_bytes(), listed).is_err());
    }
    who.sign_list(&key(5), members(&[5]), NOW).unwrap();
    let who = Who::read(&who.text()).unwrap();
    assert!(!who.follows(&trusts), "the thief's list would be taken");

    // The same way in with the trusted key's own signature is a home's.
    let moved = home().with_word(By::Holder, &key(1), &key(2), None, NOW);
    let words = Words::read(moved.unwrap().words().unwrap().as_bytes(), listed).unwrap();
    assert_eq!(words.known(), public(&key(1)));
    assert_eq!(words.holder(), public(&key(2)));
    assert!(home().words().is_some());
}
