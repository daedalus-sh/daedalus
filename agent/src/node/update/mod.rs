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
//! **Two numbers.** Updates compare builds (0.47.0, the crate's version and
//! the tag), and people see releases (0.6): `about.json` says which is which
//! (feed.rs `About`), and the names of the builds this machine speaks of are in
//! its state (`State::releases`).
//!
//! **When.** Once after a start, then once a day, by the clock on the wall: a
//! computer that slept through its hour looks when it wakes. At once when
//! somebody asks (Check now) or the server names a version. A look that failed
//! is tried again in an hour (`next_look`).
//!
//! Whether a newer release is fetched and installed or only reported is
//! config.toml's `updates` (`Config::self_update_off`).
//!
//! **Who decides.** The machine does. Every check fetches the newest signed
//! release newer than this agent, verifies it and keeps it staged (`Kept`;
//! `update_ready` in the status document). It is installed by the first of:
//!
//! 1. somebody at the machine asks for it (the app's Update button, the local
//!    socket's `update.apply`);
//! 2. the box asks for it by version (the policy's `agent_pin`: Update, on the
//!    device's page or for all of them);
//! 3. the machine updates by itself, unless its operator turned that off
//!    (`State::manual_updates`, the app's "Update automatically").
//!
//! What the box names (`asked_of`) installs exactly that release when it is
//! newer than this agent, and nothing otherwise: never a downgrade, never a
//! version that is not signed and published, or that this machine rolled
//! back from.
//!
//! A release is installed only as before: its manifest signed with a key
//! compiled in, and on probation, with the running binaries kept to go back
//! to. Going back is the probation's alone (probation.rs): the box never
//! asks for an older version, and the box refuses to store one older than
//! the machine runs (controller/decisions.rs). Nothing is kept or fetched
//! while a version is on probation: its stage is the one going back needs.
//! config.toml's `updates = "report"` still wins: the machine's word is the
//! last, and then nothing is fetched either. A moved `agent_pin` asks for a check
//! at once (node/link.rs `apply_policy`).
//!
//! `update --apply` on the command line installs what the box asks for, else
//! the newest.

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
#[cfg(target_os = "macos")]
pub(crate) use swap::version_of;
use swap::*;
pub(crate) use swap::{download_verified, store_verified};

use crate::util::Shutdown;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use crate::core::config::Config;
use crate::core::shared::Shared;
use crate::core::state::{now_rfc3339, State, StateStore};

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
/// One before it ignores the key and installs the newest again, so asking
/// for less would swing a machine back and forth.
pub const PIN_FLOOR: semver::Version = semver::Version::new(0, 39, 0);

/// The newer release the server asks for (`Policy::agent_pin`), if any, or
/// why it is refused (module doc): not a release's version, below
/// `PIN_FLOOR`. One older than this agent installs nothing.
pub fn asked_of(
    pin: Option<&str>,
    running: &semver::Version,
) -> Result<Option<semver::Version>, String> {
    let Some(pin) = pin else {
        return Ok(None);
    };
    let v = semver::Version::parse(pin.trim())
        .map_err(|_| format!("{pin:?} is not a version (`<major>.<minor>.<patch>`)"))?;
    if !v.pre.is_empty() || !v.build.is_empty() {
        return Err(format!("{pin} is not a release's version"));
    }
    if v < PIN_FLOOR {
        return Err(format!(
            "{v} is older than {PIN_FLOOR}, the first release that can be asked for"
        ));
    }
    Ok(if v > *running { Some(v) } else { None })
}

/// The newest release, downloaded and verified, waiting to be installed.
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
/// what is asked for.
pub fn update_line(
    apply: &Result<Option<semver::Version>, String>,
    ready: Option<&semver::Version>,
    state: &State,
) -> String {
    let called = |v: &semver::Version| state.called(&v.to_string()).to_string();
    let ready_note = |lead: String| match ready {
        Some(r) => format!("{lead}; {} ready to install", called(r)),
        None => lead,
    };
    match apply {
        Err(why) => ready_note(format!("the version your home asks for is refused: {why}")),
        Ok(None) => match ready {
            Some(r) => format!("{} ready to install", called(r)),
            None => "up to date".into(),
        },
        Ok(Some(v)) => format!("installing {}", called(v)),
    }
}

/// How a look at the feed went, for when the next one is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Looked {
    /// Everything it was to do is done.
    Done,
    /// The feed did not answer, or a release could not be fetched or installed.
    Failed,
    /// A release waits for the one on probation to prove itself.
    Waits,
}

/// When the feed is asked next (module doc). GitHub answers 60 anonymous
/// requests an hour to one address, which every computer at home shares.
pub fn next_look(looked: Looked) -> Duration {
    Duration::from_secs(match looked {
        Looked::Done => 24 * 3600,
        Looked::Failed => 3600,
        Looked::Waits => 600,
    })
}

