//! Who belongs to this computer's home, as this computer holds it
//! (crate::who).
//!
//! **What is believed.** The first one, when its words lead from the key this
//! computer trusts to the key that signs today. After that only what
//! `Who::beats` says: never an older one, and never another home's. Each is
//! on disk before it counts.
//!
//! **What it moves.** When the words name another holder, this computer
//! trusts that key from then on (config.toml's `settings_key`): the home got
//! a new key, or the recovery key named another computer. While it holds
//! words, a key is never followed for a rotation statement alone (link.rs):
//! whoever stole the old key can sign one.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use anyhow::{ensure, Context, Result};
use serde_json::Value;

use crate::identity::digest;
use crate::link::tls::{Recv, Tls};
use crate::link::wire::{name, Incoming};
use crate::util::LockExt;
use crate::who::{self, Ask, Told, Who};

/// How long the other side has for its words where no link is up.
const SAY: Duration = Duration::from_secs(10);

#[derive(Default)]
struct Now {
    dir: Option<PathBuf>,
    held: Option<Who>,
    /// Counts what was taken, so each is said back once.
    taken: u64,
}

#[derive(Default)]
pub struct NodeWho {
    now: Mutex<Now>,
}

impl NodeWho {
    /// The link's loop starts. A damaged file is no list: the home says it
    /// again, and the key this computer trusts still decides who is asked.
    pub fn open(&self, dir: &Path) {
        let held = who::load(dir).unwrap_or_else(|e| {
            tracing::error!(
                error = format!("{e:#}"),
                "who belongs: asking the home again"
            );
            None
        });
        let mut now = self.now.lock_ok();
        now.held = held;
        now.dir = Some(dir.into());
    }

    /// The home this computer trusts is another, or none.
    pub fn forget(&self) {
        let mut now = self.now.lock_ok();
        now.held = None;
        if let Some(dir) = &now.dir {
            let _ = std::fs::remove_file(dir.join(who::FILE));
        }
    }

    pub fn holds(&self) -> bool {
        self.now.lock_ok().held.is_some()
    }

    /// What is held, against the trusted key of digest `pin`, when the loop
    /// starts over: Some, the key to trust instead. Words of a home which
    /// that key is no part of are of another home, and go.
    pub fn settle(&self, pin: &[u8; 32]) -> Option<[u8; 32]> {
        let ours = self.now.lock_ok().held.as_ref().map(|h| h.held_by(pin));
        if ours == Some(false) {
            self.forget();
        }
        self.moves(pin)
    }

    /// The key that holds the home's settings, as far as this computer knows.
    pub fn holder(&self) -> Option<[u8; 32]> {
        self.now.lock_ok().held.as_ref().map(Who::holder)
    }

    /// What to say now; `said` is the count of what was said last on this
    /// link. None before the loop started, or with nothing new.
    pub fn ask(&self, said: &mut Option<u64>) -> Option<Ask> {
        let now = self.now.lock_ok();
        now.dir.as_ref()?;
        if *said == Some(now.taken) {
            return None;
        }
        *said = Some(now.taken);
        Some(Ask {
            who: now.held.as_ref().map(Who::text),
        })
    }

    /// Takes what `text` says if this computer, which trusts the key of
    /// digest `pin`, is to believe it. True when it is kept now.
    pub fn take(&self, pin: &[u8; 32], text: &str) -> Result<bool> {
        let new = Who::read(text)?;
        let mut now = self.now.lock_ok();
        match &now.held {
            Some(held) if *held == new => return Ok(false),
            Some(held) => {
                // Or the home lost its own, began again, and has it back.
                let back = new.restores(held) && new.number() > held.number();
                if !new.beats(held) && !back {
                    tracing::warn!("who belongs: an older or a foreign list was not taken");
                    return Ok(false);
                }
            }
            None => ensure!(new.follows(pin), "not from the home this computer trusts"),
        }
        let dir = now.dir.as_ref().context("not started")?;
        who::keep(dir, &new)?;
        tracing::info!(
            number = new.number(),
            members = new.members().len(),
            "who belongs: a newer list"
        );
        now.held = Some(new);
        now.taken += 1;
        Ok(true)
    }

    /// Asks whoever is at the other end of `tls`, which is not the key this
    /// computer trusts, for the home's words; says its own, so that a home
    /// which was overruled hears it too. True when something new is held.
    pub fn exchange(&self, pin: &[u8; 32], tls: &mut Tls) -> Result<bool> {
        tls.set_max_line(crate::ipc::door::MAX_LINE);
        let ask = Ask {
            who: self.now.lock_ok().held.as_ref().map(Who::text),
        };
        tls.send(&crate::link::wire::request(1, name::WHO, &ask))?;
        let until = std::time::Instant::now() + SAY;
        loop {
            match tls.recv()? {
                Recv::Line(line) => {
                    let Ok(Incoming::Answer { result, .. }) = Incoming::parse(&line) else {
                        anyhow::bail!("not an answer");
                    };
                    let told = result.map_err(|e| anyhow::anyhow!(e.msg))?;
                    return self.told(pin, told);
                }
                Recv::Idle if std::time::Instant::now() < until => {}
                _ => anyhow::bail!("it said nothing"),
            }
        }
    }

    pub fn told(&self, pin: &[u8; 32], told: Value) -> Result<bool> {
        let told: Told = serde_json::from_value(told)?;
        told.who.map_or(Ok(false), |text| self.take(pin, &text))
    }

    /// Whether the key of digest `pin` is one this computer has to leave for
    /// the holder of today.
    pub fn moves(&self, pin: &[u8; 32]) -> Option<[u8; 32]> {
        self.holder().filter(|holder| digest(holder) != *pin)
    }
}

#[cfg(test)]
mod tests;
