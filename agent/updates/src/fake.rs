//! The in-memory host the tests drive: scripted replies, a failure injected
//! at a chosen occurrence of a chosen effect, and a reply lost (the effect
//! applied or not) at a chosen perform, which is `core` killed mid-step.
use crate::{Effect, Host, Lost, Observation, Reply};
use std::collections::BTreeMap;

/// The effect's name, as its serde tag spells it.
pub fn name(e: &Effect) -> String {
    serde_json::to_value(e).expect("an effect serializes")["effect"]
        .as_str()
        .expect("tagged")
        .to_string()
}

pub type Script = Box<dyn FnMut(&Effect) -> Reply>;

pub struct Fake {
    script: Script,
    /// (effect name, its n-th answered occurrence from 1, the reply standing
    /// for its failure).
    pub fail: Vec<(String, usize, Reply)>,
    /// Lose the reply of this perform (0-based over the fake's life); `true`
    /// when the effect took effect before the reply was lost.
    pub lose: Option<(usize, bool)>,
    /// Inspect answers `Unknown`.
    pub unknown: bool,
    /// Inspect answers `Running` this many times first.
    pub running: usize,
    performs: usize,
    counts: BTreeMap<String, usize>,
    /// Effects that changed something (not idempotent, answered well).
    pub applied: Vec<String>,
    /// Every effect answered, in order (a lost one is not).
    pub log: Vec<Effect>,
    unanswered: Vec<(Effect, Reply)>,
    /// Locks taken again by the driver, in order (not in `log`).
    pub relocks: Vec<String>,
    /// Refuse this many relocks first (another holder).
    pub refuse_relock: usize,
}

impl Fake {
    pub fn new(script: Script) -> Self {
        Fake {
            script,
            fail: Vec::new(),
            lose: None,
            unknown: false,
            running: 0,
            performs: 0,
            counts: BTreeMap::new(),
            relocks: Vec::new(),
            refuse_relock: 0,
            applied: Vec::new(),
            log: Vec::new(),
            unanswered: Vec::new(),
        }
    }

    fn answer(&mut self, e: &Effect) -> Reply {
        let n = name(e);
        let count = self.counts.entry(n.clone()).or_default();
        *count += 1;
        let count = *count;
        if let Some((_, _, r)) = self.fail.iter().find(|(f, c, _)| *f == n && *c == count) {
            return r.clone();
        }
        (self.script)(e)
    }

    pub fn names(&self) -> Vec<String> {
        self.log.iter().map(name).collect()
    }
}

impl Host for Fake {
    fn perform(&mut self, e: &Effect) -> Result<Reply, Lost> {
        let i = self.performs;
        self.performs += 1;
        if let Some((at, took)) = self.lose {
            if at == i {
                self.lose = None;
                // A read lost is a read not made; only a change can have
                // happened behind a lost reply.
                if took && !e.idempotent() {
                    let r = self.answer(e);
                    if r.is_ok() {
                        self.applied.push(name(e));
                    }
                    self.unanswered.push((e.clone(), r));
                }
                return Err(Lost);
            }
        }
        let r = self.answer(e);
        if r.is_ok() && !e.idempotent() {
            self.applied.push(name(e));
        }
        self.log.push(e.clone());
        Ok(r)
    }

    fn relock(&mut self, lock: &Effect) -> Result<bool, Lost> {
        if self.refuse_relock > 0 {
            self.refuse_relock -= 1;
            return Ok(false);
        }
        self.relocks.push(name(lock));
        Ok(true)
    }

    fn inspect(&mut self, e: &Effect) -> Observation {
        if self.unknown {
            return Observation::Unknown;
        }
        if self.running > 0 {
            self.running -= 1;
            return Observation::Running;
        }
        match self.unanswered.iter().position(|(x, _)| x == e) {
            Some(pos) => {
                let (e, r) = self.unanswered.remove(pos);
                self.log.push(e);
                Observation::Applied(r)
            }
            None => Observation::NotApplied,
        }
    }
}
