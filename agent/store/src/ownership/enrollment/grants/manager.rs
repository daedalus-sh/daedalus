//! An owner must be able to withdraw a signed exchange even when delivery
//! failed before the machine's first link. No machine row or IP is required.
use super::{devices::Level, *};

pub struct Facts {
    pub level: Level,
    pub name: String,
    pub seen: Option<i64>,
}
pub struct Record {
    pub exchange: [u8; 32],
    pub subject: [u8; 32],
    pub username: String,
    pub role: Role,
    pub device: bool,
    pub remote: bool,
    pub state: String,
    pub device_facts: Option<Facts>,
    pub started: i64,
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
            "SELECT g.exchange,g.subject,p.username,i.role,g.purpose='device',g.peer IS NOT NULL,g.state,
               g.started,d.level,d.name,d.seen
             FROM enrollment_grants g JOIN invitations i ON i.exchange=g.exchange
             JOIN people p ON p.id=i.person
             LEFT JOIN enrollment_devices d ON d.locator=i.locator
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
        let mut result = Vec::new();
        while let Some(row) = rows.next()? {
            let facts = match row.get::<_, Option<String>>(8)? {
                None => None,
                Some(level) => Some(Facts {
                    level: Level::parse(&level).context("invalid device level")?,
                    name: row.get(9)?,
                    seen: row.get(10)?,
                }),
            };
            let username: String = row.get(2)?;
            ensure!(valid(&username), "invalid enrollment record");
            result.push(Record {
                exchange: row.get(0)?,
                subject: row.get(1)?,
                username,
                role: Role::parse(&row.get::<_, String>(3)?).context("invalid enrollment role")?,
                device: row.get(4)?,
                remote: row.get(5)?,
                state: row.get(6)?,
                started: row.get(7)?,
                device_facts: facts,
            });
        }
        Ok(result)
    }
}
