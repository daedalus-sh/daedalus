//! Orders from the home (crate::orders), at the computer that carries them
//! out.
//!
//! **Whose.** Signed for this computer by the key that holds the home's
//! settings, as this computer knows it (node/who.rs). A home that no longer
//! holds them is not listened to, whatever it can still sign.
//!
//! **What was meant is on disk first** (`Kept`): the values where the app's
//! secrets are, then the order, then the work, then the answer. An agent cut
//! anywhere finds the order at its next start and carries it out again, which
//! starts nothing twice (`Containers::carry`). The home asks again until it
//! has the answer, and gets the one that is kept.
//!
//! **The owner's word.** Nothing is run while apps are off here, and an order
//! never turns them on. What the home put here comes back when they are
//! turned on again (`Kept::runs`); that goes with the home (`forget`).

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

use daedalus_core::net::line::Stream;
use daedalus_plan::document::Plan;
use serde::{Deserialize, Serialize};

use crate::core::shared::Shared;
use crate::net::Sock;
use crate::node::containers::{self, Ask, Carry};
use crate::node::front::{line, one_line};
use crate::orders::{step, Order, Said, Stand, ORDER, READY};
use crate::util::{write_atomic, Access, LockExt, Shutdown};

pub const FILE: &str = "orders.json";
const LOOK: Duration = Duration::from_millis(300);
/// How often a home that waits hears that it is still being done.
const ALIVE: Duration = Duration::from_secs(5);
/// How long the home has to say its order.
const SAY: Duration = Duration::from_secs(60);
/// An order that is cut this often is given up.
const TRIES: u32 = 3;

const OFF: &str = "Its owner did not let it run apps. That is turned on at the computer itself.";

/// What the orders ask of this computer.
pub trait Runs: Send + Sync {
    /// Its owner lets it run apps; since when.
    fn on(&self) -> Option<SystemTime>;
    /// It can take something to do now.
    fn free(&self) -> bool;
    fn ask(&self, carry: Carry) -> Result<u32, String>;
    /// What became of it, once it is done.
    fn answer(&self, id: u32) -> Option<(bool, String)>;
    fn doing(&self) -> Option<String>;
    /// It looked, and runs no app at all.
    fn bare(&self) -> bool;
    /// Keep a value; whether there was none before.
    fn put_secret(&self, app: &str, name: &str, lines: &str) -> Result<bool, String>;
    fn drop_secret(&self, app: &str, name: &str);
    /// The app has folders here.
    fn keeps(&self, app: &str) -> bool;
}

/// The containers here.
pub struct Here(pub Arc<Shared>);

