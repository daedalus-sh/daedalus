//! Who belongs to a home, as every one of its computers keeps it: two kinds
//! of signed text, copied whole.
//!
//! - **The words** say who may sign: the key that holds the settings, and
//!   the public half of the recovery key. Each word names the word before
//!   it, so together they are one chain from the home's first key. A word is
//!   signed by the holder of the word before, or by that word's recovery key.
//! - **The list** says which keys belong, under the last word, and is signed
//!   by the holder it names.
//!
//! Which of two is kept (`Who::beats`): the one whose chain goes further;
//! under the same last word, the list with the higher number; and where two
//! chains part, the recovery key's word over a holder's. So whoever steals
//! the computer that holds the settings can sign for a while, and nothing it
//! ever signs stands once the recovery key has named another. Two words of
//! one holder at the same place never replace each other: only the recovery
//! key settles that.
//!
//! Only public keys are in here: no names, no addresses, no secret.

use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::identity::{digest, Identity};
use crate::meeting::signed::{self, Bytes32};

const WORD: &[u8] = b"daedalus who word/1";
const LIST: &[u8] = b"daedalus who list/1";
const VERSION: u8 = 1;
const MAX_WORD: usize = 1024;
const MAX_LIST: usize = 96 * 1024;
pub const MAX_MEMBERS: usize = 512;
/// Holders' words stop before the end, so there is always room for the
/// recovery key's.
const MAX_WORDS: usize = 256;
const MAX_HOLDERS_WORDS: usize = 192;
/// The whole, as it travels and as it is kept.
pub const MAX: usize = 384 * 1024;
/// Where a meeting server takes a home's words (`Words`).
pub const PATH: &str = "/meet/who";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Computer,
    /// A person's phone.
    Device,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Member {
    pub key: Bytes32,
    pub kind: Kind,
}

/// Who signed a word.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum By {
    Holder,
    Recovery,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Word {
    v: u8,
    number: u64,
    by: By,
    holder: Bytes32,
    #[serde(deserialize_with = "Option::deserialize")]
    recovery: Option<Bytes32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct List {
    v: u8,
    number: u64,
    members: Vec<Member>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Whole {
    origin: Bytes32,
    words: Vec<String>,
    list: String,
}

/// The words without the list, for a meeting server: it learns which key
/// the home it serves has now, and no computer's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Only {
    origin: Bytes32,
    words: Vec<String>,
}

/// What stands after a word.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Head {
    by: By,
    number: u64,
    holder: [u8; 32],
    recovery: Option<[u8; 32]>,
    /// What the next word and the list are bound to.
    mark: [u8; 32],
}

impl Head {
    fn first(origin: [u8; 32]) -> Self {
        Self {
            by: By::Holder,
            number: 0,
            holder: origin,
            recovery: None,
            mark: mark(b"origin", &origin),
        }
    }

    fn after(&self, text: &str) -> Result<Self> {
        let body = signed::peek::<Word>(text, MAX_WORD)?;
        let signer = match body.by {
            By::Holder => self.holder,
            By::Recovery => self.recovery.context("no recovery key to sign it")?,
        };
        let word: Word = signed::open(text, MAX_WORD, WORD, &self.mark, |_| signer)?;
        ensure!(word.v == VERSION, "a word of another version");
        ensure!(word.number > self.number, "a word with an older number");
        Ok(Self {
            by: word.by,
            number: word.number,
            holder: word.holder.0,
            recovery: word.recovery.map(|r| r.0),
            mark: mark(b"word", text.as_bytes()),
        })
    }
}

fn mark(what: &[u8], of: &[u8]) -> [u8; 32] {
    let mut all = Sha256::new();
    all.update(b"daedalus who/1\0");
    all.update(what);
    all.update(b"\0");
    all.update(of);
    all.finalize().into()
}

/// The first key and every word after it, checked.
fn heads(origin: [u8; 32], words: &[String]) -> Result<Vec<Head>> {
    ensure!(words.len() <= MAX_WORDS, "too many words");
    let mut heads = vec![Head::first(origin)];
    for word in words {
        let next = heads[heads.len() - 1].after(word)?;
        heads.push(next);
    }
    Ok(heads)
}

