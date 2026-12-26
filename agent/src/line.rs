//! The direct line (core/src/net/line.rs) between a computer and its home:
//! what the two say about it over the link, and what each keeps of it. The
//! home's side is controller/line.rs, a computer's node/line.rs.
//!
//! The link and santree's pipe go over the line when there is one, and the
//! way they always went when there is not. Updates never do: they come from
//! the release feed, and a line has no talk by which one could.

use std::path::Path;

use anyhow::{Context, Result};
use daedalus_core::meeting::signed::Bytes32;
use serde::{Deserialize, Serialize};

use crate::util::{write_atomic, Access};

/// What a talk over the line is for. The other side drops any other name.
pub mod talk {
    /// The link (link/), as over TCP: its own TLS, keys and grants.
    pub const LINK: &str = "link";
    /// To the session host on the home, which checks the key itself.
    pub const SESSIONS: &str = "sessions";
    /// To the home: which apps of its other computers open here
    /// (node/front/away.rs).
    pub const APPS: &str = "apps";
    /// A visit to one of them: from a computer to the home, and from the home to
    /// the computer with the app.
    pub const VISIT: &str = "visit";
    /// A request to the models of the computer that is asked (node/models.rs),
    /// from the home.
    pub const MODEL: &str = "model";
    /// To the home: a request to its models, from an app the home put on this
    /// computer (node/asks.rs).
    pub const ASK: &str = "ask";
    /// From the home: run this app, or take it off (crate::orders).
    pub const RUN: &str = "run";
}

/// The link's `line`: a computer asks how to call its home.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ask {
    /// Its own signed note, once it has a line; its pass is for that address.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// The home's answer: nothing while it has no line.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Told {
    /// The home's signed note.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Its relay, and the caller's pass there.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub relay: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pass: Option<String>,
}

/// What a computer keeps to call its home before any link is up.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Known {
    /// The home's key: the note is believed for this one alone.
    pub key: Bytes32,
    /// The key that signed the note, where the home has a new one since: its
    /// address is the same, and the note under the new key comes over the link.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signed_by: Option<Bytes32>,
    pub note: String,
    pub relay: Option<String>,
    pub pass: Option<String>,
}

/// Both sides' file, private: the line's address key above all, so that the
/// address, and the passes for it, outlive a restart.
#[derive(Clone, Serialize, Deserialize)]
pub struct Kept {
    pub address_key: Bytes32,
    /// The home's: its line has been on, and starts with it from now on.
    #[serde(default)]
    pub on: bool,
    /// A computer's.
    #[serde(default)]
    pub home: Option<Known>,
}

impl Kept {
    /// The file, or a new address where there is none or it is damaged: the
    /// other side only needs the next note.
    pub fn load(file: &Path) -> Self {
        let kept = std::fs::read(file).ok();
        let kept = kept.and_then(|text| serde_json::from_slice(&text).ok());
        kept.unwrap_or_else(|| Self {
            address_key: Bytes32(*crate::identity::Identity::generate().seed()),
            on: false,
            home: None,
        })
    }
    pub fn keep(&self, file: &Path) -> Result<()> {
        let text = serde_json::to_vec(self)?;
        write_atomic(file, &text, Access::Private).context("keeping the line's file")
    }
}
