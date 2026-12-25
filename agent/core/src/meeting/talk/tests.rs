//! The talk with a server that does what it likes: reads, changes, repeats,
//! holds back, stands in the middle and guesses.

use super::*;
use crate::meeting::address::Reach;
use std::time::Instant;

struct Computer {
    id: Identity,
    name: &'static str,
}
impl Computer {
    fn new(name: &'static str) -> Self {
        let id = Identity::generate();
        Self { id, name }
    }
    fn key(&self) -> [u8; 32] {
        self.id.public_key().to_bytes()
    }
    fn me(&self) -> Me<'_> {
        let reach = Reach {
            kind: "iroh/1".into(),
            address: format!("address of {}", self.name),
            relays: vec![],
            direct: vec![],
        };
        Me {
            id: &self.id,
            name: self.name,
            system: System::Macos,
            address: Some(Address::sign(&self.id, 1, reach).unwrap()),
        }
    }
}

fn mine() -> Answer {
    Answer {
        whose: Whose::Mine,
        pass: None,
    }
}

/// A whole talk. `server` gets each message with its number, 0 to 5, and
/// gives what arrives.
fn talk(
    a: &Computer,
    b: &Computer,
    typed: (&Code, Code),
    answers: (Answer, Answer),
    mut server: impl FnMut(usize, String) -> String,
) -> (Result<Joined>, Result<Joined>) {
    let run = || -> Result<_> {
        let (m, inviting) = invite(typed.0)?;
        let (m, joining) = join_by(typed.1, &server(0, m))?;
        let (m, shows) = inviting.hear(&server(1, m), a.me())?;
        let (m, met_a) = joining.hear(&server(2, m), b.me())?;
        let met_b = shows.hear(&server(3, m), &a.id)?;
        assert_eq!(met_a.secret(), met_b.secret());
        let (from_a, a_waits) = met_b.answer(answers.0)?;
        let (from_b, b_waits) = met_a.answer(answers.1)?;
        Ok((
            a_waits.hear(&server(4, from_b)),
            b_waits.hear(&server(5, from_a)),
        ))
    };
    run().unwrap_or_else(|e| (Err(anyhow::anyhow!("{e:#}")), Err(e)))
}

fn code() -> (Code, Code) {
    let one = Code::typed("K7QF").unwrap();
    let two = Code::read(&one.show("")).unwrap();
    (one, two)
}

#[test]
fn two_computers_meet_and_the_server_learns_nothing() {
    let (a, b) = (Computer::new("Studio Mac"), Computer::new("Ana's MacBook"));
    let typed = code();
    let linked = Code::linked("K7QF").unwrap();
    let read = Code::read_link(&linked.show("meet.example.org")).unwrap().1;
    for (shown, typed) in [typed, (linked, read)] {
        let mut heard = String::new();
        let mut from_a = mine();
        from_a.pass = Some("a pass".into());
        let secret = String::from_utf8(shown.secret()[5..].to_vec()).unwrap();
        let (at_a, at_b) = talk(&a, &b, (&shown, typed), (from_a, mine()), |_, m| {
            heard += &m;
            m
        });
        let (at_a, at_b) = (at_a.unwrap(), at_b.unwrap());
        assert_eq!((at_a.card.key.0, at_b.card.key.0), (b.key(), a.key()));
        assert_eq!(at_a.card.name, "Ana's MacBook");
        assert_eq!(at_b.address.unwrap().reach.address, "address of Studio Mac");
        assert_eq!((at_a.pass, at_b.pass.as_deref()), (None, Some("a pass")));
        for said in [
            secret,
            "Studio".into(),
            "MacBook".into(),
            "address".into(),
            URL_SAFE_NO_PAD.encode(a.key()),
            URL_SAFE_NO_PAD.encode(b.key()),
        ] {
            assert!(!heard.contains(&said), "the server read {said}");
        }
    }
}

