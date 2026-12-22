//! Durable machine and device grants. The controller verifies possession before
//! prepare and supplies the actual peer key on each subsequent call. There is
//! no lookup by node id, network address, browser identity or tunnel key.
mod device;
pub mod manager;
use super::{invitations::ready, *};
use crate::people::{Role, Timing};

pub struct Authority<'a> {
    pub fence: Fence<'a>,
    pub site: &'a str,
    pub controller: [u8; 32],
}
pub struct Claim<'a> {
    pub exchange: [u8; 32],
    pub binding: [u8; 32],
    pub key: [u8; 32],
    pub device_digest: Option<[u8; 32]>,
    pub purpose: &'static str,
    pub peer: Option<&'a str>,
}
pub struct Grant {
    pub exchange: [u8; 32],
    pub person: i64,
    pub role: Role,
}

/// An interrupted attempt is reconciled by exchange and the full peer key.
/// Never delete a client by a recycled address or numeric id.
pub struct Outstanding {
    pub exchange: [u8; 32],
    pub peer: Option<String>,
    pub preparing: bool,
}

fn consent(db: &Connection, c: &Claim, now: i64, t: Timing) -> Result<()> {
    ensure!(
        db.query_row(
            "SELECT EXISTS(SELECT 1 FROM invitations i
         JOIN invitation_keys k ON k.locator=i.locator AND k.subject=?1
         JOIN people p ON p.id=i.person AND p.role=i.role AND p.disabled_at IS NULL
         JOIN sessions s ON s.digest=i.issuer_session
         JOIN people a ON a.id=s.person AND a.role='owner' AND a.disabled_at IS NULL
         WHERE i.exchange=?2 AND i.binding=?3 AND i.spent BETWEEN i.issued AND ?4
           AND i.expires>?4 AND i.invalidated=0 AND i.revoked IS NULL AND s.revoked_at IS NULL
           AND s.last_seen BETWEEN ?4-?5 AND ?4 AND s.expires_at>?4)",
            params![c.key, c.exchange, c.binding, now, t.idle],
            |r| r.get::<_, bool>(0)
        )?,
        "enrollment consent expired"
    );
    Ok(())
}

fn owner(db: &Connection, session: &[u8; 32], now: i64, t: Timing) -> Result<String> {
    Ok(db.query_row(
        "SELECT a.username FROM sessions s JOIN people a ON a.id=s.person
         WHERE s.digest=?1 AND a.role='owner' AND a.disabled_at IS NULL AND s.revoked_at IS NULL
           AND s.last_seen BETWEEN ?2-?3 AND ?2 AND s.expires_at>?2",
        params![session, now, t.idle],
        |r| r.get(0),
    )?)
}

