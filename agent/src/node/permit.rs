//! What this machine lets the server have, switched on at the machine by its
//! owner (core/allow.rs): the one writer of config.toml's `allow` while the
//! service runs, and what a change does at once.
//!
//! - **At the start** (`settle`) a file from before the list is written out:
//!   a joined machine keeps what it did (every name it had, and `state`,
//!   `awake` and `updates`, which it did unasked; `apps` where it was on), and
//!   one that never joined allows nothing. `inventory` it never did, so it is
//!   off until somebody switches it on. Joined is a pin and a kept policy,
//!   which only an approval writes.
//! - **A switch** (`switch`, `allow.set` on the local socket) edits the file,
//!   then `take`: the policy is masked again, the apps' switch follows, and
//!   the link starts over, so the server keeps nothing of what was on.
//! - **`daedalus-agent allow`** writes the file itself as an administrator
//!   and asks `link.reload` (`reload`): how the app does it on Windows, where
//!   the socket serves every signed-in user.
//! - A log-out, another controller and a revocation empty the list.

use std::path::Path;
use std::sync::Mutex;

use anyhow::{bail, Result};

use crate::core::allow::{Allow, Entry};
use crate::core::config::{self, Config, ALLOW_VERSION};
use crate::core::shared::Shared;
use crate::node::checks;
use crate::util::LockExt;

/// One edit of the file at a time.
static EDIT: Mutex<()> = Mutex::new(());

/// The machine's list at the service's start (module doc).
pub fn settle(cfg: &Config, path: &Path, joined: bool, apps: bool) -> Allow {
    if cfg.keeps_settings() {
        return Allow::all();
    }
    if cfg.allow_version >= ALLOW_VERSION {
        return Allow::of(Some(cfg.allow.as_deref().unwrap_or_default()));
    }
    let list = before(cfg.allow.as_deref(), joined, apps);
    if path.exists() {
        match config::set_allow_at(path, &list) {
            Ok(()) => tracing::info!(
                ?list,
                joined,
                "allow: what this computer did is written down"
            ),
            Err(e) => tracing::error!(
                error = format!("{e:#}"),
                "allow: not written down; tried again at the next start"
            ),
        }
    }
    Allow::of(Some(&list))
}

/// What a file without `allow_version` meant.
fn before(list: Option<&[String]>, joined: bool, apps: bool) -> Vec<String> {
    let mut out: Vec<String> = match list {
        Some(l) => l.to_vec(),
        None if !joined => vec![],
        None => Entry::all()
            .filter(|e| !Entry::NEW.contains(e) && *e != Entry::Inventory)
            .map(|e| e.name().to_string())
            .collect(),
    };
    if joined {
        for e in Entry::NEW {
            if (e != Entry::Apps || apps) && !out.iter().any(|n| n == e.name()) {
                out.push(e.name().into());
            }
        }
    }
    out
}

/// Switch `entry` in the config.toml at `path`.
pub fn set_at(path: &Path, entry: Entry, on: bool) -> Result<()> {
    let _one = EDIT.lock_ok();
    let cfg = config::load_at(path)?;
    if cfg.allow_version < ALLOW_VERSION {
        bail!("start the agent once first: it has not written down what this computer allows");
    }
    let mut list = cfg.allow.unwrap_or_default();
    list.retain(|n| n.trim() != entry.name());
    if on {
        list.push(entry.name().into());
    }
    config::set_allow_at(path, &list)
}

/// Whether `entry` may be switched on here: the computer has it to give, and
/// what it needs (node/checks/). One that is on already stays so.
pub fn may(path: &Path, entry: Entry) -> Result<()> {
    if !entry.offered() {
        bail!("this computer has no \"{}\" to switch on", entry.label());
    }
    let list = config::load_at(path)?.allow.unwrap_or_default();
    if !list.iter().any(|n| n.trim() == entry.name()) {
        if let Some(why) = checks::stops(entry) {
            bail!("{why}");
        }
    }
    Ok(())
}

/// `allow.set`: the file, then the running service.
pub fn switch(shared: &Shared, path: &Path, entry: Entry, on: bool) -> Result<()> {
    if on {
        may(path, entry)?;
    }
    set_at(path, entry, on)?;
    reload(shared, path)?;
    tracing::info!(%entry, on, "allow: switched at this computer");
    Ok(())
}

/// The list in the config.toml at `path`, taken by the running service.
pub fn reload(shared: &Shared, path: &Path) -> Result<()> {
    let cfg = config::load_at(path)?;
    // A file that has no list yet changes nothing here (`settle`).
    if !cfg.keeps_settings() && cfg.allow_version >= ALLOW_VERSION {
        take(
            shared,
            Allow::of(Some(cfg.allow.as_deref().unwrap_or_default())),
        );
    }
    Ok(())
}

/// Nothing is allowed any more: the controller it was said to is gone.
pub fn forget(shared: &Shared, path: &Path) {
    let _one = EDIT.lock_ok();
    if path.exists() {
        if let Err(e) = config::set_allow_at(path, &[]) {
            tracing::error!(error = format!("{e:#}"), "allow: the list was not emptied");
        }
    }
    take(shared, Allow::of(Some(&[])));
}

fn take(shared: &Shared, allow: Allow) {
    let before = shared.settings.allow();
    if before == allow {
        return;
    }
    shared.settings.set_allow(allow.clone());
    apps_follow(&allow);
    if allow.permits(Entry::Apps) && !before.permits(Entry::Apps) {
        shared.containers.switched();
    }
    shared.link.again();
}

/// The apps' own switch says what the list says.
pub fn apps_follow(allow: &Allow) {
    // Tests take lists against a real data directory's path: never write it.
    if cfg!(test) || !crate::os::containers::SUPPORTED {
        return;
    }
    let on = allow.permits(Entry::Apps);
    if on != crate::node::containers::switched_on() {
        if let Err(e) = crate::node::containers::switch(on) {
            tracing::error!(error = %e, on, "allow: the apps' switch did not follow");
        }
    }
}

#[cfg(test)]
mod tests;
