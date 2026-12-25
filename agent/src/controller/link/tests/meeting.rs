//! Two agents joining by a code, whole: the newcomer as `daedalus-agent join`
//! runs it (meeting/join.rs), the home as its page does (controller/meeting.rs
//! and the registry's `welcome`), the real meeting server on loopback between
//! them, and then the newcomer's first line. `Bend` is a server that reads,
//! changes, repeats or loses what passes; one that stands in the middle has
//! to know the code (core/src/meeting/talk/tests.rs), and guessing it is
//! `a_wrong_code_ends_it`.
use super::grants::{site_with, Site, OWNER};
use super::*;
use crate::controller::meeting::{Home, Meetings, Stage as At, View};
use crate::meeting::{
    join::{Joins, Stage},
    Server,
};
use anyhow::Result;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Mutex;

/// What it does with one request's body on the way in; None loses it.
type Bend = Arc<dyn Fn(&str, serde_json::Value) -> Option<serde_json::Value> + Send + Sync>;

struct Town {
    site: Site,
    url: String,
    /// All that passed the server, both ways.
    read: Arc<Mutex<String>>,
    _program: (meet::Running, tokio::runtime::Runtime),
}

fn pass(client: TcpStream, to: &str, bend: &Bend, read: &Mutex<String>) -> Option<()> {
    let mut r = BufReader::new(client.try_clone().ok()?);
    let mut first = String::new();
    r.read_line(&mut first).ok()?;
    let path = first.split(' ').nth(1)?.to_owned();
    let mut length = 0;
    loop {
        let mut line = String::new();
        r.read_line(&mut line).ok()?;
        if line.trim().is_empty() {
            break;
        }
        if let Some(n) = line.to_lowercase().strip_prefix("content-length:") {
            length = n.trim().parse().ok()?;
        }
    }
    let mut body = vec![0; length];
    r.read_exact(&mut body).ok()?;
    let url = format!("{to}{path}");
    let sent = if length == 0 {
        ureq::get(&url).call()
    } else {
        let ask = bend(&path, serde_json::from_slice(&body).ok()?)?;
        ureq::post(&url).send_bytes(ask.to_string().as_bytes())
    };
    let (Ok(answer) | Err(ureq::Error::Status(_, answer))) = sent else {
        return None;
    };
    let status = answer.status();
    let mut said = String::new();
    answer.into_reader().read_to_string(&mut said).ok()?;
    let mut read = read.lock().unwrap();
    read.push_str(&String::from_utf8_lossy(&body));
    read.push_str(&said);
    drop(read);
    let mut w = client;
    let length = said.len();
    let head = format!("HTTP/1.1 {status} X\r\ncontent-length: {length}\r\nconnection: close");
    write!(w, "{head}\r\n\r\n{said}").ok()
}

/// A home, and its meeting server behind `bend`. None when not root (`site`).
fn town(name: &str, bend: Bend) -> Result<Option<Town>> {
    let door = TcpListener::bind("127.0.0.1:0")?;
    let url = format!("http://localhost:{}", door.local_addr()?.port());
    let inner = TcpListener::bind("127.0.0.1:0")?.local_addr()?;
    let runtime = tokio::runtime::Runtime::new()?;
    let mut key = String::new();
    let site = site_with(name, &[], |registry, home| {
        key = home.public_key_hex();
        let keys = Arc::new(Keys::fixed(home).unwrap());
        let who = scratch(&format!("{name}-who"));
        let home = Home {
            who: Arc::new(crate::controller::who::Home::open(&who, keys.clone())),
            keys,
            name: "The House".into(),
            origin: "https://home.example.org".into(),
            at: Box::new(|| vec!["home.example.org:7788".into()]),
            number: scratch(&format!("{name}-number")).join("number"),
        };
        registry.with_meetings(Meetings::new(home, Server::at(&url)))
    })?;
    let Some(site) = site else { return Ok(None) };
    let config = serde_json::json!({
        "listen": inner.to_string(), "url": url, "homes": [key], "metrics": "127.0.0.1:0",
    });
    let running = runtime.block_on(meet::start(serde_json::from_value(config)?))?;
    let read = Arc::new(Mutex::new(String::new()));
    let (to, seen) = (format!("http://{inner}"), read.clone());
    std::thread::spawn(move || {
        for client in door.incoming().flatten() {
            let (to, bend, seen) = (to.clone(), bend.clone(), seen.clone());
            std::thread::spawn(move || pass(client, &to, &bend, &seen));
        }
    });
    Ok(Some(Town {
        site,
        url,
        read,
        _program: (running, runtime),
    }))
}
fn honest() -> Bend {
    Arc::new(|_, ask| Some(ask))
}

