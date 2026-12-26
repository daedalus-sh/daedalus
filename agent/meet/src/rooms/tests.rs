use super::*;
use daedalus_core::identity::Identity;
use std::collections::HashSet;

const NAME: &str = "meet.example.org";

struct Rig {
    rooms: Rooms,
    home: Identity,
    now: Instant,
}
fn rig() -> Rig {
    let home = Identity::generate();
    let homes = Arc::new(Homes::new(HashSet::from([home.public_key().to_bytes()])));
    Rig {
        rooms: Rooms::new(NAME.into(), homes, false),
        home,
        now: Instant::now(),
    }
}
fn at(n: u8) -> IpAddr {
    [192, 0, 2, n].into()
}
fn seat(n: usize) -> String {
    format!("{n:026}")
}
impl Rig {
    fn pass(&self, home: &Identity) -> Option<String> {
        let unix = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        Some(Pass::sign(home, NAME, For::Room, unix.as_secs() as i64).unwrap())
    }
    fn open(&self, n: usize, from: u8) -> Result<String, No> {
        let ask = Ask {
            seat: seat(n),
            pass: self.pass(&self.home),
            ..Ask::default()
        };
        Ok(self.rooms.open(ask, at(from), self.now)?.room.unwrap())
    }
    fn join(&self, n: usize, room: &str, from: u8) -> Result<Said, No> {
        self.rooms.join(ask(n, room), at(from), self.now)
    }
}
fn ask(n: usize, room: &str) -> Ask {
    Ask {
        seat: seat(n),
        room: Some(room.into()),
        ..Ask::default()
    }
}
fn say(n: usize, room: &str, message: usize, text: &str) -> Ask {
    Ask {
        n: Some(message),
        text: Some(text.into()),
        ..ask(n, room)
    }
}

#[test]
fn a_room_serves_two_once_for_ten_minutes() {
    let mut r = rig();
    let room = r.open(1, 1).unwrap();
    // Asked again after a lost answer: the same room.
    assert_eq!(r.open(1, 1).unwrap(), room);
    r.join(2, &room, 2).unwrap();
    r.join(2, &room, 2).unwrap();
    assert_eq!(r.join(3, &room, 3), Err(No::Taken));
    r.now += LIFE;
    assert_eq!(r.join(2, &room, 2), Err(No::NoRoom));
    assert_eq!(
        r.rooms.say(say(1, &room, 0, "x"), at(1), r.now),
        Err(No::NoRoom)
    );
    r.rooms.sweep(r.now);
    assert!(r.rooms.state().rooms.is_empty());
    r.rooms.sweep(r.now + LIFE);
    let state = r.rooms.state();
    assert!(state.counts.is_empty());
}

#[test]
fn only_a_known_homes_pass_opens_a_room() {
    let r = rig();
    let stranger = Identity::generate();
    let line = Pass::sign(&r.home, NAME, For::Line("x".into()), 1).unwrap();
    for pass in [None, r.pass(&stranger), Some(line), Some("junk".into())] {
        let ask = Ask {
            seat: seat(1),
            pass,
            ..Ask::default()
        };
        assert_eq!(r.rooms.open(ask, at(1), r.now), Err(No::NotServed));
    }
    let nobody = Rooms::new(NAME.into(), Arc::default(), false);
    let ask = Ask {
        seat: seat(1),
        pass: r.pass(&r.home),
        ..Ask::default()
    };
    assert_eq!(nobody.open(ask, at(1), r.now), Err(No::NotServed));
}

#[test]
fn a_new_home_opens_rooms_where_anyone_may_and_never_the_last_ones() {
    let mut r = rig();
    r.rooms.for_all = true;
    let others = |n: usize| {
        let ask = Ask {
            seat: seat(n),
            pass: r.pass(&Identity::generate()),
            ..Ask::default()
        };
        r.rooms
            .open(ask, [10, 0, (n / 250) as u8, (n % 250) as u8].into(), r.now)
    };
    for n in 0..OF_OTHERS {
        others(n).unwrap();
    }
    assert_eq!(others(OF_OTHERS), Err(No::Full));
    r.open(9000, 9).unwrap();
    // A pass for something else still opens nothing.
    let line = Pass::sign(&Identity::generate(), NAME, For::Line("x".into()), 1).unwrap();
    let ask = Ask {
        seat: seat(1),
        pass: Some(line),
        ..Ask::default()
    };
    assert_eq!(r.rooms.open(ask, at(1), r.now), Err(No::NotServed));
}

