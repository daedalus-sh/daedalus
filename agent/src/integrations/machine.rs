//! An integration's reader on this machine: one thread each, its queue to
//! the link, and what it says of itself in the machine's window.
//!
//! **When one runs.** The thread is started only where config.toml's `allow`
//! names the id, the machine reports something at all (`telemetry`) and the
//! manifest names its system. It then waits, reading nothing, until the
//! box's policy asks for it (`Policy::integrations`), and is let go of when
//! the policy stops asking.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;
use serde_json::Value;

use super::{Integration, ALL};
use crate::core::shared::Shared;
use crate::link::wire::{self, name, IntegrationMessage};
use crate::node::playing::PlayingCell;
use crate::util::{LockExt, Shutdown};

/// A request's body, answered or refused in words.
pub type AnswerFn = fn(&Value) -> Result<Value, String>;

/// What a machine runs of an integration.
pub struct Reader {
    /// Reads until `Until::wait` says to stop.
    pub run: fn(&Hub, &Until),
    /// Answers a request from the box.
    pub answer: Option<AnswerFn>,
    /// The window whose picture is taken while the reader runs.
    pub window: Option<Window>,
}

/// How a window is recognised.
pub struct Window {
    /// Its exact title, on Windows.
    pub title: &'static str,
    /// Its class there, for a title that is not always found.
    pub class: Option<&'static str>,
    /// Its application's name in lower case, on macOS.
    pub owner: fn(&str) -> bool,
}

/// How often a waiting reader looks at the policy.
const TICK: Duration = Duration::from_secs(2);
/// Messages waiting for the link.
pub const MAX_QUEUE: usize = 1024;
/// Messages the link sends of one integration per pass of its loop.
pub const DRAIN: usize = 32;

/// One reader's way to the box: the messages waiting for the link
/// (node/link.rs drains them), and what the reader looks at now.
pub struct Hub {
    pub id: &'static str,
    version: u32,
    pub playing: PlayingCell,
    queue: Mutex<VecDeque<String>>,
    dropped: AtomicU64,
    resync: AtomicBool,
}

impl Hub {
    pub fn new(i: &Integration) -> Self {
        Self {
            id: i.id,
            version: i.declared().agent.protocol,
            playing: PlayingCell::default(),
            queue: Mutex::default(),
            dropped: AtomicU64::new(0),
            resync: AtomicBool::new(false),
        }
    }

    /// One message for the box; the oldest is dropped when too many wait.
    pub fn send(&self, body: &impl Serialize) {
        let line = self.line(body);
        let mut q = self.queue.lock_ok();
        if q.len() >= MAX_QUEUE {
            q.pop_front();
            self.dropped.fetch_add(1, Ordering::Relaxed);
        }
        q.push_back(line);
    }

    /// `body` as the link's line.
    pub fn line(&self, body: &impl Serialize) -> String {
        wire::event(
            name::INTEGRATION,
            &IntegrationMessage {
                integration: self.id.to_string(),
                version: self.version,
                body: serde_json::to_value(body).unwrap_or(Value::Null),
            },
        )
    }

    pub fn waiting(&self) -> usize {
        self.queue.lock_ok().len()
    }

    /// Up to `n` messages for the link, oldest first.
    pub fn drain(&self, n: usize) -> Vec<String> {
        let mut q = self.queue.lock_ok();
        let n = n.min(q.len());
        q.drain(..n).collect()
    }

    /// What waited while the link was down is dropped and the reader sends
    /// everything again: the box may have missed any of it.
    pub fn request_resync(&self) {
        self.queue.lock_ok().clear();
        self.resync.store(true, Ordering::Relaxed);
    }

    pub fn take_resync(&self) -> bool {
        self.resync.swap(false, Ordering::Relaxed)
    }

    pub fn dropped(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }
}

/// Every reader's hub, in `ALL`'s order.
pub struct Hubs(Vec<Hub>);

impl Default for Hubs {
    fn default() -> Self {
        Self(ALL.iter().map(|i| Hub::new(i)).collect())
    }
}

impl Hubs {
    pub fn iter(&self) -> impl Iterator<Item = &Hub> {
        self.0.iter()
    }

    pub fn get(&self, id: &str) -> Option<&Hub> {
        self.0.iter().find(|h| h.id == id)
    }
}

/// How long a reader runs: while the service does and the box wants it.
pub struct Until {
    shared: Arc<Shared>,
    stop: Shutdown,
    id: &'static str,
}

impl Until {
    fn wanted(&self) -> bool {
        wanted(&self.shared, self.id)
    }

    /// Wait `d`; true when the reader is to return.
    pub fn wait(&self, d: Duration) -> bool {
        self.stop.wait(d) || !self.wanted()
    }
}

/// Whether the box asks for `id` here, as this machine takes its policy.
pub fn wanted(shared: &Shared, id: &str) -> bool {
    shared
        .settings
        .policy()
        .integrations
        .iter()
        .any(|w| w == id)
}

/// The integrations whose reader this machine may start (module doc).
pub fn startable(allow: &crate::core::allow::Allow) -> Vec<&'static Integration> {
    ALL.iter()
        .copied()
        .filter(|i| allow.permits(crate::core::allow::Entry::Integration(i.id)))
        .filter(|i| {
            let systems = &i.declared().agent.systems;
            systems.iter().any(|s| s == std::env::consts::OS)
        })
        .collect()
}

