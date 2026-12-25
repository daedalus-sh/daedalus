//! The home's side of a model name with several computers (card 11.8,
//! controller/models.rs): what is known now of each computer, the way to its
//! models, its wake-up call, and the outside service.
//!
//! **The way** is the computer's direct line, whose other end asks its owner's
//! settings itself (`talk::MODEL`, node/models.rs). An agent that does not know
//! that talk, or one without a line, is reached at its address on the home's
//! network, as every model was before.
//!
//! **What is known** is read again for each request: the file with the names,
//! whether each computer belongs and is connected, and what it allows. Only
//! its list of models is up to `FRESH` old here, on top of its own report's
//! age.
use super::super::reports::date_parse;
use super::gateway::{inputs_for, stored_bindings, with_store, Http, Inputs};
use crate::api::wire::NodeSummary;
use crate::controller::decisions::exec::routes;
use crate::controller::link::Registry;
use crate::controller::models::{Limits, Outside, Router, Seen, Way, World};
use crate::core::allow::Entry;
use crate::line::talk;
use crate::link::wire::NodeState;
use crate::net::Sock;
use crate::node::front;
use crate::node::models::{Ask, Said};
use crate::util::{write_atomic, Access, LockExt};
use anyhow::Context as _;
use daedalus_controller_core::litellm::{self, permits, Policies, Read, STALE_MS};
use daedalus_controller_core::models::{Candidate, Memory, Not};
use daedalus_controller_core::render::nodes::{Binding, BOX};
use std::collections::HashMap;
use std::io::Write;
use std::net::{TcpStream, ToSocketAddrs, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

const KEY: &str = "models-key";
/// How long a reading of the computers' lists serves the next requests.
const FRESH: Duration = Duration::from_secs(2);
/// How long a computer has to take a request.
const WAY: Duration = Duration::from_millis(700);
const DIAL: Duration = Duration::from_secs(3);
/// How long an outside service may say nothing.
const OUTSIDE: Duration = Duration::from_secs(600);

struct Running {
    router: Arc<Router>,
    to: routes::Router,
}
static RUNNING: OnceLock<Running> = OnceLock::new();

/// Where the gateway sends the names given to computers; None on a server
/// that has no way in for it.
pub(super) fn way_in() -> Option<routes::Router> {
    RUNNING.get().map(|r| r.to.clone())
}

pub(super) fn router() -> Option<&'static Arc<Router>> {
    RUNNING.get().map(|r| &r.router)
}

/// Answers the gateway at the socket nix names (`DAEDALUS_MODELS_SOCKET`),
/// which `DAEDALUS_MODELS_URL` leads to. Without them names go as before.
pub(in crate::service) fn start(registry: Option<&Arc<Registry>>, dir: &Path) {
    let socket = std::env::var_os("DAEDALUS_MODELS_SOCKET").map(PathBuf::from);
    let url = std::env::var("DAEDALUS_MODELS_URL").ok();
    let (Some(socket), Some(url), Some(registry)) = (socket, url, registry) else {
        return;
    };
    if let Err(e) = open(registry, dir, &socket, url) {
        tracing::error!(error = format!("{e:#}"), "models: no computer is chosen");
    }
}

fn open(registry: &Arc<Registry>, dir: &Path, socket: &Path, url: String) -> anyhow::Result<()> {
    let peer = crate::service::edge::adapter_uid("MODELS").context("DAEDALUS_MODELS_UID")?;
    let key = key(&dir.join(KEY))?;
    let world = Home {
        registry: registry.clone(),
        read: Mutex::default(),
    };
    let router = Arc::new(Router::new(Box::new(world), key.clone(), Limits::default()));
    crate::controller::models::listen(router.clone(), socket, peer)?;
    let to = routes::Router { url, key };
    let _ = RUNNING.set(Running { router, to });
    Ok(())
}

/// The word the gateway shows, made here once.
fn key(file: &Path) -> anyhow::Result<String> {
    if let Ok(known) = std::fs::read_to_string(file) {
        if known.len() == 64 {
            return Ok(known);
        }
    }
    let mut bytes = [0; 32];
    rand_core::RngCore::fill_bytes(&mut rand_core::OsRng, &mut bytes);
    let made = hex::encode(bytes);
    write_atomic(file, made.as_bytes(), Access::Private)?;
    Ok(made)
}

struct Home {
    registry: Arc<Registry>,
    read: Mutex<Option<(Instant, Arc<Inputs>)>>,
}

/// What the home sees of a computer at this moment.
#[derive(Clone, Copy)]
struct Live {
    belongs: bool,
    connected: bool,
    allows: bool,
}

