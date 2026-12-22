//! The body of an `aoe` message (link/wire.rs `IntegrationMessage`): one
//! reading of a recorded game, as the game writes it.

use serde::{Deserialize, Serialize};

/// What one message holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// The reader itself: where it looks, what it found, what went wrong.
    Client,
    /// One game's lobby, from its recording's header: settings, players, map.
    Game,
    /// Where the reading of one game stands: its clock, whether it is being
    /// played, whether it ended.
    Status,
    /// A run of one game's operations, in order (`first` is the place of
    /// the first; each carries its own).
    Ops,
    #[serde(other)]
    Unknown,
}

/// One reading. `key` is the game (the lobby's id, with the clock it starts
/// at when restored from a save); empty for `client`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Frame {
    /// Counts up within one run of the agent.
    pub seq: u64,
    /// When it was read, RFC 3339.
    pub at: String,
    pub kind: Kind,
    pub key: String,
    pub body: serde_json::Value,
}

impl Frame {
    /// A short key of printable ASCII and a short clock; the link bounds
    /// the size.
    pub fn check(&self) -> Result<(), String> {
        if self.key.len() > 128 || !self.key.bytes().all(|b| (0x21..0x7f).contains(&b)) {
            return Err("a game's key is at most 128 bytes of printable ASCII".into());
        }
        if self.at.len() > 64 {
            return Err("a frame's clock is too long".into());
        }
        if self.kind == Kind::Unknown {
            return Err("a frame of a kind this controller does not know".into());
        }
        Ok(())
    }
}