#[test]
fn whatever_the_server_changes_somebody_stops() {
    let (a, b) = (Computer::new("one"), Computer::new("two"));
    for message in 0..6 {
        let mut length = usize::MAX;
        let mut at = 0;
        while at < length {
            let (shown, typed) = code();
            let (at_a, at_b) = talk(&a, &b, (&shown, typed), (mine(), mine()), |n, m| {
                if n != message {
                    return m;
                }
                length = m.len();
                let mut bytes = m.into_bytes();
                bytes[at] = if bytes[at] == b'A' { b'B' } else { b'A' };
                String::from_utf8(bytes).unwrap()
            });
            // A changed answer stops its reader; the other has its own, and
            // finds nobody on the line.
            let stopped = match message {
                4 => at_a.is_err(),
                5 => at_b.is_err(),
                _ => at_a.is_err() && at_b.is_err(),
            };
            assert!(stopped, "message {message}, byte {at}");
            // Every byte of the small ones, some of the long ones.
            at += 1 + length / 60;
        }
    }
}

#[test]
fn nothing_said_twice_is_believed() {
    let (a, b) = (Computer::new("one"), Computer::new("two"));
    let same = code();
    let mut first = vec![];
    let done = talk(&a, &b, (&same.0, same.1), (mine(), mine()), |_, m| {
        first.push(m.clone());
        m
    });
    assert!(done.0.is_ok() && done.1.is_ok());
    // An earlier talk's messages, even by the same code; and in place of any
    // message another of the same talk, back to who said it too.
    for old in 0..6 {
        for place in 0..6 {
            let again = Code::read(&same.0.show("")).unwrap();
            let (at_a, at_b) = talk(&a, &b, (&same.0, again), (mine(), mine()), |n, m| {
                if n == place {
                    first[old].clone()
                } else {
                    m
                }
            });
            assert!(at_a.is_err() || at_b.is_err(), "old {old} as {place}");
            let (shown, typed) = code();
            let mut said: Vec<String> = vec![];
            let (at_a, at_b) = talk(&a, &b, (&shown, typed), (mine(), mine()), |n, m| {
                said.push(m.clone());
                if n == place && old < n {
                    said[old].clone()
                } else {
                    m
                }
            });
            if old < place {
                assert!(at_a.is_err() || at_b.is_err(), "{old} as {place}");
            }
        }
    }
}

#[test]
fn a_talk_held_back_past_ten_minutes_ends() {
    let (a, b) = (Computer::new("one"), Computer::new("two"));
    let late = Life {
        start: Instant::now(),
        wall: std::time::SystemTime::now() - crate::meeting::LIFE,
    };
    // A computer that slept: only the wall clock moved.
    assert!(late.left().is_zero() && late.check().is_err());
    let (shown, typed) = code();
    let (hello, mut inviting) = invite(&shown).unwrap();
    let (reply, mut joining) = join_by(typed, &hello).unwrap();
    inviting.life = late;
    assert!(inviting.hear(&reply, a.me()).is_err());
    joining.life = late;
    assert!(joining.hear("{}", b.me()).is_err());
}

/// The server plays the joiner to one and the inviter to the other, with a
/// code of its own.
fn in_the_middle(guess: impl Fn() -> Code, real: &(Code, Code)) -> (Result<()>, Result<()>) {
    let (a, b, evil) = (
        Computer::new("one"),
        Computer::new("two"),
        Computer::new("evil"),
    );
    let (hello, inviting) = invite(&real.0).unwrap();
    let to_a = (|| {
        let (reply, joining) = join_by(guess(), &hello)?;
        let (shown, shows) = inviting.hear(&reply, a.me())?;
        let (card, _) = joining.hear(&shown, evil.me())?;
        assert_eq!(shows.hear(&card, &a.id)?.card.name, "evil");
        Ok(())
    })();
    let typed = Code::read(&real.0.show("")).unwrap();
    let to_b = (|| {
        let (hello, inviting) = invite(&guess())?;
        let (reply, joining) = join_by(typed, &hello)?;
        // The joiner has said one thing and waits. What it said tells the
        // server whether this guess was right, and nothing on any other.
        let (shown, _) = inviting.hear(&reply, evil.me())?;
        joining.hear(&shown, b.me())?;
        Ok(())
    })();
    (to_a, to_b)
}

