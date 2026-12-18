//! The one executor shape for every updater: write the step, then do it.
//!
//! The journal is the run. `Started(effect)` is written before the effect is
//! asked for and `Replied(reply)` once its answer is in; a machine rebuilt by
//! replaying the journal is the machine that wrote it. What a restart finds
//! is therefore one of two things: a run between steps, which simply goes
//! on, or one step started and never answered. That step is sent again only
//! when sending it twice cannot do harm ([`Effect::idempotent`]); otherwise
//! the host is asked what actually happened, and an answer it cannot give
//! blocks the run for a person (handoff rule 3: never blindly resend).
use crate::{Effect, Machine, Next, Outcome, Reply};
use serde::{Deserialize, Serialize};

/// One journal line. Persisted before (`Started`) and after (`Replied`) each
/// effect, never across one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "entry", content = "value", rename_all = "kebab-case")]
pub enum Entry {
    Started(Effect),
    Replied(Reply),
}

/// What the host can say about an effect whose reply never arrived.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Observation {
    /// It happened, and this is what it would have answered.
    Applied(Reply),
    /// Proven not to have happened, and nothing of it is still running.
    NotApplied,
    /// Still going (root's watchdog during an engine switch).
    Running,
    /// The host cannot tell.
    Unknown,
}

/// The reply did not reach `core`: the process ended, or the link did,
/// between asking and hearing. The effect may or may not have happened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lost;

/// Everything that touches the box. A real adapter runs one branchless step
/// per call; the tests use an in-memory fake.
pub trait Host {
    fn perform(&mut self, effect: &Effect) -> Result<Reply, Lost>;
    fn inspect(&mut self, effect: &Effect) -> Observation;
    /// Take a process lock again (a lock effect, never journaled): before
    /// the first effect that needs it in a process that did not take it,
    /// after a restart or in root's unit. `false`: held elsewhere.
    fn relock(&mut self, lock: &Effect) -> Result<bool, Lost> {
        self.perform(lock).map(|r| r.is_ok())
    }
    /// Keep one journal line where a restart finds it (6.7.4: the store),
    /// as the driver takes it: a `Started` before its effect is asked for,
    /// a `Replied` before the machine absorbs it. A line that cannot be kept
    /// stops the run (`Halted`) with the journal as far as it was kept: a
    /// start never kept is an effect never asked for, and a reply never kept
    /// leaves its effect pending, inspected on resume.
    fn record(&mut self, _entry: &Entry) -> Result<(), Lost> {
        Ok(())
    }
}

/// Where a call to [`Driver::run`] left the run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Progress {
    Finished(Outcome),
    /// The host cannot say whether this effect happened: reconcile by hand,
    /// nothing is resent.
    Blocked(Effect),
    /// Come back later: the effect is still running, or a lock the run held
    /// before a restart cannot be taken again yet.
    Waiting(Effect),
    /// A reply was lost; the journal is consistent and can be resumed.
    Halted,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JournalError {
    /// A started effect is not the one the replayed machine asks for: the
    /// journal belongs to another request or another version of the rules.
    Diverged { at: usize },
    /// Two starts without a reply, or a reply without a start.
    Malformed { at: usize },
    /// The journal continues past the run's end.
    PastEnd { at: usize },
}

pub struct Driver<M> {
    machine: M,
    journal: Vec<Entry>,
    pending: Option<Effect>,
    rebuild_lock: bool,
    workspace_lock: bool,
}

impl<M: Machine> Driver<M> {
    pub fn start(machine: M) -> Self {
        Driver {
            machine,
            journal: Vec::new(),
            pending: None,
            rebuild_lock: false,
            workspace_lock: false,
        }
    }

