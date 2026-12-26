//! What the agent on a Mac asks of the agent inside its small Linux: this
//! runner's `Machine` (runner.rs), one call to a connection, a line of JSON
//! each way. The answer is `Result<_, String>`, the reason in words.
//!
//! The image is pinned and is older than the agent that starts it, so a
//! change here needs a new image: raise `PROTOCOL`, make the image
//! (agent/macos/linux/README.md) and pin it. An agent never talks to a Linux of
//! another number.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use serde::{Deserialize, Serialize};

pub const PROTOCOL: u32 = 2;
/// The vsock ports the Linux answers on, to the Mac alone: helper.swift has
/// the same two.
pub const CALLS: u32 = 1024;
/// Takes an app's port as two bytes, the high one first, then is a connection
/// to it. `document::MODELS` is no app's: a container's name follows, after
/// its length, and the connection is the next one that this container makes
/// to that port of its own network. Until then it says `WAITS` each second,
/// then `COMES`; `NOT` is that the container does not run. An image from
/// before card 11.11 hangs up, so this alone raises no `PROTOCOL`.
pub const DOOR: u32 = 1026;
pub const WAITS: u8 = b'.';
pub const COMES: u8 = b'V';
pub const NOT: u8 = b'!';
/// The longest line either side reads.
pub const LONGEST: u64 = 32 << 20;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Call {
    /// `Hello`.
    Hello,
    /// The Mac's time. `{"off_ms": …}`, how far off it was.
    Time {
        ms: i64,
    },
    /// Stop every app, then the Linux.
    Stop,
    Setup,
    Ready,
    Podman {
        args: Vec<String>,
        env: Option<String>,
        limit: Duration,
    },
    HostId(u32),
    Look(String),
    Wrote(String),
    WriteFile {
        path: String,
        text: String,
    },
    KeepFiles(BTreeSet<String>),
    /// What the apps wrote, on the disk.
    Written,
    /// The folders of the Mac that are there and no others, by the place
    /// each is shared at: found at the path they have on the Mac.
    Folders(BTreeMap<String, String>),
    /// Podman's own store gone, as when apps are switched off.
    Rest,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Hello {
    pub protocol: u32,
    pub version: String,
}
