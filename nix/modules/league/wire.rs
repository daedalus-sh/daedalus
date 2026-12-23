//! The body of a `league` message (link/wire.rs `IntegrationMessage`): one
//! reading of the client or the game, as it answered.

use serde::{Deserialize, Serialize};

/// What one message read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// The client itself: whether it runs, its phase, how it was reached.
    Client,
    /// One endpoint of the client's own API (the LCU), by its path.
    Lcu,
    /// The game's Live Client Data API (`127.0.0.1:2999`), by its path.
    Live,
    #[serde(other)]
    Unknown,
}

/// One reading, sent when it changed and again every few minutes whatever
/// it says.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Frame {
    /// Counts up within one run of the reader.
    pub seq: u64,
    /// When it was read, RFC 3339.
    pub at: String,
    pub kind: Kind,
    /// The path read (`/lol-gameflow/v1/session`, `/liveclientdata/allgamedata`);
    /// empty for `client`.
    pub key: String,
    /// The endpoint's JSON as it answered, or null when there is nothing
    /// there now (the client closed, no lobby, the game ended).
    pub body: serde_json::Value,
}

/// The longest key a frame may name.
pub const MAX_KEY: usize = 512;

impl Frame {
    /// A key of printable ASCII within its bound and a short clock; the link
    /// bounds the size.
    pub fn check(&self) -> Result<(), String> {
        if self.key.len() > MAX_KEY || !self.key.bytes().all(|b| (0x21..0x7f).contains(&b)) {
            return Err(format!(
                "a key is at most {MAX_KEY} bytes of printable ASCII"
            ));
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