/// Whether the chain `new` stands over `old`, both from one first key; None
/// when they are the same.
fn over(new: &[Head], old: &[Head]) -> Option<bool> {
    let same = new.iter().zip(old).take_while(|(n, o)| n.mark == o.mark);
    let same = same.count();
    Some(match (new.get(same), old.get(same)) {
        (None, None) => return None,
        (Some(_), None) => true,
        (None, Some(_)) => false,
        (Some(n), Some(o)) => match (n.by, o.by) {
            (By::Recovery, By::Holder) => true,
            (By::Recovery, By::Recovery) => (n.number, n.mark) > (o.number, o.mark),
            (By::Holder, _) => false,
        },
    })
}

/// Where the key `is` looks for stands in the chain, if that key itself
/// signed what comes after it. A stranger can begin a chain, name that key as
/// its second holder and a recovery key of its own beside it; until the key
/// has signed, nothing there is its word.
fn proved(heads: &[Head], is: impl Fn(&[u8; 32]) -> bool) -> Option<usize> {
    let signed = |at: usize| heads.get(at + 1).is_none_or(|next| next.by == By::Holder);
    (0..heads.len()).find(|at| is(&heads[*at].holder) && signed(*at))
}

/// A home's words alone, checked (`Only`).
#[derive(Debug, Clone)]
pub struct Words {
    /// From the known key on.
    heads: Vec<Head>,
}

impl Words {
    /// `known` is asked about each key the text names, before any signature
    /// is checked: a stranger's words cost nothing.
    pub fn read(text: &[u8], known: impl Fn(&[u8; 32]) -> bool) -> Result<Self> {
        ensure!(text.len() <= MAX, "too long");
        let only: Only = serde_json::from_slice(text)?;
        ensure!(only.words.len() <= MAX_WORDS, "too many words");
        let mut any = known(&only.origin.0);
        for word in &only.words {
            any |= known(&signed::peek::<Word>(word, MAX_WORD)?.holder.0);
        }
        ensure!(any, "not a home known here");
        let mut heads = heads(only.origin.0, &only.words)?;
        let from = proved(&heads, known).context("the key known here did not sign it")?;
        // No list is here, so a chain that ends at that key proves nothing.
        ensure!(from + 1 < heads.len(), "nothing new");
        heads.drain(..from);
        Ok(Self { heads })
    }
    /// The key it was believed by.
    pub fn known(&self) -> [u8; 32] {
        self.heads[0].holder
    }
    /// The key that holds the settings today.
    pub fn holder(&self) -> [u8; 32] {
        self.heads[self.heads.len() - 1].holder
    }
    /// As `Who::beats`.
    pub fn beats(&self, ours: &Self) -> bool {
        over(&self.heads, &ours.heads) == Some(true)
    }
}

/// The words and the list, checked: there is no other way to have one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Who {
    whole: Whole,
    /// The first key, then one for each word.
    heads: Vec<Head>,
    list: List,
}

impl Who {
    /// A home that has none yet: `home` holds its settings.
    pub fn begin(home: &Identity, members: Vec<Member>, now: u64) -> Result<Self> {
        let origin = home.public_key().to_bytes();
        let whole = Whole {
            origin: Bytes32(origin),
            words: vec![],
            list: String::new(),
        };
        let mut who = Self {
            whole,
            heads: vec![Head::first(origin)],
            list: List {
                v: VERSION,
                number: 0,
                members: vec![],
            },
        };
        who.sign_list(home, members, now)?;
        Ok(who)
    }

    pub fn read(text: &str) -> Result<Self> {
        ensure!(text.len() <= MAX, "too long");
        let whole: Whole = serde_json::from_str(text)?;
        let heads = heads(whole.origin.0, &whole.words)?;
        let head = &heads[heads.len() - 1];
        let list: List = signed::open(&whole.list, MAX_LIST, LIST, &head.mark, |_| head.holder)?;
        ensure!(list.v == VERSION, "a list of another version");
        ensure!(list.members.len() <= MAX_MEMBERS, "too many members");
        ensure!(
            list.members.windows(2).all(|w| w[0].key.0 < w[1].key.0),
            "the list is not in order"
        );
        Ok(Self { whole, heads, list })
    }

    pub fn text(&self) -> String {
        serde_json::to_string(&self.whole).expect("texts and a key")
    }

    /// The words alone (`Words`); None before the first one.
    pub fn words(&self) -> Option<String> {
        let only = Only {
            origin: self.whole.origin,
            words: self.whole.words.clone(),
        };
        let text = || serde_json::to_string(&only).expect("texts and a key");
        (!self.is_first()).then(text)
    }

    fn head(&self) -> &Head {
        &self.heads[self.heads.len() - 1]
    }

    /// The key that holds the home's settings.
    pub fn holder(&self) -> [u8; 32] {
        self.head().holder
    }

