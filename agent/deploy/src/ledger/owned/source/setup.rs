//! What the setup already registered and applied, so it is not retried.
//! Store only the hash of the proposed registry, never another copy of the
//! operator's settings.
use super::*;
use crate::apps::SetupApply;
use sha2::{Digest, Sha256};

impl Ledger {
    pub fn setup_memory(&self) -> Result<(Option<[u8; 32]>, Option<SetupApply>)> {
        let (hash, apply): (Option<[u8; 32]>, Option<String>) = self
            .db
            .query_row(
                "SELECT register_sha256,setup_apply FROM deploy_setup",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?
            .unwrap_or_default();
        Ok((
            hash,
            apply.as_deref().map(serde_json::from_str).transpose()?,
        ))
    }

    pub fn remember_registration(&mut self, text: &str) -> Result<()> {
        self.db.execute(
            "INSERT INTO deploy_setup(singleton,register_sha256) VALUES(1,?)
 ON CONFLICT(singleton) DO UPDATE SET register_sha256=excluded.register_sha256",
            [Sha256::digest(text.as_bytes()).as_slice()],
        )?;
        Ok(())
    }

    pub fn remember_setup_apply(&mut self, last: Option<&SetupApply>) -> Result<()> {
        self.db.execute(
            "INSERT INTO deploy_setup(singleton,setup_apply) VALUES(1,?)
 ON CONFLICT(singleton) DO UPDATE SET setup_apply=excluded.setup_apply",
            [last.map(serde_json::to_string).transpose()?],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_two_memories_are_independent() -> Result<()> {
        let db = Connection::open_in_memory()?;
        db.execute_batch(super::super::super::TABLES)?;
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
        Ok(())
    }
}
