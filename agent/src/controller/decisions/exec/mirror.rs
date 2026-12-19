//! 6.3.4, dormant: Postgres's side of the machines handoff. While Rust owns
//! the family, its journal feeds `nodes` in order as a passive copy until
//! 6.3.5; the way back hands Node that copy at the latest checkpoint.
//!
//! Every write is a whole row, so replaying a batch is harmless and a lost
//! answer is simply sent again; the checkpoint moves only after Postgres
//! committed, and only to the next batch (a gap or a duplicate is refused
//! by the store). Equality is Postgres's own: the registry's images are
//! sent as JSON, typed through `nodes`'s row type, and compared row by row
//! with the table, so a timestamp's spelling never decides it.
//!
//! The order of a handoff, both ways: the dispatch already sends machine
//! writes to the new owner (which refuses them until it owns the family),
//! the old owner is paused, the copy is read or caught up, the two are
//! compared, then the transfer and the resume.
use anyhow::{ensure, Context, Result};
use daedalus_store::{
    ownership::{
        machines::{Entry, Image, FAMILY},
        Executor, Fence,
    },
    Store,
};
use serde_json::Value;

/// One SQL script in, one text value per line out.
pub trait Sql {
    fn run(&mut self, script: &str) -> Result<Vec<String>>;
}

/// Every row of `nodes`, in one read-only snapshot.
pub const READ: &str = "BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY;
SET LOCAL statement_timeout='10s';
SELECT to_jsonb(n)::text FROM nodes n ORDER BY id;
COMMIT;";

fn ident(k: &str) -> Result<String> {
    ensure!(
        !k.is_empty()
            && k.len() <= 63
            && k.bytes()
                .next()
                .is_some_and(|b| b.is_ascii_lowercase() || b == b'_')
            && k.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'),
        "not a column name: {k}"
    );
    Ok(format!("\"{k}\""))
}

/// A string literal (standard_conforming_strings, Postgres's default).
fn literal(s: &str) -> Result<String> {
    ensure!(!s.contains('\0'), "a NUL in a value");
    Ok(format!("'{}'", s.replace('\'', "''")))
}

/// The rows `READ` printed.
pub fn rows(lines: &[String]) -> Result<Vec<Image>> {
    lines
        .iter()
        .filter(|l| !l.is_empty())
        .map(|l| match serde_json::from_str(l)? {
            Value::Object(m) => Ok(m),
            _ => anyhow::bail!("a row that is not an object"),
        })
        .collect()
}

/// One batch of the journal as one transaction.
pub fn batch(entries: &[Entry]) -> Result<String> {
    let mut sql = String::from("BEGIN;\nSET LOCAL statement_timeout='10s';\n");
    for (_, id, image) in entries {
        match image {
            Some(image) => {
                let set = image
                    .keys()
                    .filter(|k| *k != "id")
                    .map(|k| ident(k).map(|c| format!("{c}=EXCLUDED.{c}")))
                    .collect::<Result<Vec<_>>>()?;
                ensure!(!set.is_empty(), "{id}: an image with no columns");
                sql.push_str(&format!(
                    "INSERT INTO nodes SELECT * FROM jsonb_populate_record(NULL::nodes,{}::jsonb) ON CONFLICT (id) DO UPDATE SET {};\n",
                    literal(&serde_json::to_string(image)?)?,
                    set.join(",")
                ));
            }
            None => sql.push_str(&format!("DELETE FROM nodes WHERE id={};\n", literal(id)?)),
        }
    }
    sql.push_str("COMMIT;\n");
    Ok(sql)
}

/// How many rows of `nodes` differ from these images, typed by Postgres.
pub fn differences(images: &[Image]) -> Result<String> {
    let all = literal(&serde_json::to_string(images)?)?;
    Ok(format!(
        "BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY;
SET LOCAL statement_timeout='10s';
SELECT count(*) FROM nodes n FULL JOIN (
  SELECT r.* FROM jsonb_array_elements({all}::jsonb) e, jsonb_populate_record(NULL::nodes,e) r
) x USING (id)
WHERE n.id IS NULL OR x.id IS NULL OR to_jsonb(n) <> to_jsonb(x);
COMMIT;"
    ))
}

fn equal(sql: &mut dyn Sql, images: &[Image]) -> Result<()> {
    let out = sql.run(&differences(images)?)?;
    let n: i64 = out
        .iter()
        .find(|l| !l.is_empty())
        .context("no count")?
        .trim()
        .parse()?;
    ensure!(n == 0, "{n} rows of nodes differ from the registry");
    Ok(())
}

/// Send what Postgres has not acknowledged, at most `limit` entries; how
/// many went. An error leaves the checkpoint where it was. One push at a
/// time in this process (the owner's tick and a decision's flush), so two
/// never send the same batch and race to acknowledge it.
pub fn push(store: &mut Store, sql: &mut dyn Sql, limit: u32) -> Result<usize> {
    static PUSHING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = PUSHING.lock().unwrap_or_else(|p| p.into_inner());
    let (acked, _) = store.mirror_position()?;
    let entries = store.machine_journal(acked, limit)?;
    let (Some(first), Some(last)) = (entries.first(), entries.last()) else {
        return Ok(0);
    };
    sql.run(&batch(&entries)?)?;
    store.ack_mirror(first.0, last.0)?;
    Ok(entries.len())
}