#[test]
fn a_home_and_an_address_have_limits() {
    let r = rig();
    for n in 0..OF_A_HOME {
        r.open(n, n as u8).unwrap();
    }
    assert_eq!(r.open(99, 99), Err(No::TooMany));
    // Walking through the names from one address, and from one IPv6 home.
    let r = rig();
    for _ in 0..TRIES {
        assert_eq!(r.join(1, "0000", 7), Err(No::NoRoom));
    }
    assert_eq!(r.join(1, "0000", 7), Err(No::TooMany));
    assert_eq!(r.join(1, "0000", 8), Err(No::NoRoom));
    // Not through the other requests either.
    let r2 = rig();
    for _ in 0..TRIES {
        let _ = r2.rooms.say(say(1, "0000", 0, "x"), at(7), r2.now);
    }
    assert_eq!(
        r2.rooms.say(say(1, "0000", 0, "x"), at(7), r2.now),
        Err(No::TooMany)
    );
    let v6 = |text: &str| counted(text.parse().unwrap());
    assert_eq!(v6("2001:db8:1:2:aaaa::1"), v6("2001:db8:1:2:bbbb::9"));
    assert_ne!(v6("2001:db8:1:2::1"), v6("2001:db8:1:3::1"));
    assert_eq!(v6("::ffff:192.0.2.7"), at(7));
    // A new ten minutes starts from nothing.
    let mut r = r;
    r.now += LIFE;
    assert_eq!(r.join(1, "0000", 7), Err(No::NoRoom));
}

#[test]
fn a_side_says_little_and_never_changes_it() {
    let r = rig();
    let room = r.open(1, 1).unwrap();
    r.join(2, &room, 2).unwrap();
    let said = |ask| r.rooms.say(ask, at(1), r.now);
    said(say(1, &room, 0, "first")).unwrap();
    said(say(1, &room, 0, "first")).unwrap();
    assert_eq!(said(say(1, &room, 0, "other")), Err(No::Unreadable));
    assert_eq!(said(say(1, &room, 2, "skipped")), Err(No::Unreadable));
    let long = "x".repeat(talk::MAX + 1);
    assert_eq!(said(say(1, &room, 1, &long)), Err(No::Unreadable));
    for n in 1..MESSAGES {
        said(say(1, &room, n, "more")).unwrap();
    }
    assert_eq!(said(say(1, &room, MESSAGES, "more")), Err(No::Unreadable));
    // Somebody who knows the room and not a seat neither speaks nor hears.
    assert_eq!(said(say(9, &room, 0, "x")), Err(No::NoRoom));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_side_hears_as_soon_as_the_other_says_and_when_it_leaves() {
    let r = Arc::new(rig());
    let room = r.open(1, 1).unwrap();
    let hear = |n: usize, message: usize, wait: u64| {
        let (r, room) = (r.clone(), room.clone());
        tokio::spawn(async move {
            let ask = Ask {
                n: Some(message),
                ..ask(n, &room)
            };
            r.rooms.hear(&ask, at(1), Duration::from_millis(wait)).await
        })
    };
    // Nobody yet: an empty answer, not an error.
    assert_eq!(hear(1, 0, 20).await.unwrap(), Ok(Said::default()));
    let waiting = hear(1, 0, 5000);
    tokio::time::sleep(Duration::from_millis(50)).await;
    r.join(2, &room, 2).unwrap();
    r.rooms
        .say(say(2, &room, 0, "hello"), at(2), r.now)
        .unwrap();
    let heard = waiting.await.unwrap().unwrap();
    assert_eq!(heard.text.as_deref(), Some("hello"));
    // Three waits on one seat: the third is refused, and an ended one frees
    // its place.
    let two = [hear(1, 1, 300), hear(1, 1, 300)];
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(hear(1, 1, 300).await.unwrap(), Err(No::TooMany));
    for one in two {
        one.await.unwrap().unwrap();
    }
    let waiting = hear(1, 1, 5000);
    tokio::time::sleep(Duration::from_millis(50)).await;
    // What was said is still heard after its speaker left.
    r.rooms.leave(&ask(2, &room), at(2), r.now).unwrap();
    assert_eq!(waiting.await.unwrap(), Err(No::Left));
    assert_eq!(
        hear(1, 0, 20).await.unwrap().unwrap().text.as_deref(),
        Some("hello")
    );
    r.rooms.leave(&ask(1, &room), at(1), r.now).unwrap();
    assert!(r.rooms.state().rooms.is_empty());
}
