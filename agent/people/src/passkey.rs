//! Passkeys: signing in with what unlocks the computer or the phone, and no
//! password. WebAuthn's two answers, checked here and nowhere else.
//!
//! **The name.** A browser makes a passkey for one site name, and only on a
//! page it trusts: https, or `localhost` and what is under it. So a home with
//! no domain has them too, as `<name>.localhost`, on the computer that shows
//! the page. Where a browser has none, the password is the way in.
//!
//! **What is checked**, for both answers: the kind, a challenge this process
//! made in the last five minutes and that nobody used, the page's own origin,
//! the site name's hash, and that the person was seen by their device (a
//! fingerprint, a face, its password). A new passkey is taken at its word
//! ("none" attestation): it is its owner's own claim. An answer must carry a
//! signature by the key the store has, and a count that went up if it counts.
//!
//! **Asked again.** Where a page asks for the password again before an act a
//! borrowed browser must not do, a passkey does as well: its answer gives a
//! word good once, for a minute, in the password's place.
use super::*;
pub use daedalus_store::people::passkeys::Listed;
use daedalus_store::people::passkeys::{New, Passkey};
use ring::signature::{UnparsedPublicKey, ECDSA_P256_SHA256_ASN1, ED25519};
use serde::Deserialize;
use std::collections::HashMap;

/// How long a browser may take to answer.
pub const CHALLENGE_TTL: i64 = 5 * 60;
/// How long an answer stands for the password.
const WORD_TTL: i64 = 60;
const WORD: &str = "passkey:";
/// More than this many open questions and the oldest goes.
const OPEN: usize = 256;

/// The page an answer came from.
#[derive(Debug, Clone)]
pub struct Page {
    pub origin: String,
    /// The site name: the host alone, no port.
    pub name: String,
}

/// An answer as the page sends it: base64url, no padding.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Answer {
    id: String,
    client: String,
    data: String,
    #[serde(default)]
    signature: String,
}
#[derive(Deserialize)]
struct Client {
    #[serde(rename = "type")]
    kind: String,
    challenge: String,
    origin: String,
    #[serde(rename = "crossOrigin", default)]
    cross: bool,
}

/// A passkey just made.
pub(crate) struct Made {
    id: Vec<u8>,
    key: Vec<u8>,
    count: u32,
}
impl Made {
    pub(crate) fn new(&self) -> New<'_> {
        New {
            id: &self.id,
            key: &self.key,
            count: self.count,
        }
    }
}

/// What the pages and the store share of it, in memory alone: a restart
/// forgets both, and the page asks again.
#[derive(Default)]
pub(crate) struct Passkeys {
    /// Challenge → until when.
    open: Mutex<HashMap<String, i64>>,
    /// A word's digest → whose, until when.
    words: Mutex<HashMap<[u8; 32], (i64, i64)>>,
}

const PRESENT: u8 = 0x01;
const VERIFIED: u8 = 0x04;
const KEY_INSIDE: u8 = 0x40;

