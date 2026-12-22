//! A store filled with enrollment rows, for tests alone: none of this is in a
//! build that ships. A real site starts with no rows (`witness/found.rs`);
//! the box has some from before the signed grants, so tests need them too.
use super::*;
use serde::Deserialize;

// All timestamps are UTC epoch microseconds, including nullable fields.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    node_tokens: Vec<Token>,
    node_tunnels: Vec<Tunnel>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Token {
    node_id: String,
    token_hash: String,
    created_at: i64,
    #[serde(deserialize_with = "Option::deserialize")]
    last_used_at: Option<i64>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Tunnel {
    node_id: String,
    client_id: i32,
    address: String,
    created_at: i64,
}
impl Snapshot {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        ensure!(
            bytes.len() <= 8 * 1024 * 1024,
            "enrollment snapshot too large"
        );
        let s: Self = serde_json::from_slice(bytes)
            .map_err(|_| anyhow::anyhow!("invalid enrollment snapshot"))?;
        for r in &s.node_tokens {
            ensure!(
                machines::valid_node_id(&r.node_id) && digest(&r.token_hash),
                "invalid token row"
            );
        }
        for r in &s.node_tunnels {
            ensure!(
                machines::valid_node_id(&r.node_id) && r.client_id > 0 && valid(&r.address),
                "invalid tunnel row"
            );
        }
        Ok(s)
    }
}

impl Store {
    /// A started enrollment holding these rows, and the people it needs. The
    /// witness is `initialize_enrollment_witness`, after the machines.
    pub fn stage_enrollment(&mut self, epoch: &str, s: &Snapshot) -> Result<()> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        crate::people::install(&tx)?;
        begin(&tx, epoch)?;
        for r in &s.node_tokens {
            tx.execute(
                "INSERT INTO enrollment_tokens VALUES(?,?,?,?)",
                params![r.node_id, r.token_hash, r.created_at, r.last_used_at],
            )?;
        }
        for r in &s.node_tunnels {
            tx.execute(
                "INSERT INTO enrollment_tunnels VALUES(?,?,?,?)",
                params![r.node_id, r.client_id, r.address, r.created_at],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// A started machines registry holding `rows`, journalled by nobody.
    pub fn stage_machines(&mut self, rows: &[machines::Image]) -> Result<()> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        machines::begin(&tx)?;
        for image in rows {
            tx.execute(
                "INSERT INTO machines(id,image) VALUES(?,?)",
                params![machines::checked(image)?, serde_json::to_string(image)?],
            )?;
        }
        tx.commit()?;
        Ok(())
    }
}