/// Whether a computer can answer for a name now.
fn able(
    read: Option<&Read>,
    policies: Option<&Policies>,
    c: (&str, &str),
    live: Live,
    reported: Option<f64>,
    now: f64,
) -> Result<Memory, Not> {
    let (model, alias) = c;
    let read = read.filter(|_| live.belongs).ok_or(Not::Left)?;
    if !live.allows {
        return Err(Not::Refused);
    }
    if !permits(&read.provider, policies, model, alias) {
        return Err(Not::Off);
    }
    if !live.connected {
        return Err(Not::Asleep);
    }
    let has = |m: &&litellm::Model| m.id == model && m.downloaded;
    let mine = read.reading.models.iter().find(has);
    if !read.reading.reachable {
        // It just woke up: its last report is from before, and only asking
        // tells more. A new report that says its models are down counts.
        return match reported {
            Some(at) if now - at <= STALE_MS => Err(Not::Silent),
            _ => Ok(Memory::Free),
        };
    }
    let mine = mine.ok_or(Not::NoModel)?;
    let loaded = &read.reading.health.loaded;
    if loaded.iter().any(|l| l.id == model) {
        return Ok(Memory::Ready);
    }
    // One of another kind stays where it is: only its like makes room.
    let mode = |id: &str| read.reading.models.iter().find(|m| m.id == id);
    let alike = |id: &str| mode(id).is_none_or(|m| m.mode == mine.mode);
    Ok(match loaded.iter().any(|l| alike(&l.id)) {
        true => Memory::Others,
        false => Memory::Free,
    })
}

/// `http://name:port` as an address to dial, and the name to say there.
fn address(base: &str) -> Option<&str> {
    base.strip_prefix("http://")?.split('/').next()
}

/// The call every sleeping computer's network card listens for.
fn call(mac: &str) -> Option<Vec<u8>> {
    let mac = mac.replace(['-', ':'], "");
    let mac = hex::decode(mac).ok().filter(|m| m.len() == 6)?;
    let mut all = vec![0xff; 6];
    all.extend(mac.repeat(16));
    Some(all)
}

impl Home {
    fn inputs(&self) -> Option<Arc<Inputs>> {
        let mut held = self.read.lock_ok();
        if let Some((at, read)) = &*held {
            if at.elapsed() < FRESH {
                return Some(read.clone());
            }
        }
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .ok()?;
        let export = std::env::var_os("DAEDALUS_CONTROLLER_EXPORT").map(PathBuf::from);
        let now = chrono::Utc::now().timestamp_millis() as f64;
        let read = runtime.block_on(inputs_for(export.as_deref(), now, false));
        let read = read
            .map_err(|error| tracing::warn!(error, "models: the computers could not be read"))
            .ok()?;
        let read = Arc::new(read);
        *held = Some((Instant::now(), read.clone()));
        Some(read)
    }

    fn live(&self, machine: &str) -> (Live, Option<NodeSummary>) {
        if machine == BOX {
            let live = Live {
                belongs: true,
                connected: true,
                allows: true,
            };
            return (live, None);
        }
        let node = self.registry.get(machine, false).ok().map(|d| d.node);
        let key = node.as_ref().and_then(key_of);
        let live = Live {
            belongs: key.is_some_and(|k| self.registry.may_speak(&k))
                && node.as_ref().is_some_and(|n| n.state == NodeState::Approved),
            connected: node.as_ref().is_some_and(|n| n.connected),
            allows: node
                .as_ref()
                .and_then(|n| n.status.as_ref())
                .is_none_or(|s| s.allow.permits(Entry::Providers)),
        };
        (live, node)
    }

    fn seen(&self, name: &str, binding: &Binding) -> Option<Seen> {
        let read = self.inputs()?;
        let now = chrono::Utc::now().timestamp_millis() as f64;
        let computers = binding.computers().into_iter().map(|c| {
            let at = format!("{}/{}", c.machine, c.kind);
            let (live, node) = self.live(&c.machine);
            let mine = |r: &&Read| r.provider.machine == c.machine && r.provider.kind == c.kind;
            let reported = read.received.get(&c.machine).and_then(|t| date_parse(t));
            Candidate {
                able: able(
                    read.reads.iter().find(mine),
                    read.policies.get(&at),
                    (&c.model, name),
                    live,
                    reported,
                    now,
                ),
                name: match c.machine == BOX {
                    true => "Your home".into(),
                    false => self
                        .registry
                        .node_name(&c.machine)
                        .or_else(|| node.and_then(|n| n.hostname))
                        .unwrap_or_else(|| "A computer that left".into()),
                },
                machine: c.machine,
                kind: c.kind,
                model: c.model,
                waiting: 0,
            }
        });
        Some(Seen {
            computers: computers.collect(),
            wake: binding.wake,
            outside: binding.outside.clone(),
        })
    }

