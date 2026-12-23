//! Self-update from the engine repository's `agent-v*` releases.
//!
//! The loop asks GitHub for the repository's releases, keeps the ones whose
//! tag is `agent-v<semver>` (the engine's own releases are `v*` and are not
//! ours), newest first, neither drafts nor prereleases, newer than this
//! agent, and reads each one's `release.json` until one holds: signed with a
//! release key compiled in (`RELEASE_PUBLIC_KEYS`), its version its tag's,
//! and for this binary's own target the size and SHA-256 of every asset
//! (feed.rs, signature.rs). Each asset is downloaded, capped at its size and
//! flushed to disk, and kept only when it hashes to the manifest — on
//! Windows and Linux beside the binary as `.new` (files.rs); on macOS the
//! one app bundle, unpacked into its slot's stage and fenced there — Apple's
//! signature with our team, the manifest's version from the staged service
//! itself (bundle.rs, slot.rs); the probation is recorded; only then is the
//! running binary renamed to `.old` and the new one moved into its place —
//! on macOS the two bundles exchanged, the previous one kept as `old` —
//! the new service binary asked its version — the manifest's, or it all
//! goes back — and the process exits non-zero: the Service Control
//! Manager's recovery action (launchd's KeepAlive on macOS, systemd's
//! `Restart=always` on Linux) starts it again on the new binary, on
//! probation until it has run long enough to prove itself, the previous
//! one kept for going back to (probation.rs).
//!
//! Trust is the key, not the transport: GitHub over TLS says where the files
//! are, the signed manifest says what they are. Losing every listed private
//! key strands every agent on its version — the recovery copies are the
//! operator's, outside this repository.
//!
//! Whether a newer release is fetched and applied or only reported is
//! config.toml's `updates` (`Config::self_update_off`).
//!
//! **Kept, then applied from the box** (wave 6.3.8, agent 0.40.0). The
//! updater no longer installs a release by itself. Every check it fetches
//! the newest signed release newer than this agent, verifies it and keeps it
//! staged (`Kept`; the status page and the box read it as `update_ready`).
//! It installs a release only when the box asks for it by version: the
//! policy's `agent_pin`, which the box sets per machine or for all
//! (Devices › Add and manage). The box's apply, by what it names (`apply_of`):
//!
//! | the box's apply is…                  | the updater                                          |
//! |--------------------------------------|------------------------------------------------------|
//! | absent                               | keeps the newest ready, installs nothing             |
//! | this agent's version                 | keeps the newest ready, installs nothing             |
//! | newer                                | installs exactly it (the kept one, or fetched), never one past it |
//! | older                                | installs nothing: an apply never downgrades           |
//! | not signed, not published, not found | installs nothing, and says why                       |
//! | rolled back from on this machine     | installs nothing, and says why                       |
//! | not `<semver>`, or below `PIN_FLOOR` | installs nothing, and says why                       |
//!
//! A release is installed only as before: its manifest signed with a key
//! compiled in, and on probation, with the running binaries kept to go back
//! to. Going back is the probation's alone (probation.rs): the box never
//! asks for an older version, and the box refuses to store one older than
//! the machine runs (controller/decisions.rs). Nothing is kept or fetched
//! while a version is on probation: its stage is the one going back needs.
//! config.toml's `updates = "report"` still wins: the machine's word is the
//! last, and then nothing is fetched either. A moved apply asks for a check
//! at once (node/link.rs `apply_policy`); `update --apply` on the command
//! line follows the apply the service last kept, and installs the newest
//! only on a machine that never kept a policy (no box to ask).
//!
//! An agent before 0.40.0 (and at least `PIN_FLOOR`) reads the same key as a
//! pin: absent, it installs the newest by itself; present, exactly that
//! release. So 0.40.0 is the last release installed the old way, and the
//! box holds every machine but the first one at its version (an apply of
//! the version it runs) until 0.40.0 has proved itself there.

// How a release is put in place: the binaries beside this one on Windows and
// Linux (files.rs); on macOS the app bundle, whole, in its fixed slot
// (bundle.rs, slot.rs). Both answer to the same names.
#[cfg(target_os = "macos")]
mod bundle;
mod feed;
#[cfg(not(target_os = "macos"))]
mod files;
mod probation;
mod signature;
#[cfg(any(target_os = "macos", all(test, target_os = "linux")))]
mod slot;
mod swap;

#[cfg(target_os = "macos")]
pub use bundle::*;
pub use feed::*;
#[cfg(not(target_os = "macos"))]
pub use files::*;
pub use probation::*;
pub use signature::*;
#[cfg(target_os = "macos")]
pub use slot::{remove, Slot};
pub(crate) use swap::download_verified;
#[cfg(target_os = "macos")]
pub(crate) use swap::version_of;
use swap::*;

