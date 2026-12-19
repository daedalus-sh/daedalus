//! Retry suppression belongs to the active writer. Store only the hash of
//! the proposed registry, never another copy of the operator's settings.
use super::*;
use crate::apps::SetupApply;
use sha2::{Digest, Sha256};

impl Ledger {
    pub fn setup_memory(&self) -> Result<(Option<[u8; 32]>, Option<SetupApply>)> {
        let tx = self.db.unchecked_transaction()?;
        active(&tx)?;
        let (hash, apply): (Option<[u8;32]>, Option<String>) = tx.query_row(
            "SELECT register_sha256,setup_apply FROM deploy_setup JOIN temp.holder USING(epoch,generation)",
            [], |r| Ok((r.get(0)?,r.get(1)?))
        ).optional()?.unwrap_or_default();
        tx.commit()?;
        Ok((
            hash,
            apply.as_deref().map(serde_json::from_str).transpose()?,
        ))
    }

    pub fn remember_registration(&mut self, text: &str) -> Result<()> {
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        active(&tx)?;
        tx.execute("INSERT INTO deploy_setup(singleton,epoch,generation,register_sha256)
 SELECT 1,epoch,generation,? FROM temp.holder WHERE true
 ON CONFLICT(singleton) DO UPDATE SET epoch=excluded.epoch,generation=excluded.generation,
 register_sha256=excluded.register_sha256,setup_apply=CASE WHEN epoch=excluded.epoch AND generation=excluded.generation THEN setup_apply END", [Sha256::digest(text.as_bytes()).as_slice()])?;
        tx.commit()?;
        Ok(())
    }

    pub fn remember_setup_apply(&mut self, last: Option<&SetupApply>) -> Result<()> {
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        active(&tx)?;
        tx.execute("INSERT INTO deploy_setup(singleton,epoch,generation,setup_apply)
 SELECT 1,epoch,generation,? FROM temp.holder WHERE true
 ON CONFLICT(singleton) DO UPDATE SET epoch=excluded.epoch,generation=excluded.generation,
 setup_apply=excluded.setup_apply,register_sha256=CASE WHEN epoch=excluded.epoch AND generation=excluded.generation THEN register_sha256 END", [last.map(serde_json::to_string).transpose()?])?;
        tx.commit()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn retry_suppression_is_scoped_to_the_active_writer() -> Result<()> {
        let db = Connection::open_in_memory()?;
        db.execute_batch(super::super::super::TABLES)?;
        db.execute_batch(
            "CREATE TABLE owners(epoch,generation,family,executor,paused,checkpoint);
 INSERT INTO owners VALUES('one',1,'deploy','rust',0,1);
 CREATE TEMP TABLE holder(epoch,generation);
 INSERT INTO holder VALUES('one',1);",
        )?;
        let mut ledger = Ledger { db };
        let run = SetupApply {
            id: "run".into(),
            apps: vec!["demo".into()],
        };
        assert_eq!(ledger.setup_memory()?, (None, None));
        ledger.remember_registration("file")?;
        ledger.remember_setup_apply(Some(&run))?;
        ledger.remember_registration("file2")?;
        let hash = Some(Sha256::digest(b"file2").into());
        assert_eq!(ledger.setup_memory()?, (hash, Some(run.clone())));
        ledger.remember_setup_apply(None)?;
        assert_eq!(ledger.setup_memory()?, (hash, None));
        ledger.db.execute_batch("UPDATE owners SET generation=2")?;
        assert!(ledger.remember_setup_apply(Some(&run)).is_err());
        assert!(ledger.remember_registration("stale").is_err());
        assert!(ledger.setup_memory().is_err());
        ledger.db.execute_batch("UPDATE holder SET generation=2")?;
        assert_eq!(ledger.setup_memory()?, (None, None));
        ledger.remember_setup_apply(Some(&run))?;
        assert_eq!(ledger.setup_memory()?, (None, Some(run)));
        Ok(())
    }
}
