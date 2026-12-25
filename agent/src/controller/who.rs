//! Who belongs, on the home's side (crate::who): it signs the list, every
//! computer gets it over its link, and says back which one it holds.
//!
//! **What is signed** is what the store lets in, asked again at every change
//! and every second (link/registry.rs). A set that is the same is not signed
//! again. `Registry::may_speak` asks this list.
//!
//! **Whose word counts.** The home signs with its own key. A computer may
//! hold a chain that goes further: this home's own, when its files are from
//! a backup, and then it is taken back; or one where the recovery key names
//! another holder, and then this home is `overruled`. It signs nothing more
//! until the recovery key says otherwise. Nothing here takes over by itself.
//!
//! **Files**, each written whole or not at all: `who.json`, what every
//! computer holds too, and `who-heard.json`, which one each of them holds.
//! Without the second the computers only say it again.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use anyhow::{bail, ensure, Context, Result};
use daedalus_core::meeting::signed::Bytes32;
use daedalus_store::ownership::enrollment::grants::belonging::Belongs;
use serde::{Deserialize, Serialize};

use super::rotation::Keys;
use crate::identity::Identity;
use crate::util::{write_atomic, Access, LockExt};
use crate::who::{self, Ask, By, Kind, Member, Told, Who};

pub const HEARD_FILE: &str = "who-heard.json";
/// Removals still waiting to be heard that are kept, the newest.
const MAX_REMOVED: usize = 64;

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Heard {
    /// The number of the list each computer holds, by its key.
    computers: BTreeMap<String, u64>,
    /// What the pages called everyone on the list.
    names: BTreeMap<String, String>,
    removed: Vec<Removed>,
    /// Whose recovery key the words name.
    recovery: Option<Named>,
}

/// Off the list, and not yet known to every computer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Removed {
    key: Bytes32,
    name: String,
    /// Seconds.
    at: u64,
    /// The first list without it.
    number: u64,
}

/// The home's recovery key as the words name it, whose it is, and the digest
/// the store knows it by: another digest there says the two parted.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Named {
    pub key: Bytes32,
    pub person: i64,
    pub name: String,
    pub digest: Bytes32,
}

/// What the pages say of it.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct View {
    /// The recovery key named another computer.
    pub overruled: bool,
    /// The recovery key the words name.
    pub recovery: Option<[u8; 32]>,
    /// Whose that is, when it was named here.
    pub named: Option<Named>,
    /// How many computers are on the list.
    pub computers: usize,
    /// Computers that hold no list yet, by key.
    pub without: Vec<[u8; 32]>,
    pub removed: Vec<Waiting>,
}

/// What the pages say of it, by name (service/web/nodes.rs).
#[derive(Debug, Serialize)]
pub struct Page {
    /// The recovery key gave the settings to another computer.
    pub overruled: bool,
    pub without: Vec<Without>,
    pub removed: Vec<Unheard>,
}
/// A computer that holds no list yet: one with an older Daedalus, or one that
/// has been off since its home has one.
#[derive(Debug, Serialize)]
pub struct Without {
    pub name: String,
    pub connected: bool,
}
/// A removed computer, since when (seconds), and who has not heard.
#[derive(Debug, Serialize)]
pub struct Unheard {
    pub name: String,
    pub at: u64,
    pub waiting: Vec<String>,
}

/// A removed computer, and who has not heard.
#[derive(Debug, PartialEq, Eq)]
pub struct Waiting {
    pub name: String,
    pub at: u64,
    pub by: Vec<[u8; 32]>,
}

#[derive(Default)]
struct Now {
    who: Option<Who>,
    heard: Heard,
}

pub struct Home {
    dir: PathBuf,
    keys: Arc<Keys>,
    now: Mutex<Now>,
}