pub fn run_loop(cfg: Config, shared: Arc<Shared>, stop: Shutdown) {
    let mut wait = Duration::from_secs(30);
    // The newest release, verified and waiting (module doc); held in memory
    // for the life of the service, fetched again after a restart.
    let mut kept: Option<Kept> = None;
    loop {
        if sleep_until_stop(&stop, &shared, wait) {
            return;
        }

        let now = now_rfc3339();
        let running = running_version();
        let refused = shared.state.get().rolled_back.map(|r| r.version);
        let probation = shared.state.get().probation;
        let off = cfg.self_update_off();
        let asked = shared.update.take_apply();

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
        let mut looked = if checked {
            Looked::Done
        } else {
            Looked::Failed
        };
        if let Some(rel) = &newest {
            shared
                .state
                .edit(|s| s.name_release(&rel.version.to_string(), rel.name.as_deref()));
        }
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
                            tracing::info!(version = %rel.version, "kept ready");
                            kept = Some(Kept {
                                version: rel.version.clone(),
                                staged,
                            });
                        }
                        Err(e) => {
                            tracing::warn!(error = format!("{e:#}"), "release not kept");
                            looked = Looked::Failed;
                            let build = rel.version.to_string();
                            let state = shared.state.get();
                            notes.push(format!("{} not kept: {e:#}", state.called(&build)));
                        }
                    }
                }
            }
        }
        shared
            .update
            .set_ready(kept.as_ref().map(|k| k.version.to_string()));

        // 2. What to install (module doc).
        let pin = shared.settings.policy().agent_pin;
        let by_box = asked_of(pin.as_deref(), &running);
        if let Err(why) = &by_box {
            tracing::warn!(why, "the version your home asks for is refused");
        }
        let itself = (!shared.state.get().manual_updates)
            .then(|| kept.as_ref().map(|k| k.version.clone()))
            .flatten();
        let (by, apply) = match (asked, by_box, itself) {
            (Some(v), ..) => ("asked for here", Ok(Some(v))),
            (_, Ok(Some(v)), _) => ("asked for by your home", Ok(Some(v))),
            (_, _, Some(v)) => ("by itself", Ok(Some(v))),
            (_, by_box, None) => ("", by_box),
        };
        let ready = kept.as_ref().map(|k| k.version.clone());
        let state = shared.state.get();
        let mut line = update_line(&apply, ready.as_ref(), &state);
        // Not "up to date" when nobody could say so.
        if !checked && line == "up to date" {
            line = notes.remove(0);
        }
        if newest.is_some() && probation.is_some() {
            looked = Looked::Waits;
        }
        if let Ok(Some(v)) = &apply {
            let label = format!("{} ({by})", state.called(&v.to_string()));
            if let Some(why) = off {
                line = format!("{label} available; {why}");
            } else if let Some(p) = &probation {
                // The `.old` binaries are the version to go back to until
                // this one has proved itself: nothing replaces them before.
                line = format!(
                    "{label} asked; waiting for {} to prove itself first",
                    state.called(&p.version)
                );
                looked = Looked::Waits;
            } else {
                // The kept release when it is the one asked for; else exactly
                // that release, fetched and verified now.
                let staged = match kept.take() {
                    Some(k) if k.version == *v => Ok(k.staged),
                    _ => check(refused.as_deref(), &Want::Pinned(v.clone())).and_then(|rel| {
                        let rel =
                            rel.ok_or_else(|| anyhow::anyhow!("{v} is this agent already"))?;
                        shared.state.edit(|s| {
                            s.name_release(&rel.version.to_string(), rel.name.as_deref())
                        });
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
                        looked = Looked::Failed;
                    }
                }
            }
        }
        if let (Some(why), Some(n), false) = (off, newest.as_ref(), matches!(apply, Ok(Some(_)))) {
            notes.push(format!(
                "{} available; {why}",
                state.called(&n.version.to_string())
            ));
        }
        notes.insert(0, line);
        wait = next_look(looked);
        shared.state.edit(|s| {
            if checked {
                s.last_update_check = Some(now.clone());
            }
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
    store.edit(|s| s.name_release(&rel.version.to_string(), rel.name.as_deref()));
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
            s.last_update_result = Some(format!("installed {}; restarting", s.called(&label)));
            s.releases
                .insert(running_version().to_string(), crate::RELEASE.into());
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

/// How often a wait reads the clock.
const LOOK_AT_THE_CLOCK: Duration = Duration::from_secs(300);

/// The updater's wait: `total` by the clock on the wall, which goes on while the
/// computer sleeps, as a timer's does not; cut short by a "check now" — from the
/// status page or from the box, which nudges the stop (`UpdateState::
/// request_check`). Returns true when stopped.
pub(super) fn sleep_until_stop(stop: &Shutdown, shared: &Shared, total: Duration) -> bool {
    let until = SystemTime::now() + total;
    loop {
        // Taken before the flag is read, so a request between the two
        // still wakes the wait below.
        let seen = stop.nudges();
        if shared.update.take_check_request() {
            tracing::info!("update check requested from the status page");
            return false;
        }
        // A clock set back is no longer wait than the one asked for.
        let left = until
            .duration_since(SystemTime::now())
            .unwrap_or_default()
            .min(total);
        if left.is_zero() {
            return stop.is_stopped();
        }
        if stop.wait_nudged(seen, left.min(LOOK_AT_THE_CLOCK)) {
            return true;
        }
    }
}

#[cfg(test)]
mod tests;
