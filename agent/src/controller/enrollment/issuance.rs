//! SSH carries the migration invitation. A fresh Daedalus owner session
//! authorizes it. The host account and the SSH login grant no site role.
use super::{host::Host, Approval, Invitation, Purpose, Role, Store};
use crate::{controller::authority::open_people, identity};
use anyhow::{anyhow, bail, ensure, Result};
use daedalus_people::{People, Token, PASSWORD_MAX};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::Write,
    os::unix::fs::MetadataExt,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};
use terminal::Terminal;
use zeroize::Zeroizing;

pub mod manage;
mod terminal;
#[cfg(test)]
mod tests;

/// The host revalidates the session, recipient and exact approved role
/// inside the fenced write. No caller can supply the issuer's person ID.
pub fn issue(host: &mut Host<'_>, token: &Token, approval: Approval) -> Result<Invitation> {
    let digest: Zeroizing<[u8; 32]> = Zeroizing::new(Sha256::digest(token.as_str()).into());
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

pub fn run_ssh() -> Result<()> {
    let mut tty = Terminal::open()
        .map_err(|_| anyhow!("use your own interactive SSH terminal without redirection"))?;
    with_session(&mut tty, confirm).map_err(|_| anyhow!("invitation refused or interrupted"))
}

fn with_session(
    tty: &mut Terminal,
    action: impl FnOnce(&mut Terminal, &People, &Token, &mut Host<'_>) -> Result<()>,
) -> Result<()> {
    // On, with the legacy panel sign-in beside it or retired (6.4.5).
    ensure!(matches!(
        env::var("DAEDALUS_WEB_SIGNIN")?.as_str(),
        "alongside" | "only"
    ));
    let file = path("DAEDALUS_CONTROLLER_STORE")?;
    let meta = file.symlink_metadata()?;
    ensure!(meta.is_file() && meta.uid() == fs::metadata("/proc/self")?.uid());
    let authority = path("DAEDALUS_ENROLLMENT_AUTHORITY")?;
    let witness = path("DAEDALUS_ENROLLMENT_WITNESS")?;
    let generation = env::var("DAEDALUS_ENROLLMENT_GENERATION")?.parse::<i64>()?;
    ensure!(generation > 0);
    let identity =
        identity::load_at(&path(crate::core::paths::DATA_DIR_ENV)?.join(identity::FILE))?;
    let people = open_people(&file)?;
    let mut store = Store::open(&file)?;
    let mut host = Host {
        authority: &authority,
        witness: &witness,
        generation,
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
    let kind = tty.line("Purpose (machine/device): ", 7)?;
    let purpose = match kind.as_str() {
        "machine" => Purpose::Machine,
        "device" => Purpose::Device,
        _ => bail!("invalid purpose"),
    };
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
    writeln!(tty.file, "Box fingerprint {}\nInvite {} ({}) for one {} with {} access for 10 minutes.\nCheck the joining key {}",
        host.identity.fingerprint(), person.username, person.role.name(), kind.as_str(), access.as_str(), hex::encode(raw))?;
    ensure!(tty.confirm()?);
    let invitation = issue(
        host,
        token,
        Approval {
            person: person.id,
            role: person.role,
            purpose,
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
