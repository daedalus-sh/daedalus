//! The network exercises N13–16 and N18 against an in-memory LiteLLM, and
//! what a restart and a lost answer leave behind.
use super::*;
use daedalus_controller_core::{
    litellm::{inventory, Model, Policy, Reading},
    nodes_file::{self, Bind},
};
use daedalus_store::ownership::routes::Bound;
use serde_json::{json, Value};
use std::path::PathBuf;

const A: &str = "aaaaaaaaaaaaaaaa";
const B: &str = "bbbbbbbbbbbbbbbb";
/// What happens to the next change sent.
#[derive(Default, PartialEq)]
enum Fault {
    #[default]
    None,
    /// It happens, and its answer is lost.
    Lost,
    /// It does not happen, and nothing answers.
    Hang,
}

#[derive(Default)]
struct Fake {
    rows: Vec<Value>,
    ids: usize,
    reads: usize,
    /// `probe`, `add`, `remove` with the machine, in order.
    log: Vec<String>,
    fault: Fault,
    /// The gateway stops answering reads once a change was sent.
    dies: bool,
    dead: bool,
    refuses: Option<String>,
    /// An operator acting while the target is asked.
    meanwhile: Option<Box<dyn FnOnce()>>,
}

impl Fake {
    fn who(route: &Value) -> String {
        // The router is nobody's machine.
        let node = route["model_info"]["daedalus"]["node"].as_str();
        node.map_or("router", |n| &n[..1]).to_owned()
    }
    fn sent(&mut self) -> Result<(), String> {
        self.dead = self.dies;
        match std::mem::take(&mut self.fault) {
            Fault::None => Ok(()),
            _ => Err("no answer".into()),
        }
    }
    /// The machines serving `alias`, in the order their rows were added.
    fn serving(&self, alias: &str) -> String {
        let on = self.rows.iter().filter(|r| r["model_name"] == alias);
        on.map(Self::who).collect()
    }
    fn took(&mut self) -> String {
        std::mem::take(&mut self.log).join(" ")
    }
}

impl Gateway for Fake {
    fn info(&mut self) -> Result<Vec<Row>, String> {
        self.reads += 1;
        if self.dead {
            return Err("gateway down".into());
        }
        inventory(&json!({ "data": self.rows }))
    }
    fn probe(&mut self, route: &Value) -> Result<(), String> {
        self.log.push(format!("probe {}", Self::who(route)));
        if let Some(act) = self.meanwhile.take() {
            act();
        }
        self.refuses.clone().map_or(Ok(()), Err)
    }
    fn add(&mut self, route: &Value) -> Result<(), String> {
        self.log.push(format!("add {}", Self::who(route)));
        if self.fault != Fault::Hang {
            self.ids += 1;
            let mut row = route.clone();
            row["model_info"]["id"] = format!("r{}", self.ids).into();
            row["model_info"]["db_model"] = true.into();
            self.rows.push(row);
        }
        self.sent()
    }
    fn remove(&mut self, id: &str) -> Result<(), String> {
        let at = self.rows.iter().position(|r| r["model_info"]["id"] == id);
        let at = at.ok_or("no such row")?;
        self.log
            .push(format!("remove {}", Self::who(&self.rows[at])));
        if self.fault != Fault::Hang {
            self.rows.remove(at);
        }
        self.sent()
    }
}

/// A machine offering `models`, awake.
fn offer(machine: &str, models: &[&str]) -> Read {
    Read {
        provider: Provider {
            machine: machine.into(),
            kind: "lemonade".into(),
            base: format!("http://{}.lan:8000", &machine[..1]),
            offered: true,
        },
        reading: Reading {
            reachable: true,
            health: Default::default(),
            models: models
                .iter()
                .map(|id| Model {
                    id: (*id).into(),
                    mode: "chat".into(),
                    supports_tools: true,
                    supports_vision: false,
                    downloaded: true,
                })
                .collect(),
        },
    }
}

struct Dir(PathBuf);
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
impl Dir {
    fn file(&self) -> PathBuf {
        self.0.join("core.sqlite")
    }
}

/// The writer over one store, with the committed file beside it.
struct House {
    dir: Dir,
    store: Store,
    file: Bindings,
    reads: Vec<Read>,
    policies: Policies,
    router: Option<Router>,
    now: i64,
}