    /// Rebuild a run from its journal. The machine must be the one the run
    /// started with (same request, same context). Locks are not held: they
    /// died with the process that took them.
    pub fn resume(mut machine: M, journal: Vec<Entry>) -> Result<Self, JournalError> {
        let mut pending: Option<Effect> = None;
        for (at, entry) in journal.iter().enumerate() {
            match entry {
                Entry::Started(effect) => {
                    if pending.is_some() {
                        return Err(JournalError::Malformed { at });
                    }
                    match machine.next() {
                        Next::Do(wanted) if &wanted == effect => pending = Some(wanted),
                        Next::Do(_) => return Err(JournalError::Diverged { at }),
                        Next::Finish(_) => return Err(JournalError::PastEnd { at }),
                    }
                }
                Entry::Replied(reply) => {
                    let Some(effect) = pending.take() else {
                        return Err(JournalError::Malformed { at });
                    };
                    machine.absorb(&effect, reply.clone());
                }
            }
        }
        Ok(Driver {
            machine,
            journal,
            pending,
            rebuild_lock: false,
            workspace_lock: false,
        })
    }

    pub fn machine(&self) -> &M {
        &self.machine
    }
    pub fn journal(&self) -> &[Entry] {
        &self.journal
    }
    /// The effect started and not yet answered, if any.
    pub fn pending(&self) -> Option<&Effect> {
        self.pending.as_ref()
    }

    /// Run until the machine finishes or the run cannot go on now.
    pub fn run(&mut self, host: &mut impl Host) -> Progress {
        loop {
            if let Some(stop) = self.step(host) {
                return stop;
            }
        }
    }

    /// One step of [`Driver::run`]: `None` while the run goes on. For a
    /// runner that reports between steps (the status file names the
    /// machine's phase as it changes).
    pub fn step(&mut self, host: &mut impl Host) -> Option<Progress> {
        if let Some(effect) = self.pending.clone() {
            if !effect.idempotent() {
                match host.inspect(&effect) {
                    Observation::Applied(reply) => return self.record(host, &effect, reply),
                    Observation::NotApplied => {}
                    Observation::Running => return Some(Progress::Waiting(effect)),
                    Observation::Unknown => return Some(Progress::Blocked(effect)),
                }
            }
            if let Some(stop) = self.relock(host, &effect) {
                return Some(stop);
            }
            return match host.perform(&effect) {
                Ok(reply) => self.record(host, &effect, reply),
                Err(Lost) => Some(Progress::Halted),
            };
        }
        match self.machine.next() {
            Next::Finish(outcome) => Some(Progress::Finished(outcome)),
            Next::Do(effect) => {
                if let Some(stop) = self.relock(host, &effect) {
                    return Some(stop);
                }
                let started = Entry::Started(effect.clone());
                if host.record(&started).is_err() {
                    return Some(Progress::Halted);
                }
                self.journal.push(started);
                self.pending = Some(effect.clone());
                match host.perform(&effect) {
                    Ok(reply) => self.record(host, &effect, reply),
                    Err(Lost) => Some(Progress::Halted),
                }
            }
        }
    }

    /// Take again a lock a restart dropped, before an effect that ran under
    /// it. Not journaled: a lock is the process's, not the run's.
    fn relock(&mut self, host: &mut impl Host, effect: &Effect) -> Option<Progress> {
        let (rebuild, workspace) = effect.locks();
        for (need, held, lock) in [
            (rebuild, &mut self.rebuild_lock, Effect::AcquireRebuildLock),
            (
                workspace,
                &mut self.workspace_lock,
                Effect::AcquireWorkspaceLock,
            ),
        ] {
            if need && !*held {
                match host.relock(&lock) {
                    Ok(true) => *held = true,
                    Ok(false) => return Some(Progress::Waiting(effect.clone())),
                    Err(Lost) => return Some(Progress::Halted),
                }
            }
        }
        None
    }

    /// The reply, kept and then absorbed. Not kept: the effect stays
    /// pending, as if its reply had been lost.
    fn record(&mut self, host: &mut impl Host, effect: &Effect, reply: Reply) -> Option<Progress> {
        let replied = Entry::Replied(reply.clone());
        if host.record(&replied).is_err() {
            return Some(Progress::Halted);
        }
        if reply.is_ok() {
            match effect {
                Effect::AcquireRebuildLock => self.rebuild_lock = true,
                Effect::AcquireWorkspaceLock => self.workspace_lock = true,
                Effect::ReleaseWorkspaceLock => self.workspace_lock = false,
                _ => {}
            }
        }
        self.journal.push(replied);
        self.pending = None;
        self.machine.absorb(effect, reply);
        None
    }
}
