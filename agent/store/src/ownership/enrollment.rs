//! Passive enrollment import. No authority on open, no upsert or re-import.
//! The caller must quiesce the source before a real transfer. A rehearsal
//! uses an isolated store and two reads of one repeatable-read snapshot.
use super::*;
use serde::Deserialize;
use sha2::{Digest, Sha256};

pub const FAMILY: &str = "enrollment";
pub mod grants;
pub mod handoff;
pub mod invitations;
pub(super) mod links;

// Deliberately no Debug. The rows include credential digests and PKCE data.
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

fn digest(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b,b'0'..=b'9'|b'a'..=b'f'))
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

fn checksum(rows: &[Vec<serde_json::Value>; 4]) -> Result<[u8; 32]> {
    let mut h = Sha256::new();
    h.update(b"enrollment-v1\0");
    h.update(serde_json::to_vec(rows)?);
    Ok(h.finalize().into())
}

fn checkpoint(db: &Connection) -> Result<[u8; 32]> {
    let mut rows: [Vec<serde_json::Value>; 4] = Default::default();
    let queries = [
        "SELECT json_array(node_id,token_hash,created_at,last_used_at) FROM enrollment_tokens ORDER BY node_id",
        "SELECT json_array(node_id,client_id,address,created_at) FROM enrollment_tunnels ORDER BY node_id",
        "SELECT json_array(ticket_hash,client_id,address,created_by,expires_at,spent_at,created_at) FROM enrollment_tickets ORDER BY ticket_hash",
        "SELECT json_array(code_hash,node_id,client_id,challenge,controller_pin,controller_address,expires_at,created_at) FROM enrollment_codes ORDER BY code_hash"
    ];
    for (table, sql) in rows.iter_mut().zip(queries) {
        let mut q = db.prepare(sql)?;
        let mut rs = q.query([])?;
        while let Some(r) = rs.next()? {
            table.push(serde_json::from_str(&r.get::<_, String>(0)?)?);
        }
    }
    checksum(&rows)
}

/// The family with nothing in it, the controller's at once.
#[cfg(target_os = "linux")]
pub(super) fn begin(tx: &Connection, f: Fence) -> Result<()> {
    ensure!(f.family == FAMILY, "not the enrollment fence");
    tx.execute_batch(include_str!("enrollment.sql"))?;
    own(tx, f, &checkpoint(tx)?)?;
    invitations::install(tx, f)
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
        tx.execute_batch(include_str!("enrollment.sql"))?;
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
}

/// An untrusted claim, never an authorization. After consumption the service
/// must still check proof, current full key, authority, approval and binding.
/// Keep spent tickets for cleanup even when proof or expiry checks fail.
pub struct CodeClaim {
    pub node_id: String,
    pub client_id: i32,
    pub challenge: String,
    pub controller_pin: String,
    pub controller_address: String,
    pub expires_at: i64,
}
pub struct TicketClaim {
    pub client_id: i32,
    pub address: String,
    pub created_by: String,
    pub expires_at: i64,
}

fn active(tx: &Connection, f: Fence) -> Result<()> {
    ensure!(
        f.family == FAMILY && f.executor == Executor::Rust,
        "not enrollment owner"
    );
    require(tx, f, false)?;
    ensure!(
        tx.query_row(
            "SELECT max(version) FROM migrations WHERE area='enrollment'",
            [],
            |r| r.get::<_, Option<i64>>(0)
        )? == Some(1),
        "incompatible enrollment schema"
    );
    Ok(())
}

