//! The models of a home that a computer keeps itself (card 11.11): which there
//! are, on which computer, and the way to each. Which computer answers is
//! controller/models.rs's to choose, as on a server; there is no LiteLLM here.
//!
//! **A name** is a model's own without its packaging words, so nobody has to
//! give one. The same name on two computers is one model with two computers.
//!
//! **Allowed** is the one switch of each computer ("Run models"), asked there.
//! Nothing else is kept about it here.
//!
//! **What a computer had** is remembered, so that one that is asleep, or says
//! no, or lost a model, is said by its name and not as a name nobody knows.
//!
//! No computer is woken and no outside service is asked: nobody can switch
//! that on without the pages of a server.

use std::collections::BTreeMap;
use std::net::{SocketAddr, TcpStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use daedalus_controller_core::litellm::{default_alias, node_reading, Provider, Read, STALE_MS};
use daedalus_controller_core::models::{able, Candidate, Live, Not};
use daedalus_controller_core::render::nodes::BOX;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::api::wire::NodeSummary;
use crate::controller::link::Registry;
use crate::controller::models::{by_line, Caller, Limits, Outside, Router, Seen, Way, World};
use crate::core::allow::Entry;
use crate::core::facts::hostname;
use crate::core::shared::Shared;
use crate::line::talk;
use crate::link::wire::{NodeKind, NodeState};
use crate::net::Sock;
use crate::node::models::LEMONADE;
use crate::node::providers::{lemonade_port, ProviderReport};
use crate::node::{asks, permit};

use crate::util::{write_atomic, Access, LockExt};

const PATH: &str = "/api/v1";
/// How long a computer has to take a request.
const WAY: Duration = Duration::from_millis(1500);
const DIAL: Duration = Duration::from_secs(2);
/// How often what the computers have is remembered, with nobody asking.
const LEARN: Duration = Duration::from_secs(20);
/// Models remembered of one computer.
const MOST: usize = 400;

/// What the page shows: every computer that could answer.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Models {
    /// Where a program of the owner's asks, on this computer.
    pub address: Option<String>,
    pub computers: Vec<ModelsAt>,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelsAt {
    pub name: String,
    /// The one this page is on: its switch is here.
    pub here: bool,
    pub allows: bool,
    /// By the names an app shows.
    pub models: Vec<String>,
    /// Why none of them answers now, and what to do.
    pub why: Option<String>,
}

/// A model a computer has, or had.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Kept {
    mode: String,
    #[serde(default)]
    gone: bool,
}
/// By model ID.
type Had = BTreeMap<String, Kept>;

/// A computer as it is known at this moment.
struct One {
    id: String,
    name: String,
    key: Option<[u8; 32]>,
    live: Live,
    read: Read,
    /// When it said so, in milliseconds.
    reported: Option<f64>,
    had: Had,
}

/// The name of each model of a computer: its own ID where two would share one.
fn named(had: &Had) -> Vec<(String, &str, &Kept)> {
    let alias = |id: &String| Some(default_alias(id)).filter(|a| !a.is_empty());
    let mut all: Vec<(String, &str, &Kept)> = vec![];
    // One it has comes before one it had.
    for gone in [false, true] {
        let some: Vec<_> = had.iter().filter(|(_, k)| k.gone == gone).collect();
        for (id, kept) in &some {
            let its = alias(id);
            let shared = its.is_none()
                || some.iter().filter(|(o, _)| alias(o) == its).count() > 1
                || all.iter().any(|(n, ..)| Some(n) == its.as_ref());
            let name = its.filter(|_| !shared).unwrap_or_else(|| (*id).clone());
            all.push((name, id, kept));
        }
    }
    all
}

