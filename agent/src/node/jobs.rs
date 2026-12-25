//! Where each job of the home lives (core/src/jobs.rs), as this computer
//! remembers it: `jobs.json` beside config.toml, written when the computer
//! that keeps the settings says something new. The one whose key this computer
//! trusts is config.toml's alone; nothing here can move it.

use std::path::{Path, PathBuf};

use daedalus_core::jobs::JobHome;

fn file(config: &Path) -> PathBuf {
    config.with_file_name("jobs.json")
}

/// What was last kept beside `config`; nothing when there is none, or it is
/// not one the service wrote.
pub fn load(config: &Path) -> Vec<JobHome> {
    let path = file(config);
    let Ok(text) = std::fs::read_to_string(&path) else {
        return vec![];
    };
    if let Err(e) = crate::private::check_owner(&path) {
        tracing::warn!(error = %e, "jobs.json is not trusted; waiting to be told again");
        return vec![];
    }
    serde_json::from_str(&text).unwrap_or_default()
}

/// Keep `jobs`; an empty list (nobody is trusted any more) takes the file away.
pub fn keep(config: &Path, jobs: &[JobHome]) {
    let path = file(config);
    let done = if jobs.is_empty() {
        match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    } else {
        serde_json::to_string_pretty(jobs)
            .map_err(std::io::Error::other)
            .and_then(|t| {
                crate::util::write_atomic(&path, t.as_bytes(), crate::util::Access::Mode(0o644))
            })
    };
    if let Err(e) = done {
        tracing::warn!(path = %path.display(), error = %e, "where the jobs live was not kept");
    }
}
