//! An app put on a computer of the home and taken off again (card 11.6): the
//! home, the computer and the test in a process each, the computer with the
//! real runner on a machine of maps (node/containers/tests/alone.rs).
//! `STEP` takes a process away at one of its steps.

use super::*;
use crate::controller::placed::{Computer, Places, Put};
use crate::node::containers::tests::alone::{notes, Alone};
use crate::node::front::line;
use crate::node::orders::Orders;
use crate::orders::{Order, Said, SAID};
use daedalus_core::meeting::signed::Bytes32;

/// What a person enters: it is looked for where it must never be.
const VALUE: &str = "KEY=the-entered-value";

// ---- in the processes -----------------------------------------------------

pub fn with_apps(dir: &Path, id: &Identity, stop: &Shutdown) -> (Alone, Arc<Orders>) {
    let dir = dir.join("containers");
    std::fs::create_dir_all(&dir).unwrap();
    let alone = Alone::start(&dir);
    let me = *id.public_key().as_bytes();
    let orders = Orders::open(dir, me, Box::new(alone.clone()));
    let (running, stop) = (orders.clone(), stop.clone());
    std::thread::spawn(move || running.run(&stop));
    (alone, orders)
}

pub fn say_home(placed: &Places, registry: &Registry) {
    let all = placed.all(registry).unwrap();
    let all = all.iter().map(|p| {
        let why = p.refused.as_deref().unwrap_or_default();
        let flags = [(p.data, "data"), (p.gone, "gone"), (p.sent, "sent")];
        let flags = flags.iter().filter(|(is, _)| *is).map(|(_, f)| *f);
        let flags = flags.collect::<Vec<_>>().join("+");
        format!("{} {:?} {flags} {why};", p.app, p.now)
    });
    say("placed", &all.collect::<String>());
}

/// What a test tells a home; `computer` is `<key>:<name>`.
pub fn told(
    what: &str,
    with: &str,
    placed: &Arc<Places>,
    registry: &Arc<Registry>,
    keys: &Arc<Keys>,
) -> bool {
    let words: Vec<&str> = with.split(' ').collect();
    let computer = |of: &str| {
        let (key, name) = of.split_once(':').unwrap();
        let key: [u8; 32] = hex::decode(key).unwrap().try_into().unwrap();
        Computer {
            id: node_id_of(&key),
            key: Bytes32(key),
            name: name.into(),
        }
    };
    let done = match (what, &words[..]) {
        // `private`: person 1's alone; `empty`: nobody entered its value.
        ("put", [app, on, more @ ..]) => {
            let on = computer(on);
            let value = !more.contains(&"empty");
            placed.put(
                registry,
                Put {
                    app: app.to_string(),
                    plan: notes(app, &on.name),
                    on,
                    values: (value.then(|| ("key".into(), VALUE.into())))
                        .into_iter()
                        .collect(),
                    only: more.contains(&"private").then_some(1),
                },
            )
        }
        ("off", [app]) => placed.take_off(app, false),
        ("delete", [app]) => placed.take_off(app, true),
        ("forget", [app]) => placed.forget(registry, app),
        // What that computer says was taken off there, after which order.
        ("left", [app, on, number]) => {
            let left = [(app.to_string(), number.parse().unwrap())].into();
            placed.left_there(&computer(on).key.0, &left, &[]);
            Ok(())
        }
        // An order by hand: its number, and whose key signs it.
        ("order", [app, on, number, by]) => {
            let on = computer(on);
            let by = match *by {
                "home" => keys.forward().clone(),
                seed => Identity::from_seed(hex::decode(seed).unwrap().try_into().unwrap()),
            };
            let order = Order {
                by: Bytes32(*by.public_key().as_bytes()),
                number: number.parse().unwrap(),
                put: serde_json::to_value(notes(app, &on.name)).unwrap(),
                going: Default::default(),
                delete: Default::default(),
                values: [(app.to_string(), [("key".into(), VALUE.into())].into())].into(),
            };
            // It may just be coming back, and the line before it end.
            let started = Instant::now();
            let ready = || {
                let held = registry.line().unwrap().held(&on.key.0)?;
                let mut sock = Sock::Line(held.open(talk::RUN, Duration::from_secs(5)).ok()?);
                line(&mut sock, SAID, Duration::from_secs(5)).ok()?;
                Some(sock)
            };
            let mut sock = loop {
                if let Some(sock) = ready() {
                    break sock;
                }
                assert!(started.elapsed() < Duration::from_secs(20), "no line");
                std::thread::sleep(Duration::from_millis(20));
            };
            let text = order.sign(&by, &on.key.0).unwrap();
            writeln!(sock, "{text}").unwrap();
            let said: Said = loop {
                let text = line(&mut sock, SAID, Duration::from_secs(30)).unwrap();
                let said: Said = serde_json::from_str(&text).unwrap();
                if said.stand != crate::orders::Stand::Doing {
                    break said;
                }
            };
            say(
                "ordered",
                &format!("{number} {:?} {}", said.stand, said.said),
            );
            return true;
        }
        _ => return false,
    };
    say(what, done.as_ref().map_or_else(|e| e.as_str(), |()| "done"));
    true
}

