//! Which app a person put on which computer, and the orders that make it so
//! (crate::orders, Daedalus 1.0 card 11.6).
//!
//! **One home.** An app is on one computer, the one a person picked. While it
//! runs there, or its data is there, or an order is on its way that nobody
//! answered, it is put on no other (`put`). Nothing here moves an app.
//!
//! **What is kept** is one private file of the home's, `placed.json`: a row
//! for each app, and in it the last thing a person chose until its computer
//! has done or refused it. A newer choice takes the older one's place, so
//! there is never more than one order for an app. It is on disk before
//! anything is said, and marked as sent before it is: a home cut anywhere
//! says it again, with the same number, and the computer answers it once.
//!
//! **What a person entered** for an app is in that file from the choice until
//! the computer has it, and then here no more.
//!
//! **When.** As soon as the computer is on its line. Who may speak is asked
//! before each order, and the order is signed then, by today's key.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use daedalus_core::meeting::signed::Bytes32;
use daedalus_plan::document::Plan;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::link::Registry;
use super::rotation::Keys;
use crate::line::talk;
use crate::link::wire::NodeState;
use crate::meeting::number;
use crate::net::Sock;
use crate::node::front::line;
use crate::orders::{step, Order, Said, Stand, READY, SAID};
use crate::util::{write_atomic, Access, LockExt, Shutdown};

pub const FILE: &str = "placed.json";
const NUMBER: &str = "order-number";
const LOOK: Duration = Duration::from_millis(300);
/// How long a computer on its line has to take a talk.
const OPEN: Duration = Duration::from_secs(5);
/// One that works on it says so every few seconds.
const QUIET: Duration = Duration::from_secs(30);
/// Between two tries, the shortest and the longest.
const AGAIN: Duration = Duration::from_secs(2);
const AGAIN_MAX: Duration = Duration::from_secs(60);

/// The computer a person picked.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Computer {
    pub id: String,
    pub key: Bytes32,
    pub name: String,
}

/// The last choice for an app, until it is done or refused. No `Debug`: it
/// has what a person entered.
#[derive(Clone, Serialize, Deserialize)]
struct Waiting {
    number: u64,
    sent: bool,
    /// None: it goes.
    put: Option<Plan>,
    delete: bool,
    values: BTreeMap<String, String>,
}

#[derive(Clone, Serialize, Deserialize)]
struct Row {
    name: String,
    on: Computer,
    /// The person whose computers alone it may be on.
    #[serde(default)]
    only: Option<i64>,
    /// It was started there and not taken off.
    runs: bool,
    /// Something it kept may be there.
    data: bool,
    /// The last order it carried out.
    #[serde(default)]
    done: u64,
    /// Which of its secrets a person entered and the computer has.
    #[serde(default)]
    entered: BTreeSet<String>,
    /// What it runs, to see that the catalog has another now (`mark`).
    #[serde(default)]
    mark: String,
    order: Option<Waiting>,
    /// Why the last choice was refused, in the computer's words.
    #[serde(default)]
    refused: Option<String>,
    /// What the computer said beside a yes, or why it is not done yet.
    #[serde(default)]
    said: Option<String>,
}

type Rows = BTreeMap<String, Row>;

/// What a person wants of an app, and how it stands.
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(rename = "PlacedNow"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Now {
    /// Chosen, and its computer does not know it yet.
    Waiting,
    /// Its computer is at it.
    Starting,
    Runs,
    /// Being taken off; waiting for its computer, or at it.
    Leaving,
    /// Off, and what it kept is still there.
    Off,
    /// It was not started, and nothing of it is there.
    Refused,
}

/// A row as the pages read it.
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(rename = "PlacedApp"))]
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Placed {
    pub app: String,
    pub name: String,
    /// The computer's ID and its name.
    pub computer: String,
    pub computer_name: String,
    /// It is not one of the home's computers any more.
    pub gone: bool,
    /// It is on its line now.
    pub reached: bool,
    pub now: Now,
    /// Its data is there.
    pub data: bool,
    /// What it kept goes with it.
    pub deleting: bool,
    /// The computer may have heard the last choice: it can be changed, not
    /// taken back.
    pub sent: bool,
    pub refused: Option<String>,
    pub said: Option<String>,
    pub entered: BTreeSet<String>,
    pub mark: String,
}

