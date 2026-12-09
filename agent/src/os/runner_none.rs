//! GitHub's runner on an OS the agent does not run it on yet: every call
//! refuses, and the capability is not offered (api/mod.rs).

use std::path::{Path, PathBuf};

use crate::jobs::JobState;
use crate::node::runners::Account;

pub const SUPPORTED: bool = false;

const WHY: &str = "this agent runs GitHub runners on macOS only";

pub fn account() -> Result<Account, String> {
    Err(WHY.into())
}

pub fn launch(_: &Account, _: &str, _: &Path, _: &str) -> Result<(), String> {
    Err(WHY.into())
}

pub fn show(_: &Account, _: &str) -> Result<JobState, String> {
    Err(WHY.into())
}

pub fn stop(_: &Account, _: &str) -> Result<(), String> {
    Err(WHY.into())
}

pub fn clean(_: &Account, _: &str) {}

pub fn log_path(_: &Account, _: &str) -> PathBuf {
    PathBuf::new()
}

pub fn worker_log(_: &Account, _: &str) -> Option<PathBuf> {
    None
}

pub fn cost(_: u32) -> Option<(u64, u64)> {
    None
}
