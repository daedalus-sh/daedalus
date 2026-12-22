//! The machines family's owner, converged (6.3.4).
//!
//! The controller's store is the only copy of the machines: the registry,
//! the game history, the runner tables and `providers.box`. What stays of
//! the handoff is the owner itself: a fresh host enrolls the family and
//! hands it to Rust from an empty registry, and a crash between a transfer
//! and its resume is finished. The machines' journal stays the record of
//! every write (the evidence that settles a run in doubt); with nothing to
//! feed, each tick marks it acknowledged.
//!
//! `Psql` is the Apply gate's alone (controller/api/apply/publication.rs).
use anyhow::{ensure, Context, Result};
use daedalus_store::{
    ownership::{machines::FAMILY, Executor, Fence},
    Store,
};

/// One SQL script in, one text value per line out.
pub trait Sql {
    fn run(&mut self, script: &str) -> Result<Vec<String>>;
}

/// The recovery epoch the family is enrolled with on its first handoff.
pub const EPOCH: &str = "machines-1";

/// The journal acknowledged through its last entry. Answers how many
/// entries it marked.
pub fn settle(store: &mut Store) -> Result<usize> {
    let (acked, last) = store.mirror_position()?;
    if last > acked {
        store.ack_mirror(acked + 1, last)?;
    }
    Ok(usize::try_from(last - acked)?)
}

/// How long a game's second-by-second detail is kept (decision 13); its
/// summary is kept for good.
const DETAIL_DAYS: i64 = 90;

/// The daily delete of game detail past `DETAIL_DAYS` at `now`: how many
/// rows went, nothing while Rust does not own the family or it is paused.
pub fn expire(store: &mut Store, now: chrono::DateTime<chrono::Utc>) -> Result<usize> {
    let Some(owner) = store.machines_owner()? else {
        return Ok(0);
    };
    if owner.executor != Executor::Rust || owner.paused {
        return Ok(0);
    }
    let before = now - chrono::Duration::days(DETAIL_DAYS);
    store.expire_game_detail(
        owner.fence(),
        &before.format("%Y-%m-%dT%H:%M:%S").to_string(),
    )
}

/// One tick of the owner: enroll the family and hand it to Rust from an
/// empty registry (a fresh host), finish a handoff to Rust that a crash
/// left paused, or, once Rust owns it, settle the journal; and make the
/// history rows' table where there is none. A family Node still owns is
/// refused: its table is gone, so it cannot be handed over. Answers how
/// many journal entries it settled.
pub fn converge(store: &mut Store) -> Result<usize> {
    let Some(owner) = store.machines_owner()? else {
        let legacy = Fence {
            family: FAMILY,
            epoch: EPOCH,
            executor: Executor::Legacy,
            generation: 1,
        };
        store.enroll_family(legacy)?;
        store.pause(legacy)?;
        let sum = store.import_machines(legacy, &[])?;
        let rust = store.transfer(legacy, Executor::Rust, &sum, &sum)?;
        store.resume(rust, &sum)?;
        store.converge_history()?;
        return Ok(0);
    };
    let f = owner.fence();
    ensure!(
        owner.executor == Executor::Rust,
        "Node owns the machines, and since 6.3.6 they cannot be handed over: \
         hand them to Rust with the pre-6.3.6 engine first"
    );
    store.converge_history()?;
    if owner.paused {
        // A crash between a transfer and its resume: the checkpoint is
        // handed. A pause without one (a way back cut short before 6.3.6)
        // is handed to Rust again at its own digest.
        if let Ok(sum) = store.machines_checkpoint(f) {
            store.resume(f, &sum)?;
            return Ok(0);
        }
        settle(store)?;
        let sum = store.machines_handback(f)?;
        let to = store.transfer(f, Executor::Rust, &sum, &sum)?;
        store.resume(to, &sum)?;
        return Ok(0);
    }
    settle(store)
}

/// `psql` as a child, the script on stdin, its password in a pgpass file
/// only the child sees.
pub struct Psql {
    pub bin: std::path::PathBuf,
    pub dsn: String,
    pub passfile: std::path::PathBuf,
}

impl Psql {
    /// The controller's psql child, as nix names it (`DAEDALUS_MACHINES_*`).
    pub fn from_env() -> Option<Self> {
        let var = |name| std::env::var_os(name).filter(|v| !v.is_empty());
        Some(Self {
            bin: var("DAEDALUS_MACHINES_PSQL")?.into(),
            dsn: var("DAEDALUS_MACHINES_DSN")?.into_string().ok()?,
            passfile: var("DAEDALUS_MACHINES_PASSFILE")?.into(),
        })
    }
}

impl Sql for Psql {
    fn run(&mut self, script: &str) -> Result<Vec<String>> {
        use std::io::Write;
        use std::process::{Command, Stdio};
        let mut child = Command::new(&self.bin)
            .args([
                "--no-psqlrc",
                "--no-password",
                "--quiet",
                "--no-align",
                "--tuples-only",
                "--set=ON_ERROR_STOP=1",
                "--dbname",
                &self.dsn,
            ])
            .env_clear()
            .env("PGPASSFILE", &self.passfile)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .context("starting psql")?;
        child
            .stdin
            .take()
            .context("psql stdin")?
            .write_all(script.as_bytes())?;
        let out = child.wait_with_output()?;
        ensure!(out.status.success(), "psql failed: {}", out.status);
        Ok(String::from_utf8(out.stdout)?
            .lines()
            .map(str::to_owned)
            .collect())
    }
}

/// A registry handed to Rust holding these images (`to_jsonb` text), for
/// the readers' tests.
#[cfg(test)]
pub fn registry_for_tests(store: &mut Store, images: &[&str]) -> Result<()> {
    let legacy = Fence {
        family: FAMILY,
        epoch: EPOCH,
        executor: Executor::Legacy,
        generation: 1,
    };
    store.enroll_family(legacy)?;
    store.pause(legacy)?;
    let rows = images
        .iter()
        .map(|i| match serde_json::from_str(i)? {
            serde_json::Value::Object(m) => Ok(m),
            _ => anyhow::bail!("a machine that is not an object"),
        })
        .collect::<Result<Vec<_>>>()?;
    let sum = store.import_machines(legacy, &rows)?;
    let rust = store.transfer(legacy, Executor::Rust, &sum, &sum)?;
    store.resume(rust, &sum)
}

/// The history rows these changes make, written as the machines' owner, for
/// the readers' tests: after the registry's own setup, or on a fresh store.
#[cfg(test)]
pub fn history_for_tests(
    store: &mut Store,
    changes: &[daedalus_store::history::Change<'_>],
) -> Result<()> {
    converge(store)?;
    let owner = store.machines_owner()?.context("no owner")?;
    store.write_games(owner.fence(), changes)
}

#[cfg(test)]
mod tests;