use crate::util::Shutdown;
use std::sync::Arc;
use std::time::Duration;

use crate::core::config::Config;
use crate::core::shared::Shared;
use crate::core::state::{now_rfc3339, StateStore};

/// The ed25519 public keys a release manifest may be signed with (32 bytes
/// each, hex). The first is the current key, whose private half signs every
/// release (`AGENT_SIGNING_KEY` in the engine repository's `release`
/// environment); a second, kept offline, is the one to move to when the
/// first is lost or leaks: a release signed with it that drops the first.
/// Every installed agent trusts only what is listed here, so a key is
/// added in a release signed with one it already trusts. The second, the
/// spare, was added in 0.39.0; its private half is the operator's, offline.
pub const RELEASE_PUBLIC_KEYS: &[&str] = &[
    "27dc531d10284f3de682907886cbef2f1c380b7cd8fecd91f93691ce6f1aa62f",
    "98e9cce707cf27a394038fac3f7408517fe46c476c969c28681e60bb47fb7af1",
];

/// What a release carries for this target, and what each asset becomes on
/// disk: the service binary and the tray, named by Rust target in the
/// release and by their plain names beside this executable — on macOS the
/// one app bundle that holds both. The required ones must be present and
/// signed, or the release is skipped — on Windows a service without its
/// tray, or the reverse, is a half-installed version. The optional ones (the Linux tray, x86_64 only)
/// are updated where installed and never hold an update back. The tables
/// are per OS (`os::ASSETS`, `os::OPTIONAL_ASSETS`).
pub use crate::os::{ASSETS, OPTIONAL_ASSETS};

pub(super) const TAG_PREFIX: &str = "agent-v";

/// The oldest release the box may name: the first that reads `agent_pin`.
/// One before it ignores the key and installs the newest again, so an apply
/// below it would swing a machine back and forth.
pub const PIN_FLOOR: semver::Version = semver::Version::new(0, 39, 0);

/// What the box's apply asks of this machine (module doc).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Apply {
    /// The box has applied no release here: keep the newest ready.
    Waiting,
    /// The box applies the version this agent runs: nothing to install.
    Hold(semver::Version),
    /// The box applies this newer release: install exactly it.
    Install(semver::Version),
}

/// The box's apply (`Policy::agent_pin`) against the version `running`, or
/// why it is refused (module doc): not a release's version, below
/// `PIN_FLOOR`, or older than this agent — an apply never downgrades.
pub fn apply_of(pin: Option<&str>, running: &semver::Version) -> Result<Apply, String> {
    let Some(pin) = pin else {
        return Ok(Apply::Waiting);
    };
    let v = semver::Version::parse(pin.trim())
        .map_err(|_| format!("{pin:?} is not a version (`<major>.<minor>.<patch>`)"))?;
    if !v.pre.is_empty() || !v.build.is_empty() {
        return Err(format!("{pin} is not a release's version"));
    }
    if v < PIN_FLOOR {
        return Err(format!(
            "{v} is older than {PIN_FLOOR}, the first release that reads the box's apply"
        ));
    }
    match v.cmp(running) {
        std::cmp::Ordering::Less => Err(format!(
            "{v} is older than this agent ({running}): an apply never downgrades"
        )),
        std::cmp::Ordering::Equal => Ok(Apply::Hold(v)),
        std::cmp::Ordering::Greater => Ok(Apply::Install(v)),
    }
}

/// The newest release, downloaded and verified, waiting to be applied.
pub struct Kept {
    pub version: semver::Version,
    pub staged: Staged,
}

/// What the updater keeps ready, given what it holds and what the feed's
/// newest is (module doc): `Keep` the newest when it is not the one held,
/// `Drop` what is held when nothing newer exists (or the machine reports
/// only), `Stay` otherwise.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Keeping {
    Keep,
    Drop,
    Stay,
}

/// `Keeping` for the version held, the feed's newest, and whether the
/// updater may fetch now (not `updates = "report"`, nothing on probation).
pub fn keeping(
    held: Option<&semver::Version>,
    newest: Option<&semver::Version>,
    may_fetch: bool,
) -> Keeping {
    match (held, newest) {
        (_, None) if held.is_some() => Keeping::Drop,
        (Some(_), _) if !may_fetch => Keeping::Drop,
        (Some(h), Some(n)) if h == n => Keeping::Stay,
        (_, Some(_)) if may_fetch => Keeping::Keep,
        _ => Keeping::Stay,
    }
}