    /// None: it has no line, or an agent that does not know this talk.
    fn by_line(&self, node: &NodeSummary, kind: &str) -> Option<Result<Sock, Not>> {
        let held = self.registry.line()?.held(&key_of(node)?)?;
        let mut to = Sock::Line(held.open(talk::MODEL, WAY).ok()?);
        to.set_write_timeout(Some(WAY)).ok()?;
        to.write_all(&front::one_line(&Ask { kind: kind.into() }))
            .ok()?;
        let said = front::line(&mut to, 64, DIAL).ok()?;
        to.set_write_timeout(None).ok()?;
        Some(match serde_json::from_str(&said).ok()? {
            Said::Go => Ok(to),
            Said::Refused => Err(Not::Refused),
            Said::Silent => Err(Not::Silent),
        })
    }
}

fn key_of(node: &NodeSummary) -> Option<[u8; 32]> {
    hex::decode(&node.public_key).ok()?.try_into().ok()
}

impl World for Home {
    fn look(&self, name: &str) -> Option<Seen> {
        let bindings = stored_bindings()?;
        self.seen(name, bindings.get(name)?)
    }

    fn still(&self, name: &str, c: &Candidate) -> Result<(), Not> {
        let (live, _) = self.live(&c.machine);
        if !live.belongs {
            return Err(Not::Left);
        }
        if !live.allows {
            return Err(Not::Refused);
        }
        // An unreadable file changes nothing.
        if let Some(all) = stored_bindings() {
            let given = all.get(name).is_some_and(|b| {
                let same = |g: &daedalus_controller_core::render::nodes::Computer| {
                    g.machine == c.machine && g.kind == c.kind
                };
                b.computers().iter().any(same)
            });
            if !given {
                return Err(Not::Off);
            }
        }
        live.connected.then_some(()).ok_or(Not::Asleep)
    }

    fn open(&self, c: &Candidate) -> Result<Way, Not> {
        let path = match c.kind.as_str() {
            crate::node::models::LEMONADE => "/api/v1",
            _ => "/v1",
        };
        let read = self.inputs().ok_or(Not::Silent)?;
        let mine = |r: &&Read| r.provider.machine == c.machine && r.provider.kind == c.kind;
        let base = read.reads.iter().find(mine).ok_or(Not::Left)?;
        let host = address(&base.provider.base).ok_or(Not::Silent)?;
        let way = |sock| Way {
            sock,
            host: host.into(),
            path,
        };
        if let (_, Some(node)) = self.live(&c.machine) {
            if let Some(line) = self.by_line(&node, &c.kind) {
                return line.map(way);
            }
        }
        let mut all = host.to_socket_addrs().map_err(|_| Not::Silent)?;
        let dial = |at| TcpStream::connect_timeout(&at, DIAL).ok();
        let sock = all.find_map(dial).ok_or(Not::Silent)?;
        let _ = sock.set_nodelay(true);
        Ok(way(Sock::Tcp(sock)))
    }

    fn wake(&self, machine: &str) -> Result<(), String> {
        let (_, node) = self.live(machine);
        let mac = node.and_then(|n| n.mac);
        let call = mac.as_deref().and_then(call).ok_or(
            "cannot be woken, because the address of its network card is not known",
        )?;
        let sent = UdpSocket::bind("0.0.0.0:0").and_then(|s| {
            s.set_broadcast(true)?;
            s.send_to(&call, "255.255.255.255:9")
        });
        sent.map(drop)
            .map_err(|_| "could not be called on your network".into())
    }

    fn outside(&self, model: &str, ask: &str, kind: &str, body: Vec<u8>)
        -> Result<Outside, String> {
        if !is_outside(model) {
            return Err("is not one your home uses any more".into());
        }
        let gateway = Http::from_env().ok_or("cannot be reached: LiteLLM is off")?;
        gateway.pass(ask, kind, body, OUTSIDE)
    }
}

/// Whether `model` is a name an outside service answers for, and no
/// computer's: a name never leads back to itself.
pub(super) fn is_outside(model: &str) -> bool {
    let bound = stored_bindings().is_none_or(|b| b.contains_key(model));
    let sources = with_store(|s| s.sources());
    !bound
        && sources.is_ok_and(|all| {
            let on = |k: &daedalus_store::sources::Kept| k.source.on && !k.source.leaving;
            all.iter().any(|k| on(k) && k.source.answers(model))
        })
}