impl Home {
    /// Before the first computer is answered. A damaged list is begun again,
    /// and taken back from the first computer that holds it.
    pub fn open(dir: &Path, keys: Arc<Keys>) -> Self {
        let who = who::load(dir).unwrap_or_else(|e| {
            tracing::error!(error = format!("{e:#}"), "who belongs: beginning again");
            None
        });
        let heard = std::fs::read(dir.join(HEARD_FILE)).ok();
        let heard = heard.and_then(|text| serde_json::from_slice(&text).ok());
        let this = Self {
            dir: dir.into(),
            keys,
            now: Mutex::new(Now {
                who,
                heard: heard.unwrap_or_default(),
            }),
        };
        if let Err(e) = this.follow_keys(&mut this.now.lock_ok()) {
            tracing::error!(
                error = format!("{e:#}"),
                "who belongs: no word for the new key"
            );
        }
        this
    }

    /// A new key that has no word yet: the last start was cut off between
    /// the two.
    fn follow_keys(&self, now: &mut Now) -> Result<()> {
        let (old, new) = (self.keys.current(), self.keys.forward());
        let Some(who) = &now.who else {
            return Ok(());
        };
        if old.public_key() == new.public_key() || who.holder() != *old.public_key().as_bytes() {
            return Ok(());
        }
        let next = who.with_word(By::Holder, &old, &new, who.recovery(), who::now())?;
        self.keep(now, next)
    }

    fn keep(&self, now: &mut Now, who: Who) -> Result<()> {
        who::keep(&self.dir, &who)?;
        now.who = Some(who);
        Ok(())
    }
    fn keep_heard(&self, now: &Now) {
        let kept = serde_json::to_vec(&now.heard)
            .map_err(anyhow::Error::from)
            .and_then(|text| {
                Ok(write_atomic(
                    &self.dir.join(HEARD_FILE),
                    &text,
                    Access::Private,
                )?)
            });
        if let Err(e) = kept {
            tracing::warn!(error = format!("{e:#}"), "who belongs: what was heard");
        }
    }

    /// The key this home signs with, if the words still name it.
    fn signer(&self, who: &Who) -> Option<Identity> {
        self.keys.holding(&who.holder())
    }

    /// Signs again when who belongs changed. `ask` reads that under this
    /// lock, so an older answer never replaces a newer one. What it read is
    /// the answer.
    pub fn refresh(&self, ask: impl FnOnce() -> Result<Vec<Belongs>>) -> Result<Vec<Belongs>> {
        let mut locked = self.now.lock_ok();
        let now = &mut *locked;
        let all = ask()?;
        let mut members: Vec<Member> = all
            .iter()
            .map(|b| Member {
                key: Bytes32(b.key),
                kind: if b.device {
                    Kind::Device
                } else {
                    Kind::Computer
                },
            })
            .collect();
        members.sort_by_key(|m| m.key.0);
        members.dedup_by_key(|m| m.key.0);
        let next = match &now.who {
            None => {
                // The old key first: computers that trust it can follow.
                let old = self.keys.current();
                self.keep(now, Who::begin(&old, members, who::now())?)?;
                self.follow_keys(now)?;
                None
            }
            Some(who) if who.members() == members => None,
            Some(who) => match self.signer(who) {
                Some(id) => Some(who.with_members(&id, members, who::now())?),
                None => return Ok(all),
            },
        };
        let mut heard = now.heard.clone();
        if let Some(next) = next {
            let gone = now.who.iter().flat_map(Who::members);
            for m in gone.filter(|m| !next.has(&m.key.0)) {
                let key = hex::encode(m.key.0);
                heard.removed.push(Removed {
                    key: m.key,
                    name: heard.names.get(&key).cloned().unwrap_or(key),
                    at: who::now(),
                    number: next.number(),
                });
            }
            self.keep(now, next)?;
        }
        let who = now.who.as_ref().context("just kept")?;
        heard.names = all
            .iter()
            .map(|b| (hex::encode(b.key), b.name.clone()))
            .collect();
        heard.settle(who);
        self.keep_heard_if(now, heard);
        Ok(all)
    }

    fn keep_heard_if(&self, now: &mut Now, heard: Heard) {
        if serde_json::to_value(&heard).ok() != serde_json::to_value(&now.heard).ok() {
            now.heard = heard;
            self.keep_heard(now);
        }
    }

