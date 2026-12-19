//! A paired device may surrender only the precise grant it used to connect.
use super::*;

impl Store {
    pub fn leave_device(
        &mut self,
        a: &Authority,
        key: &[u8; 32],
        exchange: &[u8; 32],
        now: i64,
    ) -> Result<()> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        ready(&tx, a.fence)?;
        let actor: String = tx.query_row(
            "SELECT p.username FROM enrollment_grants g
             JOIN invitations i ON i.exchange=g.exchange AND i.invalidated=0 AND i.revoked IS NULL
             JOIN people p ON p.id=i.person AND p.role=i.role AND p.disabled_at IS NULL
             WHERE g.subject=?1 AND g.exchange=?2 AND g.purpose='device'
               AND g.state='active' AND g.activated<=?3 AND g.site=?4
               AND g.controller=?5 AND g.epoch=?6 AND g.generation=?7",
            params![
                key,
                exchange,
                now,
                a.site,
                a.controller,
                a.fence.epoch,
                a.fence.generation
            ],
            |r| r.get(0),
        )?;
        ensure!(tx.execute(
            "UPDATE enrollment_grants SET state=CASE WHEN peer IS NULL THEN 'ended' ELSE 'cleanup' END
             WHERE exchange=?1 AND subject=?2 AND purpose='device' AND state='active'",
            params![exchange,key])? == 1, "device enrollment changed");
        tx.execute(
            "INSERT INTO access_events(at,actor,kind,subject) VALUES(?,?,'enrollment.device_left',hex(?))",
            params![now,actor,key],
        )?;
        tx.commit()?;
        Ok(())
    }
}
