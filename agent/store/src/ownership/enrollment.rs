//! Enrollment rows: the codes, tickets, phone tokens and tunnels a machine or
//! a phone joins with. No authority on open: every call names its fence.
use super::*;

pub const FAMILY: &str = "enrollment";
pub mod grants;
pub mod handoff;
pub mod invitations;
pub(super) mod links;
#[cfg(any(test, feature = "testing"))]
mod staging;
#[cfg(any(test, feature = "testing"))]
pub use staging::Snapshot;

fn digest(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b,b'0'..=b'9'|b'a'..=b'f'))
}

#[cfg(any(test, feature = "testing", target_os = "linux"))]
fn checksum(rows: &[Vec<serde_json::Value>; 4]) -> Result<[u8; 32]> {
    use sha2::Digest;
    let mut h = sha2::Sha256::new();
    h.update(b"enrollment-v1\0");
    h.update(serde_json::to_vec(rows)?);
    Ok(h.finalize().into())
}

#[cfg(any(test, feature = "testing", target_os = "linux"))]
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
            "node_pair_tickets":[{"ticket_hash":"2".repeat(64),"client_id":2,"address":"192.0.2.2","created_by":"user","expires_at":20,"spent_at":null,"created_at":1}],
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
    fn one_attempt_per_claim_and_none_while_paused() -> Result<()> {
        let mut s = store()?;
        let rows = fixture();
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
        assert!(s.take_pair_ticket(rust, ticket, 7).is_err());
        assert!(s.take_enrollment_code(rust, code).is_err());
        Ok(())
    }
}