impl Passkeys {
    pub(crate) fn challenge(&self, now: i64) -> String {
        let made = URL_SAFE_NO_PAD.encode(random::<32>());
        let mut open = self.open.lock().unwrap_or_else(|e| e.into_inner());
        open.retain(|_, until| *until > now);
        if open.len() >= OPEN {
            let oldest = open.iter().min_by_key(|(_, t)| **t).map(|(c, _)| c.clone());
            oldest.and_then(|c| open.remove(&c));
        }
        open.insert(made.clone(), now + CHALLENGE_TTL);
        made
    }
    fn spend(&self, challenge: &str, now: i64) -> bool {
        let mut open = self.open.lock().unwrap_or_else(|e| e.into_inner());
        open.remove(challenge).is_some_and(|until| until > now)
    }
    /// The parts both answers share: the id, the raw client data and the
    /// authenticator's data, once everything about them is right.
    fn read(&self, text: &str, kind: &str, page: &Page, now: i64) -> Option<Read> {
        let a: Answer = serde_json::from_str(text).ok()?;
        let bytes = |s: &str| URL_SAFE_NO_PAD.decode(s).ok();
        let (id, client, data) = (bytes(&a.id)?, bytes(&a.client)?, bytes(&a.data)?);
        let said: Client = serde_json::from_slice(&client).ok()?;
        let head = data.get(..37)?;
        let flags = head[32];
        let good = self.spend(&said.challenge, now)
            && said.kind == kind
            && said.origin == page.origin
            && !said.cross
            && head[..32] == sha256(page.name.as_bytes())
            && flags & PRESENT != 0
            && flags & VERIFIED != 0
            && (1..=1023).contains(&id.len());
        let count = u32::from_be_bytes(head[33..37].try_into().ok()?);
        good.then(|| Read {
            count,
            signature: bytes(&a.signature).unwrap_or_default(),
            id,
            client,
            data,
        })
    }
    /// A passkey the browser just made, or None.
    pub(crate) fn made(&self, text: &str, page: &Page, now: i64) -> Option<Made> {
        let r = self.read(text, "webauthn.create", page, now)?;
        if r.data[32] & KEY_INSIDE == 0 {
            return None;
        }
        // After the head: the maker's id (16), the passkey's id with its
        // length, then the public key.
        let len = usize::from(u16::from_be_bytes(r.data.get(53..55)?.try_into().ok()?));
        let id = r.data.get(55..55 + len)?;
        let key = r.data.get(55 + len..)?;
        if id != r.id {
            return None;
        }
        Some(Made {
            key: public_key(key)?,
            count: r.count,
            id: r.id,
        })
    }
    /// The word that stands for `person`'s password once.
    pub(crate) fn word(&self, person: i64, now: i64) -> String {
        let word = format!("{WORD}{}", URL_SAFE_NO_PAD.encode(random::<32>()));
        let mut words = self.words.lock().unwrap_or_else(|e| e.into_inner());
        words.retain(|_, (_, until)| *until > now);
        words.insert(sha256(word.as_bytes()), (person, now + WORD_TTL));
        word
    }
    /// Whether `typed` is such a word of `person`'s; spent by asking.
    pub(crate) fn stands(&self, person: i64, typed: &str, now: i64) -> bool {
        let mut words = self.words.lock().unwrap_or_else(|e| e.into_inner());
        typed.starts_with(WORD)
            && words
                .remove(&sha256(typed.as_bytes()))
                .is_some_and(|(whose, until)| whose == person && until > now)
    }
}

struct Read {
    id: Vec<u8>,
    client: Vec<u8>,
    data: Vec<u8>,
    signature: Vec<u8>,
    count: u32,
}

/// The two kinds of key asked for, as CTAP2's canonical CBOR writes them: one
/// layout each, so nothing is parsed. What follows it (extensions) is left
/// out. Kept as one byte for the kind and then the key.
fn public_key(cose: &[u8]) -> Option<Vec<u8>> {
    const P256: &[u8] = &[0xa5, 1, 2, 3, 0x26, 0x20, 1, 0x21, 0x58, 32];
    const Y: &[u8] = &[0x22, 0x58, 32];
    const ED: &[u8] = &[0xa4, 1, 1, 3, 0x27, 0x20, 6, 0x21, 0x58, 32];
    if let Some(rest) = cose.strip_prefix(P256) {
        let (x, rest) = (rest.get(..32)?, rest.get(32..)?);
        let y = rest.strip_prefix(Y)?.get(..32)?;
        // 0x04 begins an uncompressed point, and names the kind as well.
        return Some([&[4], x, y].concat());
    }
    let x = cose.strip_prefix(ED)?.get(..32)?;
    Some([&[1], x].concat())
}
fn signed(key: &[u8], r: &Read) -> bool {
    let whole = [&r.data[..], &sha256(&r.client)].concat();
    match key.split_first() {
        Some((4, _)) => UnparsedPublicKey::new(&ECDSA_P256_SHA256_ASN1, key)
            .verify(&whole, &r.signature)
            .is_ok(),
        Some((1, key)) => UnparsedPublicKey::new(&ED25519, key)
            .verify(&whole, &r.signature)
            .is_ok(),
        _ => false,
    }
}

impl People {
    /// A question for the browser to answer with a passkey.
    pub fn passkey_challenge(&self, now: i64) -> String {
        self.passkeys.challenge(now)
    }

    /// Whether this code would make the first owner now: asked before the
    /// browser makes a passkey that would be for nothing.
    pub fn setup_code_works(&self, code: &str, now: i64) -> Result<Result<(), Refusal>> {
        if self.owner_exists()? {
            return Ok(Err(Refusal::OwnerExists));
        }
        let Some(digest) = setup_digest(code) else {
            return Ok(Err(Refusal::Code));
        };
        let live = self.access(false, |s| s.setup_code_live(&digest, now))?;
        Ok(live.then_some(()).ok_or(Refusal::Code))
    }