// ---- the tests -------------------------------------------------------------

fn on(id: &Identity, name: &str) -> String {
    format!("{}:{name}", id.public_key_hex())
}

/// A home and one computer that may run apps.
fn two(name: &str) -> (World, Side, Identity, Side) {
    let world = World::new(name);
    let a = one();
    let mut home = world.home();
    home.tell(&format!("known {}", on(&a, "studio")));
    let mut node = world.node("a", &a, &world.at());
    node.tell("apps_on -");
    node.wait("way", "direct", 30);
    (world, home, a, node)
}

const RUNS: &str = "notes Runs data ;";
const OFF: &str = "notes Off data ;";
/// What the computer says with nothing, and with the app started once.
const NOTHING: &str = "runs  folders  secrets  made 0";
fn up(app: &str, starts: usize) -> String {
    format!(
        "runs daedalus-{app}.dbx{starts},daedalus-{app}.webx{starts} {}",
        kept(app)
    )
}
fn kept(app: &str) -> String {
    format!("folders /d/apps/{app}/data,/d/apps/{app}/db secrets {app}/db,{app}/key made 1")
}

fn ends_with(side: &Side, key: &str, end: &str, secs: u64) {
    let started = Instant::now();
    while !side.all(key).last().is_some_and(|l| l.ends_with(end)) {
        let all = side.all(key);
        assert!(
            started.elapsed() < Duration::from_secs(secs),
            "{key} does not end with {end}: {all:?}"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}
fn has(side: &Side, key: &str, part: &str, secs: u64) {
    let started = Instant::now();
    while !side.all(key).last().is_some_and(|l| l.contains(part)) {
        let all = side.all(key);
        assert!(
            started.elapsed() < Duration::from_secs(secs),
            "{key} has no {part}: {all:?}"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn an_app_is_started_stopped_and_removed_on_the_computer_a_person_picked() {
    let (world, mut home, a, mut node) = two("run");
    let studio = on(&a, "studio");
    assert!(node.is("apps", NOTHING));
    home.tell(&format!("put notes {studio}"));
    home.wait("placed", RUNS, 30);
    node.wait("apps", &up("notes", 1), 5);
    // What was entered is at the computer, and no more at home.
    let everywhere = |dir: &str, deep: &str| {
        let text = std::fs::read_to_string(world.dir.join(dir).join(deep));
        text.unwrap_or_default().contains("the-entered-value")
    };
    assert!(everywhere("a", "containers/world.json"));
    assert!(!everywhere("a", "containers/orders.json"));
    assert!(!everywhere("home", "placed.json"));

    // It lives there: on no other computer.
    let b = one();
    home.tell(&format!("known {studio} {}", on(&b, "laptop")));
    let before = home.all("put").len();
    home.tell(&format!("put notes {}", on(&b, "laptop")));
    let why = home.answer("put", before, 5);
    assert!(
        why.contains("is on studio") && why.contains("cannot move it yet"),
        "{why}"
    );

    // Off: what it kept stays, and it comes back with it.
    home.tell("off notes");
    home.wait("placed", OFF, 30);
    node.wait("apps", &format!("runs  {}", kept("notes")), 5);
    home.tell(&format!("put notes {studio} empty"));
    home.wait("placed", RUNS, 30);
    has(&node, "apps", &kept("notes"), 5);

    // Apps are switched off at the computer, and on again.
    node.tell("apps_off -");
    node.wait("apps", &format!("runs  {}", kept("notes")), 10);
    node.tell("apps_on -");
    has(&node, "apps", "runs daedalus-notes.db", 20);

    home.tell("delete notes");
    home.wait("placed", "", 30);
    node.wait("apps", "runs  folders  secrets  made 1", 5);
    // And only now it may be somewhere else.
    let before = home.all("put").len();
    home.tell(&format!("put notes {}", on(&b, "laptop")));
    assert_eq!(home.answer("put", before, 5), "done");
}

/// Its owner has the last word: what they remove at the computer stays away.
#[test]
fn an_app_removed_at_its_computer_does_not_come_back() {
    let (world, mut home, a, mut node) = two("taken-off");
    let studio = on(&a, "studio");
    home.tell(&format!("put notes {studio}"));
    home.wait("placed", RUNS, 30);
    node.tell("takes_off notes");
    let gone = "runs  folders  secrets  made 1";
    node.wait("apps", gone, 10);
    // Neither when apps are allowed again, nor when Daedalus starts again.
    node.tell("apps_off -");
    node.tell("apps_on -");
    std::thread::sleep(Duration::from_secs(1));
    node.kill();
    let node = world.node("a", &a, &world.at());
    node.wait("way", "direct", 30);
    std::thread::sleep(Duration::from_secs(1));
    assert!(node.is("apps", gone), "{:?}", node.all("apps"));
    // The home hears it; what is older than its last order says nothing.
    home.tell(&format!("left notes {studio} 0"));
    std::thread::sleep(Duration::from_millis(500));
    assert!(home.is("placed", RUNS));
    home.tell(&format!("left notes {studio} {}", u64::MAX));
    home.wait("placed", "", 5);
    home.tell(&format!("put notes {studio}"));
    home.wait("placed", RUNS, 30);
}

#[test]
fn a_computer_that_is_away_does_it_when_it_is_back_and_once() {
    let world = World::new("run-away");
    let a = one();
    let studio = on(&a, "studio");
    let mut home = world.home();
    home.tell(&format!("known {studio}"));
    home.tell(&format!("put notes {studio}"));
    home.wait("placed", "notes Waiting  ;", 10);
    // The choice outlives the home, and the computer hears it when it comes.
    home.kill();
    let home = world.home();
    home.wait("placed", "notes Waiting  ;", 10);
    let mut node = world.node("a", &a, &world.at());
    node.tell("apps_on -");
    home.wait("placed", RUNS, 40);
    node.wait("apps", &up("notes", 1), 5);
    // Its apps run on without the home.
    home.kill();
    std::thread::sleep(Duration::from_secs(1));
    assert!(node.is("apps", &up("notes", 1)));
    let mut home = world.home();
    // Taken off while it is away.
    node.kill();
    home.tell("delete notes");
    has(&home, "placed", "notes Leaving data", 10);
    let node = world.node("a", &a, &world.at());
    home.wait("placed", "", 40);
    node.wait("apps", "runs  folders  secrets  made 1", 5);

    // One that nobody heard is only taken back.
    node.kill();
    home.tell(&format!("put notes {studio}"));
    home.wait("placed", "notes Waiting  ;", 10);
    home.tell("off notes");
    home.wait("placed", "", 5);
}

#[test]
fn a_person_reads_why_it_does_not_run_there_and_nothing_is_left() {
    let (_world, mut home, a, mut node) = two("run-refused");
    let studio = on(&a, "studio");
    for (lacks, says) in [
        ("memory", "of free memory"),
        ("disk", "of free disk"),
        ("image", "is built for linux/riscv64"),
    ] {
        node.tell(&format!("lacks {lacks}"));
        std::thread::sleep(Duration::from_millis(100));
        home.tell(&format!("put notes {studio}"));
        has(&home, "placed", says, 30);
        has(&home, "placed", "Nothing was started", 1);
        has(&home, "placed", "notes Refused  ", 1);
        has(&node, "apps", "runs  folders  secrets  ", 5);
    }
    node.tell("lacks nothing");
    std::thread::sleep(Duration::from_millis(100));
    // Its value was not entered.
    home.tell(&format!("put notes {studio} empty"));
    has(
        &home,
        "placed",
        "secrets.key: its value is not on this computer. Nothing",
        30,
    );
    // The owner of the computer said no.
    node.tell("apps_off -");
    std::thread::sleep(Duration::from_millis(100));
    home.tell(&format!("put notes {studio}"));
    has(&home, "placed", "Its owner did not let it run apps", 30);
    has(&node, "apps", "runs  folders  secrets  ", 5);
    // It was never there, so another computer may have it.
    let b = one();
    home.tell(&format!("known {studio} {}", on(&b, "laptop")));
    let before = home.all("put").len();
    home.tell(&format!("put notes {}", on(&b, "laptop")));
    assert_eq!(home.answer("put", before, 5), "done");
}

#[test]
fn a_private_app_goes_to_no_computer_of_another_person() {
    let world = World::new("run-private");
    let (a, b) = (one(), one());
    let mut home = world.home();
    let (studio, theirs) = (on(&a, "studio"), on(&b, "bob-laptop"));
    home.tell(&format!("known {studio} {theirs}"));
    home.tell(&format!("put notes {theirs} private"));
    let why = home.answer("put", 0, 5);
    assert!(why.starts_with("This app is private"), "{why}");
    assert!(home.is("placed", ""));
    home.tell(&format!("put notes {studio} private"));
    assert_eq!(home.answer("put", 1, 5), "done");
    // The computer changed hands before it was back: nothing is said to it.
    let mut node = world.node("a", &a, &world.at());
    home.tell(&format!("known {} {theirs}", on(&a, "bob-studio")));
    node.tell("apps_on -");
    node.wait("way", "direct", 30);
    std::thread::sleep(Duration::from_secs(4));
    assert!(node.is("apps", NOTHING), "{:?}", node.all("apps"));
    home.wait("placed", "notes Waiting  ;", 1);
}

#[test]
fn an_order_counts_once_and_only_from_the_home_that_holds_the_settings() {
    let (_world, mut home, a, node) = two("run-number");
    let studio = on(&a, "studio");
    let mut order = |number: u64, by: &str, says: &str| {
        let before = home.all("ordered").len();
        home.tell(&format!("order notes {studio} {number} {by}"));
        let said = home.answer("ordered", before, 30);
        assert!(said.starts_with(&format!("{number} {says}")), "{said}");
    };
    // Signed by a key that holds no settings here.
    order(
        100,
        &hex::encode(*one().seed()),
        "Later It listens to another home",
    );
    assert!(node.is("apps", NOTHING));
    order(100, "home", "Done");
    node.wait("apps", &up("notes", 1), 5);
    // The same one again, and an older one.
    order(100, "home", "Done");
    order(99, "home", "Old");
    assert!(node.is("apps", &up("notes", 1)), "{:?}", node.all("apps"));
    // The home gets a new key; what the old one signs counts no more.
    let old = hex::encode(*_world.home.seed());
    home.tell("rotate -");
    home.answer("rotate", 0, 10);
    let holder = node.all("holder").last().cloned().unwrap();
    let started = Instant::now();
    while node.is("holder", &holder) {
        assert!(started.elapsed() < Duration::from_secs(30), "no new holder");
        std::thread::sleep(Duration::from_millis(20));
    }
    let mut order = |number: u64, by: &str, says: &str| {
        let before = home.all("ordered").len();
        home.tell(&format!("order notes {studio} {number} {by}"));
        let said = home.answer("ordered", before, 30);
        assert!(said.starts_with(&format!("{number} {says}")), "{said}");
    };
    node.wait("way", "direct", 30);
    order(101, &old, "Later It listens to another home");
    order(101, "home", "Done");
}

#[test]
fn a_computer_that_left_the_home_is_told_nothing_more() {
    let (_world, mut home, a, node) = two("run-left");
    let b = one();
    home.tell(&format!("put notes {}", on(&a, "studio")));
    home.wait("placed", RUNS, 30);
    home.tell("forget notes");
    assert!(home
        .answer("forget", 0, 5)
        .contains("still one of your computers"));
    home.tell(&format!("known {}", on(&b, "laptop")));
    has(&home, "placed", "notes Runs data+gone", 10);
    // It cannot be asked to stop, and its data is not anywhere else.
    home.tell("off notes");
    std::thread::sleep(Duration::from_secs(2));
    assert!(node.is("apps", &up("notes", 1)));
    has(&home, "placed", "notes Leaving data+gone", 1);
    home.tell("forget notes");
    home.wait("placed", "", 5);
}

#[test]
fn an_older_computer_is_sent_nothing() {
    let world = World::new("run-older");
    let a = one();
    let mut home = world.home();
    home.tell(&format!("known {}", on(&a, "studio")));
    let mut node = world.process("node", "a", &a, &world.at(), &[("OLDER", "1")]);
    node.tell("apps_on -");
    node.wait("way", "direct", 30);
    home.tell(&format!("put notes {}", on(&a, "studio")));
    std::thread::sleep(Duration::from_secs(3));
    // Not marked as sent, so it can be taken back; and updated, it does it.
    home.wait("placed", "notes Waiting  ;", 1);
    node.kill();
    let node = world.node("a", &a, &world.at());
    home.wait("placed", RUNS, 40);
    node.wait("apps", &up("notes", 1), 5);
}

#[test]
fn an_older_home_leaves_the_apps_of_a_computer_alone() {
    let world = World::new("run-older-home");
    let a = one();
    let studio = on(&a, "studio");
    let mut home = world.home();
    home.tell(&format!("known {studio}"));
    let mut node = world.node("a", &a, &world.at());
    node.tell("apps_on -");
    home.tell(&format!("put notes {studio}"));
    home.wait("placed", RUNS, 40);
    // The home goes back to a version from before, and the computer starts anew.
    home.kill();
    let home = world.home_with(&[("OLDER", "1")]);
    node.kill();
    let node = world.node("a", &a, &world.at());
    node.wait("way", "direct", 30);
    has(&node, "apps", &kept("notes"), 20);
    has(&node, "apps", "runs daedalus-notes.db", 20);
    std::thread::sleep(Duration::from_secs(2));
    has(&node, "apps", "runs daedalus-notes.db", 1);
    // And forward again: it is taken off as ever.
    home.kill();
    let mut home = world.home();
    home.tell("delete notes");
    home.wait("placed", "", 40);
}

// ---- the power goes -------------------------------------------------------

/// Whether the process is gone by itself.
fn cut(side: &mut Side) -> bool {
    side.child.try_wait().unwrap().is_some()
}

/// Runs `case` with the power going at step 0, 1, 2… until one is past the
/// end, some at a time.
fn at_every_step(case: impl Fn(usize) -> bool + Sync) {
    let (next, done) = (AtomicUsize::new(0), AtomicUsize::new(usize::MAX));
    std::thread::scope(|s| {
        for _ in 0..6 {
            s.spawn(|| loop {
                let n = next.fetch_add(1, Ordering::SeqCst);
                if n > done.load(Ordering::SeqCst) {
                    return;
                }
                if !case(n) {
                    done.fetch_min(n, Ordering::SeqCst);
                }
            });
        }
    });
    let steps = done.load(Ordering::SeqCst);
    assert!(steps > 8, "only {steps} steps");
    println!("{steps} steps");
}

/// The computer's power goes at each step of a start, and of a removal.
#[test]
fn a_computer_cut_at_any_step_ends_with_the_app_there_once_or_gone() {
    at_every_step(|n| {
        let world = World::new("cut-node");
        let a = one();
        let mut home = world.home();
        home.tell(&format!("known {}", on(&a, "studio")));
        let apps = world.dir.join("a/containers");
        std::fs::create_dir_all(&apps).unwrap();
        std::fs::write(apps.join("on"), "").unwrap();
        // Its first look at an empty machine has steps of its own.
        let started =
            |n: usize| world.process("node", "a", &a, &world.at(), &[("STEP", &n.to_string())]);
        home.tell(&format!("put notes {}", on(&a, "studio")));
        let mut node = started(n);
        let until = Instant::now() + Duration::from_secs(60);
        let mut fell = false;
        while !home.is("placed", RUNS) {
            assert!(Instant::now() < until, "step {n}: {:?}", home.all("placed"));
            if !fell && cut(&mut node) {
                fell = true;
                node = world.node("a", &a, &world.at());
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        has(&node, "apps", "runs daedalus-notes.db", 10);
        has(&node, "apps", &kept("notes"), 5);
        node.kill();

        // And its way off, with what it kept.
        home.tell("delete notes");
        has(&home, "placed", "notes Leaving", 5);
        let mut node = started(n);
        let mut fell_again = false;
        let until = Instant::now() + Duration::from_secs(60);
        while !home.is("placed", "") {
            assert!(Instant::now() < until, "step {n}: {:?}", home.all("placed"));
            if !fell_again && cut(&mut node) {
                fell_again = true;
                node = world.node("a", &a, &world.at());
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        ends_with(&node, "apps", "runs  folders  secrets  made 1", 10);
        fell || fell_again
    });
}

/// The home's power goes at each step: before the choice is kept, before and
/// after it is said, before and after the answer.
#[test]
fn a_home_cut_at_any_step_starts_it_once() {
    at_every_step(|n| {
        let world = World::new("cut-home");
        let a = one();
        let mut home = world.home();
        home.tell(&format!("known {}", on(&a, "studio")));
        let mut node = world.node("a", &a, &world.at());
        node.tell("apps_on -");
        node.wait("way", "direct", 30);
        home.kill();
        let mut home = world.home_with(&[("STEP", &n.to_string())]);
        let mut fell = false;
        for (tell, ends) in [
            (format!("put notes {}", on(&a, "studio")), RUNS),
            ("delete notes".to_string(), ""),
        ] {
            let until = Instant::now() + Duration::from_secs(60);
            let _ = writeln!(home.tell, "{tell}");
            let mut kept = false;
            while !(home.is("placed", ends) && kept) {
                assert!(Instant::now() < until, "step {n}: {:?}", home.all("placed"));
                kept |= home.all(tell.split(' ').next().unwrap()).len() == 1;
                if cut(&mut home) {
                    assert!(!fell, "it fell twice");
                    fell = true;
                    // A person who saw no answer chooses again; one that was
                    // kept needs nobody.
                    home = world.home();
                    let said = std::fs::read_to_string(world.dir.join("home/placed.json"));
                    let said = said.unwrap_or_default();
                    let there = match ends {
                        "" => !said.contains("\"delete\":true") && said.contains("notes"),
                        _ => !said.contains("notes"),
                    };
                    kept = !there;
                    if there {
                        home.tell(&tell);
                    }
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            let says = match ends {
                "" => "runs  folders  secrets  made 1".into(),
                // Never twice, whatever the home did not hear.
                _ => up("notes", 1),
            };
            node.wait("apps", &says, 10);
        }
        fell
    });
}
