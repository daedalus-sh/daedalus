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
    pub fn claim_module_action(
        &mut self,
        actor: &str,
        request: &str,
        unit: &str,
        digest: &[u8; 32],
        current: bool,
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
        if !current || tx.execute(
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
