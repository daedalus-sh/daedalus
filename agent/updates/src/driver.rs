//! The one executor for every updater: write the step down, then do it.
//!
//! The host keeps a line before an effect is asked for (`Started`) and one
//! when its answer is in (`Replied`). That is a log for a person: a run that
//! ends without an answer is interrupted, never picked up again, and nothing
//! it asked for is sent twice.
use crate::{Effect, Machine, Next, Outcome, Reply};
use serde::{Deserialize, Serialize};

/// One line of the log.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "entry", content = "value", rename_all = "kebab-case")]
pub enum Entry {
    Started(Effect),
    Replied(Reply),
}

/// No answer came back: the effect may or may not have happened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lost;

/// Everything that touches the box. A real adapter runs one branchless step
/// per call; the tests use an in-memory fake.
pub trait Host {
    fn perform(&mut self, effect: &Effect) -> Result<Reply, Lost>;
    /// Keep one line: a `Started` before its effect is asked for, a
    /// `Replied` before the machine absorbs it. A line that cannot be kept
    /// interrupts the run.
    fn record(&mut self, entry: &Entry) -> Result<(), Lost>;
}

/// Where a run stopped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Progress {
    Finished(Outcome),
    /// Nobody can say whether the last effect happened.
    Interrupted,
}

pub struct Driver<M> {
    machine: M,
    interrupted: bool,
}

impl<M: Machine> Driver<M> {
    pub fn start(machine: M) -> Self {
        Driver {
            machine,
            interrupted: false,
        }
    }

    pub fn machine(&self) -> &M {
        &self.machine
    }

    /// One effect, start to answer: `None` while the run goes on. For a
    /// runner that reports between steps (the status file names the
    /// machine's phase as it changes).
    pub fn step(&mut self, host: &mut impl Host) -> Option<Progress> {
        if self.interrupted {
            return Some(Progress::Interrupted);
        }
        let effect = match self.machine.next() {
            Next::Finish(outcome) => return Some(Progress::Finished(outcome)),
            Next::Do(effect) => effect,
        };
        match Self::ask(host, &effect) {
            Ok(reply) => {
                self.machine.absorb(&effect, reply);
                None
            }
            Err(Lost) => {
                self.interrupted = true;
                Some(Progress::Interrupted)
            }
        }
    }

    fn ask(host: &mut impl Host, effect: &Effect) -> Result<Reply, Lost> {
        host.record(&Entry::Started(effect.clone()))?;
        let reply = host.perform(effect)?;
        host.record(&Entry::Replied(reply.clone()))?;
        Ok(reply)
    }
}
