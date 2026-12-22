//! A store filled with enrollment rows, for tests alone: none of this is in a
//! build that ships. A real site starts with no rows (`witness/found.rs`);
//! the box's own were copied from its former database in wave 6.4.3. Tests in
//! three crates still need such rows, because the box has them.
use super::*;
use serde::Deserialize;

// All timestamps are UTC epoch microseconds, including nullable fields.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    node_tokens: Vec<Token>,
    node_tunnels: Vec<Tunnel>,
    node_pair_tickets: Vec<Ticket>,
    enroll_codes: Vec<Code>,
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
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Ticket {
    ticket_hash: String,
    client_id: i32,
    address: String,
    created_by: String,
    expires_at: i64,
    #[serde(deserialize_with = "Option::deserialize")]
    spent_at: Option<i64>,
    created_at: i64,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Code {
    code_hash: String,
    node_id: String,
    client_id: i32,
    challenge: String,
    controller_pin: String,
    controller_address: String,
    expires_at: i64,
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
        for r in &s.node_pair_tickets {
            ensure!(
                digest(&r.ticket_hash)
                    && r.client_id > 0
                    && valid(&r.address)
                    && valid(&r.created_by),
                "invalid ticket row"
            );
        }
        for r in &s.enroll_codes {
            ensure!(
                digest(&r.code_hash)
                    && machines::valid_node_id(&r.node_id)
                    && r.client_id > 0
                    && valid(&r.controller_pin)
                    && valid(&r.controller_address)
                    && r.challenge.len() == 43
                    && r.challenge
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_')),
                "invalid code row"
            );
        }
        Ok(s)
    }

    // The source checkpoint is computed independently of SQLite. JSON arrays
    // frame the columns; row order and table boundaries are explicit.
    fn rows(&self) -> [Vec<serde_json::Value>; 4] {
        use serde_json::json;
        [
            self.node_tokens
                .iter()
                .map(|r| json!([r.node_id, r.token_hash, r.created_at, r.last_used_at]))
                .collect(),
            self.node_tunnels
                .iter()
                .map(|r| json!([r.node_id, r.client_id, r.address, r.created_at]))
                .collect(),
            self.node_pair_tickets
                .iter()
                .map(|r| {
                    json!([
                        r.ticket_hash,
                        r.client_id,
                        r.address,
                        r.created_by,
                        r.expires_at,
                        r.spent_at,
                        r.created_at
                    ])
                })
                .collect(),
            self.enroll_codes
                .iter()
                .map(|r| {
                    json!([
                        r.code_hash,
                        r.node_id,
                        r.client_id,
                        r.challenge,
                        r.controller_pin,
                        r.controller_address,
                        r.expires_at,
                        r.created_at
                    ])
                })
                .collect(),
        ]
    }
    pub fn checkpoint(&self) -> Result<[u8; 32]> {
        let mut rows = self.rows();
        for table in &mut rows {
            table.sort_unstable_by(|a, b| a[0].as_str().cmp(&b[0].as_str()));
        }
        checksum(&rows)
    }
}

impl Store {
    /// Initial copy only. A failed comparison rolls back schema and rows.
    /// Never use a historical snapshot to refresh a store after consumption.
    pub fn import_enrollment(&mut self, f: Fence, s: &Snapshot, expected: &[u8; 32]) -> Result<()> {
        ensure!(
            f.family == FAMILY && f.executor == Executor::Legacy && f.generation == 1,
            "not initial enrollment"
        );
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        require(&tx, f, true)?;
        tx.execute_batch(include_str!("../enrollment.sql"))?;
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
        for r in &s.node_pair_tickets {
            tx.execute(
                "INSERT INTO enrollment_tickets VALUES(?,?,?,?,?,?,?)",
                params![
                    r.ticket_hash,
                    r.client_id,
                    r.address,
                    r.created_by,
                    r.expires_at,
                    r.spent_at,
                    r.created_at
                ],
            )?;
        }
        for r in &s.enroll_codes {
            tx.execute(
                "INSERT INTO enrollment_codes VALUES(?,?,?,?,?,?,?,?)",
                params![
                    r.code_hash,
                    r.node_id,
                    r.client_id,
                    r.challenge,
                    r.controller_pin,
                    r.controller_address,
                    r.expires_at,
                    r.created_at
                ],
            )?;
        }
        ensure!(
            &checkpoint(&tx)? == expected,
            "enrollment comparison failed"
        );
        tx.commit()?;
        Ok(())
    }
    pub fn enrollment_checkpoint(&mut self, f: Fence) -> Result<[u8; 32]> {
        ensure!(f.family == FAMILY, "wrong family");
        let tx = self.0.transaction()?;
        require(&tx, f, true)?;
        let hash = checkpoint(&tx)?;
        tx.commit()?;
        Ok(hash)
    }

    /// The invitation and grant tables over rows staged here; a new site gets
    /// them from `begin`.
    pub fn enable_invitations(&mut self, f: Fence) -> Result<()> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        invitations::install(&tx, f)?;
        tx.commit()?;
        Ok(())
    }
}