impl Town {
    fn home(&self) -> &Arc<Meetings> {
        self.site.ctl.registry.meetings().unwrap()
    }
    /// A fresh code, whatever became of the last.
    fn code(&self) -> View {
        self.home().end();
        let view = self.home().show().unwrap();
        assert!(view.stage == At::Open && view.code.is_some() && view.link.is_some());
        view
    }
    fn join(&self, code: &str, id: &Identity) -> Arc<Joins> {
        let url = self.url.clone();
        let joins = Arc::new(Joins::with(Box::new(move |_| Server::at(&url))));
        joins.begin(code, id.clone(), "Attic".into()).unwrap();
        joins
    }
    fn there(&self, stage: At) -> View {
        wait_for(stage.name(), 10, || {
            self.home().view().is_some_and(|v| v.stage == stage)
        });
        self.home().view().unwrap()
    }
    /// The owner's yes, as the page sends it.
    fn yes(&self, view: &View) -> Result<()> {
        let yes = self.site.ctl.registry.welcome(OWNER);
        let key = view.them.as_ref().unwrap().key.0;
        self.home().answer(&view.id, &key, Some(yes))
    }
    /// What the home says to its first line: `approved`, or `pending`.
    fn line(&self, id: &Identity) -> Result<String> {
        let (_link, reply) = raw(&self.site.ctl, id)?;
        let reply: serde_json::Value = serde_json::from_str(&reply)?;
        Ok(reply["ok"]["state"].as_str().unwrap_or("refused").into())
    }
}
fn here(joins: &Joins, stage: Stage) -> crate::meeting::join::View {
    wait_for(&format!("{stage:?}"), 10, || {
        joins.view().is_some_and(|v| v.stage == stage)
    });
    joins.view().unwrap()
}

#[test]
fn two_computers_join_by_a_code_and_the_first_line_is_in() -> Result<()> {
    let Some(t) = town("join", honest())? else {
        return Ok(());
    };
    // Typed, then read from the QR code: the home shows both at once.
    for (n, linked) in [(41, false), (42, true)] {
        let id = id(n);
        assert_eq!(t.line(&id)?, "pending");
        let view = t.code();
        assert_eq!(t.home().show()?.id, view.id, "one code for the whole home");
        let code = if linked { view.link } else { view.code }.unwrap();
        let joins = t.join(&code, &id);
        // Each shows the other, and nothing is decided yet.
        let home = here(&joins, Stage::Met).home.unwrap();
        let key = crate::identity::digest(t.site.ctl.id.public_key().as_bytes());
        let key = crate::identity::format_fingerprint(&key);
        assert_eq!((home.name.as_str(), home.key), ("The House", key));
        assert_eq!(home.at, "home.example.org:7788");
        let met = t.there(At::Met);
        let them = met.them.as_ref().unwrap();
        assert!(them.name == "Attic" && them.key.0 == id.public_key().to_bytes());
        assert_eq!(t.line(&id)?, "pending");
        // Another key than the one shown is not what the owner answers.
        assert!(t.home().answer(&met.id, &[1; 32], None).is_err());

        t.yes(&met)?;
        assert!(t.yes(&met).is_err(), "answered twice");
        joins.answer(true)?;
        here(&joins, Stage::Joined);
        t.there(At::Joined);
        assert_eq!(t.line(&id)?, "approved");
        // The code is spent.
        let late = t.join(&code, &Identity::generate());
        assert!(here(&late, Stage::Ended).why.is_some());
    }
    // The server passed it all on, and learned nothing of it.
    let read = t.read.lock().unwrap().clone();
    let home = t.site.ctl.id.public_key_hex();
    let clear = ["The House", "Attic", "home.example.org"];
    assert!(read.len() > 1000 && !clear.iter().any(|w| read.contains(w)));
    assert!(!read.contains(&id(41).public_key_hex()) && !read.contains(&home[..16]));
    Ok(())
}

#[test]
fn a_no_on_either_side_lets_nobody_in() -> Result<()> {
    let Some(t) = town("no", honest())? else {
        return Ok(());
    };
    for (n, home, there) in [(43, false, true), (44, true, false)] {
        let id = id(n);
        let joins = t.join(&t.code().code.unwrap(), &id);
        here(&joins, Stage::Met);
        let met = t.there(At::Met);
        if home {
            t.yes(&met)?;
        } else {
            t.home()
                .answer(&met.id, &id.public_key().to_bytes(), None)?;
        }
        // The other one may have left already.
        let _ = joins.answer(there);
        assert!(here(&joins, Stage::Ended).why.is_some());
        assert!(t.there(At::Ended).why.is_some());
        assert_eq!(t.line(&id)?, "pending");
    }
    Ok(())
}

