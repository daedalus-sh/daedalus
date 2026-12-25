//! A machine away from home, and a machine that leaves.
//!
//! **Away from home** (`tunnel`). A machine joins at home, by the key its
//! owner approved (pair.rs, link/). Once approved it may ask the box, over
//! that link, for a WireGuard tunnel of its own (tunnel/):
//!
//! ```text
//! tray or `daedalus-agent tunnel` ─ link.tunnel ─▶ service: a fresh WireGuard key
//!   service ─ `tunnel {public_key}` over the approved link ─▶ box
//!   box ─ the peer written on this machine's grant, then made ─▶ Remote
//!   service ─ tunnel.toml, settings_address ─ the link again, through it
//! ```
//!
//! The private key never leaves this machine. The tunnel reaches the box's
//! link and nothing else, which the machine reaches at home anyway, so it is
//! no new right: the operator asks for it, without an administrator. The
//! box's key stays the one this machine already trusts; nothing the answer
//! says can move it. Revoking the machine removes its peer.
//!
//! **Leaving** (`leave`): the link tells the controller (answered within
//! `LEAVE_WAIT`), then `forget_box`: the pin and the controller's address
//! out of config.toml and its `allow` emptied, the tunnel stopped, `tunnel.toml` and the kept policy
//! deleted. No answer in time is no reason to stay (the box may be gone),
//! but a refusal is: the box answered that nobody heard it, so the machine
//! stays for another try. A tunnelled machine the box revokes forgets it the
//! same way (node/link.rs).
//!
//! **Who may** (ipc/local/): root, the service's own user, and the user who
//! installed the agent (`os::operator_allowed`).

use std::path::PathBuf;
use std::time::Duration;

use crate::core::config::Config;
use crate::core::paths;
use crate::core::shared::Shared;
use crate::ipc::door::Peer;
use crate::ipc::rpc::{ApiError, ErrorCode};
use crate::net::Dialer;
use crate::node::tunnel::{Settings, Tunnel};
use daedalus_core::tunnel::enrollment::LocalKey;
pub use daedalus_core::wireguard::Remote;

/// How long a leaving machine waits for the controller's acknowledgement.
pub const LEAVE_WAIT: Duration = Duration::from_secs(3);
/// How long the box has to make a tunnel (controller/vpn.rs allows 7 s).
const TUNNEL_WAIT: Duration = Duration::from_secs(10);

/// The files that say which box this machine is on and how it gets there:
/// the data directory's (`Files::here`), or a test's.
#[derive(Clone, Debug)]
pub struct Files {
    /// tunnel.toml (tunnel/).
    pub tunnel: PathBuf,
    pub config: PathBuf,
    /// The kept policy (paths.rs `save_policy`).
    pub policy: PathBuf,
}

impl Files {
    /// The service's own, in its data directory.
    pub fn here() -> Self {
        Self {
            tunnel: paths::tunnel_path(),
            config: paths::config_path(),
            policy: paths::policy_path(),
        }
    }
}

/// Whether `peer` may ask for a tunnel or leave (module doc).
pub fn may_enroll(peer: Option<&Peer>) -> bool {
    crate::ipc::door::peer_allowed(peer, &crate::os::operator_allowed())
}

fn unavailable(msg: impl Into<String>) -> ApiError {
    ApiError::new(ErrorCode::Unavailable, msg)
}

fn internal(e: impl std::fmt::Display) -> ApiError {
    ApiError::new(ErrorCode::Internal, e.to_string())
}

/// `link.tunnel` (module doc). Asked again after a lost answer, the box
/// replaces the peer it made for the last key.
pub fn tunnel(shared: &Shared, files: &Files) -> Result<String, ApiError> {
    if files.tunnel.try_exists().map_err(internal)? {
        return Ok("this computer already has its tunnel to your home".into());
    }
    if !shared.link.linked() {
        return Err(unavailable(
            "your home must have approved this computer and be connected to it first",
        ));
    }
    let key = LocalKey::generate();
    let answer = shared
        .link
        .request_tunnel(key.public_key())
        .recv_timeout(TUNNEL_WAIT);
    // Not taken in time: withdrawn, so a later link does not send it.
    shared.link.take_tunnel();
    let remote = answer
        .map_err(|_| unavailable("your home did not answer in time; try again"))?
        .map_err(|why| unavailable(format!("your home made no tunnel ({why})")))?;
    install(shared, files, key, remote)
}

