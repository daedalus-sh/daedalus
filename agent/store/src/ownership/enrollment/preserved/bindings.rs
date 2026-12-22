//! The tunnels from before the signed grants, each bound once to the peer key
//! it was reviewed with. The binding stays after a withdrawal: it names the
//! exact peer to take away, and never another one at the same address.
use super::*;
use std::net::Ipv4Addr;

#[derive(PartialEq, Eq)]
pub struct LegacyPeer {
    pub node_id: String,
    pub identity: [u8; 32],
    pub client_id: i32,
    pub address: Ipv4Addr,
    pub peer: [u8; 32],
}

pub struct LegacyTunnel {
    pub binding: LegacyPeer,
    pub created_at: i64,
}

impl Store {
    /// For tests: bind the staged tunnels. Both lists hold the same clients, the
    /// reviewed inventory and a fresh observation of the provider.
    /// All calls here must run under witnessed_enrollment.
    #[cfg(any(test, feature = "testing"))]
    pub fn bind_legacy_peers(
        &mut self,
        epoch: &str,
        reviewed: &[LegacyPeer],
        actual: &[LegacyPeer],
    ) -> Result<()> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        invitations::ready(&tx, epoch)?;
        ensure!(
            reviewed.len() == actual.len()
                && reviewed.len()
                    == tx.query_row("SELECT count(*) FROM enrollment_tunnels", [], |r| r
                        .get::<_, usize>(0))?,
            "incomplete peer inventory"
        );
        tx.execute_batch("CREATE TABLE enrollment_legacy_peers(
          node_id TEXT PRIMARY KEY, identity BLOB UNIQUE NOT NULL CHECK(length(identity)=32),
          client_id INTEGER UNIQUE NOT NULL,address TEXT UNIQUE NOT NULL,
          peer BLOB UNIQUE NOT NULL CHECK(length(peer)=32),created_at INTEGER NOT NULL
        ) STRICT;
        CREATE TRIGGER fixed_peer BEFORE UPDATE ON enrollment_legacy_peers BEGIN SELECT RAISE(ABORT,'fixed peer'); END;
        CREATE TRIGGER keep_peer BEFORE DELETE ON enrollment_legacy_peers BEGIN SELECT RAISE(ABORT,'fixed peer'); END;")?;
        for b in reviewed {
            ensure!(
                b.identity != [0; 32]
                    && b.peer != [0; 32]
                    && b.identity != b.peer
                    && actual.contains(b),
                "provider identity mismatch"
            );
            ensure!(
                tx.execute(
                    "INSERT INTO enrollment_legacy_peers
                SELECT t.node_id,?1,t.client_id,t.address,?2,t.created_at
                FROM enrollment_tunnels t JOIN enrollment_legacy_links l ON l.id=t.node_id
                WHERE t.node_id=?3 AND t.client_id=?4 AND t.address=?5 AND l.withdrawn=0
                AND l.public_key=lower(hex(?1))",
                    params![
                        b.identity,
                        b.peer,
                        b.node_id,
                        b.client_id,
                        b.address.to_string()
                    ]
                )? == 1,
                "unbound legacy peer"
            );
        }
        tx.execute_batch("CREATE TRIGGER seal_peers BEFORE INSERT ON enrollment_legacy_peers BEGIN SELECT RAISE(ABORT,'sealed peers'); END;")?;
        tx.commit()?;
        Ok(())
    }

    pub fn withdrawn_tunnels(&self, epoch: &str) -> Result<Vec<LegacyTunnel>> {
        let tx = self.0.unchecked_transaction()?;
        invitations::ready(&tx, epoch)?;
        // A box that never had a tunnel from before the grants has no list of
        // them either (`bind_legacy_peers` made it): none to take away.
        if !tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='enrollment_legacy_peers')",
            [],
            |r| r.get::<_, bool>(0),
        )? {
            return Ok(vec![]);
        }
        let mut q = tx.prepare(
            "SELECT b.node_id,b.identity,b.client_id,b.address,b.peer,b.created_at
           FROM enrollment_legacy_peers b JOIN enrollment_legacy_links l ON l.id=b.node_id
           JOIN enrollment_tunnels t USING(node_id,client_id,address,created_at)
           WHERE l.withdrawn=1 AND l.public_key=lower(hex(b.identity)) ORDER BY b.node_id",
        )?;
        let mut rows = q.query([])?;
        let mut out = vec![];
        while let Some(r) = rows.next()? {
            out.push(LegacyTunnel {
                binding: LegacyPeer {
                    node_id: r.get(0)?,
                    identity: r.get(1)?,
                    client_id: r.get(2)?,
                    address: r.get::<_, String>(3)?.parse()?,
                    peer: r.get(4)?,
                },
                created_at: r.get(5)?,
            });
        }
        Ok(out)
    }
    /// Only after verifying the exact peer is absent from both provider
    /// inventory and kernel. A failed observation leaves cleanup pending.
    pub fn acknowledge_tunnel_removal(&mut self, epoch: &str, t: &LegacyTunnel) -> Result<()> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        invitations::ready(&tx, epoch)?;
        let b = &t.binding;
        ensure!(tx.execute("DELETE FROM enrollment_tunnels WHERE node_id=?1 AND client_id=?2 AND address=?3 AND created_at=?4
          AND EXISTS(SELECT 1 FROM enrollment_legacy_peers b JOIN enrollment_legacy_links l ON b.node_id=l.id
          WHERE b.node_id=?1 AND b.client_id=?2 AND b.address=?3 AND b.created_at=?4 AND b.identity=?5 AND b.peer=?6
          AND l.public_key=lower(hex(?5)) AND l.withdrawn=1)",params![b.node_id,b.client_id,b.address.to_string(),t.created_at,b.identity,b.peer])?==1,"stale tunnel cleanup");
        tx.commit()?;
        Ok(())
    }
}
