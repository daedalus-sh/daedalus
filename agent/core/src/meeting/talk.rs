//! What the two computers say, with no input or output of its own: every
//! step takes the other's message and gives the next one. A step takes
//! `self`, so a code is tried once whatever its host does; after an error
//! there is nothing left to try again with.
//!
//! ```text
//! inviter                                      joiner
//!   1  v, session, share                  →
//!   2                                     ←    v, share, proof
//!   3  proof, sealed card                 →
//!   4                                     ←    sealed card
//!   5  sealed answer                     ↔     sealed answer
//! ```
//!
//! The joiner proves the code first and the inviter says nothing more to one
//! who does not know it. Each side shows the other's name and asks whose
//! computer that is; they have joined when both gave the same answer.

use anyhow::{bail, ensure, Context, Result};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use chacha20poly1305::{
    aead::{AeadInPlace, KeyInit},
    ChaCha20Poly1305,
};
use hmac::{Hmac, Mac};
use rand_core::{OsRng, RngCore};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use super::{
    address::Address,
    code::Code,
    cpace::Half,
    join,
    signed::{self, Bytes32},
    Life,
};
use crate::{identity::Identity, joining::device_name};

pub const VERSION: u32 = 1;
/// The longest message, in bytes: what a server passes on.
pub const MAX: usize = 8192;
const NAME: &[u8] = b"meet/1";
const INVITER: &[u8] = b"inviter";
const JOINER: &[u8] = b"joiner";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Hello {
    v: u32,
    session: Bytes32,
    share: Bytes32,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Reply {
    v: u32,
    share: Bytes32,
    proof: Bytes32,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Shown {
    proof: Bytes32,
    card: String,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ShownBack {
    card: String,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Answered {
    answer: String,
}

/// What a computer says of itself: nothing here is a secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Card {
    /// Its name for people.
    pub name: String,
    /// The computer: its key.
    pub key: Bytes32,
    pub system: System,
    /// Where it is reached today (`Address::sign`), if it is anywhere yet.
    pub address: Option<String>,
}

/// What it runs: the other side must know a phone from a computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum System {
    Macos,
    Windows,
    Linux,
    Ios,
    Ipados,
}
impl System {
    /// This program's own. An iPad says so itself.
    pub const HERE: Self = if cfg!(target_os = "macos") {
        Self::Macos
    } else if cfg!(windows) {
        Self::Windows
    } else if cfg!(target_os = "ios") {
        Self::Ios
    } else {
        Self::Linux
    };
    /// As a computer names itself on the link.
    pub fn name(self) -> &'static str {
        match self {
            Self::Macos => "macos",
            Self::Windows => "windows",
            Self::Linux => "linux",
            Self::Ios => "ios",
            Self::Ipados => "ipados",
        }
    }
    pub fn phone(self) -> bool {
        matches!(self, Self::Ios | Self::Ipados)
    }
}

/// Whose the other computer is, as the person at this one says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Whose {
    Mine,
    SomebodyElses,
    /// Not the computer they expected.
    Nobodys,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Answer {
    pub whose: Whose,
    /// The home's pass to its relay for the newcomer's address
    /// (`pass::For::Line`), from the inviter.
    pub pass: Option<String>,
}

fn read<T: DeserializeOwned>(text: &str) -> Result<T> {
    ensure!(text.len() <= MAX, "a message too long");
    serde_json::from_str(text)
        .ok()
        .context("not a message of this talk")
}

fn mac(key: &[u8], parts: &[&[u8]]) -> Hmac<Sha256> {
    let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(key).expect("any length is a key");
    for part in parts {
        mac.update(part);
    }
    mac
}

/// The keys of one talk: HKDF-SHA256 over CPace's key, salted with the hash
/// of everything said before the key existed.
struct Keys {
    root: Zeroizing<[u8; 32]>,
    said: [u8; 32],
}
impl Keys {
    fn new(shared: &[u8; 64], room: &str, hello: &str, share: &[u8; 32]) -> Self {
        let mut said = vec![];
        join(&mut said, &[NAME, room.as_bytes(), hello.as_bytes(), share]);
        let said: [u8; 32] = Sha256::digest(&said).into();
        Self {
            root: Zeroizing::new(mac(&said, &[shared]).finalize().into_bytes().into()),
            said,
        }
    }
    fn key(&self, who: &[u8], what: &[u8]) -> Zeroizing<[u8; 32]> {
        let one = mac(&*self.root, &[NAME, b" ", who, b" ", what, &[1]]);
        Zeroizing::new(one.finalize().into_bytes().into())
    }
    fn proof(&self, who: &[u8]) -> Hmac<Sha256> {
        mac(&*self.key(who, b"proof"), &[&self.said])
    }
    fn prove(&self, who: &[u8]) -> Bytes32 {
        Bytes32(self.proof(who).finalize().into_bytes().into())
    }
    fn check(&self, who: &[u8], proof: &Bytes32) -> Result<()> {
        // In constant time.
        self.proof(who)
            .verify_slice(&proof.0)
            .ok()
            .context("the other computer does not know the code")
    }
    /// One key for each speaker and message, so every nonce is zero once.
    fn seal(&self, who: &[u8], what: &[u8], value: &impl Serialize) -> Result<String> {
        let mut text = serde_json::to_vec(value)?;
        ChaCha20Poly1305::new((&*self.key(who, what)).into())
            .encrypt_in_place(&Default::default(), &self.said, &mut text)
            .ok()
            .context("could not seal")?;
        Ok(URL_SAFE_NO_PAD.encode(text))
    }
    fn open<T: DeserializeOwned>(&self, who: &[u8], what: &[u8], sealed: &str) -> Result<T> {
        let mut text = URL_SAFE_NO_PAD.decode(sealed)?;
        ChaCha20Poly1305::new((&*self.key(who, what)).into())
            .decrypt_in_place(&Default::default(), &self.said, &mut text)
            .ok()
            .context("a message was changed on the way")?;
        Ok(serde_json::from_slice(&text)?)
    }

    /// The card, signed for this talk and this part in it, then sealed: a
    /// card heard in another talk is worth nothing here.
    fn seal_card(&self, who: &[u8], me: Me) -> Result<String> {
        let card = Card {
            name: device_name(me.name).context("a computer needs a name")?,
            key: Bytes32(me.id.public_key().to_bytes()),
            system: me.system,
            address: me.address,
        };
        let card = signed::sign(me.id, b"meet/1 card", &self.bound(who), &card)?;
        self.seal(who, b"card", &card)
    }
    fn open_card(
        &self,
        who: &[u8],
        id: &Identity,
        sealed: &str,
    ) -> Result<(Card, Option<Address>)> {
        let text: String = self.open(who, b"card", sealed)?;
        let mut card: Card =
            signed::open(&text, MAX, b"meet/1 card", &self.bound(who), |c: &Card| {
                c.key.0
            })?;
        ensure!(
            card.key.0 != id.public_key().to_bytes(),
            "this is the same computer"
        );
        card.name = device_name(&card.name).context("a computer without a name")?;
        let address = card.address.as_deref();
        let address = address.map(|a| Address::open(a, &card.key.0)).transpose()?;
        Ok((card, address))
    }
    fn bound(&self, who: &[u8]) -> Vec<u8> {
        let mut out = vec![];
        join(&mut out, &[&self.said, who]);
        out
    }
}

/// What CPace is told of the talk.
fn context(room: &str) -> Vec<u8> {
    let mut out = vec![];
    join(&mut out, &[NAME, room.as_bytes(), INVITER, JOINER]);
    out
}

/// The inviter, its code shown.
pub struct Inviting {
    half: Half,
    session: [u8; 32],
    hello: String,
    room: String,
    life: Life,
}

pub fn invite(code: &Code) -> Result<(String, Inviting)> {
    let life = Life::new();
    let mut session = [0; 32];
    OsRng.fill_bytes(&mut session);
    let half = Half::new(code.secret(), &context(code.room()), &session);
    let hello = serde_json::to_string(&Hello {
        v: VERSION,
        session: Bytes32(session),
        share: Bytes32(half.share),
    })?;
    let inviting = Inviting {
        half,
        session,
        hello: hello.clone(),
        room: code.room().into(),
        life,
    };
    Ok((hello, inviting))
}

impl Inviting {
    /// How long the code still works.
    pub fn left(&self) -> std::time::Duration {
        self.life.left()
    }

    /// The one guess. Nothing about this computer is said unless it is right.
    pub fn hear(self, reply: &str, me: Me) -> Result<(String, Shows)> {
        self.life.check()?;
        let reply: Reply = read(reply)?;
        ensure!(reply.v == VERSION, "the other computer needs an update");
        let mine = self.half.share;
        let shared = self.half.finish(
            &reply.share.0,
            &self.session,
            (&mine, INVITER),
            (&reply.share.0, JOINER),
        )?;
        let keys = Keys::new(&shared, &self.room, &self.hello, &reply.share.0);
        keys.check(JOINER, &reply.proof)?;
        let said = serde_json::to_string(&Shown {
            proof: keys.prove(INVITER),
            card: keys.seal_card(INVITER, me)?,
        })?;
        let life = self.life;
        Ok((said, Shows { keys, life }))
    }
}

/// This computer, for its card.
pub struct Me<'a> {
    pub id: &'a Identity,
    pub name: &'a str,
    pub system: System,
    pub address: Option<String>,
}

