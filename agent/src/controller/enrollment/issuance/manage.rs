//! Fresh owner sign-in over the same private SSH terminal as issuance.
//! Resolve an index only against the displayed snapshot. Recheck every
//! field, including both full keys and the exchange, under the witness.
use super::*;
use crate::controller::vpn::Provider;
use daedalus_controller_core::operations::{Access, Catalog, Endpoint};
use daedalus_people::{permits, TIMING};
use daedalus_store::ownership::enrollment::grants::manager::Record;

#[cfg(test)]
pub(super) mod tests;

pub fn run_ssh() -> Result<()> {
    let mut tty = Terminal::open()
        .map_err(|_| anyhow!("use your own interactive SSH terminal without redirection"))?;
    with_session(&mut tty, review)
        .map_err(|_| anyhow!("grant action refused or interrupted; check the current list"))
}

enum Action<'a> {
    Revoke,
    Allow(&'a str),
    Deny(&'a str),
}

fn eligible(catalog: &Catalog, role: Role) -> impl Iterator<Item = (&Endpoint, &str)> {
    catalog.phone_operations().filter(move |(_, op)| {
        catalog
            .access(op)
            .is_some_and(|access| access != Access::SignIn && permits(role, access))
    })
}

fn list(host: &mut Host<'_>, session: &[u8; 32]) -> Result<Vec<Record>> {
    host.inspect(|c, now| c.store.owner_grants(&c.authority(), session, now, TIMING))
}

#[derive(PartialEq, Eq)]
enum Outcome {
    Applied,
    CleanupPending,
}

fn change(
    host: &mut Host<'_>,
    session: &[u8; 32],
    shown: &Record,
    action: Action<'_>,
    remove: impl FnOnce(&[u8; 32], &str) -> Result<()>,
) -> Result<Outcome> {
    host.run(|c, now| {
        let a = c.authority();
        ensure!(
            c.store
                .owner_grants(&a, session, now, TIMING)?
                .iter()
                .any(|r| r == shown),
            "grant changed"
        );
        match action {
            Action::Allow(op) => {
                ensure!(shown.device && shown.state == "active");
                let catalog = Catalog::load().map_err(anyhow::Error::msg)?;
                let mut matches = eligible(&catalog, shown.role).filter(|(_, id)| *id == op);
                let (endpoint, _) = matches.next().ok_or_else(|| anyhow!("scope unavailable"))?;
                ensure!(matches.next().is_none(), "ambiguous scope");
                c.allow_phone(session, &shown.exchange, &catalog, endpoint, op, now)?;
            }
            Action::Deny(op) => {
                c.store
                    .withdraw_operation(&a, session, shown, op, now, TIMING)?;
            }
            Action::Revoke => {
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
            }
        }
        Ok(Outcome::Applied)
    })
}

fn review(tty: &mut Terminal, _: &People, token: &Token, host: &mut Host<'_>) -> Result<()> {
    let session: Zeroizing<[u8; 32]> = Zeroizing::new(Sha256::digest(token.as_str()).into());
    let rows = list(host, &session)?;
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
        if r.device {
            writeln!(tty.file, "Operations [{}]", r.operations.join(", "))?;
        }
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
    let mut operation = String::new();
    let verb = if row.device && row.state == "active" {
        let choice = tty.line("Action (allow/deny/revoke): ", 6)?;
        match choice.as_str() {
            "allow" => {
                let catalog = Catalog::load().map_err(anyhow::Error::msg)?;
                for (ep, op) in eligible(&catalog, row.role) {
                    if let Endpoint::Phone { method, route } = ep {
                        writeln!(tty.file, "{op}  {method} {route}")?;
                    }
                }
                operation = tty.line("One exact operation to allow: ", 256)?.to_string();
                ensure!(eligible(&catalog, row.role).any(|(_, op)| op == operation));
                "allow"
            }
            "deny" => {
                operation = tty
                    .line("One assigned operation to remove: ", 256)?
                    .to_string();
                ensure!(row.operations.contains(&operation));
                "deny"
            }
            "revoke" => "revoke",
            _ => bail!("invalid action"),
        }
    } else {
        "revoke"
    };
    writeln!(
        tty.file,
        "{verb} {operation} for {}\nKey {}\nExchange {}",
        row.username,
        hex::encode(row.subject),
        hex::encode(row.exchange)
    )?;
    ensure!(tty.confirm_action(verb)?);
    let action = match verb {
        "allow" => Action::Allow(&operation),
        "deny" => Action::Deny(&operation),
        _ => Action::Revoke,
    };
    let result = change(host, &session, row, action, |exchange, key| {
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
