//! New, pinned machine invitations. Legacy browser callbacks do not enter
//! this path. Neither the private key nor the verifier is sent in the hello.
use super::*;
use anyhow::{ensure, Result};
use daedalus_core::{
    identity::Identity,
    invitation::{Challenge, Hello, Invitation, Proof, Purpose, Receipt},
    tunnel::enrollment::{LocalKey, PeerConfig},
};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Remote {
    pub address: std::net::SocketAddrV4,
    pub peer: PeerConfig,
}

/// The caller chooses the address (including a manually entered one).
/// Both calls must use confidential transport. The clock is sampled again
/// after each network call. Return the old local format only after receipt
/// authentication, so the installer never accepts a server private key.
pub fn exchange(
    id: &Identity,
    invite: Invitation,
    site: &str,
    installed_pin: Option<&str>,
    mut clock: impl FnMut() -> i64,
    challenge: impl FnOnce(Hello) -> Result<Challenge>,
    redeem: impl FnOnce(Proof) -> Result<Receipt<Remote>>,
) -> Result<EnrollRedeemed> {
    let pin = installed_pin.map(parse_fingerprint).transpose()?;
    let key = LocalKey::generate();
    let attempt = invite.begin(
        id,
        Purpose::Machine,
        site,
        pin.as_ref(),
        Some(key.public_key()),
        clock(),
    )?;
    let offered = challenge(attempt.hello())?;
    let (proof, pending) = attempt.prove(id, offered, clock())?;
    let signed = redeem(proof)?;
    let (pin, remote) = pending.accept(signed, clock())?;
    let wireguard = key.finish(remote.peer).map_err(anyhow::Error::msg)?;
    let settings = wireguard
        .checked()
        .map_err(|_| anyhow::anyhow!("invalid tunnel settings"))?;
    ensure!(
        remote.address.port() != 0 && settings.target == *remote.address.ip(),
        "wrong tunnel destination"
    );
    Ok(EnrollRedeemed {
        node: id.node_id(),
        controller: crate::api::wire::EnrollController {
            pin,
            address: remote.address.to_string(),
        },
        wireguard,
    })
}

/// Only the service supplies the local IPC peer, never the remote request.
pub struct Login<'a> {
    pub caller: Option<&'a Peer>,
    pub site: &'a str,
    pub app: &'a str,
    pub invite: Invitation,
}

pub fn finish(
    shared: &Shared,
    files: &Files,
    login: Login<'_>,
    clock: impl FnMut() -> i64,
    challenge: impl FnOnce(Hello) -> Result<Challenge>,
    redeem: impl FnOnce(Proof) -> Result<Receipt<Remote>>,
) -> Result<String, ApiError> {
    if !may_finish(login.caller)
        || !shared.role.link
        || files.tunnel.try_exists().map_err(internal)?
    {
        return Err(unavailable("this machine cannot start an invitation"));
    }
    let app = app_url(login.app).map_err(|_| unavailable("invalid enrollment address"))?;
    let config = crate::core::config::load_at(&files.config).map_err(internal)?;
    let id = crate::identity::load_or_create_at(&files.identity).map_err(internal)?;
    let answer = exchange(
        &id,
        login.invite,
        login.site,
        config.controller_pin.as_deref(),
        clock,
        challenge,
        redeem,
    )
    .map_err(|_| unavailable("invitation refused"))?;
    if files.tunnel.try_exists().map_err(internal)?
        || crate::core::config::load_at(&files.config)
            .map_err(internal)?
            .controller_pin
            != config.controller_pin
        || crate::identity::load_or_create_at(&files.identity)
            .map_err(internal)?
            .public_key()
            != id.public_key()
    {
        return Err(unavailable("machine changed during enrollment"));
    }
    super::install(shared, files, &app, answer)
}