fn setup(name: &str) -> House {
    let dir = std::env::temp_dir().join(format!("routes-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let dir = Dir(dir);
    let mut store = Store::open(&dir.file()).unwrap();
    store.stage_machines(&[]).unwrap();
    let mut house = House {
        dir,
        store,
        file: Bindings::new(),
        reads: vec![offer(A, &["m"]), offer(B, &["m"])],
        policies: Policies::new(),
        router: None,
        now: 1_800_000_000_000,
    };
    // The model's own name is withdrawn: only the test's aliases are served.
    house.assign("m", None, 0).unwrap();
    house
}

impl House {
    /// An operator's move, decided against `expected`, committed to the file.
    fn assign(&mut self, alias: &str, to: Option<&str>, expected: u64) -> Result<u64, String> {
        let live = self.store.route(alias).unwrap();
        let bind = Bind {
            alias: alias.into(),
            expected,
            floor: live.map_or(0, |b| b.revision as u64),
            machine: to.map(Into::into),
            kind: "lemonade".into(),
            model: "m".into(),
            also: vec![],
            wake: false,
            outside: None,
        };
        self.file = nodes_file::bound(&self.file, &bind).map_err(|e| format!("{e:?}"))?;
        Ok(self.file[alias].revision)
    }
    fn sync(&mut self, gw: &mut Fake) -> Summary {
        self.now += 300_000;
        let policies = self.policies.clone();
        let offers = Offers {
            reads: &self.reads,
            policies: &|_| Some(policies.clone()),
            router: self.router.clone(),
        };
        sync(&mut self.store, gw, Some(&self.file), &offers, self.now).unwrap()
    }
    fn actual(&self, alias: &str) -> Option<(String, i64)> {
        let seen = self.store.route_observed(alias).unwrap()?;
        seen.actual.map(|(p, _, rev)| (p[..1].to_owned(), rev))
    }
    /// The process ends and starts again on the same store.
    fn restart(self) -> Self {
        let House { dir, store, .. } = self;
        drop(store);
        let store = Store::open(&dir.file()).unwrap();
        House { dir, store, ..self }
    }
}

fn why(s: &Summary) -> &str {
    s.skipped.last().map_or("", |s| &s.why)
}

/// `chat` served by A at revision 1.
fn on_a(name: &str) -> (House, Fake) {
    let (mut b, mut gw) = (setup(name), Fake::default());
    b.assign("chat", Some(A), 0).unwrap();
    let s = b.sync(&mut gw);
    assert_eq!(s.created, ["chat"], "{s:?}");
    assert_eq!(gw.took(), "probe a add a");
    (b, gw)
}

#[test]
fn n13_the_alias_stays_with_its_machine_through_sleep_and_a_new_address() {
    let (mut b, mut gw) = on_a("n13");
    // A sleeps; B offers the same model and gets nothing.
    b.reads[0].reading.reachable = false;
    assert_eq!(b.sync(&mut gw).kept, ["chat"]);
    // A returns at a new endpoint: asked there before the row changes.
    b.reads[0] = offer(A, &["m"]);
    b.reads[0].provider.base = "http://a2.lan:8000".into();
    assert_eq!(b.sync(&mut gw).updated, ["chat"]);
    assert_eq!(gw.took(), "probe a add a remove a");
    assert_eq!(gw.serving("chat"), "a");
    let base = gw.rows[0]["litellm_params"]["api_base"].as_str().unwrap();
    assert!(base.starts_with("http://a2.lan"), "{base}");
    // A is revoked: retired, and still nothing for B without a move.
    b.reads.remove(0);
    assert_eq!(b.sync(&mut gw).deleted, ["chat"]);
    assert_eq!(gw.took(), "remove a");
    b.sync(&mut gw);
    assert_eq!((gw.took(), b.actual("chat")), (String::new(), None));
}

#[test]
fn n14_each_observation_counts_on_its_own() {
    let (mut b, mut gw) = on_a("n14");
    b.assign("chat", Some(B), 1).unwrap();
    // Its service is down or its report stale; the model is not all there.
    b.reads[1].reading.reachable = false;
    assert!(why(&b.sync(&mut gw)).contains("not answering"));
    b.reads[1] = offer(B, &["m"]);
    b.reads[1].reading.models[0].downloaded = false;
    assert!(why(&b.sync(&mut gw)).contains("not answering"));
    // Its permission is off.
    b.reads[1] = offer(B, &["m"]);
    b.reads[1].provider.offered = false;
    assert!(why(&b.sync(&mut gw)).contains("does not offer"));
    assert_eq!(gw.took(), "");
    // Everything reports well and the gateway cannot get an answer.
    b.reads[1] = offer(B, &["m"]);
    gw.refuses = Some("connection refused".into());
    let s = b.sync(&mut gw);
    assert!(why(&s).ends_with("connection refused"), "{s:?}");
    assert_eq!(gw.took(), "probe b");
    // A served all along, and is what the store says serves.
    assert_eq!(gw.serving("chat"), "a");
    assert_eq!(b.actual("chat"), Some(("a".into(), 1)));
    gw.refuses = None;
    assert_eq!(b.sync(&mut gw).updated, ["chat"]);
    assert_eq!(gw.took(), "probe b add b remove a");
    assert_eq!(b.actual("chat"), Some(("b".into(), 2)));
    // Its permission goes while it serves: retired, not kept.
    b.reads[1].provider.offered = false;
    b.sync(&mut gw);
    assert_eq!(gw.took(), "remove b");
}

#[test]
fn n15_one_winning_revision_and_nothing_resurrected() {
    let (mut b, mut gw) = on_a("n15");
    // Two operators read revision 1 and move it: one wins.
    assert_eq!(b.assign("chat", Some(B), 1), Ok(2));
    assert_eq!(b.assign("chat", Some(A), 1), Err("BindingStale".into()));
    // B's row lands and its answer is lost: read back, never sent twice.
    gw.fault = Fault::Lost;
    let s = b.sync(&mut gw);
    assert_eq!((s.updated, s.error), (vec!["chat".to_owned()], None));
    assert_eq!(gw.took(), "probe b add b remove a");
    // A late report or change for revision 1 records and sends nothing.
    let late = b.store.observe_route("chat", 1, Some((A, "m", 1)), "late");
    assert!(!late.unwrap());
    let effect = Effect {
        alias: "chat",
        revision: 1,
        provider: "aaaaaaaaaaaaaaaa/lemonade",
        step: "add x",
        key: "late",
    };
    assert_eq!(b.store.begin_route(effect).unwrap(), Begun::Moved);
    assert_eq!(b.actual("chat"), Some(("b".into(), 2)));
    // Withdrawn; then the older file comes back.
    let older = b.file.clone();
    b.assign("chat", None, 2).unwrap();
    assert_eq!(b.sync(&mut gw).deleted, ["chat"]);
    b.file = older;
    let s = b.sync(&mut gw);
    assert!(why(&s).contains("revision 2 of its assignment, not revision 3"));
    assert_eq!(
        (gw.serving("chat"), gw.took()),
        ("".into(), "remove b".into())
    );
}

#[test]
fn a_move_made_while_the_target_is_asked_wins() {
    let (mut b, mut gw) = on_a("raced");
    b.assign("chat", Some(B), 1).unwrap();
    // The operator changes their mind while B loads: back to A.
    let path = b.dir.file();
    let mut newer = b.file.clone();
    let back = newer.get_mut("chat").unwrap();
    (back.machine, back.revision) = (Some(A.into()), 3);
    let adopt = newer.clone();
    gw.meanwhile = Some(Box::new(move || {
        let mut other = Store::open(&path).unwrap();
        assert!(other.adopt_routes(&adopt).unwrap().is_empty());
    }));
    b.sync(&mut gw);
    // B never got a row; A's is rewritten for revision 3.
    assert_eq!(gw.took(), "probe b add a remove a");
    assert_eq!(b.actual("chat"), Some(("a".into(), 3)));
}

#[test]
fn n16_a_provider_in_doubt_holds_only_its_own_work() {
    let (mut b, mut gw) = (setup("n16"), Fake::default());
    for (alias, to) in [("chat", A), ("code", A), ("embed", B)] {
        b.assign(alias, Some(to), 0).unwrap();
    }
    // Another process left A with a change nothing has answered for.
    b.store.adopt_routes(&b.file).unwrap();
    let begun = b.store.begin_route(Effect {
        alias: "gone",
        ..effect_of("chat", "aaaaaaaaaaaaaaaa/lemonade")
    });
    assert_eq!(begun.unwrap(), Begun::Moved);
    let Begun::Run(run) = b
        .store
        .begin_route(effect_of("code", "aaaaaaaaaaaaaaaa/lemonade"))
        .unwrap()
    else {
        panic!("not begun")
    };
    // Reconnects do not add up: one lease per provider, and B is free.
    for _ in 0..5 {
        let again = b
            .store
            .begin_route(effect_of("chat", "aaaaaaaaaaaaaaaa/lemonade"));
        assert_eq!(again.unwrap(), Begun::Busy);
    }
    assert_eq!(b.store.route_doubt("code").unwrap().unwrap().run, run);
    let s = b.sync(&mut gw);
    assert!(s.skipped.iter().all(|s| s.alias == "chat"), "{s:?}");
    assert!(why(&s).contains("without an answer"));
    // Chat waited, code's was settled by the read, embed never noticed.
    assert_eq!(gw.took(), "probe a probe a add a probe b add b");
    assert_eq!(b.sync(&mut gw).created, ["chat"]);
    assert_eq!(gw.serving("chat"), "a");
    // A hanging gateway gets one change per sync, not a storm.
    b.assign("chat", Some(B), 1).unwrap();
    gw.took();
    gw.fault = Fault::Hang;
    let s = b.sync(&mut gw);
    assert!(why(&s).contains("did not take a change"), "{s:?}");
    assert_eq!(gw.took(), "probe b add b");
    assert_eq!(gw.serving("chat"), "a");
    assert_eq!(b.sync(&mut gw).updated, ["chat"]);
}

fn effect_of<'a>(alias: &'a str, provider: &'a str) -> Effect<'a> {
    Effect {
        alias,
        revision: 1,
        provider,
        step: "add none",
        key: alias,
    }
}

#[test]
fn n18_a_restored_file_is_reported_and_the_next_move_passes_it() {
    let (mut b, mut gw) = on_a("n18");
    let older = b.file.clone();
    b.assign("chat", Some(B), 1).unwrap();
    b.sync(&mut gw);
    b.store
        .adopt_routes(&b.file)
        .map(|d| assert!(d.is_empty()))
        .unwrap();
    gw.took();
    // An older file, then one without the alias: B keeps serving.
    for (file, held) in [(older.clone(), 1), (Bindings::new(), 0)] {
        b.file = file;
        let s = b.sync(&mut gw);
        assert!(
            why(&s).contains(&format!("holds revision {held} ")),
            "{s:?}"
        );
        assert_eq!((gw.serving("chat"), gw.took()), ("b".into(), "".into()));
    }
    // The same revision naming another machine is not followed either.
    b.file = older.clone();
    b.file.get_mut("chat").unwrap().revision = 2;
    b.sync(&mut gw);
    assert_eq!(gw.took(), "");
    // Assigned again over the restored file: past both.
    b.file = older;
    assert_eq!(b.assign("chat", Some(A), 1), Ok(3));
    assert_eq!(b.sync(&mut gw).updated, ["chat"]);
    // It holds after a restart too, and an unreadable file changes nothing.
    let mut b = b.restart();
    assert_eq!(b.sync(&mut gw).kept, ["chat"]);
    let offers = Offers {
        reads: &b.reads,
        policies: &|_| None,
        router: None,
    };
    let s = sync(&mut b.store, &mut gw, None, &offers, b.now).unwrap();
    assert_eq!(
        (s.kept, gw.serving("chat")),
        (vec!["chat".into()], "a".into())
    );
}

#[test]
fn an_asleep_target_leaves_the_previous_one_serving() {
    let (mut b, mut gw) = on_a("asleep");
    b.assign("chat", Some(B), 1).unwrap();
    b.reads[1].reading.reachable = false;
    for _ in 0..3 {
        assert!(why(&b.sync(&mut gw)).contains("not answering"));
    }
    assert_eq!((gw.serving("chat"), gw.took()), ("a".into(), "".into()));
    assert_eq!(b.actual("chat"), Some(("a".into(), 1)));
    // It wakes: the move goes on by itself.
    b.reads[1] = offer(B, &["m"]);
    assert_eq!(b.sync(&mut gw).updated, ["chat"]);
    assert_eq!(gw.took(), "probe b add b remove a");
}

#[test]
fn a_restart_in_the_middle_of_a_move_settles_from_the_gateway() {
    for (fault, name) in [(Fault::Lost, "lost"), (Fault::Hang, "hang")] {
        let landed = fault == Fault::Lost;
        let (mut b, mut gw) = on_a(name);
        b.assign("chat", Some(B), 1).unwrap();
        // B's row is sent, nothing answers, and the process ends.
        (gw.fault, gw.dies) = (fault, true);
        assert!(b.sync(&mut gw).error.is_some());
        let run = b.store.route_doubt("chat").unwrap().unwrap().run;
        let mut b = b.restart();
        // The machines' own recovery leaves the run to the writer.
        assert!(b.store.doubts().unwrap().is_empty());
        assert_eq!(b.store.route_doubt("chat").unwrap().unwrap().run, run);
        (gw.dies, gw.dead) = (false, false);
        gw.took();
        assert_eq!(b.sync(&mut gw).updated, ["chat"]);
        let sent = if landed {
            "remove a"
        } else {
            "probe b add b remove a"
        };
        assert_eq!(gw.took(), sent);
        assert_eq!(gw.serving("chat"), "b");
        assert_eq!(b.store.route_doubt("chat").unwrap(), None);
    }
}

#[test]
fn an_add_that_lands_late_is_retired() {
    let (mut b, mut gw) = on_a("late");
    let mut twice = gw.rows[0].clone();
    twice["model_info"]["id"] = "late".into();
    gw.rows.push(twice);
    b.sync(&mut gw);
    assert_eq!(
        (gw.serving("chat"), gw.took()),
        ("a".into(), "remove a".into())
    );
}

#[test]
fn a_first_binding_takes_over_a_row_the_offers_made() {
    let (mut b, mut gw) = (setup("first"), Fake::default());
    b.reads.pop();
    b.file.clear();
    // Nothing bound: the sync serves the offer, asking nothing.
    assert_eq!(b.sync(&mut gw).created, ["m"]);
    assert_eq!(gw.took(), "add a");
    // Bound where it is: rewritten under the binding, with no inference.
    b.assign("m", Some(A), 0).unwrap();
    assert_eq!(b.sync(&mut gw).updated, ["m"]);
    assert_eq!(gw.took(), "add a remove a");
    assert_eq!(b.actual("m"), Some(("a".into(), 1)));
    // Switched off by policy, whatever the binding says.
    let off = Policy {
        offer: Some(false),
        ..Policy::default()
    };
    b.policies.insert("m".into(), off);
    b.sync(&mut gw);
    assert_eq!(gw.took(), "remove a");
    assert_eq!(
        b.store.route("m").unwrap(),
        Some(Bound {
            target: Some((format!("{A}/lemonade"), "m".into())),
            revision: 1
        })
    );
}

// ---- a name with several computers (card 11.8) ----------------------------

const TO: &str = "http://chooser:8480";

/// `chat` given to A and B, by way of the router.
fn on_both(name: &str) -> (House, Fake) {
    let (mut b, gw) = on_a(name);
    b.router = Some(Router {
        url: TO.into(),
        key: "word".into(),
    });
    let mut both = b.file["chat"].clone();
    both.revision += 1;
    both.also = vec![daedalus_controller_core::render::nodes::Computer {
        machine: B.into(),
        kind: "lemonade".into(),
        model: "m".into(),
    }];
    b.file.insert("chat".into(), both);
    (b, gw)
}

#[test]
fn a_name_of_two_computers_goes_by_the_router() {
    let (mut b, mut gw) = on_both("both");
    // The old row answers until the gateway reached the router, and no model
    // is asked for that.
    gw.refuses = Some("down".into());
    assert!(why(&b.sync(&mut gw)).contains("this server did not answer"));
    assert_eq!(
        (gw.serving("chat"), gw.took()),
        ("a".into(), "probe router".into())
    );
    assert_eq!(
        gw.rows[0]["litellm_params"]["api_base"],
        "http://a.lan:8000/api/v1"
    );
    gw.refuses = None;
    assert_eq!(b.sync(&mut gw).updated, ["chat"]);
    assert_eq!(gw.took(), "probe router add a remove a");
    let row = gw.rows[0].clone();
    let to = &row["litellm_params"];
    assert_eq!(to["api_base"], format!("{TO}/chat/v1"));
    assert_eq!(to["api_key"], "word");
    assert_eq!(to["timeout"], 600);
    assert_eq!(to["num_retries"], 0);

    // Asleep, one or both, or not allowed: the row stays, the router says it.
    for n in [0, 1] {
        b.reads[n].reading.reachable = false;
        assert_eq!(b.sync(&mut gw).kept, ["chat"]);
    }
    b.reads[0].provider.offered = false;
    assert_eq!(b.sync(&mut gw).kept, ["chat"]);
    assert_eq!((gw.took(), &gw.rows[0]), (String::new(), &row));

    // Its first computer goes: nothing is asked, and the name stays up.
    let mut one = b.file["chat"].clone();
    one.revision += 1;
    one = one.clone().with(one.also);
    one.wake = true;
    b.file.insert("chat".into(), one);
    assert_eq!(b.sync(&mut gw).updated, ["chat"]);
    assert_eq!(gw.took(), "probe router add b remove a");
    assert_eq!(gw.rows[0]["litellm_params"]["timeout"], 690);
}

#[test]
fn without_the_router_a_name_goes_back_to_its_first_computer() {
    let (mut b, mut gw) = on_both("back");
    b.sync(&mut gw);
    gw.took();
    b.router = None;
    assert_eq!(b.sync(&mut gw).updated, ["chat"]);
    assert_eq!(gw.took(), "probe a add a remove a");
    assert_eq!(
        gw.rows[0]["litellm_params"]["api_base"],
        "http://a.lan:8000/api/v1"
    );
}