pub struct Places {
    dir: PathBuf,
    rows: Mutex<Result<Rows, String>>,
    /// What each app's computer does now, from its last line.
    doing: Mutex<BTreeMap<String, String>>,
}

/// An app to put on a computer.
pub struct Put {
    pub app: String,
    pub on: Computer,
    /// A plan with that app alone.
    pub plan: Plan,
    /// What a person entered, by the secret's name: `NAME=value` lines.
    pub values: BTreeMap<String, String>,
    /// The person whose computers alone may have it.
    pub only: Option<i64>,
}

/// What an app runs, short.
pub fn mark(plan: &Plan, app: &str) -> String {
    let text = serde_json::to_vec(&plan.apps.get(app)).unwrap_or_default();
    hex::encode(&Sha256::digest(text)[..8])
}

fn read(dir: &Path) -> Result<Rows, String> {
    match std::fs::read(dir.join(FILE)) {
        Ok(text) => serde_json::from_slice(&text).map_err(|e| {
            format!("Which app is on which computer cannot be read, so nothing is changed: {e}.")
        }),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Rows::new()),
        Err(e) => Err(format!(
            "Which app is on which computer cannot be read, so nothing is changed: {e}."
        )),
    }
}

/// The rows, where they could be read.
struct Held<'a>(MutexGuard<'a, Result<Rows, String>>);
impl Held<'_> {
    fn rows(&self) -> Result<&Rows, String> {
        self.0.as_ref().map_err(Clone::clone)
    }
}

impl Places {
    pub fn open(dir: &Path) -> Arc<Self> {
        let rows = read(dir);
        if let Err(e) = &rows {
            tracing::error!(error = %e, "placed");
        }
        Arc::new(Self {
            dir: dir.into(),
            rows: Mutex::new(rows),
            doing: Mutex::default(),
        })
    }

