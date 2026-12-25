//! What the home orders of one of its computers: run this app, or take it off
//! (Daedalus 1.0 card 11.6). The home's side is controller/placed/, a
//! computer's node/orders.rs.
//!
//! **One line each way.** The home opens a talk (`talk::RUN`) and says an
//! order, signed for that computer by the key that holds the settings. The
//! computer says how it stands, a line at a time, until it is done or refused.
//!
//! The computer speaks first (`READY`): an older one hangs up instead, and has
//! heard nothing.
//!
//! **Once.** Every order has a number, and a home's numbers only rise. The
//! computer keeps the last one it took with what became of it, so the same
//! order again is answered and not carried out again, and an older one is
//! turned away. A home without an answer says its order again.
//!
//! **Values.** An order brings what a person entered for the app. That is why
//! it has no `Debug`, and is never kept or logged as it came: the computer
//! puts the values where the app's secrets are and keeps the rest.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::Result;
use daedalus_core::meeting::signed::{self, Bytes32};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::identity::Identity;

const WHAT: &[u8] = b"order/1";
/// A computer's first line.
pub const READY: &str = "order/1";
/// The longest signed order, and the longest answer.
pub const ORDER: usize = 4 << 20;
pub const SAID: usize = 16 << 10;

/// By app, then by the secret's name: its lines, `NAME=value`.
pub type Values = BTreeMap<String, BTreeMap<String, String>>;

#[derive(Serialize, Deserialize)]
pub struct Order {
    /// Who signed it.
    pub by: Bytes32,
    pub number: u64,
    /// A plan (daedalus_plan) with the apps that are to run there: none when
    /// one only goes.
    pub put: Value,
    /// The apps to take off, and those whose data goes too.
    #[serde(default)]
    pub going: BTreeSet<String>,
    #[serde(default)]
    pub delete: BTreeSet<String>,
    #[serde(default)]
    pub values: Values,
}

impl Order {
    /// For the computer with this key alone.
    pub fn sign(&self, home: &Identity, computer: &[u8; 32]) -> Result<String> {
        signed::sign(home, WHAT, computer, self)
    }
    pub fn open(text: &str, computer: &[u8; 32]) -> Result<Self> {
        signed::open(text, ORDER, WHAT, computer, |o: &Self| o.by.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stand {
    /// Being carried out; `said` is what it does.
    Doing,
    Done,
    /// It will not be, and nothing of it was started.
    Refused,
    /// Not now: the home says it again.
    Later,
    /// A newer order was taken here before it.
    Old,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Said {
    pub number: u64,
    pub stand: Stand,
    #[serde(default)]
    pub said: String,
    /// The apps of the order that keep something at the computer, once it is
    /// done or refused.
    #[serde(default)]
    pub kept: BTreeSet<String>,
}

/// Where a test takes the power away: each call is one more step.
#[cfg(test)]
pub fn step() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::LazyLock;
    static AT: LazyLock<Option<usize>> =
        LazyLock::new(|| std::env::var("DAEDALUS_LINE_TEST_STEP").ok()?.parse().ok());
    static STEP: AtomicUsize = AtomicUsize::new(0);
    if *AT == Some(STEP.fetch_add(1, Ordering::SeqCst)) {
        std::process::abort();
    }
}
#[cfg(not(test))]
pub fn step() {}