/// What it says now, over what it said before.
fn learn(had: &mut Had, read: &Read) {
    if !read.reading.reachable {
        return;
    }
    let now: Had = (read.reading.models.iter().filter(|m| m.downloaded))
        .take(MOST)
        .map(|m| {
            let mode = m.mode.clone();
            (m.id.clone(), Kept { mode, gone: false })
        })
        .collect();
    had.retain(|id, _| !now.contains_key(id));
    had.values_mut().for_each(|k| k.gone = true);
    while had.len() + now.len() > MOST && had.pop_first().is_some() {}
    had.extend(now);
}

impl One {
    fn new(
        id: String,
        name: String,
        key: Option<[u8; 32]>,
        live: Live,
        said: (Option<Vec<ProviderReport>>, Option<f64>),
        now: f64,
    ) -> Self {
        let (providers, reported) = said;
        let answer = json!({"connected": live.connected, "providers": providers});
        let read = |answer: Result<&Value, &str>| node_reading(LEMONADE, answer, now, reported);
        let reading = read(Ok(&answer)).or_else(|_| read(Err("unread")));
        Self {
            read: Read {
                provider: Provider {
                    machine: id.clone(),
                    kind: LEMONADE.into(),
                    base: String::new(),
                    // Its own switch says it, and nothing else.
                    offered: true,
                },
                reading: reading.unwrap_or_else(|_| unreachable!("no answer reads as silence")),
            },
            id,
            name,
            key,
            live,
            reported,
            had: Had::new(),
        }
    }

    fn able(&self, model: &str, now: f64) -> Result<daedalus_controller_core::models::Memory, Not> {
        let names = (model, "");
        able(Some(&self.read), None, names, self.live, self.reported, now)
    }

    fn candidate(&self, name: &str, now: f64) -> Option<Candidate> {
        let all = named(&self.had);
        let (_, model, _) = all.into_iter().find(|(n, ..)| n == name)?;
        Some(Candidate {
            machine: self.id.clone(),
            kind: LEMONADE.into(),
            model: model.into(),
            name: self.name.clone(),
            able: self.able(model, now),
            waiting: 0,
        })
    }

    fn at(&self, now: f64) -> ModelsAt {
        let models: Vec<_> = sorted(named(&self.had));
        let here = self.id == BOX;
        let name = &self.name;
        let fresh = self.reported.is_some_and(|at| now - at <= STALE_MS);
        let why = if !self.live.allows {
            let switch = Entry::Providers.label();
            let why = format!(
                "{name} does not allow it yet. Open Daedalus on {name} and switch on \"{switch}\"."
            );
            Some(why).filter(|_| !here)
        } else if !self.live.connected {
            Some(format!("{name} is asleep or away."))
        } else if !fresh {
            Some(format!("Daedalus is looking for models on {name}."))
        } else if !self.read.reading.reachable {
            Some(format!(
                "No model server runs on {name}. Get Lemonade there, from lemonade-server.ai, \
                 and download a model in it."
            ))
        } else if models.is_empty() {
            Some(format!(
                "Lemonade on {name} has no model yet. Download one in it."
            ))
        } else {
            None
        };
        ModelsAt {
            name: name.clone(),
            here,
            allows: self.live.allows,
            models,
            why,
        }
    }
}

/// The names of what is there still, those that chat first.
fn sorted(all: Vec<(String, &str, &Kept)>) -> Vec<String> {
    let mut all: Vec<_> = (all.into_iter())
        .filter(|(.., k)| !k.gone)
        .map(|(n, _, k)| (k.mode != "chat", n))
        .collect();
    all.sort();
    all.into_iter().map(|(_, n)| n).collect()
}

fn names_of(all: &[One]) -> Vec<String> {
    let mut merged: Vec<(String, &str, &Kept)> = all.iter().flat_map(|c| named(&c.had)).collect();
    merged.sort_by(|a, b| {
        (a.2.gone, a.2.mode != "chat", &a.0).cmp(&(b.2.gone, b.2.mode != "chat", &b.0))
    });
    let mut seen = std::collections::BTreeSet::new();
    merged.retain(|(n, ..)| seen.insert(n.clone()));
    sorted(merged)
}

