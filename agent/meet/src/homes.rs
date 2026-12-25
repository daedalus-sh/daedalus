//! The homes served here. The host lists each by one key; a home that got a
//! new one says so with its own words (`daedalus_core::who`), which lead from
//! the key on the list to the key of today. Kept in memory: a home that is
//! turned away after a restart says them again.

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, MutexGuard, PoisonError};

use anyhow::{ensure, Result};
use daedalus_core::who::Words;

type Key = [u8; 32];

#[derive(Debug, Default)]
pub struct Homes {
    listed: HashSet<Key>,
    /// The words of each, by the key on the list.
    moved: Mutex<HashMap<Key, Words>>,
}

impl Homes {
    pub fn new(listed: HashSet<Key>) -> Self {
        Self {
            listed,
            moved: Mutex::default(),
        }
    }

    fn moved(&self) -> MutexGuard<'_, HashMap<Key, Words>> {
        self.moved.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The key on the list stays served beside the new one: the passes it
    /// signed run on.
    pub fn serves(&self, key: &Key) -> bool {
        self.listed.contains(key) || self.moved().values().any(|w| w.holder() == *key)
    }

    /// One new key for each key on the list, and the recovery key's word over
    /// a holder's: whoever stole an old key takes no place from its home.
    pub fn hear(&self, text: &[u8]) -> Result<()> {
        let words = Words::read(text, |key| self.listed.contains(key))?;
        let mut moved = self.moved();
        let held = moved.get(&words.known());
        let newer = held.is_none_or(|h| words.beats(h) || h.holder() == words.holder());
        ensure!(newer, "older than what is known");
        moved.insert(words.known(), words);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use daedalus_core::identity::Identity;
    use daedalus_core::who::{By, Who};

    fn key(id: &Identity) -> Key {
        id.public_key().to_bytes()
    }

    #[test]
    fn a_home_with_a_new_key_is_served_and_nobody_else_by_its_words() {
        let ids: Vec<_> = (0..5).map(|_| Identity::generate()).collect();
        let [first, second, thief, recovery, stranger] = &ids[..] else {
            unreachable!()
        };
        let homes = Homes::new(HashSet::from([key(first)]));
        let begun = Who::begin(first, vec![], 1).unwrap();
        let named = begun
            .with_word(By::Holder, first, first, Some(key(recovery)), 2)
            .unwrap();
        // The key on the list is stolen, and names the thief's.
        let stolen = named.with_word(By::Holder, first, thief, None, 3).unwrap();
        let hear = |who: &Who| homes.hear(who.words().unwrap().as_bytes());
        hear(&stolen).unwrap();
        assert!(homes.serves(&key(thief)) && !homes.serves(&key(second)));
        // The recovery key's word takes that back, for good.
        let back = named
            .with_word(By::Recovery, recovery, second, Some(key(recovery)), 4)
            .unwrap();
        hear(&back).unwrap();
        assert!(homes.serves(&key(second)) && !homes.serves(&key(thief)));
        assert!(hear(&stolen).is_err());
        hear(&back).unwrap();
        assert!(homes.serves(&key(second)) && homes.serves(&key(first)));

        // Another home's, one that only names a key listed here, and noise.
        let other = Who::begin(stranger, vec![], 1).unwrap();
        let other = other.with_word(By::Holder, stranger, thief, None, 2);
        assert!(hear(&other.unwrap()).is_err());
        let mut forged: serde_json::Value = serde_json::from_str(&back.words().unwrap()).unwrap();
        forged["origin"] = hex::encode(key(stranger)).into();
        assert!(homes.hear(forged.to_string().as_bytes()).is_err());
        for bad in [&b""[..], b"{}", &vec![b' '; daedalus_core::who::MAX + 1]] {
            assert!(homes.hear(bad).is_err());
        }
        assert!(!homes.serves(&key(stranger)) && !homes.serves(&key(thief)));
    }
}
