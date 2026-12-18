//! One durable receipt per named action. Only the digest of a preview
//! is stored. A lost acknowledgement blocks another run on the same unit.
use super::*;
use rusqlite::{params, OptionalExtension};

#[derive(Debug, PartialEq)]
pub enum Claim {
    Start(i64),
    Previous(i64, Option<String>),
    Refused,
}

impl Store {
    /// An interrupted request may have reached the host. A stale row alone
    /// never authorizes a retry. The caller must also establish quiescence
    /// and obtain a new confirmation that names this particular receipt.
    pub fn pending_module_action(&self, unit: &str) -> Result<Option<(i64, i64)>> {
        if !self.0.table_exists(None, "module_actions_v1")? {
            return Ok(None);
        }
        Ok(self.0.query_row(
            "SELECT id,unixepoch()-started FROM module_actions_v1 WHERE unit=? AND finished IS NULL",
            [unit], |r| Ok((r.get(0)?,r.get(1)?)),
        ).optional()?)
    }

    pub fn claim_module_action(
        &mut self,
        actor: &str,
        request: &str,
        unit: &str,
        digest: &[u8; 32],
        current: bool,
    ) -> Result<Claim> {
        self.claim_after_recovery(actor, request, unit, digest, current, None)
    }

    pub fn claim_after_recovery(
        &mut self,
        actor: &str,
        request: &str,
        unit: &str,
        digest: &[u8; 32],
        current: bool,
        interrupted: Option<i64>,
    ) -> Result<Claim> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute_batch("CREATE TABLE IF NOT EXISTS module_actions_v1(
            id INTEGER PRIMARY KEY, actor TEXT NOT NULL, request TEXT NOT NULL,
            unit TEXT NOT NULL, digest BLOB UNIQUE NOT NULL, started INTEGER NOT NULL,
            finished INTEGER, outcome TEXT CHECK(outcome IN ('done','failed','refused')),
            UNIQUE(actor,request)
        ) STRICT;
        CREATE UNIQUE INDEX IF NOT EXISTS module_action_busy ON module_actions_v1(unit) WHERE finished IS NULL;")?;
        if let Some((id, same, outcome)) = tx.query_row(
            "SELECT id, digest=? AND unit=?, outcome FROM module_actions_v1 WHERE actor=? AND request=?",
            params![digest, unit, actor, request], |r| Ok((r.get(0)?,r.get::<_,bool>(1)?,r.get(2)?))
        ).optional()? {
            return Ok(if same { Claim::Previous(id,outcome) } else { Claim::Refused });
        }
        if !current {
            return Ok(Claim::Refused);
        }
        if let Some(id) = interrupted {
            // Keep the outcome NULL permanently. Idle proves the old attempt
            // stopped, not whether its effect succeeded. Roll back this
            // update if the new request cannot be claimed.
            if tx.execute(
                "UPDATE module_actions_v1 SET finished=unixepoch() WHERE id=? AND unit=? AND finished IS NULL",
                params![id,unit],
            )? != 1 {
                return Ok(Claim::Refused);
            }
        }
        if tx.execute(
            "INSERT INTO module_actions_v1(actor,request,unit,digest,started) VALUES(?,?,?,?,unixepoch()) ON CONFLICT DO NOTHING",
            params![actor,request,unit,digest],
        )? != 1 {
            return Ok(Claim::Refused);
        }
        let id = tx.last_insert_rowid();
        tx.commit()?;
        Ok(Claim::Start(id))
    }

    pub fn finish_module_action(&mut self, id: i64, outcome: &str) -> Result<()> {
        ensure!(self.0.execute("UPDATE module_actions_v1 SET outcome=?,finished=unixepoch() WHERE id=? AND finished IS NULL",params![outcome,id])? == 1, "no pending action");
        Ok(())
    }
}

#[test]
fn only_one_effect_per_preview_request_and_unit() -> Result<()> {
    let mut s = Store(Connection::open_in_memory()?);
    let claim =
        |s: &mut Store, r: &str, d: u8| s.claim_module_action("owner", r, "unit", &[d; 32], true);
    assert_eq!(claim(&mut s, "one", 1)?, Claim::Start(1));
    assert_eq!(claim(&mut s, "two", 2)?, Claim::Refused);
    assert_eq!(claim(&mut s, "one", 1)?, Claim::Previous(1, None));
    s.finish_module_action(1, "done")?;
    assert_eq!(claim(&mut s, "one", 2)?, Claim::Refused);
    assert_eq!(claim(&mut s, "two", 1)?, Claim::Refused);
    assert_eq!(
        s.claim_module_action("owner", "one", "unit", &[1; 32], false)?,
        Claim::Previous(1, Some("done".into()))
    );
    assert_eq!(claim(&mut s, "two", 2)?, Claim::Start(2));
    Ok(())
}

#[test]
fn interrupted_run_needs_an_exact_new_claim() -> Result<()> {
    let mut s = Store(Connection::open_in_memory()?);
    assert_eq!(s.pending_module_action("u")?, None);
    assert_eq!(
        s.claim_module_action("a", "one", "u", &[1; 32], true)?,
        Claim::Start(1)
    );
    for (current, old, d) in [(false, 1, 2), (true, 2, 2), (true, 1, 1)] {
        assert_eq!(
            s.claim_after_recovery("a", "two", "u", &[d; 32], current, Some(old))?,
            Claim::Refused
        );
        assert_eq!(s.pending_module_action("u")?.unwrap().0, 1);
    }
    assert_eq!(
        s.claim_after_recovery("a", "two", "u", &[2; 32], true, Some(1))?,
        Claim::Start(2)
    );
    assert_eq!(
        s.claim_module_action("a", "one", "u", &[1; 32], true)?,
        Claim::Previous(1, None)
    );
    assert_eq!(
        s.claim_after_recovery("a", "three", "u", &[3; 32], true, Some(1))?,
        Claim::Refused
    );
    assert_eq!(s.pending_module_action("u")?.unwrap().0, 2);
    Ok(())
}
