//! How two computers that know nothing of each other meet: a short code read
//! from one and typed on the other, and a server between them that passes a
//! few messages it can neither read nor change unseen. `SPEC.md` beside this
//! file is the wire format; other programs depend on it.
//!
//! - `code`: the code people type, and the link a QR code holds
//! - `cpace`: the exchange that turns the code into a key, one guess a side
//! - `talk`: the messages, with no input or output of their own
//! - `room`: the server's rooms, and both sides' way through a talk
//! - `address`: a computer's signed word on where it is reached today
//! - `pass`: a home's signed word that lets a computer use the server
//!
//! Only names, public keys and addresses are said here. Nothing that must
//! stay secret for years may be: the exchange does not resist a quantum
//! computer that comes later.

pub mod address;
pub mod code;
mod cpace;
pub mod pass;
pub mod room;
pub mod signed;
pub mod talk;

use std::time::{Duration, Instant, SystemTime};

/// How long a code works, by the clock of each of the three.
pub const LIFE: Duration = Duration::from_secs(600);

/// The ten minutes. Two clocks, because one stops while a computer sleeps
/// and a person can set the other.
#[derive(Clone, Copy)]
struct Life {
    start: Instant,
    wall: SystemTime,
}
impl Life {
    fn new() -> Self {
        Self {
            start: Instant::now(),
            wall: SystemTime::now(),
        }
    }
    fn left(&self) -> Duration {
        let slept = self.wall.elapsed().unwrap_or_default();
        LIFE.saturating_sub(self.start.elapsed().max(slept))
    }
    fn check(&self) -> anyhow::Result<()> {
        anyhow::ensure!(!self.left().is_zero(), "the code has expired");
        Ok(())
    }
}

/// Appends the parts, each after its length, so that no two lists of parts
/// give the same bytes. Lengths as CPace writes them (LEB128).
pub(crate) fn join(out: &mut Vec<u8>, parts: &[&[u8]]) {
    for part in parts {
        let mut n = part.len();
        while n > 0x7f {
            out.push(n as u8 | 0x80);
            n >>= 7;
        }
        out.push(n as u8);
        out.extend_from_slice(part);
    }
}