struct Home {
    shared: Arc<Shared>,
    nodes: Arc<Registry>,
    file: PathBuf,
    /// By computer.
    had: Mutex<BTreeMap<String, Had>>,
    /// Why this computer's switch did not move.
    stuck: Mutex<Option<String>>,
}

fn now() -> f64 {
    chrono::Utc::now().timestamp_millis() as f64
}

/// When a report came, in milliseconds.
fn at_ms(at: &str) -> Option<f64> {
    let at = chrono::DateTime::parse_from_rfc3339(at).ok()?;
    Some(at.timestamp_millis() as f64)
}

fn key_of(node: &NodeSummary) -> Option<[u8; 32]> {
    hex::decode(&node.public_key).ok()?.try_into().ok()
}

impl Home {
    fn here(&self, now: f64) -> One {
        let live = Live {
            belongs: true,
            connected: true,
            allows: self.shared.settings.allow().permits(Entry::Providers),
        };
        let said = self.shared.providers.get();
        let at = said.is_some().then_some(now);
        One::new(BOX.into(), hostname(), None, live, (said, at), now)
    }

    fn there(&self, node: &NodeSummary, now: f64) -> Option<One> {
        if node.state != NodeState::Approved || node.kind != NodeKind::Agent {
            return None;
        }
        let key = key_of(node)?;
        let live = Live {
            belongs: self.nodes.may_speak(&key),
            connected: node.connected,
            allows: (node.status.as_ref()).is_none_or(|s| s.allow.permits(Entry::Providers)),
        };
        let name = self.nodes.node_name(&node.id);
        let name = name.or_else(|| node.hostname.clone());
        let said = self.nodes.providers(&node.id).ok();
        let at = said.as_ref().and_then(|s| s.received_at.as_deref());
        let at = at.and_then(at_ms);
        let list = said.and_then(|s| s.providers);
        Some(One::new(
            node.id.clone(),
            name.unwrap_or_else(|| "A computer".into()),
            Some(key),
            live,
            (list, at),
            now,
        ))
    }

    /// Every computer of the home, this one first.
    fn all(&self) -> Vec<One> {
        let now = now();
        let there = self.nodes.list();
        let mut all = vec![self.here(now)];
        all.extend(there.iter().filter_map(|n| self.there(n, now)));
        let mut had = self.had.lock_ok();
        let before = had.clone();
        for c in &mut all {
            let its = had.entry(c.id.clone()).or_default();
            learn(its, &c.read);
            c.had = its.clone();
        }
        // Those that left. Before the first is known, nobody did.
        if all.len() > 1 {
            had.retain(|id, _| all.iter().any(|c| c.id == *id));
        }
        if *had != before {
            let text = serde_json::to_vec(&*had).unwrap_or_default();
            if let Err(e) = write_atomic(&self.file, &text, Access::Private) {
                tracing::warn!(error = %e, "models: what the computers have is not remembered");
            }
        }
        all
    }

    fn one(&self, id: &str) -> Option<One> {
        let now = now();
        match id == BOX {
            true => Some(self.here(now)),
            false => self.there(&self.nodes.get(id, false).ok()?.node, now),
        }
    }
}

impl World for Arc<Home> {
    fn names(&self) -> Vec<String> {
        names_of(&self.all())
    }

    fn look(&self, name: &str) -> Option<Seen> {
        let now = now();
        let all = self.all();
        let computers: Vec<_> = all.iter().filter_map(|c| c.candidate(name, now)).collect();
        (!computers.is_empty()).then_some(Seen {
            computers,
            wake: false,
            outside: None,
        })
    }

    fn still(&self, _: &str, c: &Candidate) -> Result<(), Not> {
        let live = self.one(&c.machine).ok_or(Not::Left)?.live;
        match live {
            Live { belongs: false, .. } => Err(Not::Left),
            Live { allows: false, .. } => Err(Not::Refused),
            Live {
                connected: false, ..
            } => Err(Not::Asleep),
            _ => Ok(()),
        }
    }

