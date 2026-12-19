//! An owner must be able to withdraw a signed exchange even when delivery
//! failed before the machine's first link. No machine row or IP is required.
use super::*;

#[derive(PartialEq, Eq)]
pub struct Record {
    pub exchange: [u8; 32],
    pub subject: [u8; 32],
    pub username: String,
    pub role: Role,
    pub device: bool,
    pub remote: bool,
    pub state: String,
    pub operations: Vec<String>,
}

impl Store {
    pub fn owner_grants(
        &mut self,
        a: &Authority,
        session: &[u8; 32],
        now: i64,
        t: Timing,
    ) -> Result<Vec<Record>> {
        let tx = self.0.transaction()?;
        ready(&tx, a.fence)?;
        owner(&tx, session, now, t)?;
        let mut stmt = tx.prepare(
            "SELECT g.exchange,g.subject,p.username,i.role,g.purpose='device',g.peer IS NOT NULL,g.state
             FROM enrollment_grants g JOIN invitations i ON i.exchange=g.exchange
             JOIN people p ON p.id=i.person
             WHERE g.site=?1 AND g.controller=?2 AND g.epoch=?3 AND g.generation=?4
               AND g.state IN ('preparing','active','cleanup')
             ORDER BY g.started,g.exchange",
        )?;
        let mut rows = stmt.query(params![
            a.site,
            a.controller,
            a.fence.epoch,
            a.fence.generation
        ])?;
        let mut scopes = tx.prepare(
            "SELECT operation FROM enrollment_device_operations WHERE exchange=? ORDER BY operation",
        )?;
        let mut result = Vec::new();
        while let Some(row) = rows.next()? {
            let exchange: [u8; 32] = row.get(0)?;
            let operations = scopes
                .query_map([exchange], |r| r.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let username: String = row.get(2)?;
            ensure!(
                valid(&username) && operations.iter().all(|op| valid(op)),
                "invalid enrollment record"
            );
            result.push(Record {
                exchange,
                subject: row.get(1)?,
                username,
                role: Role::parse(&row.get::<_, String>(3)?).context("invalid enrollment role")?,
                device: row.get(4)?,
                remote: row.get(5)?,
                state: row.get(6)?,
                operations,
            });
        }
        Ok(result)
    }

    /// Withdrawal remains possible when an operation disappears from the
    /// current catalog. A replacement enrollment cannot inherit the edit.
    pub fn withdraw_operation(
        &mut self,
        a: &Authority,
        session: &[u8; 32],
        record: &Record,
        operation: &str,
        now: i64,
        t: Timing,
    ) -> Result<()> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        ready(&tx, a.fence)?;
        let actor = owner(&tx, session, now, t)?;
        ensure!(
            valid(operation)
                && tx.execute(
                    "DELETE FROM enrollment_device_operations WHERE operation=? AND exchange IN
               (SELECT exchange FROM enrollment_grants WHERE exchange=? AND subject=?
                AND purpose='device' AND state='active' AND site=? AND controller=?
                AND epoch=? AND generation=? AND activated<=?)",
                    params![
                        operation,
                        record.exchange,
                        record.subject,
                        a.site,
                        a.controller,
                        a.fence.epoch,
                        a.fence.generation,
                        now
                    ],
                )? == 1,
            "device permission unavailable"
        );
        tx.execute(
            "INSERT INTO access_events(at,actor,kind,subject) VALUES(?,?,?,hex(?))",
            params![
                now,
                actor,
                format!("enrollment.deny.{operation}"),
                record.subject
            ],
        )?;
        tx.commit()?;
        Ok(())
    }
}
