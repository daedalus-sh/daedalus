//! Where a computer is reached today, in its own signed word. The computer
//! is its key, and that never changes; the address is whatever carries the
//! line this year (`kind`), and a newer note replaces it. So another
//! transport, or another kind of address, is a new note and not a new
//! computer.
//!
//! The note says where to call, not who answers: whoever answers proves the
//! computer's key on the line itself (net/line.rs).

use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

use super::signed::{self, Bytes32};
use crate::identity::Identity;

const WHAT: &[u8] = b"address/1";
pub const MAX: usize = 4096;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reach {
    /// What carries the line and how its address is written: `iroh/1`, or
    /// `home/1`, a home's web address with its link's in `direct`.
    pub kind: String,
    /// The address, as that transport writes it.
    pub address: String,
    /// The relays it listens at.
    pub relays: Vec<String>,
    /// `ip:port`s that may work without one.
    pub direct: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Address {
    v: u32,
    /// The computer: its key.
    pub key: Bytes32,
    /// Rises with every note this computer makes; the highest counts.
    pub number: u64,
    pub reach: Reach,
}

impl Address {
    /// `number` is the host's to keep: above the last one it signed.
    pub fn sign(id: &Identity, number: u64, reach: Reach) -> Result<String> {
        let key = Bytes32(id.public_key().to_bytes());
        let v = 1;
        let text = signed::sign(
            id,
            WHAT,
            b"",
            &Self {
                v,
                key,
                number,
                reach,
            },
        )?;
        ensure!(text.len() <= MAX, "too many addresses");
        Ok(text)
    }

    /// The note of the computer whose key is `of`.
    pub fn open(text: &str, of: &[u8; 32]) -> Result<Self> {
        let note: Self = signed::open(text, MAX, WHAT, b"", |n: &Self| n.key.0)?;
        ensure!(note.v == 1, "an address of a newer kind");
        ensure!(note.key.0 == *of, "another computer's address");
        Ok(note)
    }

    /// The same, for somebody who knows an earlier one: an old note played
    /// again changes nothing.
    pub fn newer(self, known: &Self) -> Option<Self> {
        (self.key == known.key && self.number > known.number).then_some(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_note_is_its_computers_and_only_a_newer_one_counts() {
        let (a, b) = (Identity::generate(), Identity::generate());
        let (ka, kb) = (a.public_key().to_bytes(), b.public_key().to_bytes());
        let reach = |address: &str| Reach {
            kind: "iroh/1".into(),
            address: address.into(),
            relays: vec!["https://meet.example.org".into()],
            direct: vec!["192.0.2.7:4242".into()],
        };
        let first = Address::sign(&a, 1, reach("one")).unwrap();
        let second = Address::sign(&a, 2, reach("two")).unwrap();
        let old = Address::open(&first, &ka).unwrap();
        let new = Address::open(&second, &ka).unwrap();
        assert!(Address::open(&first, &kb).is_err());
        assert_eq!(new.clone().newer(&old), Some(new.clone()));
        assert_eq!(old.newer(&new), None);
        assert_eq!(new.clone().newer(&new), None);
        // Another's note in this one's name, and one changed on the way.
        let body = second.split_once('.').unwrap().0;
        let theirs = Address::sign(&b, 9, reach("evil")).unwrap();
        let mixed = format!("{body}.{}", theirs.split_once('.').unwrap().1);
        assert!(Address::open(&mixed, &ka).is_err());
        assert!(Address::open(&theirs, &ka).is_err());
    }
}
