//! A request of the home to a computer's models on its line (card 11.8), the
//! computer's owner and its agent being on the other side.

use super::*;
use crate::controller::line::Held;
use crate::controller::models::by_line;
use crate::link::wire::{ProviderPolicy, ProvidersPolicy};
use crate::node::models::LEMONADE;

/// Where the test's stand-in model server is.
pub fn at() -> ProvidersPolicy {
    let port = std::env::var(format!("{ROLE}_MODELS")).ok();
    let port = port.map(|p| ProviderPolicy {
        port: p.parse().ok(),
        ..Default::default()
    });
    ProvidersPolicy { lemonade: port }
}

/// In the home's process: asks for three pieces of an answer, each of which
/// the server gives when the test lets it.
pub fn ask(held: Option<Held>, what: &str) {
    let Some(talk) = held.and_then(|h| h.open(what, Duration::from_secs(2)).ok()) else {
        return say("model", "no line");
    };
    std::thread::spawn(move || {
        let mut to = match by_line(talk, LEMONADE) {
            None => return say("model", "does not know"),
            Some(Err(not)) => return say("model", &format!("{not:?}")),
            Some(Ok(to)) => to,
        };
        to.write_all(b"question\n").unwrap();
        for line in BufReader::new(to).lines() {
            match line {
                Ok(line) => say("model", &line),
                Err(_) => return say("model", "cut"),
            }
        }
        say("model", "over");
    });
}

#[test]
fn the_home_asks_a_computers_models_and_its_owner_has_the_last_word() {
    let world = World::new("models");
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = server.local_addr().unwrap().port().to_string();
    let mut home = world.home_with(&[("MODELS", &port)]);
    let a = one();
    home.tell(&format!("known {}", a.public_key_hex()));
    let mut with = world.node("with", &a, &world.at());
    with.wait("way", "direct", 30);
    let ask = |home: &mut Side, what: &str| {
        home.tell(&format!("model {} {what}", a.public_key_hex()));
    };
    let asked = || {
        let (one, _) = server.accept().unwrap();
        let mut one = BufReader::new(one);
        let mut question = String::new();
        one.read_line(&mut question).unwrap();
        assert_eq!(question, "question\n");
        one.into_inner()
    };

    // Piece by piece, and to its end.
    ask(&mut home, talk::MODEL);
    let mut one = asked();
    for part in ["first", "second"] {
        writeln!(one, "{part}").unwrap();
        home.wait("model", part, 10);
    }
    drop(one);
    home.wait("model", "over", 10);

    // The owner says no while it answers: it stops, there and here.
    ask(&mut home, talk::MODEL);
    let mut one = asked();
    writeln!(one, "third").unwrap();
    home.wait("model", "third", 10);
    with.tell("allow files");
    one.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let end = one.read(&mut [0]);
    let slow = end.is_err_and(|e| e.kind() == std::io::ErrorKind::WouldBlock);
    assert!(!slow, "it still answers");
    until("it ends", 10, || !home.is("model", "third"));
    // And from then on it is not asked at all.
    ask(&mut home, talk::MODEL);
    home.wait("model", "Refused", 10);
    server.set_nonblocking(true).unwrap();
    assert!(server.accept().is_err());
    server.set_nonblocking(false).unwrap();

    // Allowed again, and an agent that does not know what is asked: the home
    // is told nothing and takes the way of before.
    with.tell("allow providers");
    ask(&mut home, "a talk of later");
    home.wait("model", "does not know", 10);
    ask(&mut home, talk::MODEL);
    drop(asked());
    home.wait("model", "over", 10);

    // No model server there.
    drop(server);
    ask(&mut home, talk::MODEL);
    home.wait("model", "Silent", 10);
}
