use super::*;
use daedalus_core::meeting::{
    address::{Address, Reach},
    room::{Ask, Refusal, Said, HEAR, JOIN, OPEN, SAY},
};
use std::sync::Arc;
use std::time::Instant;

/// The server as far as one room needs it (the real one is agent/meet).
#[derive(Default)]
struct Room {
    seats: Vec<String>,
    said: [Vec<String>; 2],
    left: bool,
}
type Shared = Arc<Mutex<Room>>;

fn serve(room: &Shared, path: &str, body: &[u8]) -> (u16, Vec<u8>) {
    let ask: Ask = serde_json::from_slice(body).unwrap();
    let until = Instant::now() + Duration::from_millis(300);
    let no = |no: No| {
        (
            no.status(),
            serde_json::to_vec(&json!(Refusal { no })).unwrap(),
        )
    };
    loop {
        let mut r = room.lock_ok();
        if matches!(path, OPEN | JOIN) {
            r.seats.push(ask.seat.clone());
        }
        let side = r.seats.iter().position(|s| *s == ask.seat).unwrap();
        let mut said = Said::default();
        match path {
            OPEN => said.room = Some("K7QF".into()),
            SAY => r.said[side].push(ask.text.clone().unwrap()),
            LEAVE => r.left = true,
            HEAR => said.text = r.said[1 - side].get(ask.n.unwrap()).cloned(),
            _ => {}
        }
        if path == HEAR && said.text.is_none() {
            if r.left {
                return no(No::Left);
            }
            drop(r);
            if Instant::now() < until {
                std::thread::sleep(Duration::from_millis(5));
                continue;
            }
        }
        return (200, serde_json::to_vec(&said).unwrap());
    }
}

struct Town {
    room: Shared,
    link: String,
    home: std::thread::JoinHandle<Result<(String, [u8; 32])>>,
    key: [u8; 32],
}
/// A home showing its code, whose person answers `whose`.
fn town(whose: Whose) -> Town {
    let room = Shared::default();
    let (to, (show, shown)) = (room.clone(), sync_channel(1));
    let id = Identity::generate();
    let key = id.public_key().to_bytes();
    let home = std::thread::spawn(move || {
        let reach = Reach {
            kind: "home/1".into(),
            address: "https://home.example.org".into(),
            relays: vec![],
            direct: vec!["home.example.org:7788".into()],
        };
        let me = Me {
            id: &id,
            name: "The House",
            system: System::Linux,
            address: Some(Address::sign(&id, 1, reach)?),
        };
        let post = move |path: &str, body: Vec<u8>| Ok(serve(&to, path, &body));
        let meeting = room::invite(post, "pass".into(), me, Code::linked, |code| {
            show.send(code.show("meet.example.org").to_string())
                .unwrap()
        })?;
        let (name, secret) = (meeting.met.card.name.clone(), *meeting.met.secret());
        meeting.answer(Answer { whose, pass: None })?;
        Ok((name, secret))
    });
    let link = shown.recv().unwrap();
    Town {
        room,
        link,
        home,
        key,
    }
}

fn read(ptr: *mut c_char) -> Value {
    // SAFETY: only receives fresh strings from the library.
    unsafe {
        let v: Value = serde_json::from_slice(CStr::from_ptr(ptr).to_bytes()).unwrap();
        daedalus_free(ptr);
        v
    }
}
fn c(text: &str) -> CString {
    CString::new(text).unwrap()
}

/// The app: it carries what it is given until there is something to show.
fn carry(room: &Shared, handle: &CString, mut last: Value) -> Value {
    while let Some(send) = last["ok"]["send"].as_object() {
        let (path, body) = (
            send["path"].as_str().unwrap(),
            send["body"].as_str().unwrap(),
        );
        let (status, body) = serve(room, path, body.as_bytes());
        let reply = json!({"status": status, "body": String::from_utf8(body).unwrap()});
        let reply = c(&reply.to_string());
        // SAFETY: valid C strings until the call returns.
        last = read(unsafe { daedalus_meet_next(handle.as_ptr(), reply.as_ptr()) });
    }
    last
}
fn scan(town: &Town) -> (CString, Value) {
    let input = json!({"link": town.link, "name": "Ana’s iPhone", "os": "ios"});
    let input = c(&input.to_string());
    // SAFETY: a valid C string until the call returns.
    let first = read(unsafe { daedalus_meet_begin(input.as_ptr()) });
    assert_eq!(first["ok"]["app"], "https://meet.example.org");
    let handle = c(first["ok"]["handle"].as_str().unwrap());
    let met = carry(&town.room, &handle, first);
    assert_eq!(met["ok"]["met"]["name"], "The House");
    (handle, met)
}
fn answer(town: &Town, handle: &CString, mine: bool) -> Value {
    // SAFETY: a valid C string until the call returns.
    let next = read(unsafe { daedalus_meet_answer(handle.as_ptr(), mine) });
    carry(&town.room, handle, next)
}

/// The app has one meeting and one join, shared by the tests' threads.
#[test]
fn the_app_meets_a_home_and_goes_on_to_join_it() {
    let _one = crate::ffi::pair::tests::SERIAL.lock_ok();
    // Both say yes: the join goes on with the ticket the two share.
    let t = town(Whose::Mine);
    let (handle, _) = scan(&t);
    let done = answer(&t, &handle, true);
    let joining = &done["ok"]["joining"];
    let (name, secret) = t.home.join().unwrap().unwrap();
    assert_eq!(name, "Ana’s iPhone");
    assert_eq!(joining["app"], "https://home.example.org");
    assert_eq!(joining["send"]["path"], daedalus_core::joining::ASK);
    let pin = daedalus_core::identity::digest(&t.key);
    let ticket = Ticket::shared("https://home.example.org", pin, secret.into()).unwrap();
    let ask: daedalus_core::joining::Ask =
        serde_json::from_str(joining["send"]["body"].as_str().unwrap()).unwrap();
    assert_eq!(ask.ticket, ticket.id());

    // A no there, and a no here.
    for (there, here, why) in [
        (Whose::Nobodys, true, "the other computer said no"),
        (Whose::Mine, false, "you said no"),
    ] {
        let t = town(there);
        let (handle, _) = scan(&t);
        assert_eq!(answer(&t, &handle, here)["ok"]["ended"], why);
        assert!(t.home.join().unwrap().is_err());
    }

    // Given up at the question: the home hears of it at once.
    let t = town(Whose::Mine);
    let (handle, _) = scan(&t);
    // SAFETY: a valid C string until each call returns.
    let last = read(unsafe { daedalus_meet_cancel(handle.as_ptr()) });
    assert_eq!(last["ok"]["send"]["path"], LEAVE);
    let body = last["ok"]["send"]["body"].as_str().unwrap();
    serve(&t.room, LEAVE, body.as_bytes());
    assert!(t.home.join().unwrap().is_err());
    // SAFETY: as above.
    assert!(read(unsafe { daedalus_meet_answer(handle.as_ptr(), true) })["error"].is_string());

    // Nothing else is a code.
    for link in ["daedalus://pair?p=x", "meet:1/x", ""] {
        let input = c(&json!({"link": link, "name": "x", "os": "ios"}).to_string());
        // SAFETY: a valid C string until the call returns.
        assert!(read(unsafe { daedalus_meet_begin(input.as_ptr()) })["error"].is_string());
    }
}