#[test]
fn a_wrong_code_ends_it() -> Result<()> {
    let Some(t) = town("wrong", honest())? else {
        return Ok(());
    };
    let view = t.code();
    let right = view.code.unwrap();
    // The room is right, the secret is one letter off.
    let last = if right.ends_with('7') { '8' } else { '7' };
    let wrong = format!("{}{last}", &right[..right.len() - 1]);
    let guess = t.join(&wrong, &id(45));
    here(&guess, Stage::Ended);
    // One guess, and the code is over in both its forms, for everybody.
    t.there(At::Ended);
    for code in [right, view.link.unwrap()] {
        let joins = t.join(&code, &id(46));
        here(&joins, Stage::Ended);
    }
    assert_eq!(t.line(&id(45))?, "pending");
    Ok(())
}

/// The home's seat is the one that opened a room.
fn homes(seats: &Mutex<Vec<String>>, path: &str, ask: &serde_json::Value) -> bool {
    let seat = ask["seat"].as_str().unwrap().to_owned();
    let mut seats = seats.lock().unwrap();
    if path == "/meet/v1/open" {
        seats.push(seat.clone());
    }
    seats.contains(&seat)
}

#[test]
fn a_lost_last_answer_still_joins() -> Result<()> {
    for (n, home_misses) in [(47, true), (48, false)] {
        let seats = Mutex::default();
        let lose: Bend = Arc::new(move |path, ask| {
            let home = homes(&seats, path, &ask);
            let last = path == "/meet/v1/hear" && ask["n"] == 2;
            (!(last && home == home_misses)).then_some(ask)
        });
        let Some(t) = town(&format!("lost{n}"), lose)? else {
            return Ok(());
        };
        let id = id(n);
        let joins = t.join(&t.code().code.unwrap(), &id);
        here(&joins, Stage::Met);
        t.yes(&t.there(At::Met))?;
        joins.answer(true)?;
        here(&joins, Stage::Joined);
        // The home let it in, or does at its first line: that key, once.
        t.there(if home_misses {
            At::Expected
        } else {
            At::Joined
        });
        assert_eq!(t.line(&Identity::generate())?, "pending");
        assert_eq!(t.line(&id)?, "approved");
    }
    Ok(())
}

#[test]
fn a_server_that_changes_or_repeats_lets_nobody_in() -> Result<()> {
    // The five messages before the answers: whose, and which.
    let cases = [(true, 0), (false, 0), (true, 1), (false, 1)];
    for (case, (homes_own, which)) in cases.into_iter().enumerate() {
        for repeat in [false, true] {
            if repeat && which == 0 {
                continue;
            }
            let (seats, first) = (Mutex::default(), Mutex::new(None));
            let bend: Bend = Arc::new(move |path, mut ask| {
                let home = homes(&seats, path, &ask);
                if path == "/meet/v1/say" && home == homes_own {
                    if ask["n"] == 0 {
                        *first.lock().unwrap() = ask["text"].as_str().map(str::to_owned);
                    }
                    if ask["n"] == which {
                        let text = ask["text"].as_str().unwrap();
                        ask["text"] = if repeat {
                            first.lock().unwrap().clone().into()
                        } else {
                            // Its last letters are a proof or a seal.
                            let at = text.len() - 8;
                            let other = if &text[at..=at] == "A" { "B" } else { "A" };
                            format!("{}{other}{}", &text[..at], &text[at + 1..]).into()
                        };
                    }
                }
                Some(ask)
            });
            let Some(t) = town(&format!("bent{case}{repeat}"), bend)? else {
                return Ok(());
            };
            let id = Identity::generate();
            let joins = t.join(&t.code().code.unwrap(), &id);
            // One side stops; the other, if it got further, never hears a yes.
            wait_for("somebody to stop", 10, || {
                let there = t.home().view().map(|v| v.stage);
                joins.view().unwrap().stage == Stage::Ended || there == Some(At::Ended)
            });
            assert!(t.home().view().unwrap().them.is_none(), "case {case}");
            assert_eq!(t.line(&id)?, "pending");
        }
    }
    Ok(())
}
