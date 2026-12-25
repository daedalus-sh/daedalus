//! Who belongs to the home (`daedalus_core::who`), as both sides keep it and
//! say it: the home's side is controller/who.rs, a computer's node/who.rs.
//!
//! One file, written whole or not at all, so a power cut leaves the last one
//! or the new one. A computer says what it holds and hears the newer one; it
//! asks again once it has kept that, which is how the home knows it did.

use std::path::Path;

use anyhow::{Context, Result};
pub use daedalus_core::who::{By, Kind, Member, Who};
use serde::{Deserialize, Serialize};

use crate::util::{write_atomic, Access};

pub const FILE: &str = "who.json";

/// The link's `who`: what a computer holds, if anything.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ask {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub who: Option<String>,
}

/// The answer, and the home's `who` event: the newer one, or nothing where
/// both hold the same.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Told {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub who: Option<String>,
}

/// None where there is no file. A damaged one is an error: what it said is
/// not known, and that is not the same as nothing.
pub fn load(dir: &Path) -> Result<Option<Who>> {
    match std::fs::read_to_string(dir.join(FILE)) {
        Ok(text) => Who::read(&text)
            .map(Some)
            .with_context(|| format!("{FILE} is damaged")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| format!("reading {FILE}")),
    }
}

pub fn keep(dir: &Path, who: &Who) -> Result<()> {
    write_atomic(&dir.join(FILE), who.text().as_bytes(), Access::Private)
        .with_context(|| format!("keeping {FILE}"))
}

/// Seconds, for a number that is at least the time.
pub fn now() -> u64 {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    now.map_or(0, |t| t.as_secs())
}
