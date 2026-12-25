//! This computer as a home of its own (card 10.5, "Start here"): what its
//! window shows of it, in every build. What carries it out is
//! controller/home.rs, in a build that can.

use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::util::LockExt;

/// The home this computer keeps, or could.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HomeReport {
    /// A home can start here: this agent has all of it, and the computer
    /// belongs to none.
    pub can: bool,
    /// This computer keeps its home itself.
    pub on: bool,
    /// What stands in its way now, in a sentence; it is tried again.
    pub problem: Option<String>,
    /// Where it opens in a browser here, once it does.
    pub address: Option<String>,
    /// Somebody owns it. Before that, `home.door` leads to its first page.
    pub owned: bool,
}

/// `home.door`'s answer: a page to open in the browser, once.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HomeDoor {
    pub url: String,
}

/// What the service knows of the home it keeps.
#[derive(Default)]
pub struct HomeHub(Mutex<Now>);

#[derive(Default)]
struct Now {
    problem: Option<String>,
    owned: bool,
}

impl HomeHub {
    pub fn problem(&self) -> Option<String> {
        self.0.lock_ok().problem.clone()
    }
    pub fn stands(&self, problem: Option<String>) {
        self.0.lock_ok().problem = problem;
    }
    /// A home that has an owner has one for good: asked until then.
    pub fn owned(&self, ask: impl FnOnce() -> bool) -> bool {
        if !self.0.lock_ok().owned {
            let owned = ask();
            self.0.lock_ok().owned = owned;
        }
        self.0.lock_ok().owned
    }
}