impl Store {
    /// Persist before issuing any external request. Never replay a prepare.
    pub fn prepare_enrollment(
        &mut self,
        a: &Authority,
        c: &Claim,
        now: i64,
        t: Timing,
    ) -> Result<()> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        ready(&tx, a.fence)?;
        consent(&tx, c, now, t)?;
        tx.execute(
            "INSERT INTO enrollment_grants(exchange,subject,purpose,site,controller,epoch,generation,peer,state,started)
             VALUES(?,?,?,?,?,?,?,?,'preparing',?)",
            params![c.exchange,c.key,c.purpose,a.site,a.controller,a.fence.epoch,a.fence.generation,c.peer,now])?;
        match (c.purpose, c.device_digest) {
            ("machine", None) => (),
            ("device", Some(digest)) if digest != [0; 32] => {
                ensure!(
                    tx.execute(
                        "INSERT INTO enrollment_device_tokens(exchange,digest)
                        SELECT ?1,?2 WHERE NOT EXISTS(SELECT 1 FROM enrollment_tokens
                         WHERE lower(token_hash)=lower(hex(?2)))",
                        params![c.exchange, digest]
                    )? == 1,
                    "device credential conflict"
                );
            }
            _ => anyhow::bail!("invalid credential binding"),
        }
        tx.commit()?;
        Ok(())
    }

    /// Resolve a proof-bound digest under the witness. The caller still
    /// checks this exact exchange, the person and the operation on every use.
    pub fn device_subject(&self, f: Fence, digest: &[u8; 32]) -> Result<([u8; 32], [u8; 32])> {
        let tx = self.0.unchecked_transaction()?;
        ready(&tx, f)?;
        Ok(tx.query_row(
            "SELECT g.subject,g.exchange FROM enrollment_device_tokens t
            JOIN enrollment_grants g ON g.exchange=t.exchange
            WHERE t.digest=? AND g.state='active' AND g.purpose='device'",
            [digest],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?)
    }

    /// Called only after verified readback. Consent must still hold now.
    pub fn activate_enrollment(
        &mut self,
        a: &Authority,
        c: &Claim,
        now: i64,
        t: Timing,
    ) -> Result<()> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        ready(&tx, a.fence)?;
        consent(&tx, c, now, t)?;
        ensure!(
            tx.execute(
                "UPDATE enrollment_grants SET state='active',activated=?1
             WHERE exchange=?2 AND subject=?3 AND purpose=?4 AND peer IS ?5
               AND site=?6 AND controller=?7 AND epoch=?8 AND generation=?9
               AND state='preparing' AND started<=?1",
                params![
                    now,
                    c.exchange,
                    c.key,
                    c.purpose,
                    c.peer,
                    a.site,
                    a.controller,
                    a.fence.epoch,
                    a.fence.generation
                ]
            )? == 1,
            "grant no longer pending"
        );
        tx.execute(
            "INSERT INTO access_events(at,actor,kind,subject)
             SELECT ?1,a.username,'enrollment.activated',hex(k.subject)
             FROM invitations i JOIN invitation_keys k ON k.locator=i.locator
             JOIN sessions s ON s.digest=i.issuer_session JOIN people a ON a.id=s.person WHERE i.exchange=?2",
            params![now,c.exchange])?;
        tx.commit()?;
        Ok(())
    }

    /// A device operation requires a separate explicit approval. None is
    /// reserved for opening a link and conveys no operation permission.
    pub fn current_enrollment(
        &mut self,
        a: &Authority,
        key: &[u8; 32],
        purpose: &str,
        operation: Option<&str>,
        now: i64,
    ) -> Result<Grant> {
        let tx = self.0.transaction()?;
        ready(&tx, a.fence)?;
        let (exchange,person,role):(_,_,String)=tx.query_row(
            "SELECT g.exchange,p.id,p.role FROM enrollment_grants g
             JOIN invitations i ON i.exchange=g.exchange AND i.invalidated=0 AND i.revoked IS NULL
             JOIN people p ON p.id=i.person AND p.role=i.role AND p.disabled_at IS NULL
             WHERE g.subject=?1 AND g.purpose=?2 AND g.state='active' AND g.activated<=?3
               AND g.site=?4 AND g.controller=?5 AND g.epoch=?6 AND g.generation=?7
               AND (?8 IS NULL OR (g.purpose='device' AND EXISTS
                 (SELECT 1 FROM enrollment_device_operations WHERE exchange=g.exchange AND operation=?8)))",
            params![key,purpose,now,a.site,a.controller,a.fence.epoch,a.fence.generation,operation],
            |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
        Ok(Grant {
            exchange,
            person,
            role: Role::parse(&role).context("unknown role")?,
        })
    }

    /// Owner actions target an exact enrollment, never its replacement.
    /// Some(operation) adds a phone scope. None withdraws the whole grant.
    pub fn manage_enrollment(
        &mut self,
        a: &Authority,
        session: &[u8; 32],
        exchange: &[u8; 32],
        operation: Option<&str>,
        now: i64,
        t: Timing,
    ) -> Result<()> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        ready(&tx, a.fence)?;
        let actor = owner(&tx, session, now, t)?;
        let subject:String=tx.query_row(
            "SELECT hex(subject) FROM enrollment_grants WHERE exchange=? AND site=? AND controller=?
              AND epoch=? AND generation=? AND state IN ('preparing','active') AND started<=?",
            params![exchange,a.site,a.controller,a.fence.epoch,a.fence.generation,now],|r|r.get(0))?;
        let action = if let Some(op) = operation {
            ensure!(valid(op) && tx.execute(
                "INSERT INTO enrollment_device_operations SELECT exchange,? FROM enrollment_grants
                 WHERE exchange=? AND state='active' AND purpose='device'",
                 params![op,exchange])?==1,"device permission refused");
            format!("enrollment.allow.{op}")
        } else {
            tx.execute("UPDATE enrollment_grants SET state=CASE WHEN peer IS NULL THEN 'ended' ELSE 'cleanup' END WHERE exchange=?",[exchange])?;
            "enrollment.revoked".into()
        };
        tx.execute(
            "INSERT INTO access_events(at,actor,kind,subject) VALUES(?,?,?,?)",
            params![now, actor, action, subject],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// The peer of an active machine grant, for the exact exchange and key a
    /// live link was admitted under.
    pub fn machine_peer(
        &self,
        a: &Authority,
        exchange: &[u8; 32],
        key: &[u8; 32],
    ) -> Result<Option<String>> {
        Ok(self.0.query_row(
            "SELECT peer FROM enrollment_grants WHERE exchange=? AND subject=? AND purpose='machine'
              AND state='active' AND site=? AND controller=? AND epoch=? AND generation=?",
            params![exchange, key, a.site, a.controller, a.fence.epoch, a.fence.generation],
            |r| r.get(0),
        )?)
    }

    /// Record the peer an approved machine's tunnel is about to be made for,
    /// before the provider is asked: a crash or a withdrawal finds it. `held`
    /// is the peer read before, whose removal the caller confirmed.
    pub fn set_machine_peer(
        &mut self,
        a: &Authority,
        exchange: &[u8; 32],
        key: &[u8; 32],
        held: Option<&str>,
        peer: &str,
        now: i64,
    ) -> Result<()> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        ready(&tx, a.fence)?;
        ensure!(
            tx.execute(
                "UPDATE enrollment_grants SET peer=?1 WHERE exchange=?2 AND subject=?3
                  AND purpose='machine' AND state='active' AND peer IS ?4 AND site=?5
                  AND controller=?6 AND epoch=?7 AND generation=?8",
                params![
                    peer,
                    exchange,
                    key,
                    held,
                    a.site,
                    a.controller,
                    a.fence.epoch,
                    a.fence.generation
                ]
            )? == 1,
            "changed enrollment"
        );
        tx.execute(
            "INSERT INTO access_events(at,actor,kind,subject)
             SELECT ?1,p.username,'enrollment.tunnel',hex(?2) FROM enrollment_grants g
             JOIN invitations i ON i.exchange=g.exchange JOIN people p ON p.id=i.person
             WHERE g.exchange=?3",
            params![now, key, exchange],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn outstanding_enrollments(&mut self, a: &Authority) -> Result<Vec<Outstanding>> {
        let tx = self.0.transaction()?;
        ready(&tx, a.fence)?;
        let mut stmt=tx.prepare(
            "SELECT exchange,peer,state='preparing' FROM enrollment_grants
             WHERE state IN ('preparing','cleanup') AND site=? AND controller=? AND epoch=? AND generation=?")?;
        let rows = stmt.query_map(
            params![a.site, a.controller, a.fence.epoch, a.fence.generation],
            |r| {
                Ok(Outstanding {
                    exchange: r.get(0)?,
                    peer: r.get(1)?,
                    preparing: r.get(2)?,
                })
            },
        )?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Only after the provider writer is drained and this specific peer is
    /// confirmed absent. A crash or unknown result keeps the record open.
    pub fn finish_enrollment_cleanup(&mut self, a: &Authority, record: &Outstanding) -> Result<()> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        ready(&tx, a.fence)?;
        ensure!(tx.execute(
            "UPDATE enrollment_grants SET state='ended' WHERE exchange=? AND peer IS ? AND site=?
             AND controller=? AND epoch=? AND generation=? AND state=?",
            params![record.exchange,record.peer,a.site,a.controller,a.fence.epoch,a.fence.generation,
                    if record.preparing {"preparing"}else{"cleanup"}])?==1,"changed enrollment");
        tx.commit()?;
        Ok(())
    }
}