/// The one line the status page shows for a check: what is kept ready and
/// what the box's apply makes of it.
pub fn apply_line(apply: &Result<Apply, String>, ready: Option<&semver::Version>) -> String {
    let ready_note = |lead: String| match ready {
        Some(r) => format!(
            "{lead}; {r} ready; press Apply in Devices › Add and manage on the box to install it"
        ),
        None => lead,
    };
    match apply {
        Err(why) => ready_note(format!(
            "the box's apply is refused: {why}; nothing installed"
        )),
        Ok(Apply::Waiting) => {
            match ready {
                Some(r) => {
                    format!("{r} ready; press Apply in Devices › Add and manage on the box to install it")
                }
                None => "up to date".into(),
            }
        }
        Ok(Apply::Hold(v)) => ready_note(format!("at {v}, the release the box applies")),
        Ok(Apply::Install(v)) => format!("{v} applied by the box"),
    }
}

pub fn run_loop(cfg: Config, shared: Arc<Shared>, stop: Shutdown) {
    let interval = cfg.update_interval();
    let mut wait = Duration::from_secs(30);
    // The newest release, verified and waiting (module doc); held in memory
    // for the life of the service, fetched again after a restart.
    let mut kept: Option<Kept> = None;
    loop {
        if sleep_until_stop(&stop, &shared, wait) {
            return;
        }
        wait = interval;

        let now = now_rfc3339();
        let running = running_version();
        let refused = shared.state.get().rolled_back.map(|r| r.version);
        let probation = shared.state.get().probation;
        let off = cfg.self_update_off();

        // 1. The newest release, kept ready.
        let mut notes: Vec<String> = vec![];
        let newest = match check(refused.as_deref(), &Want::Newest) {
            Ok(rel) => rel,
            Err(e) => {
                tracing::warn!(error = format!("{e:#}"), "update check failed");
                notes.push(format!("check failed: {e:#}"));
                None
            }
        };
        let checked = notes.is_empty();
        shared
            .update
            .set_available(newest.as_ref().map(|r| r.version.to_string()));
        let may_fetch = off.is_none() && probation.is_none();
        if checked {
            match keeping(
                kept.as_ref().map(|k| &k.version),
                newest.as_ref().map(|r| &r.version),
                may_fetch,
            ) {
                Keeping::Drop => kept = None,
                Keeping::Stay => {}
                Keeping::Keep => {
                    let rel = newest.as_ref().expect("a newest to keep");
                    kept = None;
                    match download_and_verify(rel) {
                        Ok(staged) => {
                            tracing::info!(version = %rel.version, "kept ready for the box to apply");
                            kept = Some(Kept {
                                version: rel.version.clone(),
                                staged,
                            });
                        }
                        Err(e) => {
                            tracing::warn!(error = format!("{e:#}"), "release not kept");
                            notes.push(format!("{} not kept: {e:#}", rel.version));
                        }
                    }
                }
            }
        }
        shared
            .update
            .set_ready(kept.as_ref().map(|k| k.version.to_string()));

        // 2. What the box applies.
        let pin = shared.settings.policy().agent_pin;
        let apply = apply_of(pin.as_deref(), &running);
        if let Err(why) = &apply {
            tracing::warn!(why, "the box's apply is refused");
        }
        let ready = kept.as_ref().map(|k| k.version.clone());
        let mut line = apply_line(&apply, ready.as_ref());
        if let Ok(Apply::Install(v)) = &apply {
            let label = format!("{v} (applied by the box)");
            if let Some(why) = off {
                line = format!("{label} available; {why}");
            } else if let Some(p) = &probation {
                // The `.old` binaries are the version to go back to until
                // this one has proved itself: nothing replaces them before.
                line = format!(
                    "{label} asked; waiting for {} to prove itself first",
                    p.version
                );
            } else {
                // The kept release when it is the one applied; else exactly
                // that release, fetched and verified now.
                let staged = match kept.take() {
                    Some(k) if k.version == *v => Ok(k.staged),
                    _ => check(refused.as_deref(), &Want::Pinned(v.clone())).and_then(|rel| {
                        let rel =
                            rel.ok_or_else(|| anyhow::anyhow!("{v} is this agent already"))?;
                        download_and_verify(&rel)
                    }),
                };
                shared.update.set_ready(None);
                match staged.and_then(|s| install_kept(v, s, &shared.state, &now)) {
                    Ok(()) => {
                        shared.update.set_restart_pending();
                        tracing::info!(
                            version = label,
                            "installed; exiting so the service restarts on it"
                        );
                        // A moment for the log to flush and the status page to
                        // say why, then a non-zero exit: the recovery action
                        // `install` configured (KeepAlive on macOS) restarts
                        // the service.
                        std::thread::sleep(Duration::from_secs(2));
                        std::process::exit(3);
                    }
                    Err(e) => {
                        tracing::error!(error = format!("{e:#}"), "update not installed");
                        line = format!("{label} not installed: {e:#}");
                    }
                }
            }
        }
        if let (Some(why), Some(n), false) =
            (off, newest.as_ref(), matches!(apply, Ok(Apply::Install(_))))
        {
            notes.push(format!("{} available; {why}", n.version));
        }
        notes.insert(0, line);
        shared.state.edit(|s| {
            s.last_update_check = Some(now.clone());
            s.last_update_result = Some(notes.join("; "));
        });
    }
}