    fn held(&self) -> Held<'_> {
        Held(self.rows.lock_ok())
    }

    /// On disk, and then so.
    fn keep(&self, held: &mut Held, rows: Rows) -> Result<(), String> {
        step();
        let text = serde_json::to_vec(&rows).map_err(|e| e.to_string())?;
        write_atomic(&self.dir.join(FILE), &text, Access::Private)
            .map_err(|e| format!("The choice was not kept: {e}."))?;
        step();
        *held.0 = Ok(rows);
        Ok(())
    }

    fn next(&self) -> Result<u64, String> {
        number::next(&self.dir.join(NUMBER)).map_err(|e| format!("{e:#}"))
    }

    /// Put an app on a computer, or again on the one it is on.
    pub fn put(&self, registry: &Registry, put: Put) -> Result<(), String> {
        if let Some(why) = foreign(registry, put.only, &put.on) {
            return Err(why);
        }
        let app = put.plan.apps.get(&put.app).ok_or("no such app")?;
        let mut held = self.held();
        let mut rows = held.rows()?.clone();
        let had = rows.get(&put.app);
        if let Some(had) = had.filter(|r| r.on.key != put.on.key) {
            let on = &had.on.name;
            let on_its_way = had.order.as_ref().is_some_and(|o| o.sent);
            if had.runs || had.data || on_its_way {
                return Err(format!(
                    "{} is on {on}, and so is its data. It stays there: Daedalus cannot move it yet.",
                    had.name
                ));
            }
        }
        let had = had.filter(|r| r.on.key == put.on.key);
        let number = self.next()?;
        let mut plan = put.plan.clone();
        // It rises with every choice, so an older copy is known as one.
        plan.homes.insert(put.app.clone(), number as u32);
        let row = Row {
            name: app.name.clone(),
            only: put.only,
            runs: had.is_some_and(|r| r.runs),
            data: had.is_some_and(|r| r.data),
            done: had.map_or(0, |r| r.done),
            entered: had.map(|r| r.entered.clone()).unwrap_or_default(),
            mark: mark(&put.plan, &put.app),
            on: put.on,
            order: Some(Waiting {
                number,
                sent: false,
                put: Some(plan),
                delete: false,
                values: put.values,
            }),
            refused: None,
            said: None,
        };
        rows.insert(put.app, row);
        self.keep(&mut held, rows)
    }

    /// Take an app off its computer; with `delete`, what it kept goes too.
    /// A choice that no computer heard is only taken back.
    pub fn take_off(&self, app: &str, delete: bool) -> Result<(), String> {
        let mut held = self.held();
        let mut rows = held.rows()?.clone();
        let row = rows
            .get_mut(app)
            .ok_or("This app is on no other computer.")?;
        let heard = row.order.as_ref().is_some_and(|o| o.sent);
        (row.refused, row.said) = (None, None);
        if row.runs || heard || (row.data && delete) {
            row.order = Some(Waiting {
                number: self.next()?,
                sent: false,
                put: None,
                delete,
                values: BTreeMap::new(),
            });
        } else if row.data {
            row.order = None;
        } else {
            rows.remove(app);
        }
        self.keep(&mut held, rows)
    }

    /// Forget an app whose computer left the home: it can be put on another
    /// one, where it starts empty.
    pub fn forget(&self, registry: &Registry, app: &str) -> Result<(), String> {
        let mut held = self.held();
        let mut rows = held.rows()?.clone();
        let row = rows.get(app).ok_or("This app is on no other computer.")?;
        if called(registry, &row.on).is_some() {
            return Err(format!(
                "{} is still one of your computers. Take {} off it instead.",
                row.on.name, row.name
            ));
        }
        rows.remove(app);
        self.keep(&mut held, rows)
    }

    /// Every app that is, or is to be, on another computer.
    pub fn all(&self, registry: &Registry) -> Result<Vec<Placed>, String> {
        let rows = self.held().rows()?.clone();
        let doing = self.doing.lock_ok().clone();
        let line = registry.line();
        let row = |(app, r): (String, Row)| {
            let name = called(registry, &r.on);
            let at_it = doing.get(&app).cloned();
            let now = match &r.order {
                Some(o) if o.put.is_none() => Now::Leaving,
                Some(_) if at_it.is_some() => Now::Starting,
                Some(_) => Now::Waiting,
                None if r.runs => Now::Runs,
                None if r.data => Now::Off,
                None => Now::Refused,
            };
            Placed {
                gone: name.is_none(),
                computer_name: name.unwrap_or_else(|| r.on.name.clone()),
                reached: line.as_ref().is_some_and(|l| l.held(&r.on.key.0).is_some()),
                computer: r.on.id,
                name: r.name,
                now,
                data: r.data,
                deleting: r.order.as_ref().is_some_and(|o| o.delete),
                sent: r.order.as_ref().is_some_and(|o| o.sent),
                refused: r.refused,
                said: at_it.or(r.said),
                entered: r.entered,
                mark: r.mark,
                app,
            }
        };
        Ok(rows.into_iter().map(row).collect())
    }

    /// The first order of each computer that has one: an older one is said
    /// before a newer one, or it would never be taken.
    fn due(&self) -> Vec<(String, Row)> {
        let held = self.held();
        let mut due: BTreeMap<[u8; 32], (u64, String, Row)> = BTreeMap::new();
        for (app, row) in held.rows().into_iter().flatten() {
            let Some(order) = &row.order else { continue };
            let first = due.get(&row.on.key.0);
            if first.is_none_or(|(number, ..)| order.number < *number) {
                due.insert(row.on.key.0, (order.number, app.clone(), row.clone()));
            }
        }
        due.into_values().map(|(_, app, row)| (app, row)).collect()
    }

    /// Change the row whose order has this number, if it still is its order.
    fn change(&self, app: &str, number: u64, how: impl FnOnce(&mut Row) -> bool) -> bool {
        let mut held = self.held();
        let Ok(mut rows) = held.rows().cloned() else {
            return false;
        };
        let Some(row) = rows.get_mut(app) else {
            return false;
        };
        if row.order.as_ref().map(|o| o.number) != Some(number) {
            return false;
        }
        if !how(row) {
            rows.remove(app);
        }
        match self.keep(&mut held, rows) {
            Ok(()) => true,
            Err(e) => {
                tracing::warn!(error = %e, "placed");
                false
            }
        }
    }

    /// The computer's last word on an order.
    fn settle(&self, app: &str, said: Said) {
        let kept = said.kept.contains(app);
        self.change(app, said.number, |row| {
            let words = Some(said.said).filter(|s| !s.is_empty());
            match (said.stand, &row.order) {
                (Stand::Doing, _) => {}
                (Stand::Later, _) => row.said = words,
                (Stand::Done, Some(order)) => {
                    row.runs = order.put.is_some();
                    row.done = said.number;
                    row.data = row.runs || kept;
                    if row.runs {
                        row.entered.extend(order.values.keys().cloned());
                    }
                    if !row.data {
                        return false;
                    }
                    (row.order, row.said, row.refused) = (None, words, None);
                }
                (Stand::Refused | Stand::Old, _) => {
                    if said.stand == Stand::Refused {
                        row.data = row.runs || kept;
                    }
                    (row.order, row.said, row.refused) = (None, None, words);
                }
                (Stand::Done, None) => {}
            }
            true
        });
    }

    /// What a person took off at the computer itself: `left`, each app with the
    /// last order that computer had then, and those whose data is still there.
    pub fn left_there(&self, computer: &[u8; 32], left: &BTreeMap<String, u64>, kept: &[String]) {
        let mut held = self.held();
        let Ok(mut rows) = held.rows().cloned() else {
            return;
        };
        let mut changed = false;
        rows.retain(|app, row| {
            let since = left.get(app).is_some_and(|number| *number >= row.done);
            if !since || !row.runs || row.order.is_some() || row.on.key.0 != *computer {
                return true;
            }
            tracing::info!(app, computer = %row.on.id, "placed: taken off at its computer");
            (row.runs, row.data, row.said) = (false, kept.contains(app), None);
            changed = true;
            row.data
        });
        if changed {
            if let Err(e) = self.keep(&mut held, rows) {
                tracing::warn!(error = %e, "placed");
            }
        }
    }

    /// What the computers say was taken off at them.
    fn hear(&self, registry: &Registry) {
        for node in registry.list() {
            let apps = node.status.as_ref().and_then(|s| s.containers.as_ref());
            let Some(apps) = apps.filter(|c| !c.left.is_empty()) else {
                continue;
            };
            let key = hex::decode(&node.public_key).ok();
            if let Some(key) = key.and_then(|k| k.try_into().ok()) {
                self.left_there(&key, &apps.left, &apps.kept);
            }
        }
    }

    /// Says one order, and hears what becomes of it.
    fn say(&self, registry: &Registry, keys: &Keys, app: &str, row: &Row) -> Result<()> {
        let order = row.order.as_ref().context("no order")?;
        let line_to = registry.line().context("no line here")?;
        let held = line_to.held(&row.on.key.0).context("not on its line")?;
        let mut sock = Sock::Line(held.open(talk::RUN, OPEN)?);
        let ready = line(&mut sock, SAID, OPEN).context("it takes no orders")?;
        anyhow::ensure!(ready == READY, "it takes no orders this home can say");
        let number = order.number;
        if !order.sent {
            let sent = self.change(app, number, |row| {
                if let Some(order) = &mut row.order {
                    order.sent = true;
                }
                row.data |= order.put.is_some();
                true
            });
            anyhow::ensure!(sent, "it was changed meanwhile");
        }
        let only = |app: &str| BTreeSet::from([app.to_string()]);
        let none = BTreeSet::new;
        let nothing = || Plan {
            version: daedalus_plan::document::VERSION,
            machine: row.on.name.clone(),
            homes: BTreeMap::new(),
            timezone: None,
            apps: BTreeMap::new(),
        };
        let home = keys.forward();
        let values = Some((app.to_string(), order.values.clone()));
        let text = Order {
            by: Bytes32(*home.public_key().as_bytes()),
            number,
            put: serde_json::to_value(order.put.clone().unwrap_or_else(nothing))?,
            going: if order.put.is_none() {
                only(app)
            } else {
                none()
            },
            delete: if order.delete { only(app) } else { none() },
            values: values.filter(|(_, v)| !v.is_empty()).into_iter().collect(),
        }
        .sign(&home, &row.on.key.0)?;
        sock.set_write_timeout(Some(QUIET))?;
        step();
        sock.write_all(text.as_bytes())?;
        sock.write_all(b"\n")?;
        drop(text);
        step();
        loop {
            let said: Said = serde_json::from_str(&line(&mut sock, SAID, QUIET)?)?;
            anyhow::ensure!(said.number == number, "an answer to another order");
            step();
            if said.stand == Stand::Doing {
                self.doing.lock_ok().insert(app.into(), said.said);
                continue;
            }
            tracing::info!(app, number, stand = ?said.stand, computer = %row.on.id, "placed");
            let later = said.stand == Stand::Later;
            self.settle(app, said);
            anyhow::ensure!(!later, "not now");
            return Ok(());
        }
    }

    /// Says what is due, until `stop`.
    pub fn start(self: &Arc<Self>, registry: Weak<Registry>, keys: Arc<Keys>, stop: Shutdown) {
        type Tries = BTreeMap<[u8; 32], (Instant, Duration)>;
        /// A computer that is being spoken to is not spoken to twice.
        struct Talking {
            now: Mutex<BTreeSet<[u8; 32]>>,
            tries: Mutex<Tries>,
        }
        let talking = Arc::new(Talking {
            now: Mutex::default(),
            tries: Mutex::default(),
        });
        let this = self.clone();
        let run = move || {
            let mut heard = Instant::now();
            while !stop.wait(LOOK) {
                let Some(registry) = registry.upgrade() else {
                    return;
                };
                if heard.elapsed() >= AGAIN {
                    heard = Instant::now();
                    this.hear(&registry);
                }
                for (app, row) in this.due() {
                    let key = row.on.key.0;
                    let line = registry.line();
                    if line.is_none_or(|l| l.held(&key).is_none()) {
                        // Back on its line, it hears it at once.
                        talking.tries.lock_ok().remove(&key);
                        continue;
                    }
                    let waits = talking.tries.lock_ok().get(&key).copied();
                    if waits.is_some_and(|(at, wait)| at.elapsed() < wait)
                        || foreign(&registry, row.only, &row.on).is_some()
                        || !registry.may_speak(&key)
                        || !talking.now.lock_ok().insert(key)
                    {
                        continue;
                    }
                    let (this, registry) = (this.clone(), registry.clone());
                    let (keys, all) = (keys.clone(), talking.clone());
                    let say = move || {
                        let said = this.say(&registry, &keys, &app, &row);
                        this.doing.lock_ok().remove(&app);
                        let mut tries = all.tries.lock_ok();
                        if let Err(e) = said {
                            tracing::info!(app, computer = %row.on.id, error = format!("{e:#}"), "placed: said again later");
                            let wait = tries.get(&key).map_or(AGAIN, |(_, w)| *w * 2);
                            tries.insert(key, (Instant::now(), wait.min(AGAIN_MAX)));
                        } else {
                            tries.remove(&key);
                        }
                        drop(tries);
                        all.now.lock_ok().remove(&key);
                    };
                    let spawned = std::thread::Builder::new().name("order".into()).spawn(say);
                    if spawned.is_err() {
                        talking.now.lock_ok().remove(&key);
                    }
                }
            }
        };
        if let Err(e) = std::thread::Builder::new().name("orders".into()).spawn(run) {
            tracing::error!(error = %e, "placed: no thread, so no app is sent anywhere");
        }
    }
}

/// Why this computer may not have an app that is one person's alone.
fn foreign(registry: &Registry, only: Option<i64>, on: &Computer) -> Option<String> {
    let only = only?;
    (registry.owner_of(&on.key.0) != Some(only)).then(|| {
        format!(
            "This app is private: it runs only on the computers of the person it belongs to, and {} is someone else's.",
            on.name
        )
    })
}

/// What a computer of the home is called today; None when it left.
fn called(registry: &Registry, on: &Computer) -> Option<String> {
    let mut all = registry.list().into_iter();
    let key = hex::encode(on.key.0);
    let there = all.find(|n| n.public_key.eq_ignore_ascii_case(&key));
    let there = there.filter(|n| matches!(n.state, NodeState::Approved))?;
    Some(registry.node_name(&there.id).unwrap_or(on.name.clone()))
}