#[test]
fn in_the_middle_the_code_is_all_that_counts() {
    let real = code();
    let (to_a, to_b) = in_the_middle(|| Code::typed("K7QF").unwrap(), &real);
    assert!(to_a.is_err() && to_b.is_err());
    // The same attack with the code itself works, so the test above fails for
    // the right reason: whoever sees the code in time is let to the question.
    let (to_a, to_b) = in_the_middle(|| Code::read(&real.0.show("")).unwrap(), &real);
    to_a.unwrap();
    to_b.unwrap();
    // A link's secret typed as a code, and another room's code, are wrong.
    let elsewhere = || {
        let text = real.0.show("");
        Code::read(&format!("K7QG{}", &text[4..])).unwrap()
    };
    let (to_a, to_b) = in_the_middle(elsewhere, &real);
    assert!(to_a.is_err() && to_b.is_err());
}

#[test]
fn a_wrong_guess_hears_nothing_and_every_guess_needs_a_new_code() {
    let a = Computer::new("one");
    let (shown, _) = code();
    let (hello, inviting) = invite(&shown).unwrap();
    let (reply, _) = join_by(Code::typed("K7QF").unwrap(), &hello).unwrap();
    // `inviting` is spent by this call: the compiler refuses a second one.
    let said = inviting.hear(&reply, a.me()).err().unwrap();
    assert_eq!(
        said.to_string(),
        "the other computer does not know the code"
    );
    // The same code shown again is another talk: the reply to the first says
    // nothing in it.
    let (_, inviting) = invite(&shown).unwrap();
    assert!(inviting.hear(&reply, a.me()).is_err());
}

#[test]
fn a_card_is_its_computers_own() {
    let (a, b, evil) = (
        Computer::new("one"),
        Computer::new("two"),
        Computer::new("evil"),
    );
    let me = |of, name, address| Me {
        id: of,
        name,
        system: System::Linux,
        address,
    };
    // With the code, but showing somebody else's key or address.
    let cards = |wrong: &dyn Fn(&Keys) -> Result<String>| {
        let (shown, typed) = code();
        let (hello, inviting) = invite(&shown).unwrap();
        let (reply, joining) = join_by(typed, &hello).unwrap();
        let (_, shows) = inviting.hear(&reply, a.me()).unwrap();
        let card = wrong(&joining.keys).unwrap();
        shows
            .hear(&serde_json::to_string(&ShownBack { card }).unwrap(), &a.id)
            .err()
            .map(|e| e.to_string())
    };
    assert!(cards(&|k| {
        let card = Card {
            name: "two".into(),
            key: Bytes32(b.key()),
            system: System::Linux,
            address: None,
        };
        let text = signed::sign(&evil.id, b"meet/1 card", &k.bound(JOINER), &card)?;
        k.seal(JOINER, b"card", &text)
    })
    .is_some());
    // Its own card, another's address note.
    assert!(cards(&|k| k.seal_card(JOINER, me(&evil.id, "evil", b.me().address))).is_some());
    // Signed for the other part of the talk.
    assert!(cards(&|k| {
        let card = Card {
            name: "evil".into(),
            key: Bytes32(evil.key()),
            system: System::Linux,
            address: None,
        };
        let text = signed::sign(&evil.id, b"meet/1 card", &k.bound(INVITER), &card)?;
        k.seal(JOINER, b"card", &text)
    })
    .is_some());
    assert_eq!(
        cards(&|k| k.seal_card(JOINER, me(&a.id, "myself", None))).as_deref(),
        Some("this is the same computer")
    );
    assert_eq!(
        cards(&|k| k.seal_card(JOINER, me(&evil.id, "evil", None))),
        None
    );
}

#[test]
fn both_people_must_say_the_same() {
    let (a, b) = (Computer::new("one"), Computer::new("two"));
    use Whose::*;
    for (one, two, joins) in [
        (Mine, Mine, true),
        (SomebodyElses, SomebodyElses, true),
        (Mine, SomebodyElses, false),
        (Mine, Nobodys, false),
        (Nobodys, Mine, false),
        (Nobodys, Nobodys, false),
    ] {
        let say = |whose| Answer { whose, pass: None };
        let (shown, typed) = code();
        let (at_a, at_b) = talk(&a, &b, (&shown, typed), (say(one), say(two)), |_, m| m);
        assert_eq!(
            (at_a.is_ok(), at_b.is_ok()),
            (joins, joins),
            "{one:?} {two:?}"
        );
    }
}

#[test]
fn a_newer_first_message_asks_for_an_update() {
    let e = join_by(code().1, r#"{"v":2,"more":"things"}"#)
        .err()
        .unwrap();
    assert_eq!(e.to_string(), "one of the two computers needs an update");
}
