use super::*;
use crate::identity::Identity;

fn no_peer(_: &[u8; 32], _: &str) -> Result<()> {
    panic!("unexpected provider call")
}

fn device(
    host: &mut Host<'_>,
    owner: &[u8; 32],
    site: &str,
    id: &Identity,
    role: Role,
) -> Result<()> {
    let invitation = host.issue(
        owner,
        Approval {
            key: id.public_key().to_bytes(),
            purpose: Purpose::Device,
            remote: false,
            role,
            person: if role == Role::Owner { 1 } else { 2 },
        },
    )?;
    let attempt = invitation.begin(id, Purpose::Device, site, None, None, now()?)?;
    let challenge = host.challenge(attempt.hello(), Purpose::Device)?;
    let (proof, pending) = attempt.prove(id, challenge, now()?)?;
    pending.accept(host.redeem_local(proof, Purpose::Device)?, now()?)?;
    Ok(())
}

/// Continue the interactive SSH fixture. No socket or network provider.
pub(in crate::controller::enrollment::issuance) fn exercise(
    host: &mut Host<'_>,
    owner: &[u8; 32],
    site: &str,
    machine: &Identity,
) -> Result<()> {
    let take = |host: &mut Host<'_>| -> Result<Record> {
        let mut rows = list(host, owner)?;
        ensure!(rows.len() == 1);
        Ok(rows.pop().unwrap())
    };
    // The first removal was recorded by the terminal without a provider.
    // The active orphan cannot reconnect and its pending peer remains visible.
    let orphan = take(host)?;
    ensure!(orphan.subject == machine.public_key().to_bytes() && orphan.state == "cleanup");
    ensure!(host.open_link(orphan.subject, Purpose::Machine).is_err());
    ensure!(list(host, &[0; 32]).is_err());
    ensure!(change(host, &[0; 32], &orphan, Action::Revoke, no_peer).is_err());
    let mut peer = None;
    let pending = change(host, owner, &orphan, Action::Revoke, |exchange, key| {
        ensure!(exchange == &orphan.exchange);
        peer = Some(key.to_owned());
        bail!("missing confirmation")
    })?;
    ensure!(pending == Outcome::CleanupPending && take(host)? == orphan);
    let confirmed = change(host, owner, &orphan, Action::Revoke, |exchange, key| {
        ensure!(exchange == &orphan.exchange && peer.as_deref() == Some(key));
        Ok(())
    })?;
    ensure!(confirmed == Outcome::Applied && list(host, owner)?.is_empty());
    ensure!(change(host, owner, &orphan, Action::Revoke, no_peer).is_err());

    let id = Identity::generate();
    let op = "identity.me";
    device(host, owner, site, &id, Role::Member)?;
    let member = take(host)?;
    ensure!(change(host, owner, &member, Action::Allow(op), no_peer).is_err());
    change(host, owner, &member, Action::Revoke, no_peer)?;
    device(host, owner, site, &id, Role::Owner)?;
    let original = take(host)?;
    ensure!(change(host, owner, &member, Action::Revoke, no_peer).is_err());
    let mut mismatch = take(host)?;
    mismatch.subject = [0; 32];
    ensure!(change(host, owner, &mismatch, Action::Revoke, no_peer).is_err());
    ensure!(change(
        host,
        owner,
        &original,
        Action::Allow("not.a.phone.route"),
        no_peer
    )
    .is_err());
    let catalog = Catalog::load().map_err(anyhow::Error::msg)?;
    let endpoint = Endpoint::Phone {
        method: "GET".into(),
        route: "/api/v1/me".into(),
    };
    let link = host.open_link(original.subject, Purpose::Device)?;
    ensure!(host
        .phone_operation(&link, &catalog, &endpoint, op)
        .is_err());
    change(host, owner, &original, Action::Allow(op), no_peer)?;
    ensure!(host.phone_operation(&link, &catalog, &endpoint, op)? == 1);
    ensure!(change(host, owner, &original, Action::Revoke, no_peer).is_err());
    let allowed = take(host)?;
    ensure!(allowed.operations == [op]);
    change(host, owner, &allowed, Action::Deny(op), no_peer)?;
    ensure!(host
        .phone_operation(&link, &catalog, &endpoint, op)
        .is_err());
    let refreshed = take(host)?;
    change(host, owner, &refreshed, Action::Revoke, no_peer)?;
    ensure!(host.open_link(original.subject, Purpose::Device).is_err());
    ensure!(list(host, owner)?.is_empty());
    Ok(())
}