    /// What the computer with `key` holds, said over its link; answered with
    /// ours unless both hold the same. True when theirs went further and is
    /// ours now: who belongs is asked for again. The mark is of the list it
    /// holds once it has the answer.
    pub fn hear(&self, key: &[u8; 32], ask: &Ask) -> Result<(Told, [u8; 32], bool)> {
        let theirs = ask.who.as_deref().map(Who::read).transpose()?;
        let mut locked = self.now.lock_ok();
        let now = &mut *locked;
        let ours = now.who.as_ref().context("no list yet")?;
        let mut taken = false;
        if let Some(theirs) = &theirs {
            let back = self.signer(theirs).filter(|_| theirs.restores(ours));
            let next = match back {
                // Signed anew, over the number of what this home began since.
                Some(id) => {
                    let number = who::now().max(ours.number() + 1);
                    Some(theirs.with_members(&id, ours.members().to_vec(), number)?)
                }
                None => theirs.beats(ours).then(|| theirs.clone()),
            };
            if let Some(next) = next {
                self.keep(now, next)?;
                self.follow_keys(now)?;
                taken = true;
                if now.who.as_ref().is_some_and(|w| self.signer(w).is_none()) {
                    tracing::error!(
                        "who belongs: the recovery key named another computer; this one signs nothing more"
                    );
                }
            }
        }
        let ours = now.who.as_ref().context("just kept")?;
        let mut heard = now.heard.clone();
        let same = theirs.as_ref() == Some(ours);
        match &theirs {
            // Another home's, or an older chain: nothing it holds counts.
            Some(t) if same || ours.beats(t) => {
                heard.computers.insert(hex::encode(key), t.number());
            }
            _ => {
                heard.computers.remove(&hex::encode(key));
            }
        }
        let (mark, who) = (ours.mark(), (!same).then(|| ours.text()));
        heard.settle(ours);
        self.keep_heard_if(now, heard);
        Ok((Told { who }, mark, taken))
    }

    /// The list as it travels, and its mark.
    pub fn list(&self) -> Option<([u8; 32], Told)> {
        let now = self.now.lock_ok();
        let who = now.who.as_ref()?;
        let told = Told {
            who: Some(who.text()),
        };
        Some((who.mark(), told))
    }
    /// The words alone, for a meeting server.
    pub fn words(&self) -> Option<String> {
        self.now.lock_ok().who.as_ref()?.words()
    }
    pub fn mark(&self) -> Option<[u8; 32]> {
        self.now.lock_ok().who.as_ref().map(Who::mark)
    }

    /// Whether `key` is a computer on the list.
    pub fn has_computer(&self, key: &[u8; 32]) -> bool {
        let now = self.now.lock_ok();
        let mut members = now.who.iter().flat_map(Who::members);
        members.any(|m| m.key.0 == *key && m.kind == Kind::Computer)
    }

    /// One word more. `with` is the recovery key's private half, where the
    /// person typed it: its word stands over whatever anybody else signed.
    /// `holder` is the key that holds the settings from here on.
    fn word(
        &self,
        now: &mut Now,
        with: Option<&Identity>,
        holder: &Identity,
        recovery: Option<[u8; 32]>,
    ) -> Result<()> {
        let who = now.who.as_ref().context("no list yet")?;
        let next = match with {
            Some(key) => {
                ensure!(
                    who.recovery() == Some(*key.public_key().as_bytes()),
                    WRONG_KEY
                );
                who.with_word(By::Recovery, key, holder, recovery, who::now())?
            }
            None => {
                let Some(id) = self.signer(who) else {
                    bail!(OVERRULED);
                };
                who.with_word(By::Holder, &id, holder, recovery, who::now())?
            }
        };
        self.keep(now, next)
    }

    /// Before a word: no computer ever joined, and none holds a list.
    fn begin(&self, now: &mut Now) -> Result<()> {
        if now.who.is_none() {
            let first = Who::begin(&self.keys.current(), vec![], who::now())?;
            self.keep(now, first)?;
            self.follow_keys(now)?;
        }
        Ok(())
    }