/// The inviter, its card sent.
pub struct Shows {
    keys: Keys,
    life: Life,
}
impl Shows {
    pub fn hear(self, card: &str, id: &Identity) -> Result<Met> {
        self.life.check()?;
        let said: ShownBack = read(card)?;
        let (card, address) = self.keys.open_card(JOINER, id, &said.card)?;
        Ok(Met {
            keys: self.keys,
            life: self.life,
            me: INVITER,
            them: JOINER,
            card,
            address,
        })
    }
}

/// The joiner, its guess made.
pub struct Joining {
    keys: Keys,
    life: Life,
}

pub fn join_by(code: Code, hello: &str) -> Result<(String, Joining)> {
    let life = Life::new();
    // Read twice: a newer version may say more than this one knows.
    #[derive(Deserialize)]
    struct Version {
        v: u32,
    }
    ensure!(
        read::<Version>(hello)?.v == VERSION,
        "one of the two computers needs an update"
    );
    let first: Hello = read(hello)?;
    let half = Half::new(code.secret(), &context(code.room()), &first.session.0);
    let mine = half.share;
    let shared = half.finish(
        &first.share.0,
        &first.session.0,
        (&first.share.0, INVITER),
        (&mine, JOINER),
    )?;
    let keys = Keys::new(&shared, code.room(), hello, &mine);
    let reply = serde_json::to_string(&Reply {
        v: VERSION,
        share: Bytes32(mine),
        proof: keys.prove(JOINER),
    })?;
    Ok((reply, Joining { keys, life }))
}

