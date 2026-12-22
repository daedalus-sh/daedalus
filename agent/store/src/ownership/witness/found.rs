//! A new site's first rows. Everything the controller guards starts here, in
//! one transaction: the people's tables, the machines, the MCP tokens and
//! enrollment, and the store's half of the witness.
//!
//! This runs only while root's first-start marker stands (the agent's
//! `controller/first_start.rs`). Root makes the marker when nothing of an
//! enrollment exists anywhere, and removes it before the controller first
//! runs, so while it stands nobody was ever let in and doing it again gives
//! nothing back. Without the marker an incomplete set is never completed: a
//! restored database looks exactly like that.
use super::*;
use crate::people;
use std::fs;

/// Whether anything of an enrollment is at `path`. A directory that is not
/// there holds nothing.
pub fn witness_present(path: &Path) -> Result<bool> {
    match path.read_dir() {
        Ok(mut entries) => Ok(entries.next().transpose()?.is_some()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

/// No family started and no person is known: a store no controller ever
/// served from.
fn untouched(db: &Connection) -> Result<bool> {
    Ok(version(db, "ownership")?.is_none()
        && (!db.table_exists(None, "people")?
            || !db.query_row("SELECT EXISTS(SELECT 1 FROM people)", [], |r| r.get(0))?))
}

impl Store {
    pub fn is_untouched(&self) -> Result<bool> {
        untouched(&self.0)
    }

    /// Start every family, or finish a start that was cut off. `seal` writes
    /// the MCP tokens' own witness; it runs before the commit, so a family
    /// never exists without it.
    ///
    /// The enrollment stamp is written as `pending`, then committed, then
    /// renamed to `current`. A crash before the commit leaves an untouched
    /// store and a `pending` no store knows: it is written again. A crash
    /// after it leaves a `pending` equal to the store's stamp: it is renamed.
    /// Any other pair is two different histories and is refused.
    pub fn found_site(
        &mut self,
        path: &Path,
        epoch: &str,
        seal: impl FnOnce() -> Result<()>,
    ) -> Result<()> {
        let lock = Locked::open(path, false)?;
        let has = |name: &str| path.join(name).try_exists();
        if self.has_family(enrollment::FAMILY)? {
            enrollment::active(&self.0, epoch)
                .context("the database belongs to another enrollment record")?;
            if has("pending")? {
                ensure!(
                    self.0.query_row(
                        "SELECT EXISTS(SELECT 1 FROM enrollment_witness WHERE id=1 AND stamp=?)",
                        [fs::read(path.join("pending"))?],
                        |r| r.get::<_, bool>(0)
                    )?,
                    "the witness belongs to another database"
                );
                lock.publish()?;
            }
        } else {
            ensure!(!has("current")?, "the witness belongs to another database");
            let tx = self
                .0
                .transaction_with_behavior(TransactionBehavior::Immediate)?;
            ensure!(untouched(&tx)?, "the database is not a new one");
            people::install(&tx)?;
            machines::begin(&tx)?;
            mcp::begin(&tx)?;
            enrollment::begin(&tx, epoch)?;
            install(
                &tx,
                lock.pending(OpenOptions::new().create(true).truncate(true))?,
            )?;
            seal()?;
            tx.commit()?;
            lock.publish()?;
        }
        drop(lock);
        self.with_current_sessions(path, epoch, |_| Ok(()))
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests;
