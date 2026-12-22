//! A new site's first rows. Everything the controller guards starts here, in
//! one transaction: the people's tables, the machines, the MCP tokens and
//! enrollment, each family the controller's from its first row, and the
//! store's half of the witness.
//!
//! This runs only while root's first-start marker stands (the agent's
//! `controller/first_start.rs`). Root makes the marker when nothing of an
//! enrollment exists anywhere, and removes it before the controller first
//! runs, so while it stands nobody was ever let in and doing it again gives
//! nothing back. Without the marker an incomplete set is never completed: a
//! restored database looks exactly like that.
use super::*;
use crate::people;

/// Whether anything of an enrollment is at `path`. A directory that is not
/// there holds nothing.
pub fn witness_present(path: &Path) -> Result<bool> {
    match path.read_dir() {
        Ok(mut entries) => Ok(entries.next().transpose()?.is_some()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

/// No family has an owner and no person is known: a store no controller ever
/// served from.
fn untouched(db: &Connection) -> Result<bool> {
    for table in ["owners", "people"] {
        if db.table_exists(None, table)?
            && db.query_row(&format!("SELECT EXISTS(SELECT 1 FROM {table})"), [], |r| {
                r.get::<_, bool>(0)
            })?
        {
            return Ok(false);
        }
    }
    Ok(true)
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
        f: Fence,
        machines_epoch: &str,
        mcp_epoch: &str,
        seal: impl FnOnce() -> Result<()>,
    ) -> Result<()> {
        let lock = Locked::open(path, false)?;
        let has = |name: &str| path.join(name).try_exists();
        if self.holds_family(enrollment::FAMILY)? {
            check(&self.0, f).context("the database belongs to another enrollment record")?;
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
            machines::begin(&tx, machines_epoch)?;
            mcp::begin(&tx, mcp_epoch)?;
            enrollment::begin(&tx, f)?;
            install(
                &tx,
                lock.pending(OpenOptions::new().create(true).truncate(true))?,
            )?;
            seal()?;
            tx.commit()?;
            lock.publish()?;
        }
        drop(lock);
        self.with_current_sessions(path, f, |_| Ok(()))
    }
}

#[cfg(test)]
mod tests;