/// Node to Rust: under the paused legacy owner, the registry becomes the
/// table as one snapshot reads it, checked equal by Postgres, then Rust
/// owns the family. Answers the Rust fence.
pub fn to_rust<'a>(store: &mut Store, legacy: Fence<'a>, sql: &mut dyn Sql) -> Result<Fence<'a>> {
    ensure!(legacy.executor == Executor::Legacy, "not the legacy owner");
    store.pause(legacy)?;
    let images = rows(&sql.run(READ)?)?;
    let sum = store.import_machines(legacy, &images)?;
    equal(sql, &store.machines()?)?;
    games::equal(store, sql)?;
    let rust = store.transfer(legacy, Executor::Rust, &sum, &sum)?;
    store.resume(rust, &sum)?;
    Ok(rust)
}

/// The way back: Rust paused, the copy caught up and checked equal by
/// Postgres, then Node owns the family again. Answers the legacy fence.
pub fn to_node<'a>(store: &mut Store, rust: Fence<'a>, sql: &mut dyn Sql) -> Result<Fence<'a>> {
    ensure!(rust.executor == Executor::Rust, "not the Rust owner");
    store.pause(rust)?;
    while push(store, sql, 256)? > 0 {}
    while games::push(store, sql, 256)? > 0 {}
    store.games_handback(rust)?;
    let sum = store.machines_handback(rust)?;
    equal(sql, &store.machines()?)?;
    games::equal(store, sql)?;
    let legacy = store.transfer(rust, Executor::Legacy, &sum, &sum)?;
    store.resume(legacy, &sum)?;
    Ok(legacy)
}

/// Whether the Rust owner feeds the passive copy (wave 6.3.5). Only an
/// explicit `DAEDALUS_MACHINES_PASSIVE=off` stops it (nix sets it with
/// `fleet.daedalus.machinesPassive = false`, legal only at `rust`): the
/// owner's tick, `machines.write` and a decision's flush then push
/// nothing, the journal stays whole in the store, and Node reads the
/// registry through `machines.rows`. A handoff back to Node pushes
/// everything regardless, so the way back is the copy as it stood at the
/// stop plus every change since, in order.
pub fn passive() -> bool {
    passive_from(std::env::var_os("DAEDALUS_MACHINES_PASSIVE").as_deref())
}

/// `passive`, from the variable's value: anything but `off` keeps it.
pub fn passive_from(value: Option<&std::ffi::OsStr>) -> bool {
    value != Some(std::ffi::OsStr::new("off"))
}

/// The recovery epoch the family is enrolled with on its first handoff.
pub const EPOCH: &str = "machines-1";

/// One tick of the owner the switch names: enroll the family, finish a
/// handoff toward `want` from wherever a crash left one (a paused owner,
/// with or without its checkpoint), or, once Rust owns it, send the
/// journal on unless `passive` is false (replication stopped, 6.3.5; a
/// handoff still sends all of it). Answers how many entries went to
/// Postgres.
pub fn converge(
    store: &mut Store,
    want: Executor,
    sql: &mut dyn Sql,
    passive: bool,
) -> Result<usize> {
    let Some(owner) = store.machines_owner()? else {
        if want == Executor::Legacy {
            return Ok(0);
        }
        store.enroll_family(Fence {
            family: FAMILY,
            epoch: EPOCH,
            executor: Executor::Legacy,
            generation: 1,
        })?;
        return converge(store, want, sql, passive);
    };
    let f = owner.fence();
    // A crash between a transfer and its resume: the checkpoint is handed.
    if owner.paused && owner.executor == want {
        if let Ok(sum) = store.machines_checkpoint(f) {
            store.resume(f, &sum)?;
            return Ok(0);
        }
    }
    if !owner.paused && owner.executor == want {
        return match want {
            Executor::Rust if !passive => Ok(0),
            Executor::Rust => Ok(push(store, sql, 256)? + games::push(store, sql, 256)?),
            Executor::Legacy => Ok(0),
        };
    }
    if !owner.paused {
        store.pause(f)?;
    }
    let sum = match owner.executor {
        // From Node: the registry becomes one snapshot of the table.
        Executor::Legacy => store.import_machines(f, &rows(&sql.run(READ)?)?)?,
        // From Rust: the copy catches up first.
        Executor::Rust => {
            while push(store, sql, 256)? > 0 {}
            while games::push(store, sql, 256)? > 0 {}
            store.games_handback(f)?;
            store.machines_handback(f)?
        }
    };
    equal(sql, &store.machines()?)?;
    // The games too: Node stopped writing them at the switch, and the
    // follower brought the last of its writes; the other way, the copy
    // is caught up.
    games::equal(store, sql)?;
    let to = store.transfer(f, want, &sum, &sum)?;
    store.resume(to, &sum)?;
    Ok(0)
}

/// `psql` as a child, the script on stdin, its password in a pgpass file
/// only the child sees.
pub struct Psql {
    pub bin: std::path::PathBuf,
    pub dsn: String,
    pub passfile: std::path::PathBuf,
}

impl Psql {
    /// The controller's psql child, as nix names it while the machines
    /// switch is set (`DAEDALUS_MACHINES_*`).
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

pub mod games;

#[cfg(test)]
mod tests;