    fn open(&self, c: &Candidate) -> Result<Way, Not> {
        let port = lemonade_port(&self.shared.settings.policy().providers);
        let way = |sock| Way {
            sock,
            host: format!("127.0.0.1:{port}"),
            path: PATH,
        };
        if c.machine == BOX {
            let at = SocketAddr::from(([127, 0, 0, 1], port));
            let sock = TcpStream::connect_timeout(&at, DIAL).map_err(|_| Not::Silent)?;
            let _ = sock.set_nodelay(true);
            return Ok(way(Sock::Tcp(sock)));
        }
        // Its line alone: a request is never sent in the clear.
        let key = self.one(&c.machine).and_then(|c| c.key).ok_or(Not::Left)?;
        let held = self.nodes.line().and_then(|l| l.held(&key));
        let talk = held.and_then(|h| h.open(talk::MODEL, WAY).ok());
        let said = talk.and_then(|t| by_line(t, &c.kind));
        said.ok_or(Not::Silent)?.map(way)
    }

    fn wake(&self, _: &str) -> Result<(), String> {
        Err("cannot be woken from here".into())
    }

    fn outside(&self, _: &str, _: &str, _: &str, _: Vec<u8>) -> Result<Outside, String> {
        Err("is not used by this home".into())
    }
}

static HERE: OnceLock<Arc<Home>> = OnceLock::new();

/// From here on this home's apps and its owner are answered.
pub fn start(shared: &Arc<Shared>, nodes: &Arc<Registry>) {
    let file = super::dir().join("private/models.json");
    let had = std::fs::read(&file).ok();
    let had = had.and_then(|b| serde_json::from_slice(&b).ok());
    let home = Arc::new(Home {
        shared: shared.clone(),
        nodes: nodes.clone(),
        file,
        had: Mutex::new(had.unwrap_or_default()),
        stuck: Mutex::default(),
    });
    if HERE.set(home.clone()).is_err() {
        return;
    }
    let world = Box::new(home.clone());
    let router = Arc::new(Router::new(world, String::new(), Limits::default()));
    asks::home(Box::new(move |sock| router.serve(sock, Caller::Known)));
    shared.front.models();
    let stop = shared.stop.clone();
    let learns = std::thread::Builder::new().name("models".into());
    let spawned = learns.spawn(move || {
        while !stop.wait(LEARN) {
            home.all();
        }
    });
    if let Err(e) = spawned {
        tracing::warn!(error = %e, "models: no thread");
    }
}

/// None before `start`, and on a server.
pub fn page() -> Option<Models> {
    let home = HERE.get()?;
    let now = now();
    let mut computers: Vec<_> = home.all().iter().map(|c| c.at(now)).collect();
    if let Some(why) = home.stuck.lock_ok().clone() {
        computers[0].why = Some(why);
    }
    Some(Models {
        address: home.shared.front.report().models,
        computers,
    })
}

/// The switch of this computer, pressed on its own home's page, which says
/// why it could not be.
pub fn allow(on: bool) {
    let Some(home) = HERE.get() else {
        return;
    };
    let path = crate::core::paths::config_path();
    let done = permit::switch(&home.shared, &path, Entry::Providers, on);
    home.shared.providers.ask_read();
    *home.stuck.lock_ok() = done
        .err()
        .map(|why| format!("It was not switched: {why:#}."));
}

#[cfg(test)]
mod tests {
    use super::*;
    use daedalus_controller_core::models::{nobody, Memory};

    const NOW: f64 = 1e12;
    const ON: Live = Live {
        belongs: true,
        connected: true,
        allows: true,
    };

