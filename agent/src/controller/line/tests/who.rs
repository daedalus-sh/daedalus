//! Who belongs (crate::who), between processes: what each one holds is read
//! from its own files, and a cut is a killed process.

use super::*;
use crate::controller::who::{Home, Named};
use crate::who::{Member, Who};
use daedalus_core::meeting::signed::Bytes32;

fn held(dir: &Path) -> Option<Who> {
    crate::who::load(dir).ok().flatten()
}
fn short(key: &[u8; 32]) -> String {
    hex::encode(&key[..4])
}
fn tag(id: &Identity) -> String {
    short(id.public_key().as_bytes())
}

// ---- in the processes -----------------------------------------------------

pub(super) fn say_node(dir: &Path) {
    let Some(who) = held(dir) else {
        return say("who", "none");
    };
    say("who", &hex::encode(who.mark()));
    say("number", &who.number().to_string());
    say("holder", &short(&who.holder()));
}

pub(super) fn say_home(home: &Home) {
    let view = home.view();
    say("who", &home.mark().map(hex::encode).unwrap_or_default());
    say("overruled", if view.overruled { "yes" } else { "no" });
    say("without", &view.without.len().to_string());
    let waits = view.removed.iter().map(|r| {
        assert!(r.at > 0);
        r.by.iter().map(short).collect::<Vec<_>>().join("+")
    });
    say("waits", &waits.collect::<Vec<_>>().join(","));
}

/// What a test tells a home.
pub(super) fn told(what: &str, with: &str, keys: &Arc<Keys>, registry: &Arc<Registry>) {
    let who = registry.who().unwrap();
    let person = |with: &str| {
        let seed = hex::decode(with).unwrap().try_into().unwrap();
        let key = Identity::from_seed(seed);
        let next = Named {
            key: Bytes32(key.public_key().to_bytes()),
            person: 1,
            name: "ana".into(),
            digest: Bytes32([0; 32]),
        };
        (key, Some(next))
    };
    let done = match what {
        "rotate" => keys
            .start(Duration::from_secs(3600), |_, new| who.new_key(new, None))
            .map(|_| ()),
        "retire" => {
            assert!(keys.retire_now());
            Ok(())
        }
        "recovery" => who
            .name_recovery(None, person(with).1)
            .map_err(|e| e.to_string()),
        // The person types the recovery key here: this one holds the settings.
        "recover" => {
            let (key, next) = person(with);
            who.name_recovery(Some(&key), next)
                .map_err(|e| e.to_string())
        }
        other => panic!("{other}"),
    };
    // Its list as it is from here on, before the word that it is done: who waits
    // for that word compares no list from before.
    say_home(who);
    say(what, done.as_ref().map_or_else(|e| e.as_str(), |()| "done"));
}

// ---- the tests ------------------------------------------------------------