impl Runs for Here {
    fn on(&self) -> Option<SystemTime> {
        containers::said_on()
    }
    fn free(&self) -> bool {
        self.0.containers.free()
    }
    fn ask(&self, carry: Carry) -> Result<u32, String> {
        self.0.containers.ask(Ask::Carry(carry))
    }
    fn answer(&self, id: u32) -> Option<(bool, String)> {
        let report = self.0.containers.get().filter(|r| r.doing.is_none())?;
        let last = report.last.filter(|l| l.id == id)?;
        Some((last.ok, last.said))
    }
    fn doing(&self) -> Option<String> {
        self.0.containers.get()?.doing
    }
    fn bare(&self) -> bool {
        self.free()
            && (self.0.containers.get()).is_some_and(|r| r.problem.is_none() && r.apps.is_empty())
    }
    fn put_secret(&self, app: &str, name: &str, lines: &str) -> Result<bool, String> {
        let new = containers::secret(app, name)?.is_none();
        containers::put_secret(app, name, lines).map(|()| new)
    }
    fn drop_secret(&self, app: &str, name: &str) {
        containers::drop_secret(app, name);
    }
    fn keeps(&self, app: &str) -> bool {
        containers::keeps(app)
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct Doing {
    carry: Carry,
    tries: u32,
    /// The values that came with it and were not here before, by app and
    /// name: gone again when it is refused.
    brought: Vec<(String, String)>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    /// The last order that was taken.
    number: u64,
    /// What it asks, until it has an answer.
    doing: Option<Doing>,
    answer: Option<(Stand, String)>,
    /// The apps it named.
    apps: BTreeSet<String>,
    /// What the home put here and did not take off.
    runs: Option<Plan>,
    /// Of those, what a person took off here, each with the last order there
    /// was: the home hears it with how this computer is (`left_here`).
    left: BTreeMap<String, u64>,
}

pub struct Orders {
    dir: PathBuf,
    /// This computer's key.
    me: [u8; 32],
    runs: Box<dyn Runs>,
    now: Mutex<Result<Kept, String>>,
}

/// The home is gone (containers/mod.rs): nothing of its orders stays. The
/// file goes, and the running `Orders` reads that there is none.
pub fn forget(dir: &Path) {
    let _ = std::fs::remove_file(dir.join(FILE));
    if let Some(orders) = HERE.get().filter(|o| o.dir == dir) {
        *orders.now.lock_ok() = Ok(Kept::default());
    }
}

/// A person takes `app` off here (containers/goes.rs). What the home put here
/// is not started again without a new order.
pub fn left(app: &str) -> Result<(), String> {
    if let Some(orders) = HERE.get() {
        return orders.left(app);
    }
    // Before the home was listened to: `open` reads what is written now.
    let dir = containers::dir();
    match read(&dir).ok().and_then(|kept| without(&kept, app)) {
        Some(next) => write(&dir, &next),
        None => Ok(()),
    }
}

/// What a person took off here of what the home put, for the home.
pub fn left_here() -> BTreeMap<String, u64> {
    let Some(orders) = HERE.get() else {
        return BTreeMap::new();
    };
    let now = orders.now.lock_ok();
    now.as_ref().map(|k| k.left.clone()).unwrap_or_default()
}
static HERE: OnceLock<Arc<Orders>> = OnceLock::new();

/// A name a file can have.
fn plain(name: &str) -> bool {
    let fine = |b: u8| b.is_ascii_alphanumeric() || b"-_".contains(&b);
    (1..=64).contains(&name.len()) && name.bytes().all(fine)
}

fn read(dir: &Path) -> Result<Kept, String> {
    match std::fs::read(dir.join(FILE)) {
        Ok(b) => serde_json::from_slice(&b)
            .map_err(|e| format!("its record of what it was asked cannot be read: {e}")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Kept::default()),
        Err(e) => Err(format!("its record of what it was asked: {e}")),
    }
}

fn write(dir: &Path, kept: &Kept) -> Result<(), String> {
    let text = serde_json::to_vec(kept).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(dir)
        .and_then(|()| write_atomic(&dir.join(FILE), &text, Access::Private))
        .map_err(|e| format!("the order was not kept: {e}"))
}

/// What there is once a person took `app` off here; None when the home did not
/// put it here.
fn without(kept: &Kept, app: &str) -> Option<Kept> {
    let mut next = kept.clone();
    let plan = next.runs.as_mut()?;
    plan.apps.remove(app)?;
    plan.homes.remove(app);
    next.left.insert(app.into(), kept.number);
    Some(next)
}

impl Orders {
    pub fn open(dir: PathBuf, me: [u8; 32], runs: Box<dyn Runs>) -> Arc<Self> {
        let now = Mutex::new(read(&dir));
        Arc::new(Self { dir, me, runs, now })
    }

    /// Those of this computer's containers.
    pub fn here(shared: &Arc<Shared>, me: [u8; 32]) -> Arc<Self> {
        let open = || Self::open(containers::dir(), me, Box::new(Here(shared.clone())));
        HERE.get_or_init(open).clone()
    }

    fn keep(&self, kept: &Kept) -> Result<(), String> {
        step();
        write(&self.dir, kept)?;
        step();
        Ok(())
    }

    /// `app` was taken off by a person here. A record that cannot be read
    /// starts nothing either.
    pub fn left(&self, app: &str) -> Result<(), String> {
        let mut now = self.now.lock_ok();
        let Ok(kept) = &mut *now else { return Ok(()) };
        if let Some(next) = without(kept, app) {
            self.keep(&next)?;
            *kept = next;
        }
        Ok(())
    }

    /// An order as it came, from the home whose key is `holder`.
    pub fn take(&self, text: &str, holder: Option<[u8; 32]>) -> Option<Said> {
        let order = match Order::open(text, &self.me) {
            Ok(o) => o,
            Err(e) => {
                tracing::warn!(error = format!("{e:#}"), "orders: not one");
                return None;
            }
        };
        let number = order.number;
        let say = |stand, said: &str| {
            Some(Said {
                number,
                stand,
                said: said.into(),
                kept: BTreeSet::new(),
            })
        };
        if holder != Some(order.by.0) {
            tracing::warn!(
                number,
                "orders: signed by a key that does not hold the settings"
            );
            return say(
                Stand::Later,
                "It listens to another home, or does not know this one's new key yet.",
            );
        }
        let mut now = self.now.lock_ok();
        let kept = match &mut *now {
            Ok(kept) => kept,
            Err(why) => return say(Stand::Refused, &format!("{why}.")),
        };
        if number < kept.number {
            return say(
                Stand::Old,
                "It was asked something newer since. Nothing was changed.",
            );
        }
        if number == kept.number {
            return Some(self.stands(kept));
        }
        if kept.doing.is_some() {
            return say(
                Stand::Later,
                "It is still busy with what it was asked before.",
            );
        }
        let mut next = Kept {
            number,
            doing: None,
            answer: None,
            apps: BTreeSet::new(),
            runs: kept.runs.clone(),
            left: kept.left.clone(),
        };
        let asks = self.may(&order);
        if let Ok(carry) = &asks {
            let all = carry.put.apps.keys().chain(&carry.going);
            next.apps = all.chain(&carry.delete).cloned().collect();
            // A newer word of the home on them.
            next.left.retain(|app, _| !next.apps.contains(app));
        }
        let refused = match asks {
            Ok(carry) if self.runs.on().is_some() => match self.values(&order) {
                Ok(brought) => {
                    next.doing = Some(Doing {
                        carry,
                        tries: 0,
                        brought,
                    });
                    None
                }
                Err(why) => Some(why),
            },
            Ok(carry) if !carry.put.apps.is_empty() => Some(OFF.into()),
            // Its folders are the apps' user's, who is only there with apps on.
            Ok(carry) if !carry.delete.is_empty() => {
                return say(
                    Stand::Later,
                    "Its data is deleted when that computer may run apps again.",
                );
            }
            Ok(carry) => {
                next.runs = after(next.runs, &carry);
                next.answer = Some((Stand::Done, String::new()));
                None
            }
            Err(why) => Some(why),
        };
        if let Some(why) = refused {
            next.answer = Some((Stand::Refused, why));
        }
        if let Err(why) = self.keep(&next) {
            return say(Stand::Later, &why);
        }
        tracing::info!(number, "orders: one from the home");
        *kept = next;
        Some(self.stands(kept))
    }

    /// What the order asks, when it is one that can be asked at all.
    fn may(&self, order: &Order) -> Result<Carry, String> {
        let put = Plan::read(&order.put)
            .map_err(|e| format!("{e}. Daedalus there may be older than at home."))?;
        let of_values = order.values.iter();
        let of_values = of_values.flat_map(|(app, v)| std::iter::once(app).chain(v.keys()));
        let mut names = put.apps.keys().chain(&order.going).chain(&order.delete);
        if !names.all(|n| plain(n)) || !of_values.into_iter().all(|n| plain(n)) {
            return Err("the order names what cannot be an app".into());
        }
        if !order.values.keys().all(|app| put.apps.contains_key(app)) {
            return Err("the order has values for an app it does not name".into());
        }
        Ok(Carry {
            fresh: {
                let new = |app: &&String| !self.runs.keeps(app);
                put.apps.keys().filter(new).cloned().collect()
            },
            put,
            going: order.going.clone(),
            delete: order.delete.clone(),
        })
    }

    /// The values, where the app's secrets are.
    fn values(&self, order: &Order) -> Result<Vec<(String, String)>, String> {
        let mut brought = Vec::new();
        for (app, values) in &order.values {
            for (name, lines) in values {
                step();
                if self.runs.put_secret(app, name, lines)? {
                    brought.push((app.clone(), name.clone()));
                }
            }
        }
        Ok(brought)
    }

    /// How the last order stands.
    fn stands(&self, kept: &Kept) -> Said {
        let (stand, said) = kept.answer.clone().unwrap_or_else(|| {
            let doing = self.runs.doing();
            (Stand::Doing, doing.unwrap_or_else(|| "Waiting".into()))
        });
        Said {
            number: kept.number,
            kept: match stand {
                Stand::Doing => BTreeSet::new(),
                _ => {
                    let keeps = |app: &&String| self.runs.keeps(app);
                    kept.apps.iter().filter(keeps).cloned().collect()
                }
            },
            stand,
            said,
        }
    }

    /// The home opened a talk: its order, and how it stands until it is done.
    pub fn talk(&self, talk: Stream, holder: Option<[u8; 32]>) {
        let mut sock = Sock::Line(talk);
        let _ = sock.set_write_timeout(Some(SAY));
        if writeln!(sock, "{READY}").is_err() {
            return;
        }
        let Ok(text) = line(&mut sock, ORDER, SAY) else {
            return;
        };
        let Some(mut said) = self.take(&text, holder) else {
            return;
        };
        drop(text);
        let number = said.number;
        loop {
            step();
            if sock.write_all(&one_line(&said)).is_err() || said.stand != Stand::Doing {
                return;
            }
            let since = Instant::now();
            loop {
                std::thread::sleep(LOOK);
                let now = match &*self.now.lock_ok() {
                    Ok(kept) if kept.number == number => self.stands(kept),
                    _ => return,
                };
                if now != said || since.elapsed() >= ALIVE {
                    said = now;
                    break;
                }
            }
        }
    }

    /// The order is done, or will not be.
    fn finish(&self, number: u64, ok: bool, said: String) {
        let mut now = self.now.lock_ok();
        let Ok(kept) = &mut *now else { return };
        let Some(doing) = kept.doing.clone().filter(|_| kept.number == number) else {
            return;
        };
        let mut next = kept.clone();
        next.doing = None;
        if ok {
            next.runs = after(next.runs, &doing.carry);
            next.answer = Some((Stand::Done, said));
        } else {
            next.answer = Some((Stand::Refused, said));
        }
        // The answer first: cut in between, a value nobody uses stays.
        match self.keep(&next) {
            Ok(()) => *kept = next,
            Err(e) => {
                tracing::warn!(error = %e, "orders");
                return;
            }
        }
        if !ok {
            for (app, name) in &doing.brought {
                self.runs.drop_secret(app, name);
            }
        }
    }

    /// Carries out what was taken, and what an agent before this one left.
    pub fn run(&self, stop: &Shutdown) {
        // The order it was asked for, and the runner's number of it.
        let mut asked: Option<(u64, u32)> = None;
        // The switch it brought the home's apps back for.
        let mut brought_back = None;
        while !stop.wait(LOOK) {
            let kept = match &*self.now.lock_ok() {
                Ok(kept) => kept.clone(),
                Err(_) => continue,
            };
            let on = self.runs.on();
            let Some(doing) = kept.doing else {
                asked = None;
                let runs = kept.runs.filter(|p| !p.apps.is_empty());
                if let Some(put) = runs.filter(|_| on.is_some() && brought_back != on) {
                    if self.runs.free() {
                        if self.runs.bare() {
                            let carry = Carry {
                                put,
                                going: Default::default(),
                                delete: Default::default(),
                                fresh: Default::default(),
                            };
                            tracing::info!("orders: the home's apps are started again");
                            let _ = self.runs.ask(carry);
                        }
                        brought_back = on;
                    }
                }
                continue;
            };
            if on.is_none() {
                self.finish(kept.number, false, OFF.into());
                continue;
            }
            match asked.filter(|(number, _)| *number == kept.number) {
                Some((_, id)) => {
                    if let Some((ok, said)) = self.runs.answer(id) {
                        // The agent goes, and the order stays for the next one.
                        if !stop.is_stopped() {
                            self.finish(kept.number, ok, said);
                        }
                        asked = None;
                    }
                }
                None if !self.runs.free() => {}
                None if doing.tries >= TRIES => {
                    let why = "It was cut off three times while it started. Try it again.";
                    self.finish(kept.number, false, why.into());
                }
                None => {
                    if !self.count(kept.number) {
                        continue;
                    }
                    match self.runs.ask(doing.carry) {
                        Ok(id) => asked = Some((kept.number, id)),
                        Err(why) => self.finish(kept.number, false, why),
                    }
                }
            }
        }
    }

    /// One more try, on disk before it is one.
    fn count(&self, number: u64) -> bool {
        let mut now = self.now.lock_ok();
        let Ok(kept) = &mut *now else { return false };
        let mut next = kept.clone();
        match &mut next.doing {
            Some(doing) if kept.number == number => doing.tries += 1,
            _ => return false,
        }
        let done = self.keep(&next).is_ok();
        if done {
            *kept = next;
        }
        done
    }
}

/// What the home has here once `carry` is done.
fn after(runs: Option<Plan>, carry: &Carry) -> Option<Plan> {
    let mut all = carry.put.clone();
    for (id, app) in runs.iter().flat_map(|p| &p.apps) {
        if !carry.going.contains(id) {
            all.apps.entry(id.clone()).or_insert_with(|| app.clone());
        }
    }
    for (thing, number) in runs.iter().flat_map(|p| &p.homes) {
        if !carry.going.contains(thing) {
            all.homes.entry(thing.clone()).or_insert(*number);
        }
    }
    (!all.apps.is_empty()).then_some(all)
}
