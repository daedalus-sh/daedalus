//! The signed exchange proves a key, not a hostname. The first TLS hello
//! supplies the machine facts. It can insert a missing row only, never
//! replace an existing decision or restore a forgotten machine's policy.
//!
//! A machine without an invitation waits instead (`unknown_machine`), and an
//! owner's approval (`approve_machine`) writes its consent, its grant and
//! its row together.
use super::*;
use crate::{
    ownership::enrollment::{grants::Authority, invitations::ready},
    people::Timing,
};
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

fn check_hello(h: &Hello<'_>) -> Result<()> {
    let digest = format!("{:x}", Sha256::digest(h.key));
    ensure!(
        [h.hostname, h.os, h.arch, h.version].into_iter().all(valid)
            && h.mac.is_none_or(valid)
            && h.lan_ip.is_none_or(valid)
            && h.id == &digest[..16],
        "invalid machine hello"
    );
    Ok(())
}

/// Whether nothing was ever decided about `key`, or the owner forgot the
/// machine after the last decision. A row, an open grant, a kept link, any
/// device grant and a grant withdrawn without a Forget are all decisions.
fn unknown(tx: &Connection, id: &str, key: &[u8; 32]) -> Result<bool> {
    installed(tx)?;
    Ok(tx.query_row(
        "WITH forgotten(seq) AS
           (SELECT max(seq) FROM machine_journal WHERE id=?1 AND image IS NULL)
         SELECT NOT EXISTS(SELECT 1 FROM machines
             WHERE id=?1 OR lower(json_extract(image,'$.public_key'))=lower(hex(?2)))
           AND NOT EXISTS(SELECT 1 FROM enrollment_legacy_links
             WHERE (id=?1 OR public_key=lower(hex(?2)))
               AND (withdrawn=0 OR (SELECT seq FROM forgotten) IS NULL))
           AND NOT EXISTS(SELECT 1 FROM enrollment_grants g
             WHERE g.subject=?2 AND (g.state!='ended' OR g.purpose!='machine' OR NOT EXISTS(
               SELECT 1 FROM runs r JOIN machine_journal j ON j.run=r.id
               WHERE r.operation=?3 AND r.target=?1 AND r.request_key=lower(hex(g.exchange))
                 AND j.seq<(SELECT seq FROM forgotten))))",
        params![id, key, JOIN],
        |r| r.get(0),
    )?)
}

impl Store {
    /// Whether this exact key may wait for a decision (`unknown`). An error
    /// is never an answer: the caller refuses.
    pub fn unknown_machine(&self, f: Fence, id: &str, key: &[u8; 32]) -> Result<bool> {
        let tx = self.0.unchecked_transaction()?;
        ready(&tx, f)?;
        unknown(&tx, id, key)
    }

    /// An owner approved the waiting key `h.key`: the consent (an invitation
    /// already spent, of the approver's session and for the approver), the
    /// active grant and the approved row, all in one transaction, or nothing.
    /// `h.exchange` is a fresh random value.
    pub fn approve_machine(
        &mut self,
        witness: &Path,
        a: &Authority,
        session: &[u8; 32],
        h: Hello<'_>,
        now: i64,
        t: Timing,
    ) -> Result<()> {
        check_hello(&h)?;
        self.witnessed_enrollment(witness, a.fence, |s| {
            let owner = s.machines_owner()?.context("missing machine owner")?;
            let tx = s
                .0
                .transaction_with_behavior(TransactionBehavior::Immediate)?;
            ready(&tx, a.fence)?;
            ensure!(unknown(&tx, h.id, &h.key)?, "machine already decided");
            // Spent and expired as it is written: no one can redeem it.
            let part = |name: &str| -> [u8; 32] {
                Sha256::new()
                    .chain_update(name)
                    .chain_update(h.exchange)
                    .chain_update(h.key)
                    .finalize()
                    .into()
            };
            let locator = part("daedalus-approval-locator-v1\0");
            ensure!(
                tx.execute(
                    "INSERT INTO invitations(locator,binding,issuer_session,person,role,issued,expires,exchange,spent)
                     SELECT ?1,?2,s.digest,p.id,p.role,?3,?3,?4,?3
                     FROM sessions s JOIN people p ON p.id=s.person
                     WHERE s.digest=?5 AND p.role='owner' AND p.disabled_at IS NULL
                       AND s.revoked_at IS NULL AND s.last_seen BETWEEN ?3-?6 AND ?3
                       AND s.expires_at>?3",
                    params![
                        locator,
                        part("daedalus-approval-binding-v1\0"),
                        now,
                        h.exchange,
                        session,
                        t.idle
                    ],
                )? == 1,
                "approval refused"
            );
            tx.execute(
                "INSERT INTO invitation_keys(locator,subject) VALUES(?,?)",
                params![locator, h.key],
            )?;
            tx.execute(
                "INSERT INTO enrollment_grants(exchange,subject,purpose,site,controller,epoch,generation,state,started,activated)
                 VALUES(?1,?2,'machine',?3,?4,?5,?6,'active',?7,?7)",
                params![h.exchange, h.key, a.site, a.controller, a.fence.epoch, a.fence.generation, now],
            )?;
            tx.execute(
                "INSERT INTO access_events(at,actor,kind,subject)
                 SELECT ?1,p.username,'enrollment.activated',hex(?2)
                 FROM sessions s JOIN people p ON p.id=s.person WHERE s.digest=?3",
                params![now, h.key, session],
            )?;
            Self::record(&tx, owner.fence(), a, &h)?;
            tx.commit()?;
            Ok(())
        })
    }

    /// Enforce the original exchange again inside the exclusive witness.
    /// Admission, registry, journal and settlement share one transaction.
    /// No external effect is needed until the existing mirror catches up.
    pub fn join_machine(&mut self, witness: &Path, a: &Authority, h: Hello<'_>) -> Result<()> {
        check_hello(&h)?;
        self.witnessed_enrollment(witness, a.fence, |s| {
            let owner = s.machines_owner()?.context("missing machine owner")?;
            let tx =
                s.0.transaction_with_behavior(TransactionBehavior::Immediate)?;
            Self::record(&tx, owner.fence(), a, &h)?;
            tx.commit()?;
            Ok(())
        })
    }

    fn record(tx: &Connection, f: Fence, a: &Authority, h: &Hello<'_>) -> Result<()> {
        ensure!(f.executor == Executor::Rust, "wrong machine owner");
        require(tx, f, false)?;
        installed(tx)?;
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
            tx,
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
        Ok(())
    }

    /// The journal's head, and whether a join was applied after `after`.
    pub fn journalled_join(&self, after: i64) -> Result<(i64, bool)> {
        Ok(self.0.query_row(
            "SELECT h.head,EXISTS(SELECT 1 FROM machine_journal j JOIN runs r ON r.id=j.run
             WHERE j.seq>?1 AND j.seq<=h.head AND r.operation=?2 AND r.state='applied')
             FROM (SELECT coalesce(max(seq),0) AS head FROM machine_journal) h",
            params![after, JOIN],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?)
    }
}