impl Joining {
    pub fn hear(self, shown: &str, me: Me) -> Result<(String, Met)> {
        self.life.check()?;
        let said: Shown = read(shown)?;
        self.keys.check(INVITER, &said.proof)?;
        let (card, address) = self.keys.open_card(INVITER, me.id, &said.card)?;
        let mine = serde_json::to_string(&ShownBack {
            card: self.keys.seal_card(JOINER, me)?,
        })?;
        let met = Met {
            keys: self.keys,
            life: self.life,
            me: JOINER,
            them: INVITER,
            card,
            address,
        };
        Ok((mine, met))
    }
}

/// Both know the code and each other's card. Now the people answer.
pub struct Met {
    keys: Keys,
    life: Life,
    me: &'static [u8],
    them: &'static [u8],
    /// The other computer; `name` is safe to show.
    pub card: Card,
    pub address: Option<Address>,
}
impl Met {
    /// 32 bytes only the two know, never sent: what a phone goes on with
    /// (`joining::Ticket::shared`).
    pub fn secret(&self) -> Zeroizing<[u8; 32]> {
        self.keys.key(b"both", b"secret")
    }
    /// How long the two may still answer.
    pub fn left(&self) -> std::time::Duration {
        self.life.left()
    }
    pub fn answer(self, answer: Answer) -> Result<(String, Waits)> {
        self.life.check()?;
        let said = serde_json::to_string(&Answered {
            answer: self.keys.seal(self.me, b"answer", &answer)?,
        })?;
        Ok((
            said,
            Waits {
                met: self,
                mine: answer.whose,
            },
        ))
    }
}

/// This side has answered.
pub struct Waits {
    met: Met,
    mine: Whose,
}
impl Waits {
    /// The other computer, joined, or why not.
    pub fn hear(self, theirs: &str) -> Result<Joined> {
        self.met.life.check()?;
        let said: Answered = read(theirs)?;
        let theirs: Answer = self.met.keys.open(self.met.them, b"answer", &said.answer)?;
        match (self.mine, theirs.whose) {
            (Whose::Nobodys, _) => bail!(SaidNo("you said no")),
            (_, Whose::Nobodys) => bail!(SaidNo("the other computer said no")),
            (a, b) if a != b => {
                bail!(SaidNo(
                    "the two answers differ on whose computers these are"
                ))
            }
            (whose, _) => Ok(Joined {
                whose,
                card: self.met.card,
                address: self.met.address,
                pass: theirs.pass,
            }),
        }
    }
}

/// The end of a talk: the other computer's key, which both hold to from now
/// on, and where to call it.
#[derive(Debug)]
pub struct Joined {
    pub whose: Whose,
    pub card: Card,
    pub address: Option<Address>,
    /// This computer's pass to the home's relay, when the other gave one.
    pub pass: Option<String>,
}

/// A person said no, or the two said different things. Any other error of
/// `Waits::hear` leaves open what the other one said.
#[derive(Debug, PartialEq, Eq)]
pub struct SaidNo(pub &'static str);
impl std::fmt::Display for SaidNo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}
impl std::error::Error for SaidNo {}

#[cfg(test)]
#[path = "talk/tests.rs"]
mod tests;