fn seed(id: &Identity) -> String {
    hex::encode(*id.seed())
}
fn list(of: &[&Identity]) -> String {
    let keys: Vec<_> = of.iter().map(|id| id.public_key_hex()).collect();
    format!("known {}", keys.join(" "))
}
fn same(home: &Side, node: &Side, secs: u64) -> Duration {
    let started = Instant::now();
    loop {
        let ours = home.all("who").last().cloned().unwrap_or_default();
        if node.is("who", &ours) {
            return started.elapsed();
        }
        assert!(
            started.elapsed() < Duration::from_secs(secs),
            "not the same list after {secs} s: {:?} {:?}",
            node.all("who"),
            node.all("error")
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}
/// What one computer held never became older.
fn only_newer(node: &Side) {
    let numbers = node.all("number");
    let numbers: Vec<u64> = numbers.iter().map(|n| n.parse().unwrap()).collect();
    assert!(numbers.windows(2).all(|w| w[0] <= w[1]), "{numbers:?}");
}

#[test]
fn a_removal_reaches_the_others_at_once_and_waits_for_the_one_that_is_off() {
    let world = World::new("who-removed");
    let (a, b, c) = (one(), one(), one());
    let mut home = world.home();
    home.tell(&list(&[&a, &b, &c]));
    let [with_a, with_b, with_c] =
        [("a", &a), ("b", &b), ("c", &c)].map(|(dir, id)| world.node(dir, id, &world.at()));
    for node in [&with_a, &with_b, &with_c] {
        node.wait("way", "direct", 30);
        same(&home, node, 5);
    }
    home.wait("without", "0", 5);
    home.wait("waits", "", 1);
    // Or a 2 from before all three were there is taken for the end of `b`'s.
    home.wait("lines", "3", 5);

    // `b` is off when `c` is removed.
    with_b.kill();
    home.wait("lines", "2", 14);
    home.tell(&list(&[&a, &b]));
    let off = home.wait("lines", "1", 5);
    assert!(off < Duration::from_secs(1), "on its line for {off:?}");
    let heard = same(&home, &with_a, 5);
    assert!(heard < Duration::from_secs(1), "heard after {heard:?}");
    println!("a removed computer is off its line after {off:?}, the other heard {heard:?} later");
    home.wait("waits", &tag(&b), 2);
    assert!(!held(&world.dir.join("a"))
        .unwrap()
        .has(c.public_key().as_bytes()));
    assert!(held(&world.dir.join("b"))
        .unwrap()
        .has(c.public_key().as_bytes()));
    // The page still says so when the home was off itself.
    home.kill();
    let home = world.home();
    home.wait("waits", &tag(&b), 5);
    // And until it has heard.
    let with_b = world.node("b", &b, &world.at());
    same(&home, &with_b, 30);
    home.wait("waits", "", 2);
    only_newer(&with_a);
    drop(with_c);
}

/// The home starts from a copy of last week, which still has the computer
/// that was removed since.
#[test]
fn an_older_list_is_refused_and_the_home_takes_the_newer_one_back() {
    let world = World::new("who-older");
    let (a, c) = (one(), one());
    let mut home = world.home();
    home.tell(&list(&[&a, &c]));
    let node = world.node("a", &a, &world.at());
    node.wait("way", "direct", 30);
    same(&home, &node, 5);
    let file = world.dir.join("home").join(crate::who::FILE);
    let old = std::fs::read(&file).unwrap();
    home.tell(&list(&[&a]));
    home.wait("waits", "", 5);
    same(&home, &node, 5);
    home.tell(&format!("recovery {}", seed(&one())));
    home.wait("recovery", "done", 5);
    same(&home, &node, 5);
    let newest = held(&world.dir.join("a")).unwrap();
    home.kill();

    std::fs::write(&file, &old).unwrap();
    let node = {
        node.kill();
        world.node("a", &a, &world.at())
    };
    let home = world.home();
    node.wait("way", "direct", 40);
    same(&home, &node, 10);
    let now = held(&world.dir.join("home")).unwrap();
    assert!(now == newest || now.beats(&newest));
    assert_eq!(now.recovery(), newest.recovery());
    assert!(!now.has(c.public_key().as_bytes()));
    only_newer(&node);
}

/// The home gets a new key while a computer is off that can call it by its
/// line alone, over the relay, and the old key is gone when it comes back.
/// The meeting server knows the old key.
#[test]
fn a_new_key_strands_nobody_who_has_the_line_alone() {
    let world = World::new("who-rotated");
    let id = one();
    let mut home = world.home_by_relay();
    home.tell(&list(&[&id]));
    let node = world.node("a", &id, &world.at());
    node.wait("way", "relay", 30);
    same(&home, &node, 5);
    node.kill();

    home.tell("rotate now");
    home.wait("rotate", "done", 5);
    home.tell("retire now");
    home.wait("retire", "done", 5);
    let new = held(&world.dir.join("home")).unwrap().holder();
    assert_ne!(new, world.home.public_key().to_bytes());
    // It comes back from a start too, where the key is all it has.
    home.kill();
    let home = world.home_by_relay();
    let node = world.node("a", &id, NOWHERE);
    println!("back after {:?}", node.wait("way", "relay", 90));
    same(&home, &node, 5);
    node.wait("holder", &short(&new), 1);
    let pin = crate::core::config::load_at(&world.dir.join("a/config.toml")).unwrap();
    assert_eq!(pin.settings_key, Some(format_fingerprint(&digest(&new))));
    // Whoever has the old key now is not the home.
    home.kill();
    let old = world.process("home", "thief", &world.home, &world.at(), &[]);
    node.wait("way", "none", 20);
    std::thread::sleep(Duration::from_secs(5));
    node.wait("holder", &short(&new), 1);
    assert_eq!(node.all("way").last().unwrap(), "none");
    drop(old);
}

/// Its pass ended while it was away: the relay lets it knock, the home gives
/// it a new one, and the line stays.
#[test]
fn a_computer_away_for_weeks_finds_back() {
    let world = World::new("who-away");
    let id = one();
    let mut home = world.home_by_relay();
    home.tell(&list(&[&id]));
    let node = world.node("a", &id, &world.at());
    node.wait("way", "relay", 30);
    let file = world.dir.join("a").join(crate::node::line::FILE);
    let pass = |file: &Path| {
        let known = Kept::load(file).home.unwrap();
        let server = world.url.split_once("://").unwrap().1;
        Pass::open_ended(&known.pass.unwrap(), server, unix()).unwrap()
    };
    until("a pass", 10, || {
        Kept::load(&file).home.is_some_and(|h| h.pass.is_some())
    });
    let good = pass(&file);
    node.kill();

    let mut known: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    let server = Server::at(&world.url).name;
    let ended = unix() - 30 * 24 * 3600;
    known["home"]["pass"] = Pass::sign(&world.home, &server, good.used_for, ended)
        .unwrap()
        .into();
    std::fs::write(&file, known.to_string()).unwrap();
    assert!(pass(&file).ended(unix()));
    let node = world.node("a", &id, NOWHERE);
    println!("back after {:?}", node.wait("way", "relay", 30));
    until("a new pass", 10, || !pass(&file).ended(unix()));
    // The knock is over after a minute; the new pass takes its place.
    std::thread::sleep(Duration::from_secs(75));
    node.wait("way", "relay", 30);
    std::thread::sleep(Duration::from_secs(5));
    assert!(node.is("way", "relay"), "{:?}", node.all("way"));
}

/// The computer with the settings is stolen, and the person typed the
/// recovery key into another one, which has the home's files.
#[test]
fn what_a_stolen_home_signs_later_loses() {
    let world = World::new("who-stolen");
    let (a, b, new, recovery) = (one(), one(), one(), one());
    let mut home = world.home();
    home.tell(&list(&[&a]));
    let node = world.node("a", &a, &world.at());
    node.wait("way", "direct", 30);
    home.tell(&format!("recovery {}", seed(&recovery)));
    home.wait("recovery", "done", 5);
    same(&home, &node, 5);
    home.kill();

    let theirs = world.dir.join("new");
    std::fs::create_dir_all(&theirs).unwrap();
    let files = world.dir.join("home");
    std::fs::copy(files.join(crate::who::FILE), theirs.join(crate::who::FILE)).unwrap();
    let start = || world.process("home", "new", &new, &world.at(), &[]);
    let mut other = start();
    other.tell(&list(&[&a]));
    // Without the recovery key it is nobody: nothing takes over by itself.
    other.wait("overruled", "yes", 5);
    node.wait("way", "none", 14);
    std::thread::sleep(Duration::from_secs(3));
    node.wait("holder", &tag(&world.home), 1);
    // A wrong one changes nothing.
    other.tell(&format!("recover {}", seed(&b)));
    let wrong = crate::controller::who::WRONG_KEY;
    other.wait("recover", wrong, 5);
    assert!(other.is("overruled", "yes"));
    other.tell(&format!("recover {}", seed(&recovery)));
    other.wait("recover", "done", 5);
    other.wait("overruled", "no", 5);
    node.wait("holder", &tag(&new), 40);
    node.wait("way", "direct", 60);
    same(&other, &node, 5);
    other.kill();

    // The thief starts the stolen one where the home was, lets a computer of
    // theirs in, and rotates its key: one word more than anybody heard.
    let mark = node.all("who").last().unwrap().clone();
    let mut stolen = world.home();
    stolen.tell(&list(&[&a, &b]));
    stolen.tell("rotate now");
    stolen.wait("rotate", "done", 5);
    // It hears from the first computer that asks, and signs no more.
    stolen.wait("overruled", "yes", 40);
    node.wait("holder", &tag(&new), 1);
    assert!(node.is("who", &mark) && !node.is("way", "direct"));
    let theirs = held(&world.dir.join("home")).unwrap();
    assert!(!theirs.has(b.public_key().as_bytes()));
    stolen.kill();
    let other = start();
    node.wait("way", "direct", 60);
    same(&other, &node, 5);
}

/// Two are up at once and each believes it holds the settings, each with a
/// computer of its own. One computer that knows the later word is enough.
#[test]
fn of_two_that_hold_the_settings_one_is_left_as_soon_as_they_hear() {
    let world = World::new("who-two");
    let (a, b, new, recovery) = (one(), one(), one(), one());
    let mut first = world.home();
    first.tell(&list(&[&a, &b]));
    let with_a = world.node("a", &a, &world.at());
    let with_b = world.node("b", &b, &world.at());
    with_a.wait("way", "direct", 30);
    with_b.wait("way", "direct", 30);
    first.tell(&format!("recovery {}", seed(&recovery)));
    first.wait("recovery", "done", 5);
    same(&first, &with_a, 5);
    same(&first, &with_b, 5);
    with_b.kill();

    let theirs = world.dir.join("new");
    std::fs::create_dir_all(&theirs).unwrap();
    let files = world.dir.join("home");
    std::fs::copy(files.join(crate::who::FILE), theirs.join(crate::who::FILE)).unwrap();
    let at = format!("127.0.0.1:{}", free());
    let mut second = world.process("home", "new", &new, &at, &[]);
    second.tell(&list(&[&a, &b]));
    second.tell(&format!("recover {}", seed(&recovery)));
    second.wait("recover", "done", 5);
    // Both sign, and neither knows of the other.
    first.tell(&list(&[&a, &b, &one()]));
    same(&first, &with_a, 5);
    for home in [&first, &second] {
        home.wait("overruled", "no", 2);
    }

    // `b` hears the second one, and then happens on the first. It knows no line:
    // that would lead it to its own home, wherever it is.
    let no_line = || {
        let _ = std::fs::remove_file(world.dir.join("b").join(crate::node::line::FILE));
    };
    no_line();
    let with_b = world.node("b", &b, &at);
    with_b.wait("holder", &tag(&new), 30);
    with_b.kill();
    no_line();
    let with_b = world.node("b", &b, &world.at());
    first.wait("overruled", "yes", 40);
    assert!(second.is("overruled", "no"));
    with_a.wait("holder", &tag(&new), 10);
    for node in [&with_a, &with_b] {
        same(&second, node, 10);
        only_newer(node);
    }
    first.wait("who", second.all("who").last().unwrap(), 5);
}

/// A home and its computers as they are before this card: no list, no words,
/// no recovery key. Nobody joins again.
#[test]
fn a_home_from_before_has_its_list_at_the_first_start() {
    let world = World::new("who-before");
    let (a, off) = (one(), one());
    std::fs::create_dir_all(world.dir.join("home")).unwrap();
    let keys = format!("{} {}", a.public_key_hex(), off.public_key_hex());
    std::fs::write(world.dir.join("home/known"), keys).unwrap();
    let node = world.node("a", &a, &world.at());
    let home = world.home();
    node.wait("way", "direct", 40);
    same(&home, &node, 5);
    // Whoever was off is in too, and said to hold no list yet.
    home.wait("without", "1", 5);
    assert!(held(&world.dir.join("a"))
        .unwrap()
        .has(off.public_key().as_bytes()));
    let off = world.node("off", &off, &world.at());
    same(&home, &off, 30);
    home.wait("without", "0", 5);
}

// ---- a power cut ----------------------------------------------------------

fn member(id: &Identity) -> Member {
    Member {
        key: daedalus_core::meeting::signed::Bytes32(id.public_key().to_bytes()),
        kind: crate::who::Kind::Computer,
    }
}
/// The n-th list of the home `id`.
fn nth(id: &Identity, n: u8) -> Who {
    let first = Who::begin(id, vec![], 1).unwrap();
    let more = |k: u8| member(&Identity::from_seed([k; 32]));
    (1..=n).fold(first, |who, k| {
        who.with_members(id, (1..=k).map(more).collect(), 1 + u64::from(k))
            .unwrap()
    })
}

/// A computer and a home that each keep a second and a third list, until the
/// cut. What is on disk before is said, so the test knows what counts.
pub(super) fn keeps_until_cut(dir: &Path, id: &Identity) {
    let node = crate::node::who::NodeWho::default();
    node.open(dir);
    let cut = std::env::var(format!("{ROLE}_CUT")).unwrap();
    crate::util::CUT_AT.store(cut.parse().unwrap(), Ordering::Relaxed);
    for n in 2..=3 {
        let took = node.take(&digest(id.public_key().as_bytes()), &nth(id, n).text());
        assert!(took.unwrap());
        say("kept", &n.to_string());
    }
    say("kept", "all");
}

#[test]
fn a_power_cut_at_any_step_leaves_a_whole_list_and_never_an_older_one() {
    let id = one();
    let dir = std::env::temp_dir().join(format!("daedalus-who-cut-{}", std::process::id()));
    let mut cuts = 0;
    for cut in 1.. {
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        crate::who::keep(&dir, &nth(&id, 1)).unwrap();
        let mut command = Command::new(std::env::current_exe().unwrap());
        command
            .args(["--ignored", "--exact", "--nocapture"])
            .arg("controller::line::tests::as_a_process")
            .env(ROLE, "cut")
            .env(format!("{ROLE}_DIR"), &dir)
            .env(format!("{ROLE}_SEED"), seed(&id))
            .env(format!("{ROLE}_AT"), "")
            .env(format!("{ROLE}_CUT"), cut.to_string());
        let out = command.output().unwrap();
        let said = String::from_utf8_lossy(&out.stdout);
        if said.contains("@kept all") {
            break;
        }
        assert!(!out.status.success());
        cuts += 1;
        let known = [3, 2]
            .into_iter()
            .find(|n| said.contains(&format!("@kept {n}")));
        let known = nth(&id, known.unwrap_or(1));
        // The next start: whole, and not older than what it had said it had.
        let node = crate::node::who::NodeWho::default();
        node.open(&dir);
        let held = crate::who::load(&dir).unwrap().expect("a list");
        assert!(held == known || held.beats(&known), "cut {cut}");
        let pin = digest(id.public_key().as_bytes());
        assert!(!node.take(&pin, &nth(&id, 0).text()).unwrap(), "cut {cut}");
        assert_eq!(crate::who::load(&dir).unwrap(), Some(held));
        // And it goes on.
        assert!(node.take(&pin, &nth(&id, 4).text()).unwrap());
    }
    assert_eq!(cuts, 8, "four steps in each of two writes");
    let _ = std::fs::remove_dir_all(&dir);
}
