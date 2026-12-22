//! The in-memory host the tests drive: scripted replies, a failure injected
//! at a chosen occurrence of a chosen effect, and an answer lost at a chosen
//! step.
use crate::{Effect, Entry, Host, Lost, Reply};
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
    /// The answer of this step (from 0) never comes back.
    pub lose: Option<usize>,
    /// The log line (from 0) that cannot be kept.
    pub refuse_line: Option<usize>,
    counts: BTreeMap<String, usize>,
    /// Every effect answered, in order (a lost one is not).
    pub log: Vec<Effect>,
    pub lines: Vec<Entry>,
}

impl Fake {
    pub fn new(script: Script) -> Self {
        Fake {
            script,
            fail: Vec::new(),
            lose: None,
            refuse_line: None,
            counts: BTreeMap::new(),
            log: Vec::new(),
            lines: Vec::new(),
        }
    }

    pub fn names(&self) -> Vec<String> {
        self.log.iter().map(name).collect()
    }
}

impl Host for Fake {
    fn perform(&mut self, e: &Effect) -> Result<Reply, Lost> {
        if self.lose == Some(self.log.len()) {
            return Err(Lost);
        }
        let n = name(e);
        let count = self.counts.entry(n.clone()).or_default();
        *count += 1;
        let count = *count;
        self.log.push(e.clone());
        Ok(
            match self.fail.iter().find(|(f, c, _)| *f == n && *c == count) {
                Some((_, _, r)) => r.clone(),
                None => (self.script)(e),
            },
        )
    }

    fn record(&mut self, entry: &Entry) -> Result<(), Lost> {
        if self.refuse_line == Some(self.lines.len()) {
            return Err(Lost);
        }
        self.lines.push(entry.clone());
        Ok(())
    }
}
