//! A home's word that lets a computer use a meeting server: to open a room,
//! or to hold a line at its relay. The server knows the homes it serves by
//! their keys and keeps nothing else, so it needs no account and no list of
//! computers. A pass is for one server and ends by itself.

use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

use super::signed::{self, Bytes32};
use crate::identity::Identity;

const WHAT: &[u8] = b"pass/1";
const MAX: usize = 1024;
/// The longest a pass may run, so that one for a computer that left the home
/// ends without a list of the taken back.
pub const ROOM_LIFE: i64 = 600;
pub const LINE_LIFE: i64 = 7 * 24 * 3600;
/// So long after its end a line's pass still gets a moment at the relay:
/// enough for a computer that was away to ask its home for a new one.
pub const AWAY: i64 = 180 * 24 * 3600;
/// How far apart two clocks may be.
const SKEW: i64 = 300;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum For {
    Room,
    /// The computer at this address of today (`address::Reach::address`).
    Line(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pass {
    pub home: Bytes32,
    /// `host` or `host:port`, as a link writes it.
    server: String,
    #[serde(rename = "for")]
    pub used_for: For,
    pub until: i64,
}

impl Pass {
    /// Only the holder of the home's key makes one.
    pub fn sign(home: &Identity, server: &str, used_for: For, now: i64) -> Result<String> {
        let life = match used_for {
            For::Room => ROOM_LIFE,
            For::Line(_) => LINE_LIFE,
        };
        let pass = Self {
            home: Bytes32(home.public_key().to_bytes()),
            server: server.into(),
            used_for,
            until: now + life,
        };
        signed::sign(home, WHAT, b"", &pass)
    }

    /// What the server `server` reads. Whether it serves the home is its own
    /// question.
    pub fn open(text: &str, server: &str, now: i64) -> Result<Self> {
        let pass = Self::open_ended(text, server, now)?;
        ensure!(!pass.ended(now), "the pass has ended");
        Ok(pass)
    }

    pub fn ended(&self, now: i64) -> bool {
        self.until <= now - SKEW
    }

    /// The same, and a line's that ended not long ago (`AWAY`).
    pub fn open_ended(text: &str, server: &str, now: i64) -> Result<Self> {
        let pass: Self = signed::open(text, MAX, WHAT, b"", |p: &Self| p.home.0)?;
        ensure!(pass.server == server, "a pass for another server");
        let life = match pass.used_for {
            For::Room => ROOM_LIFE,
            For::Line(_) => LINE_LIFE,
        };
        let after = match pass.used_for {
            For::Room => SKEW,
            For::Line(_) => AWAY,
        };
        ensure!(pass.until > now - after, "the pass has ended");
        ensure!(pass.until <= now + life + SKEW, "the pass runs too long");
        Ok(pass)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pass_is_for_one_server_and_ends() {
        let home = Identity::generate();
        let now = 1_800_000_000;
        let text = Pass::sign(&home, "meet.example.org", For::Line("abc".into()), now).unwrap();
        let read = |server, now| Pass::open(&text, server, now);
        let pass = read("meet.example.org", now).unwrap();
        assert_eq!(pass.home.0, home.public_key().to_bytes());
        assert_eq!(pass.used_for, For::Line("abc".into()));
        assert!(read("other.example.org", now).is_err());
        assert!(read("meet.example.org", now + LINE_LIFE + SKEW).is_err());
        // One that ended is good for a moment at the relay, and no more.
        let late = |now| Pass::open_ended(&text, "meet.example.org", now);
        assert!(!late(now).unwrap().ended(now));
        let away = now + LINE_LIFE + AWAY;
        assert!(late(away - 1).unwrap().ended(away - 1) && late(away).is_err());
        let room = Pass::sign(&home, "meet.example.org", For::Room, now).unwrap();
        let ended = now + ROOM_LIFE + SKEW;
        assert!(Pass::open_ended(&room, "meet.example.org", ended).is_err());
        // Signed to run for ever by a clock years ahead.
        assert!(read("meet.example.org", now - 2 * SKEW).is_err());
        assert!(Pass::open(&text[1..], "meet.example.org", now).is_err());
    }
}
