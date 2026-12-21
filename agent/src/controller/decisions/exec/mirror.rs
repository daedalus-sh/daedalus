//! The machines family's owner, converged (6.3.4), and the one read of the
//! app's tables the controller still makes (`node_tunnels`, 6.4's until
//! 6.4.3).
//!
//! Since 6.3.6 the controller's store is the only copy of the machines:
//! the registry, the game history and the runner tables. Postgres's
//! `nodes`, game and runner tables are gone, and with them the passive
//! copy and the way back to Node (a pre-6.3.6 snapshot and dump are the
//! way back now). What stays of the handoff is the owner itself: a fresh
//! host enrolls the family and hands it to Rust from an empty registry,
//! and a crash between a transfer and its resume is finished. The two
//! journals stay the record of every write (the machines' one is the
//! evidence that settles a run in doubt); with nothing left to feed, each
//! tick marks them acknowledged, and the game journal's acknowledged
//! entries go.
use anyhow::{ensure, Context, Result};
use daedalus_store::{
    ownership::{machines::FAMILY, Executor, Fence},
    Store,
};

/// One SQL script in, one text value per line out.
pub trait Sql {
    fn run(&mut self, script: &str) -> Result<Vec<String>>;
}

/// A string literal (standard_conforming_strings, Postgres's default).
fn literal(s: &str) -> Result<String> {
    ensure!(!s.contains('\0'), "a NUL in a value");
    Ok(format!("'{}'", s.replace('\'', "''")))
}

/// The recovery epoch the family is enrolled with on its first handoff.
pub const EPOCH: &str = "machines-1";

/// Both journals acknowledged through their last entry: what the passive
/// copy used to acknowledge, now that none is fed. Answers how many
/// entries it marked.
pub fn settle(store: &mut Store) -> Result<usize> {
    let mut marked = 0;
    let (acked, last) = store.mirror_position()?;
    if last > acked {
        store.ack_mirror(acked + 1, last)?;
        marked += usize::try_from(last - acked)?;
    }
    let (acked, last) = store.game_mirror_position()?;
    if last > acked {
        store.ack_game_mirror(acked + 1, last)?;
        marked += usize::try_from(last - acked)?;
    }
    Ok(marked)
}

/// One tick of the owner: enroll the family and hand it to Rust from an
/// empty registry (a fresh host), finish a handoff to Rust that a crash
/// left paused, or, once Rust owns it, settle the journals. A family Node
/// still owns is refused: its table is gone, so it cannot be handed over.
/// Answers how many journal entries it settled.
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
        return Ok(0);
    };
    let f = owner.fence();
    ensure!(
        owner.executor == Executor::Rust,
        "Node owns the machines, and since 6.3.6 they cannot be handed over: \
         hand them to Rust with the pre-6.3.6 engine first"
    );
    if owner.paused {
        // A crash between a transfer and its resume: the checkpoint is
        // handed. A pause without one (a way back cut short before 6.3.6)
        // is handed to Rust again at its own digest.
        if let Ok(sum) = store.machines_checkpoint(f) {
            store.resume(f, &sum)?;
            return Ok(0);
        }
        settle(store)?;
        store.games_handback(f)?;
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

/// Whether the app holds a tunnel for machine `id` (`node_tunnels`, the
/// app's until 6.4.3; the writer role may read it).
pub fn has_tunnel(sql: &mut dyn Sql, id: &str) -> Result<bool> {
    ensure!(
        daedalus_store::ownership::machines::valid_node_id(id),
        "not a node id"
    );
    let out = sql.run(&format!(
        "BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY;
SET LOCAL statement_timeout='10s';
SELECT EXISTS(SELECT 1 FROM node_tunnels WHERE node_id={});
COMMIT;",
        literal(id)?
    ))?;
    match out.iter().find(|l| !l.is_empty()).map(|l| l.trim()) {
        Some("t") => Ok(true),
        Some("f") => Ok(false),
        _ => anyhow::bail!("no answer about the tunnel"),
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

#[cfg(test)]
mod tests;