    /// The home gets a new key (rotation.rs, which calls this in time).
    pub fn new_key(&self, new: &Identity, with: Option<&Identity>) -> Result<()> {
        let mut now = self.now.lock_ok();
        self.begin(&mut now)?;
        let recovery = now.who.as_ref().and_then(Who::recovery);
        self.word(&mut now, with, new, recovery)
    }

    /// The recovery key is another from here on, or none.
    pub fn name_recovery(&self, with: Option<&Identity>, recovery: Option<Named>) -> Result<()> {
        let mut now = self.now.lock_ok();
        self.begin(&mut now)?;
        let holder = self.keys.forward();
        let key = recovery.as_ref().map(|n| n.key.0);
        self.word(&mut now, with, &holder, key)?;
        now.heard.recovery = recovery;
        self.keep_heard(&now);
        Ok(())
    }

    /// Whether the person's typed key, of this public half, is the one the
    /// words name.
    pub fn recovers(&self, key: &[u8; 32]) -> bool {
        let now = self.now.lock_ok();
        now.who.as_ref().and_then(Who::recovery) == Some(*key)
    }

    /// What the pages call the computer with `key`.
    pub fn name_of(&self, key: &[u8; 32]) -> String {
        let key = hex::encode(key);
        let now = self.now.lock_ok();
        now.heard.names.get(&key).cloned().unwrap_or(key)
    }

    /// `connected` is asked about a computer by its key.
    pub fn page(&self, connected: impl Fn(&[u8; 32]) -> bool) -> Page {
        let view = self.view();
        Page {
            overruled: view.overruled,
            without: view
                .without
                .iter()
                .map(|key| Without {
                    name: self.name_of(key),
                    connected: connected(key),
                })
                .collect(),
            removed: view
                .removed
                .into_iter()
                .map(|r| Unheard {
                    name: r.name,
                    at: r.at,
                    waiting: r.by.iter().map(|key| self.name_of(key)).collect(),
                })
                .collect(),
        }
    }

    pub fn view(&self) -> View {
        let now = self.now.lock_ok();
        let Some(who) = &now.who else {
            return View::default();
        };
        let computers = || who.members().iter().filter(|m| m.kind == Kind::Computer);
        let holds = |key: &[u8; 32]| now.heard.computers.get(&hex::encode(key)).copied();
        View {
            overruled: self.signer(who).is_none(),
            recovery: who.recovery(),
            named: now
                .heard
                .recovery
                .clone()
                .filter(|n| who.recovery() == Some(n.key.0)),
            computers: computers().count(),
            without: computers()
                .map(|m| m.key.0)
                .filter(|key| holds(key).is_none())
                .collect(),
            removed: now
                .heard
                .removed
                .iter()
                .map(|r| Waiting {
                    name: r.name.clone(),
                    at: r.at,
                    by: computers()
                        .map(|m| m.key.0)
                        .filter(|key| holds(key).is_some_and(|n| n < r.number))
                        .collect(),
                })
                .collect(),
        }
    }
}

pub const WRONG_KEY: &str = "that is not this home's recovery key";
pub const OVERRULED: &str = "the recovery key gave this home's settings to another computer";

impl Heard {
    /// What `who` leaves of it: who is off the list holds none, and a
    /// removal every holder heard of is over.
    fn settle(&mut self, who: &Who) {
        let on = |key: &str| {
            let mut raw = [0; 32];
            hex::decode_to_slice(key, &mut raw).is_ok() && who.has(&raw)
        };
        self.computers.retain(|key, _| on(key));
        let oldest = self.computers.values().min().copied();
        self.removed
            .retain(|r| !who.has(&r.key.0) && oldest.is_some_and(|n| n < r.number));
        let over = self.removed.len().saturating_sub(MAX_REMOVED);
        self.removed.drain(..over);
    }
}

#[cfg(test)]
mod tests;