fn install(
    shared: &Shared,
    files: &Files,
    key: LocalKey,
    remote: Remote,
) -> Result<String, ApiError> {
    // Everything the answer says, checked before anything is written.
    let wireguard = key.finish(remote.peer).map_err(unavailable)?;
    let settings: Settings = wireguard
        .checked()
        .map_err(|e| unavailable(format!("the tunnel's config: {e}")))?;
    let controller = remote.address;
    if *controller.ip() != settings.target || controller.port() == 0 {
        return Err(unavailable(format!(
            "your home's address {controller} is not the tunnel's ({})",
            settings.target
        )));
    }
    crate::node::tunnel::write_at(&wireguard, &files.tunnel)
        .map_err(|e| internal(format!("{e:#}")))?;
    let tunnel = Tunnel::start(settings.clone()).map_err(|e| {
        let _ = std::fs::remove_file(&files.tunnel);
        internal(format!("the tunnel did not start: {e}"))
    })?;
    let written = crate::core::config::write_link_config_at(
        &files.config,
        &Config {
            settings_address: Some(controller.to_string()),
            ..Config::default()
        },
    );
    if let Err(e) = written {
        tunnel.stop();
        let _ = std::fs::remove_file(&files.tunnel);
        return Err(internal(format!("{e:#}")));
    }
    // The tunnel first, then the keys: the link's next dial goes through it.
    shared.link.set_dialer(Dialer::Tunnel(tunnel));
    crate::node::pair::reload(shared, &files.config).map_err(|e| internal(format!("{e:#}")))?;
    tracing::info!(
        endpoint = %settings.endpoint,
        address = %settings.address,
        controller = %controller,
        "the link and santree go through this computer's own tunnel"
    );
    Ok(format!(
        "this computer now reaches your home from anywhere, through its own tunnel ({})",
        settings.endpoint
    ))
}

/// What a home that was not told goes on doing.
pub const STILL_LISTED: &str =
    "It lists this computer until you remove it there, in Computers.";

/// `link.leave`: tell the controller, then forget the box (module
/// doc). Logged out already is no error.
pub fn leave(shared: &Shared, files: &Files) -> Result<String, ApiError> {
    let paired = crate::node::pair::paired_at(&files.config).unwrap_or(false);
    let mut told = false;
    if shared.link.linked() {
        let answer = shared.link.request_leave().recv_timeout(LEAVE_WAIT);
        // Not taken in time: withdrawn, so a later link does not send it.
        shared.link.take_leave();
        match answer {
            Ok(Ok(())) => told = true,
            // The box answered, and nobody there heard it: logging out now
            // would leave the box holding this machine and its tunnel.
            Ok(Err(why)) => {
                return Err(unavailable(format!(
                "your home did not take the log-out ({why}); this computer is still paired, try again"
            )))
            }
            Err(_) => tracing::warn!(
                "log-out: your home did not acknowledge in time; logging out anyway"
            ),
        }
    }
    forget_box(shared, files, "logged out from this computer")
        .map_err(|e| internal(format!("{e:#}")))?;
    Ok(if told || !paired {
        "logged out: this computer no longer reaches your home".into()
    } else {
        format!("Your home was not told. {STILL_LISTED}")
    })
}

/// Forget the box (module doc): the pin and address first —
/// once they are gone nothing dials — then the tunnel, its file and the
/// kept policy. A failure to clear config.toml leaves every dial refused
/// rather than let the link try the old address directly.
pub fn forget_box(shared: &Shared, files: &Files, why: &str) -> anyhow::Result<()> {
    let old = shared.link.dialer();
    if let Err(e) = crate::core::config::clear_link_keys_at(&files.config) {
        shared.link.set_dialer(Dialer::Refused(format!(
            "the log-out did not finish ({e:#}); run `daedalus-agent install` again"
        )));
        return Err(e);
    }
    shared.link.set_dialer(Dialer::Direct);
    crate::node::containers::forget();
    if let Dialer::Tunnel(t) = old {
        t.stop();
    }
    for p in [&files.tunnel, &files.policy] {
        match std::fs::remove_file(p) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => tracing::warn!(path = %p.display(), error = %e, "log-out: not removed"),
        }
    }
    shared
        .settings
        .set_policy(crate::core::paths::node_policy(false, None));
    crate::node::pair::reload(shared, &files.config)?;
    tracing::info!(why, "logged out: no tunnel, no controller trusted");
    Ok(())
}

/// At the service's start: how it reaches the box, from the tunnel
/// it kept (net.rs `Dialer`). A tunnel config that cannot be brought up
/// refuses every dial instead of letting the link go around it.
pub fn start(shared: &Shared, files: &Files) {
    let dialer = match crate::node::tunnel::load_at(&files.tunnel) {
        Ok(None) => Dialer::Direct,
        Ok(Some(settings)) => match Tunnel::start(settings) {
            Ok(t) => Dialer::Tunnel(t),
            Err(e) => Dialer::Refused(format!("the tunnel could not start: {e}")),
        },
        Err(e) => Dialer::Refused(format!("the tunnel config: {e:#}")),
    };
    if let Dialer::Refused(why) = &dialer {
        tracing::error!(
            why,
            "tunnel: refusing every dial until this is fixed (or logged out)"
        );
    }
    shared.link.set_dialer(dialer);
}

/// A machine paired with another box while it runs: `pair` removed the last
/// box's tunnel config, and a tunnel still up for it is let go.
pub fn drop_stale_tunnel(shared: &Shared, files: &Files) {
    if let Dialer::Tunnel(t) = shared.link.dialer() {
        if !files.tunnel.exists() {
            shared.link.set_dialer(Dialer::Direct);
            t.stop();
        }
    }
}

#[cfg(test)]
mod tests;