/// A staged release put in place with the real swap (`install_staged`).
fn install_kept(
    version: &semver::Version,
    staged: Staged,
    store: &StateStore,
    now: &str,
) -> anyhow::Result<()> {
    install_staged(
        version,
        store,
        now,
        Binaries {
            swap_in: || swap_in(&staged),
            installed_version,
            roll_back,
        },
    )
}

/// Install `rel` — the service's updater and `update --apply` alike: every
/// asset downloaded and verified beside the binaries, then `install_staged`
/// with the real swap.
pub fn install(rel: &Release, store: &StateStore, now: &str) -> anyhow::Result<()> {
    let staged = download_and_verify(rel)?;
    install_staged(
        &rel.version,
        store,
        now,
        Binaries {
            swap_in: || swap_in(&staged),
            installed_version,
            roll_back,
        },
    )
}

/// What `install_staged` does to the binaries: put the staged ones in
/// place, ask the one now in place its version, put the previous ones back.
pub struct Binaries<S, V, R> {
    pub swap_in: S,
    pub installed_version: V,
    pub roll_back: R,
}

/// The staged release `version` put in place: its probation recorded — and
/// kept on disk — BEFORE anything running is touched, so a crash from here
/// on still counts its starts (audit D11); the binaries swapped in; then
/// the service binary now in place asked its version, which must be the
/// manifest's (audit D3). A swap that does not hold is undone: the
/// probation cleared, and a binary that says another version rolled back
/// and refused from then on (`State::rolled_back`).
pub fn install_staged<S, V, R>(
    version: &semver::Version,
    store: &StateStore,
    now: &str,
    bin: Binaries<S, V, R>,
) -> anyhow::Result<()>
where
    S: FnOnce() -> anyhow::Result<()>,
    V: FnOnce() -> anyhow::Result<semver::Version>,
    R: FnOnce() -> anyhow::Result<()>,
{
    use anyhow::Context;
    let label = version.to_string();
    store
        .edit_saved(|s| {
            s.last_update_check = Some(now.to_string());
            s.last_update_result = Some(format!("installed {label}; restarting"));
            s.updated_from = Some(crate::VERSION.into());
            s.updated_at = Some(now.to_string());
            begin_probation(s, &label, now);
        })
        .context("the probation could not be recorded; nothing was replaced")?;
    if let Err(e) = (bin.swap_in)() {
        store.edit(|s| s.probation = None);
        return Err(e);
    }
    let why = match (bin.installed_version)() {
        Ok(v) if v == *version => return Ok(()),
        Ok(v) => format!("the installed binary says {v}, not {label}"),
        Err(e) => format!("the installed binary does not run: {e:#}"),
    };
    let back = (bin.roll_back)();
    store.edit(|s| {
        s.probation = None;
        s.rolled_back = Some(crate::core::state::RolledBack {
            version: label.clone(),
            to: crate::VERSION.into(),
            starts: 0,
            at: now.to_string(),
        });
    });
    match back {
        Ok(()) => anyhow::bail!("{why}; put the previous binaries back"),
        Err(e) => anyhow::bail!("{why}; and the previous binaries could not be put back: {e:#}"),
    }
}

/// The updater's wait: `total`, cut short by a "check now" — from the
/// status page or from the box, which nudges the stop (`UpdateState::
/// request_check`). Returns true when stopped.
pub(super) fn sleep_until_stop(stop: &Shutdown, shared: &Shared, total: Duration) -> bool {
    let until = std::time::Instant::now() + total;
    loop {
        // Taken before the flag is read, so a request between the two
        // still wakes the wait below.
        let seen = stop.nudges();
        if shared.update.take_check_request() {
            tracing::info!("update check requested from the status page");
            return false;
        }
        let left = until.saturating_duration_since(std::time::Instant::now());
        if left.is_zero() {
            return stop.is_stopped();
        }
        if stop.wait_nudged(seen, left) {
            return true;
        }
    }
}

#[cfg(test)]
mod tests;