    pub fn recovery(&self) -> Option<[u8; 32]> {
        self.head().recovery
    }

    /// The list's number: it only rises.
    pub fn number(&self) -> u64 {
        self.list.number
    }

    pub fn members(&self) -> &[Member] {
        &self.list.members
    }

    pub fn has(&self, key: &[u8; 32]) -> bool {
        let at = self.list.members.binary_search_by(|m| m.key.0.cmp(key));
        at.is_ok()
    }

    /// Nobody has signed a word yet.
    pub fn is_first(&self) -> bool {
        self.whole.words.is_empty()
    }

    /// Whether whoever trusts the key of digest `pin`, and nothing else, can
    /// follow the chain from there to the holder of today (`proved`; at the
    /// end of the chain the list is what that key signed).
    pub fn follows(&self, pin: &[u8; 32]) -> bool {
        proved(&self.heads, |key| digest(key) == *pin).is_some()
    }

    /// Whether the key of digest `pin` ever held the settings, in a chain
    /// that is believed already.
    pub fn held_by(&self, pin: &[u8; 32]) -> bool {
        self.heads.iter().any(|h| digest(&h.holder) == *pin)
    }

    /// Whether the chain names `from` as the holder, and `to` then or later.
    pub fn leads(&self, from: &[u8; 32], to: &[u8; 32]) -> bool {
        let at = self.heads.iter().position(|h| h.holder == *from);
        at.is_some_and(|at| self.heads[at..].iter().any(|h| h.holder == *to))
    }

    /// The same words with another list.
    pub fn with_members(&self, home: &Identity, members: Vec<Member>, now: u64) -> Result<Self> {
        let mut next = self.clone();
        next.sign_list(home, members, now)?;
        Ok(next)
    }

    /// One word more, and the list again under it: `home` holds the settings
    /// from here on. `signer` is the holder of today or the recovery key.
    pub fn with_word(
        &self,
        by: By,
        signer: &Identity,
        home: &Identity,
        recovery: Option<[u8; 32]>,
        now: u64,
    ) -> Result<Self> {
        let most = match by {
            By::Holder => MAX_HOLDERS_WORDS,
            By::Recovery => MAX_WORDS,
        };
        ensure!(self.whole.words.len() < most, "no room for another word");
        let head = self.head();
        let word = Word {
            v: VERSION,
            number: after(head.number, now)?,
            by,
            holder: Bytes32(home.public_key().to_bytes()),
            recovery: recovery.map(Bytes32),
        };
        let word = signed::sign(signer, WORD, &head.mark, &word)?;
        let mut next = self.clone();
        next.heads.push(head.after(&word)?);
        next.whole.words.push(word);
        next.sign_list(home, self.list.members.clone(), now)?;
        Ok(next)
    }

    fn sign_list(&mut self, home: &Identity, mut members: Vec<Member>, now: u64) -> Result<()> {
        let head = self.head();
        if home.public_key().to_bytes() != head.holder {
            bail!("this computer does not hold the settings");
        }
        members.sort_by_key(|m| m.key.0);
        members.dedup_by_key(|m| m.key.0);
        ensure!(members.len() <= MAX_MEMBERS, "too many members");
        let list = List {
            v: VERSION,
            number: after(self.list.number, now)?,
            members,
        };
        self.whole.list = signed::sign(home, LIST, &head.mark, &list)?;
        self.list = list;
        Ok(())
    }

    /// Whether a computer that holds `ours` takes this one instead (module
    /// doc). Never for the same one, an older one, or another home's.
    pub fn beats(&self, ours: &Self) -> bool {
        self.whole.origin == ours.whole.origin
            && over(&self.heads, &ours.heads).unwrap_or(self.list.number > ours.list.number)
    }

    /// Whether this one goes on where the holder lost its own and began again:
    /// `ours` has no word yet and the same holder signs both. Its key could
    /// have signed any word here itself, so nobody gains by it.
    pub fn restores(&self, ours: &Self) -> bool {
        self.whole.origin != ours.whole.origin && ours.is_first() && self.holder() == ours.holder()
    }

    /// The digest of the whole, to say which one a computer holds.
    pub fn mark(&self) -> [u8; 32] {
        mark(b"whole", self.text().as_bytes())
    }
}

/// At least the time, so a computer that lost its number is still believed.
fn after(number: u64, now: u64) -> Result<u64> {
    let next = number.checked_add(1).context("no number is left")?;
    Ok(next.max(now))
}

#[cfg(test)]
mod tests;
