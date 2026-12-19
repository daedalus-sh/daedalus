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

// A colon cannot occur in a legacy browser callback. A staged invitation
// must never be sent to a legacy controller as a PKCE code or vice versa.
pub(crate) const HANDLE: &str = "invite:";
const LIMIT: u64 = 16 * 1024;
pub(super) const CHALLENGE: &str = "/api/agent/enroll/challenge";
const REDEEM: &str = "/api/agent/enroll/redeem";

pub(crate) fn stage(
    shared: &Shared,
    files: &Files,
    p: crate::ipc::local::InvitationParams,
) -> Result<String, ApiError> {
    if !shared.role.link
        || files.tunnel.try_exists().map_err(internal)?
        || p.invitation.len() > 4096
    {
        return Err(unavailable("this machine cannot stage an invitation"));
    }
    let app = app_url(&p.app_url).map_err(|_| unavailable("invalid enrollment address"))?;
    let invite = serde_json::from_str::<Box<Invitation>>(&p.invitation)
        .map_err(|_| unavailable("invalid invitation"))?;
    let handle = format!("{HANDLE}{}", random_token());
    shared.link.set_log_in(Some(Started {
        app,
        flow: Flow::Invitation {
            handle: handle.clone(),
            invite,
        },
        at: Instant::now(),
    }));
    Ok(handle)
}

pub(super) fn client() -> ureq::Agent {
    crate::os::tls(ureq::AgentBuilder::new())
        .user_agent(crate::http::USER_AGENT)
        .https_only(true)
        .redirects(0)
        .build()
}

fn post<T: Serialize, U: serde::de::DeserializeOwned>(
    agent: &ureq::Agent,
    url: &str,
    body: T,
    deadline: Instant,
) -> Result<U> {
    use std::io::Read;
    let left = deadline.saturating_duration_since(Instant::now());
    ensure!(!left.is_zero(), "enrollment deadline");
    let bytes = Zeroizing::new(serde_json::to_vec(&body)?);
    let response = agent
        .post(url)
        .set("Content-Type", "application/json")
        .timeout(left)
        .send_bytes(&bytes)
        .map_err(|_| anyhow::anyhow!("enrollment unavailable"))?;
    ensure!(
        response.status() == 200 && response.content_type() == "application/json",
        "invalid enrollment response"
    );
    let mut data = Zeroizing::new(Vec::new());
    response
        .into_reader()
        .take(LIMIT + 1)
        .read_to_end(&mut data)?;
    ensure!(data.len() as u64 <= LIMIT, "enrollment response too large");
    serde_json::from_slice(&data).map_err(|_| anyhow::anyhow!("invalid enrollment response"))
}

pub(super) fn take(
    shared: &Shared,
    peer: Option<&Peer>,
    code: &str,
) -> Result<(String, Invitation), ApiError> {
    let refused = || unavailable("no matching invitation");
    if !may_finish(peer) {
        return Err(refused());
    }
    let started = shared
        .link
        .take_log_in()
        .filter(|s| s.at.elapsed() < LOG_IN_TIMEOUT)
        .ok_or_else(refused)?;
    let Flow::Invitation { handle, invite } = started.flow else {
        return Err(refused());
    };
    if !bool::from(handle.as_bytes().ct_eq(code.as_bytes())) {
        return Err(refused());
    }
    Ok((started.app, *invite))
}

pub(crate) fn confirm(
    shared: &Shared,
    files: &Files,
    caller: Option<&Peer>,
    code: &str,
) -> Result<String, ApiError> {
    use std::time::{SystemTime, UNIX_EPOCH};
    let (app, invite) = take(shared, caller, code)?;
    let site = invite.site().to_owned();
    let agent = client();
    let end = Instant::now() + REDEEM_TIMEOUT;
    finish(
        shared,
        files,
        Login {
            caller,
            site: &site,
            app: &app,
            invite,
        },
        || {
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(i64::MAX)
        },
        |hello| post(&agent, &format!("{app}{CHALLENGE}"), hello, end),
        |proof| post(&agent, &format!("{app}{REDEEM}"), proof, end),
    )
}