/// The names a person can choose from; a service may answer for more.
pub(super) fn outside_names() -> Vec<String> {
    let sources = with_store(|s| s.sources()).unwrap_or_default();
    let mut all: Vec<_> = sources.iter().flat_map(|k| k.source.names()).collect();
    all.sort();
    all.dedup();
    all
}

/// The computers of every name that was given to some, as they are now.
pub(super) fn live() -> HashMap<String, Vec<Candidate>> {
    let (Some(router), Some(all)) = (router(), stored_bindings()) else {
        return HashMap::new();
    };
    let seen = |name: String| Some((name.clone(), router.look(&name)?.computers));
    all.into_keys().filter_map(seen).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use daedalus_controller_core::litellm::{node_reading, Provider};
    use serde_json::json;

    const HERE: Live = Live {
        belongs: true,
        connected: true,
        allows: true,
    };

    fn read(offered: bool, running: bool, loaded: &[&str]) -> Read {
        let answer = json!({"connected": true, "providers": [{
            "kind": "lemonade", "running": running,
            "models": [
                {"id": "m", "labels": [], "downloaded": true},
                {"id": "n", "labels": [], "downloaded": true},
                {"id": "ears", "labels": ["transcription"], "downloaded": true},
                {"id": "far", "labels": [], "downloaded": false}],
            "loaded": loaded.iter().map(|l| json!({"id": l})).collect::<Vec<_>>()}]});
        Read {
            provider: Provider {
                machine: "a".into(),
                kind: "lemonade".into(),
                base: "http://studio.lan:13305".into(),
                offered,
            },
            reading: node_reading("lemonade", Ok(&answer), 1e6, Some(1e6)).unwrap(),
        }
    }

    #[test]
    fn what_is_known_decides() {
        let ask = |r: &Read, live, model| able(Some(r), None, (model, "chat"), live, Some(1e6), 1e6);
        let up = read(true, true, &[]);
        assert_eq!(ask(&up, HERE, "m"), Ok(Memory::Free));
        assert_eq!(ask(&up, HERE, "far"), Err(Not::NoModel));
        assert_eq!(ask(&up, HERE, "gone"), Err(Not::NoModel));
        assert_eq!(ask(&read(true, true, &["m"]), HERE, "m"), Ok(Memory::Ready));
        assert_eq!(ask(&read(true, true, &["n"]), HERE, "m"), Ok(Memory::Others));
        // Another kind of model is not in its way.
        assert_eq!(ask(&read(true, true, &["ears"]), HERE, "m"), Ok(Memory::Free));
        assert_eq!(ask(&read(false, true, &[]), HERE, "m"), Err(Not::Off));
        let left = Live {
            belongs: false,
            ..HERE
        };
        assert_eq!(ask(&up, left, "m"), Err(Not::Left));
        assert_eq!(able(None, None, ("m", "chat"), HERE, None, 1e6), Err(Not::Left));
        let refuses = Live {
            allows: false,
            connected: false,
            ..HERE
        };
        assert_eq!(ask(&up, refuses, "m"), Err(Not::Refused));
        let away = Live {
            connected: false,
            ..HERE
        };
        assert_eq!(ask(&up, away, "m"), Err(Not::Asleep));
        // Its models are down, says a new report; an old one says nothing.
        let down = read(true, false, &[]);
        assert_eq!(ask(&down, HERE, "m"), Err(Not::Silent));
        let old = 1e6 + STALE_MS + 1.0;
        let woke = able(Some(&down), None, ("m", "chat"), HERE, Some(1e6), old);
        assert_eq!(woke, Ok(Memory::Free));
    }

    #[test]
    fn a_wake_up_call() {
        let all = call("02:00:5e:10:00:ff").unwrap();
        assert_eq!(all.len(), 102);
        assert_eq!(&all[..8], [0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 2, 0]);
        assert_eq!(call("02-00-5E-10-00-FF"), Some(all));
        assert_eq!(call("nothing"), None);
        assert_eq!(address("http://studio.lan:13305/"), Some("studio.lan:13305"));
    }

    #[test]
    fn the_word_is_made_once() {
        let dir = std::env::temp_dir().join(format!("models-key-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let made = key(&dir.join(KEY)).unwrap();
        assert!(made.len() == 64 && key(&dir.join(KEY)).unwrap() == made);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
