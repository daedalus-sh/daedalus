use super::*;
use crate::identity::Identity;

fn no_peer(_: &[u8; 32], _: &str) -> Result<()> {
    panic!("unexpected provider call")
}

/// Continue the interactive SSH fixture. No socket or network provider.
pub(in crate::controller::enrollment::issuance) fn exercise(
    host: &mut Host<'_>,
    owner: &[u8; 32],
    machine: &Identity,
) -> Result<()> {
    let take = |host: &mut Host<'_>| -> Result<Record> {
        let mut rows = host.grants(owner)?;
        ensure!(rows.len() == 1);
        Ok(rows.pop().unwrap())
    };
    // The first removal was recorded by the terminal without a provider.
    // The active orphan cannot reconnect and its pending peer remains visible.
    let orphan = take(host)?;
    ensure!(orphan.subject == machine.public_key().to_bytes() && orphan.state == "cleanup");
    ensure!(host.open_link(orphan.subject, Purpose::Machine).is_err());
    ensure!(host.grants(&[0; 32]).is_err());
    ensure!(revoke(host, &[0; 32], &orphan, no_peer).is_err());
    for field in ["key", "state"] {
        let mut other = take(host)?;
        match field {
            "key" => other.subject = [0; 32],
            _ => other.state = "active".into(),
        }
        ensure!(revoke(host, owner, &other, no_peer).is_err());
    }
    let mut peer = None;
    let pending = revoke(host, owner, &orphan, |exchange, key| {
        ensure!(exchange == &orphan.exchange);
        peer = Some(key.to_owned());
        bail!("missing confirmation")
    })?;
    ensure!(pending == Outcome::CleanupPending && take(host)?.state == "cleanup");
    let confirmed = revoke(host, owner, &orphan, |exchange, key| {
        ensure!(exchange == &orphan.exchange && peer.as_deref() == Some(key));
        Ok(())
    })?;
    ensure!(confirmed == Outcome::Applied && host.grants(owner)?.is_empty());
    ensure!(revoke(host, owner, &orphan, no_peer).is_err());
    Ok(())
}
