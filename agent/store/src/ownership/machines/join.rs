//! The signed exchange proves a key, not a hostname. The first TLS hello
//! supplies the machine facts. It can insert a missing row only, never
//! replace an existing decision or restore a forgotten machine's policy.
use super::*;
use crate::ownership::enrollment::grants::Authority;
use serde_json::json;

const JOIN: &str = "machines.enrollment.join";

pub struct Hello<'a> {
    pub exchange: [u8; 32],
    pub key: [u8; 32],
    pub id: &'a str,
    pub hostname: &'a str,
    pub os: &'a str,
    pub arch: &'a str,
    pub version: &'a str,
    pub mac: Option<&'a str>,
    pub lan_ip: Option<&'a str>,
}

impl Store {
    /// Enforce the original exchange again inside the exclusive witness.
    /// Admission, registry, journal and settlement share one transaction.
    /// No external effect is needed until the existing mirror catches up.
    pub fn join_machine(&mut self, witness: &Path, a: &Authority, h: Hello<'_>) -> Result<()> {
        let digest = format!("{:x}", Sha256::digest(h.key));
        ensure!(
            [h.hostname, h.os, h.arch, h.version].into_iter().all(valid)
                && h.mac.is_none_or(valid)
                && h.lan_ip.is_none_or(valid)
                && h.id == &digest[..16],
            "invalid machine hello"
        );
        self.witnessed_enrollment(witness, a.fence, |s| s.record_join(a, h))
    }

    fn record_join(&mut self, a: &Authority, h: Hello<'_>) -> Result<()> {
        let owner = self.machines_owner()?.context("missing machine owner")?;
        let f = owner.fence();
        ensure!(f.executor == Executor::Rust, "wrong machine owner");
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        require(&tx, f, false)?;
        installed(&tx)?;
        let (actor,key,request,now):(String,String,String,String)=tx.query_row(
                "SELECT issuer.username,lower(hex(g.subject)),lower(hex(g.exchange)),strftime('%Y-%m-%dT%H:%M:%SZ','now')
                 FROM enrollment_grants g JOIN invitations i ON i.exchange=g.exchange
                 JOIN invitation_keys k ON k.locator=i.locator AND k.subject=g.subject
                 JOIN people p ON p.id=i.person AND p.role=i.role AND p.disabled_at IS NULL
                 JOIN sessions s ON s.digest=i.issuer_session JOIN people issuer ON issuer.id=s.person
                 WHERE g.exchange=?1 AND g.subject=?2 AND g.purpose='machine' AND g.state='active'
                   AND g.site=?3 AND g.controller=?4 AND g.epoch=?5 AND g.generation=?6
                   AND g.activated<=unixepoch() AND i.invalidated=0 AND i.revoked IS NULL",
                params![h.exchange,h.key,a.site,a.controller,a.fence.epoch,a.fence.generation],
                |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?)))?;
        ensure!(!tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM machines WHERE id=?1 OR lower(json_extract(image,'$.public_key'))=?2)",
                params![h.id,key],|r|r.get::<_,bool>(0))?, "machine already decided");
        let Admission::New(run) = Self::reserve(
            &tx,
            f,
            Request {
                principal: &actor,
                operation: JOIN,
                target: h.id,
                key: &request,
                intent: &h.exchange,
            },
        )?
        else {
            anyhow::bail!("exchange already recorded")
        };
        ensure!(
            tx.execute(
                "UPDATE runs SET state='uncertain' WHERE id=? AND state='pending'",
                [run]
            )? == 1,
            "failed to start machine join"
        );
        let image = json!({
            "id":h.id,"public_key":key,"state":"approved",
            "hostname":h.hostname,"os":h.os,"arch":h.arch,"agent_version":h.version,
            "mac":h.mac,"lan_ip":h.lan_ip,
            "first_seen_at":now,"last_seen_at":now,"approved_at":now,"approved_by":actor,
            "revoked_at":null,
            "policy":{"claudeRemoteControl":false,"alertLinkDown":false},
            "policy_changed_by":null,"policy_changed_at":null,"device":null
        })
        .to_string();
        tx.execute(
            "INSERT INTO machines(id,image) VALUES(?,?)",
            params![h.id, image],
        )?;
        tx.execute(
            "INSERT INTO machine_journal(generation,run,id,image) VALUES(?,?,?,?)",
            params![f.generation, run, h.id, image],
        )?;
        ensure!(
            tx.execute(
                "UPDATE runs SET state='applied' WHERE id=? AND state='uncertain'",
                [run]
            )? == 1,
            "failed to settle machine join"
        );
        tx.commit()?;
        Ok(())
    }

    /// `mirrored_join` with replication stopped (wave 6.3.5): the journal's
    /// head instead of the copy's checkpoint, since Node then reads the
    /// registry itself (`machines.rows`) and nothing waits for the copy.
    pub fn journalled_join(&self, after: i64) -> Result<(i64, bool)> {
        Ok(self.0.query_row(
            "SELECT h.head,EXISTS(SELECT 1 FROM machine_journal j JOIN runs r ON r.id=j.run
             WHERE j.seq>?1 AND j.seq<=h.head AND r.operation=?2 AND r.state='applied')
             FROM (SELECT coalesce(max(seq),0) AS head FROM machine_journal) h",
            params![after, JOIN],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?)
    }

    /// A mirror flush can also happen on a browser thread. Check the
    /// acknowledged journal, regardless of which thread advanced it.
    pub fn mirrored_join(&self, after: i64) -> Result<(i64, bool)> {
        Ok(self.0.query_row(
            "SELECT acked,EXISTS(SELECT 1 FROM machine_journal j JOIN runs r ON r.id=j.run
             WHERE j.seq>?1 AND j.seq<=acked AND r.operation=?2 AND r.state='applied')
             FROM machine_mirror WHERE one=1",
            params![after, JOIN],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?)
    }
}
