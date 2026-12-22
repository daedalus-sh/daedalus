//! SSH carries a machine's invitation. A phone's is approved in the browser
//! (service/web/access/phones.rs). A fresh Daedalus owner session
//! authorizes it. The host account and the SSH login grant no site role.
use super::{host::Host, Approval, Invitation, Purpose, Role, Store};
use crate::{controller::authority::open_people, identity};
use anyhow::{anyhow, bail, ensure, Result};
use daedalus_controller_core::Unsupported;
use daedalus_people::{People, Token, PASSWORD_MAX};
use std::{
    env,
    io::Write,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};
use terminal::Terminal;
use zeroize::Zeroizing;

pub mod manage;
#[cfg_attr(not(target_os = "linux"), path = "issuance/terminal/none.rs")]
mod terminal;
#[cfg(all(test, target_os = "linux"))]
mod tests;

/// The host revalidates the session, recipient and exact approved role
/// inside the write. No caller can supply the issuer's person ID.
pub fn issue(host: &mut Host<'_>, token: &Token, approval: Approval) -> Result<Invitation> {
    let digest: Zeroizing<[u8; 32]> = Zeroizing::new(token.digest());
    host.issue(&digest, approval)
}

fn now() -> Result<i64> {
    Ok(SystemTime::now()
        .duration_since(UNIX_EPOCH)?
        .as_secs()
        .try_into()?)
}

fn path(name: &str) -> Result<PathBuf> {
    let p = PathBuf::from(env::var_os(name).ok_or_else(|| anyhow!("missing configuration"))?);
    ensure!(p.is_absolute(), "invalid configuration");
    Ok(p)
}

fn own_terminal() -> Result<Terminal> {
    Terminal::open().map_err(|e| {
        if e.is::<Unsupported>() {
            return e;
        }
        anyhow!("use your own interactive SSH terminal without redirection")
    })
}

pub fn run_ssh() -> Result<()> {
    let mut tty = own_terminal()?;
    with_session(&mut tty, confirm).map_err(|_| anyhow!("invitation refused or interrupted"))
}

fn with_session(
    tty: &mut Terminal,
    action: impl FnOnce(&mut Terminal, &People, &Token, &mut Host<'_>) -> Result<()>,
) -> Result<()> {
    let file = path("DAEDALUS_CONTROLLER_STORE")?;
    ensure!(crate::os::neighbours::is_own_file(&file)?);
    let authority = path("DAEDALUS_ENROLLMENT_AUTHORITY")?;
    let witness = path("DAEDALUS_ENROLLMENT_WITNESS")?;
    let identity =
        identity::load_at(&path(crate::core::paths::DATA_DIR_ENV)?.join(identity::FILE))?;
    let people = open_people(&file)?;
    let mut store = Store::open(&file)?;
    let mut host = Host {
        authority: &authority,
        witness: &witness,
        identity: &identity,
        store: &mut store,
    };
    let username = tty.line("Daedalus owner username: ", 32)?;
    let (token, _) = {
        let password = tty.password(PASSWORD_MAX)?;
        people
            .sign_in(&username, &password, now()?)?
            .map_err(|_| anyhow!("sign-in refused"))?
    };
    let result = action(tty, &people, &token, &mut host);
    people.sign_out(&token, now()?)?;
    result
}

fn confirm(tty: &mut Terminal, people: &People, token: &Token, host: &mut Host<'_>) -> Result<()> {
    let actor = people
        .check(token, now()?)?
        .ok_or_else(|| anyhow!("session ended"))?;
    ensure!(actor.person.role == Role::Owner && !actor.person.disabled);
    let name = tty.line("Invite which Daedalus username? ", 32)?;
    let person = people
        .list(&actor, now()?)?
        .map_err(|_| anyhow!("owner required"))?
        .into_iter()
        .map(|(p, _)| p)
        .find(|p| {
            !p.disabled && p.username == *name && daedalus_people::valid_username(&p.username)
        })
        .ok_or_else(|| anyhow!("recipient unavailable"))?;
    let access = tty.line("Access (remote/local): ", 6)?;
    let remote = match access.as_str() {
        "remote" => true,
        "local" => false,
        _ => bail!("invalid access"),
    };
    let key = tty.line(
        "Full public key shown by the joining app (64 hex digits): ",
        64,
    )?;
    let mut raw = [0; 32];
    hex::decode_to_slice(key.as_str(), &mut raw)?;
    writeln!(tty.file, "Box fingerprint {}\nInvite {} ({}) for one machine with {} access for 10 minutes.\nCheck the joining key {}",
        host.identity.fingerprint(), person.username, person.role.name(), access.as_str(), hex::encode(raw))?;
    ensure!(tty.confirm()?);
    let invitation = issue(
        host,
        token,
        Approval {
            person: person.id,
            role: person.role,
            purpose: Purpose::Machine,
            key: raw,
            remote,
        },
    )?;
    writeln!(tty.file, "Paste the next line privately in the joining app. Keep this session open until it joins.\n{}", invitation.encode()?.as_str())?;
    tty.line(
        "Press Return after joining, or now to invalidate the unused invitation. ",
        0,
    )?;
    Ok(())
}