impl Store {
    /// Consume before proof, expiry and tunnel checks, including on failure.
    /// Return only after commit. A lost response cannot revive the code.
    pub fn take_enrollment_code(&mut self, f: Fence, hash: &str) -> Result<Option<CodeClaim>> {
        ensure!(digest(hash), "invalid code digest");
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        active(&tx, f)?;
        let claim=tx.query_row(
            "DELETE FROM enrollment_codes WHERE code_hash=? RETURNING node_id,client_id,challenge,controller_pin,controller_address,expires_at",
            [hash],|r|Ok(CodeClaim{node_id:r.get(0)?,client_id:r.get(1)?,challenge:r.get(2)?,controller_pin:r.get(3)?,controller_address:r.get(4)?,expires_at:r.get(5)?})
        ).optional()?;
        tx.commit()?;
        Ok(claim)
    }
    pub fn take_pair_ticket(
        &mut self,
        f: Fence,
        hash: &str,
        now_us: i64,
    ) -> Result<Option<TicketClaim>> {
        ensure!(digest(hash), "invalid ticket digest");
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        active(&tx, f)?;
        let claim=tx.query_row(
            "UPDATE enrollment_tickets SET spent_at=? WHERE ticket_hash=? AND spent_at IS NULL RETURNING client_id,address,created_by,expires_at",
            params![now_us,hash],|r|Ok(TicketClaim{client_id:r.get(0)?,address:r.get(1)?,created_by:r.get(2)?,expires_at:r.get(3)?})
        ).optional()?;
        tx.commit()?;
        Ok(claim)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    const F: Fence = Fence {
        family: FAMILY,
        epoch: "epoch-1",
        executor: Executor::Legacy,
        generation: 1,
    };
    fn fixture() -> Snapshot {
        let node = "0123456789abcdef";
        let input = json!({
            "node_tokens":[{"node_id":node,"token_hash":"1".repeat(64),"created_at":1234567,"last_used_at":null}],
            "node_tunnels":[{"node_id":node,"client_id":1,"address":"192.0.2.1","created_at":1}],
            "node_pair_tickets":[{"ticket_hash":"2".repeat(64),"client_id":2,"address":"192.0.2.2","created_by":"user","expires_at":20,"spent_at":10,"created_at":1}],
            "enroll_codes":[{"code_hash":"3".repeat(64),"node_id":node,"client_id":1,"challenge":"a".repeat(43),"controller_pin":"fixture","controller_address":"example.invalid","expires_at":30,"created_at":2}]
        });
        Snapshot::parse(input.to_string().as_bytes()).unwrap()
    }
    fn store() -> Result<Store> {
        let db = Connection::open_in_memory()?;
        db.execute_batch(
            "CREATE TABLE migrations(area TEXT,version INTEGER,PRIMARY KEY(area,version));",
        )?;
        let mut s = Store(db);
        s.enroll_family(F)?;
        Ok(s)
    }
    #[test]
    fn exact_copy_requires_pause_and_rolls_back_on_difference() -> Result<()> {
        let mut s = store()?;
        let mut rows = fixture();
        let expected = rows.checkpoint()?;
        assert!(s.import_enrollment(F, &rows, &expected).is_err());
        s.pause(F)?;
        rows.node_pair_tickets[0].spent_at = None;
        assert!(s.import_enrollment(F, &rows, &expected).is_err());
        assert!(s.enrollment_checkpoint(F).is_err());
        s.import_enrollment(F, &fixture(), &expected)?;
        assert!(s.enrollment_checkpoint(F)? == expected);
        assert!(s.import_enrollment(F, &fixture(), &expected).is_err());
        assert!(s
            .enrollment_checkpoint(Fence { epoch: "old", ..F })
            .is_err());
        Ok(())
    }
    #[test]
    fn rejects_duplicate_client_and_unknown_fields() -> Result<()> {
        let mut s = store()?;
        s.pause(F)?;
        let mut rows = fixture();
        rows.node_tunnels.push(Tunnel {
            node_id: "0000000000000000".into(),
            client_id: 1,
            address: "192.0.2.3".into(),
            created_at: 2,
        });
        assert!(s.import_enrollment(F, &rows, &rows.checkpoint()?).is_err());
        assert!(s.enrollment_checkpoint(F).is_err());
        let bad=br#"{"node_tokens":[],"node_tunnels":[],"node_pair_tickets":[],"enroll_codes":[],"unexpected":[]}"#;
        assert!(Snapshot::parse(bad).is_err());
        let missing = json!({"node_tokens":[],"node_tunnels":[],"enroll_codes":[],"node_pair_tickets":[
            {"ticket_hash":"2".repeat(64),"client_id":2,"address":"192.0.2.2","created_by":"user","expires_at":20,"created_at":1}
        ]});
        assert!(Snapshot::parse(missing.to_string().as_bytes()).is_err());
        Ok(())
    }
    #[test]
    fn one_attempt_per_claim_and_reverse_requires_new_checkpoint() -> Result<()> {
        let mut s = store()?;
        let mut rows = fixture();
        rows.node_pair_tickets[0].spent_at = None;
        let old = rows.checkpoint()?;
        let ticket = &"2".repeat(64);
        let code = &"3".repeat(64);
        s.pause(F)?;
        s.import_enrollment(F, &rows, &old)?;
        let rust = s.transfer(F, Executor::Rust, &old, &old)?;
        assert!(s.take_pair_ticket(rust, ticket, 2).is_err());
        s.resume(rust, &old)?;
        assert!(s.take_enrollment_code(F, code).is_err());
        assert!(s
            .take_pair_ticket(
                Fence {
                    epoch: "stale",
                    ..rust
                },
                ticket,
                2
            )
            .is_err());
        assert!(s.take_pair_ticket(rust, ticket, 5)?.is_some());
        assert!(s.take_pair_ticket(rust, ticket, 6)?.is_none());
        assert!(s.take_enrollment_code(rust, code)?.is_some());
        assert!(s.take_enrollment_code(rust, code)?.is_none());
        s.pause(rust)?;
        let current = s.enrollment_checkpoint(rust)?;
        assert!(current != old);
        assert!(s.transfer(rust, Executor::Legacy, &current, &old).is_err());
        rows.enroll_codes.clear();
        rows.node_pair_tickets[0].spent_at = Some(5);
        let legacy = s.transfer(rust, Executor::Legacy, &current, &rows.checkpoint()?)?;
        s.resume(legacy, &current)?;
        assert!(s.take_enrollment_code(rust, code).is_err());
        s.pause(legacy)?;
        assert!(s.import_enrollment(legacy, &fixture(), &old).is_err());
        Ok(())
    }
}