    /// The first owner, with a passkey and no password.
    pub fn setup_with_passkey(
        &self,
        code: &str,
        username: &str,
        answer: &str,
        page: &Page,
        now: i64,
    ) -> Result<Result<(Token, Principal), Refusal>> {
        if !valid_username(username) {
            return Ok(Err(Refusal::InvalidUsername));
        }
        if let Err(r) = self.setup_code_works(code, now)? {
            return Ok(Err(r));
        }
        let Some(made) = self.passkeys.made(answer, page, now) else {
            return Ok(Err(Refusal::Passkey));
        };
        let code = setup_digest(code).expect("it just worked");
        let token = Token::mint();
        let done = self.access(true, |s| {
            let digest = token.digest();
            s.setup_first_owner_with_passkey(&code, username, &made.new(), &digest, now, TIMING)
        })?;
        Ok(set_up(done, token, now))
    }

    /// Whose passkey answered, when everything about the answer is right.
    fn passkey_of(&self, answer: &str, page: &Page, now: i64) -> Result<Option<Person>> {
        let Some(r) = self.passkeys.read(answer, "webauthn.get", page, now) else {
            return Ok(None);
        };
        let Some(Passkey { person, key, .. }) = self.access(false, |s| s.passkey(&r.id))? else {
            return Ok(None);
        };
        if person.disabled || !signed(&key, &r) {
            return Ok(None);
        }
        let used = self.access(true, |s| s.passkey_used(&r.id, r.count, now))?;
        Ok(used.then_some(person))
    }

    /// A sign-in with a passkey: it says itself who it is.
    pub fn sign_in_with_passkey(
        &self,
        answer: &str,
        page: &Page,
        now: i64,
    ) -> Result<Result<(Token, Principal), Refusal>> {
        let Some(person) = self.passkey_of(answer, page, now)? else {
            return Ok(Err(Refusal::Passkey));
        };
        let token = Token::mint();
        let open = self.access(true, |s| {
            s.session_open(person.id, &token.digest(), now, TIMING)
        })?;
        Ok(if open {
            Ok((token, principal(person, now, now + TIMING.max)))
        } else {
            Err(Refusal::Passkey)
        })
    }

    /// The word that stands for `actor`'s password once, for a passkey of
    /// theirs.
    pub fn passkey_again(
        &self,
        actor: &Principal,
        answer: &str,
        page: &Page,
        now: i64,
    ) -> Result<Result<String, Refusal>> {
        let whose = self.passkey_of(answer, page, now)?;
        Ok(whose
            .filter(|p| p.id == actor.person.id)
            .map(|p| self.passkeys.word(p.id, now))
            .ok_or(Refusal::Passkey))
    }

    /// One more passkey for `actor`, their password or a passkey asked again.
    pub fn add_passkey(
        &self,
        actor: &Principal,
        password: &str,
        answer: &str,
        page: &Page,
        now: i64,
    ) -> Result<Result<(), Refusal>> {
        if !self.verify_own_password(actor, password, now)? {
            return Ok(Err(Refusal::Credentials));
        }
        let Some(made) = self.passkeys.made(answer, page, now) else {
            return Ok(Err(Refusal::Passkey));
        };
        let added = self.access(true, |s| s.passkey_add(&actor.person, &made.new(), now))?;
        Ok(added.then_some(()).ok_or(Refusal::Passkey))
    }

    /// Takes one away; the last way in stays.
    pub fn remove_passkey(
        &self,
        actor: &Principal,
        id: &str,
        now: i64,
    ) -> Result<Result<(), Refusal>> {
        let id = URL_SAFE_NO_PAD.decode(id).unwrap_or_default();
        let gone = self.access(true, |s| s.passkey_remove(&actor.person, &id, now))?;
        Ok(gone.then_some(()).ok_or(Refusal::LastWayIn))
    }

    /// Whether `actor` has a password, and their passkeys.
    pub fn ways_in(&self, actor: &Principal) -> Result<(bool, Vec<Listed>)> {
        self.access(false, |s| s.ways_in(actor.person.id))
    }
}

#[cfg(test)]
mod tests;
