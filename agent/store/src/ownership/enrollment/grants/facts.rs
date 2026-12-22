//! What each phone last said of itself, kept for its page. Read and written
//! only for a grant that stands: a report that arrives after a revocation
//! brings nothing back.
use super::*;

pub struct Phone {
    pub subject: [u8; 32],
    /// The name its owner approved it under.
    pub name: String,
    pub started: i64,
    pub activated: i64,
    pub seen: Option<i64>,
    /// JSON, as the controller wrote it.
    pub facts: String,
}

/// The rules `current_enrollment` checks every use with.
const STANDING: &str = "enrollment_grants g
     JOIN invitations i ON i.exchange=g.exchange AND i.invalidated=0 AND i.revoked IS NULL
     JOIN people p ON p.id=i.person AND p.role=i.role AND p.disabled_at IS NULL
     WHERE g.purpose='device' AND g.state='active' AND g.site=?1 AND g.controller=?2
       AND g.epoch=?3 AND g.activated<=?4";

impl Store {
    /// Every phone that may link now and has reported, oldest first.
    pub fn reported_phones(&mut self, a: &Authority, now: i64) -> Result<Vec<Phone>> {
        let tx = self.0.transaction()?;
        ready(&tx, a.epoch)?;
        let mut stmt = tx.prepare(&format!(
            "SELECT g.subject,
               coalesce((SELECT name FROM enrollment_devices WHERE locator=i.locator),'Phone'),
               g.started,g.activated,
               (SELECT seen FROM enrollment_devices WHERE locator=i.locator),
               (SELECT facts FROM enrollment_device_facts WHERE exchange=g.exchange) AS facts
             FROM {STANDING} AND facts IS NOT NULL ORDER BY g.started,g.exchange"
        ))?;
        let rows = stmt.query_map(params![a.site, a.controller, a.epoch, now], |r| {
            Ok(Phone {
                subject: r.get(0)?,
                name: r.get(1)?,
                started: r.get(2)?,
                activated: r.get(3)?,
                seen: r.get(4)?,
                facts: r.get(5)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn phone_facts(&self, exchange: &[u8; 32]) -> Result<Option<String>> {
        Ok(self
            .0
            .query_row(
                "SELECT facts FROM enrollment_device_facts WHERE exchange=?",
                [exchange],
                |r| r.get(0),
            )
            .optional()?)
    }

    /// Like `touch_device`, it can revive nothing, so it needs no new witness.
    pub fn keep_phone_facts(
        &mut self,
        a: &Authority,
        exchange: &[u8; 32],
        facts: &str,
        now: i64,
    ) -> Result<()> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        ready(&tx, a.epoch)?;
        ensure!(
            tx.execute(
                &format!(
                    "INSERT INTO enrollment_device_facts(exchange,facts)
                     SELECT g.exchange,?6 FROM {STANDING} AND g.exchange=?5
                     ON CONFLICT(exchange) DO UPDATE SET facts=excluded.facts"
                ),
                params![a.site, a.controller, a.epoch, now, exchange, facts]
            )? == 1,
            "device unavailable"
        );
        tx.commit()?;
        Ok(())
    }
}