/// `i`'s thread, for the life of the service.
pub fn run_loop(i: &'static Integration, shared: Arc<Shared>, stop: Shutdown) {
    let until = Until {
        shared: shared.clone(),
        stop: stop.clone(),
        id: i.id,
    };
    let Some(hub) = shared.integrations.get(i.id) else {
        return;
    };
    hub.playing.set(false, None, None, None);
    while !stop.is_stopped() {
        if until.wanted() {
            (i.reader.run)(hub, &until);
            hub.playing.set(false, None, None, None);
            if !until.wanted() {
                hub.request_resync();
                tracing::info!(integration = i.id, "the box turned the reader off");
            }
        }
        stop.wait(TICK);
    }
}

/// A request from the box (`integration`), answered by the reader's
/// `answer`. Refused where the reader may not run.
pub fn answer(shared: &Shared, m: &IntegrationMessage) -> Result<Value, String> {
    let i = super::find(&m.integration).ok_or("an integration this agent does not know")?;
    m.check(i.declared().agent.protocol)?;
    if !wanted(shared, i.id) {
        return Err("the integration is off on this machine".into());
    }
    let answer = i
        .reader
        .answer
        .ok_or("the integration answers no requests")?;
    answer(&m.body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::allow::Allow;
    use crate::integrations::sample;
    use crate::link::wire::Policy;

    fn shared(allow: Allow, wants: &[&str]) -> Arc<Shared> {
        let s = Shared::new(
            crate::core::role::Role::of(crate::core::config::Mode::Node),
            crate::core::facts::Facts::default(),
            crate::core::state::State::default(),
            Policy::default(),
            crate::util::Shutdown::new(),
        );
        s.settings.set_allow(allow);
        s.settings.set_policy(Policy {
            integrations: wants.iter().map(|s| s.to_string()).collect(),
            ..Policy::default()
        });
        Arc::new(s)
    }

    fn eventually(what: &str, f: impl Fn() -> bool) {
        for _ in 0..300 {
            if f() {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("{what}");
    }

    /// The card's proof: a machine that refuses an integration never starts
    /// its reader, whatever the box asks.
    #[test]
    fn a_refused_integration_is_never_started() {
        let refuses = Allow::of(Some(&[
            "screenshots".to_string(),
            "remote_control".to_string(),
        ]));
        assert!(startable(&refuses).is_empty());
        let s = shared(refuses, &[sample::ID, "other", "nothing_here"]);
        assert!(s.settings.policy().integrations.is_empty());
        assert_eq!(
            s.settings.allow_view().policy_refused,
            [sample::ID, "other", "nothing_here"]
        );
        // Even a thread started by mistake reads nothing.
        let stop = Shutdown::new();
        let t = std::thread::spawn({
            let (s, stop) = (s.clone(), stop.clone());
            move || run_loop(&sample::INTEGRATION, s, stop)
        });
        std::thread::sleep(Duration::from_millis(100));
        stop.stop();
        t.join().unwrap();
        assert_eq!(s.integrations.get(sample::ID).unwrap().waiting(), 0);
    }

    #[test]
    fn an_id_this_agent_does_not_know_is_refused_and_said() {
        let s = shared(Allow::all(), &[sample::ID, "nothing_here"]);
        assert_eq!(s.settings.policy().integrations, [sample::ID]);
        assert_eq!(s.settings.allow_view().policy_refused, ["nothing_here"]);
    }

    #[test]
    fn a_reader_runs_while_the_box_wants_it_and_only_then() {
        let s = shared(Allow::all(), &[]);
        let stop = Shutdown::new();
        let t = std::thread::spawn({
            let (s, stop) = (s.clone(), stop.clone());
            move || run_loop(&sample::INTEGRATION, s, stop)
        });
        let hub = s.integrations.get(sample::ID).unwrap();
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(hub.waiting(), 0);
        s.settings.set_policy(Policy {
            integrations: vec![sample::ID.into()],
            ..Policy::default()
        });
        eventually("the reader started", || hub.waiting() > 0);
        assert!(hub.playing.get().running);
        let line = hub.drain(1).remove(0);
        let v: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(v["e"], name::INTEGRATION);
        let m: IntegrationMessage = serde_json::from_value(v["p"].clone()).unwrap();
        assert!(m.check(1).is_ok());
        assert_eq!(m.integration, sample::ID);
        s.settings.set_policy(Policy::default());
        eventually("the reader stopped", || !hub.playing.get().running);
        stop.stop();
        t.join().unwrap();
    }

    #[test]
    fn a_request_is_answered_by_its_reader_alone() {
        let ask = |id: &str, version| IntegrationMessage {
            integration: id.into(),
            version,
            body: serde_json::json!({ "key": "the client's", "ask": "size" }),
        };
        let s = shared(Allow::all(), &[sample::ID, "other"]);
        let got = answer(&s, &ask(sample::ID, 1)).unwrap();
        assert_eq!(got["key"], "the client's");
        assert!(answer(&s, &ask(sample::ID, 2)).is_err());
        assert!(answer(&s, &ask("other", 1)).is_err());
        assert!(answer(&s, &ask("nothing_here", 1)).is_err());
        let off = shared(Allow::all(), &[]);
        assert!(answer(&off, &ask(sample::ID, 1)).is_err());
    }

    #[test]
    fn the_queue_is_bounded_and_a_resync_empties_it() {
        let hub = Hub::new(&sample::INTEGRATION);
        for n in 0..MAX_QUEUE + 3 {
            hub.send(&n);
        }
        assert_eq!((hub.waiting(), hub.dropped()), (MAX_QUEUE, 3));
        hub.request_resync();
        assert_eq!(hub.waiting(), 0);
        assert!(hub.take_resync() && !hub.take_resync());
    }
}