    /// A computer that says it has these, over what it had.
    fn one(name: &str, live: Live, models: Option<&[(&str, &str)]>, had: Had) -> One {
        let model =
            |(id, label): &(&str, &str)| json!({"id": id, "labels": [label], "downloaded": true});
        let report = json!([{
            "kind": "lemonade", "running": models.is_some(), "loaded": [],
            "models": models.map(|all| all.iter().map(model).collect::<Vec<_>>()),
        }]);
        let answer = json!({"connected": live.connected, "providers": report});
        let mut one = One::new(
            name.to_lowercase(),
            name.into(),
            None,
            live,
            (None, Some(NOW)),
            NOW,
        );
        one.read.reading = node_reading(LEMONADE, Ok(&answer), NOW, Some(NOW)).unwrap();
        one.had = had;
        learn(&mut one.had, &one.read);
        one
    }
    const QWEN: (&str, &str) = ("Qwen3-4B-GGUF", "");
    const EARS: (&str, &str) = ("Whisper-Tiny", "transcription");

    #[test]
    fn a_name_needs_nobody_to_give_it() {
        let a = one("Studio", ON, Some(&[EARS, QWEN]), Had::new());
        let b = one("Attic", ON, Some(&[("qwen3-4b", "")]), Had::new());
        // One model on two computers is one name; what chats comes first.
        assert_eq!(names_of(&[a, b]), ["qwen3-4b", "whisper-tiny"]);
        // Two of one computer that would share a name keep their own.
        let both = [QWEN, ("Qwen3-4B-Instruct-GGUF", "")];
        let c = one("Studio", ON, Some(&both), Had::new());
        assert_eq!(names_of(&[c]), ["Qwen3-4B-GGUF", "Qwen3-4B-Instruct-GGUF"]);
    }

    #[test]
    fn each_no_is_said_by_the_computer_s_name() {
        let had = || one("Studio", ON, Some(&[QWEN]), Had::new()).had;
        let said = |c: &One| {
            let c = c.candidate("qwen3-4b", NOW).unwrap();
            nobody("qwen3-4b", &[c])
        };
        let ready = one("Studio", ON, Some(&[QWEN]), Had::new());
        let able = ready.candidate("qwen3-4b", NOW).unwrap().able;
        assert_eq!(able, Ok(Memory::Free));
        assert_eq!(ready.at(NOW).why, None);

        let asleep = Live {
            connected: false,
            ..ON
        };
        let asleep = one("Studio", asleep, None, had());
        assert!(said(&asleep).ends_with("Studio is asleep or away."));
        assert_eq!(asleep.at(NOW).why.unwrap(), "Studio is asleep or away.");
        // A chat that was begun with it still finds its name.
        assert_eq!(names_of(&[asleep]), ["qwen3-4b"]);

        let no = Live {
            allows: false,
            ..ON
        };
        let no = one("Studio", no, None, had());
        assert!(said(&no).ends_with("Studio does not allow it in its own settings."));
        assert!(no.at(NOW).why.unwrap().contains("switch on \"Run models\""));

        let removed = one("Studio", ON, Some(&[EARS]), had());
        assert!(said(&removed).ends_with("Studio does not have the model."));
        assert_eq!(names_of(&[removed]), ["whisper-tiny"]);

        let none = one("Studio", ON, None, Had::new());
        assert!(none.at(NOW).why.unwrap().contains("lemonade-server.ai"));
        assert_eq!(none.candidate("qwen3-4b", NOW), None);
    }

    #[test]
    fn what_is_remembered_stays_small() {
        let mut had = Had::new();
        for n in 0..3 {
            let ids: Vec<_> = (0..300).map(|m| format!("m{n}-{m}")).collect();
            let all: Vec<_> = ids.iter().map(|i| (i.as_str(), "")).collect();
            had = one("Studio", ON, Some(&all), had).had;
            assert!(had.len() <= MOST);
            assert_eq!(had.values().filter(|k| !k.gone).count(), 300);
        }
    }
}
