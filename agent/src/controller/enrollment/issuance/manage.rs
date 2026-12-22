//! Every open signed grant, over the same private SSH terminal as issuance,
//! to revoke one. The browser lists phones and approved machines; this also
//! shows a machine that was provisioned and never linked, which has no row
//! there. Recheck the full key, the exchange and the state under the witness.
use super::*;
use crate::controller::vpn::Provider;
use daedalus_store::ownership::enrollment::grants::manager::Record;

#[cfg(test)]
pub(super) mod tests;

pub fn run_ssh() -> Result<()> {
    let mut tty = Terminal::open()
        .map_err(|_| anyhow!("use your own interactive SSH terminal without redirection"))?;
    with_session(&mut tty, review)
        .map_err(|_| anyhow!("grant action refused or interrupted; check the current list"))
}

#[derive(PartialEq, Eq)]
enum Outcome {
    Applied,
    CleanupPending,
}

fn revoke(
    host: &mut Host<'_>,
    session: &[u8; 32],
    shown: &Record,
    remove: impl FnOnce(&[u8; 32], &str) -> Result<()>,
) -> Result<Outcome> {
    host.run(|c, now| {
        let a = c.authority();
        ensure!(
            c.store
                .owner_grants(&a, session, now, daedalus_people::TIMING)?
                .iter()
                .any(|r| r.exchange == shown.exchange
                    && r.subject == shown.subject
                    && r.state == shown.state),
            "grant changed"
        );
        if shown.state != "cleanup" {
            c.revoke_enrollment(session, &shown.exchange, now)?;
        }
        if shown.remote {
            // Local withdrawal commits before the external effect.
            // The existing cleanup worker owns unconfirmed retries.
            let row = c
                .store
                .outstanding_enrollments(&a)?
                .into_iter()
                .find(|r| r.exchange == shown.exchange && !r.preparing)
                .ok_or_else(|| anyhow!("cleanup changed"))?;
            let peer = row.peer.as_deref().ok_or_else(|| anyhow!("missing peer"))?;
            if remove(&row.exchange, peer).is_err() {
                return Ok(Outcome::CleanupPending);
            }
            c.store.finish_enrollment_cleanup(&a, &row)?;
        }
        Ok(Outcome::Applied)
    })
}

fn review(tty: &mut Terminal, _: &People, token: &Token, host: &mut Host<'_>) -> Result<()> {
    let session: Zeroizing<[u8; 32]> = Zeroizing::new(Sha256::digest(token.as_str()).into());
    let rows = host.grants(&session)?;
    writeln!(
        tty.file,
        "Signed grants on box {}",
        host.identity.fingerprint()
    )?;
    if rows.is_empty() {
        writeln!(tty.file, "No open signed grants.")?;
        return Ok(());
    }
    for (index, r) in rows.iter().enumerate() {
        ensure!(daedalus_people::valid_username(&r.username));
        writeln!(
            tty.file,
            "{}  {} ({})  {}  {}  {}\nKey {}\nExchange {}",
            index + 1,
            r.username,
            r.role.name(),
            if r.device { "device" } else { "machine" },
            if r.remote { "remote" } else { "local" },
            r.state,
            hex::encode(r.subject),
            hex::encode(r.exchange)
        )?;
    }
    let n = tty.line("Select a grant number, or Return to finish: ", 10)?;
    if n.is_empty() {
        return Ok(());
    }
    let row = n
        .parse::<usize>()?
        .checked_sub(1)
        .and_then(|i| rows.get(i))
        .ok_or_else(|| anyhow!("invalid selection"))?;
    writeln!(
        tty.file,
        "revoke for {}\nKey {}\nExchange {}",
        row.username,
        hex::encode(row.subject),
        hex::encode(row.exchange)
    )?;
    ensure!(tty.confirm_action("revoke")?);
    let result = revoke(host, &session, row, |exchange, key| {
        Provider::configured()?
            .ok_or_else(|| anyhow!("missing provider"))?
            .remove(exchange, key)
    })?;
    match result {
        Outcome::Applied => writeln!(tty.file, "Grant change confirmed.")?,
        Outcome::CleanupPending => {
            writeln!(tty.file,"Grant revoked. Tunnel removal is unconfirmed. The controller will retry. Check the list before continuing.")?;
            bail!("cleanup pending")
        }
    }
    Ok(())
}
