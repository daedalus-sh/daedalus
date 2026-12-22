//! A phone's level: what its owner lets it do, as two words rather than a
//! list of operations. The controller reads each operation's mode from the
//! catalog compiled into it (controller/enrollment/grants.rs), so a level
//! means the same after an operation is added, split or removed.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    /// The phone catalog's reads.
    Look,
    /// All of the phone catalog.
    Act,
}
impl Level {
    pub fn name(self) -> &'static str {
        match self {
            Self::Look => "look",
            Self::Act => "act",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "look" => Some(Self::Look),
            "act" => Some(Self::Act),
            _ => None,
        }
    }
}

pub(super) fn level(tx: &Connection, exchange: &[u8; 32]) -> Result<Option<Level>> {
    let found: Option<String> = tx
        .query_row(
            "SELECT d.level FROM enrollment_devices d JOIN invitations i ON i.locator=d.locator
             WHERE i.exchange=?",
            [exchange],
            |r| r.get(0),
        )
        .optional()?;
    found
        .map(|s| Level::parse(&s).context("invalid device level"))
        .transpose()
}

impl Store {
    /// A store that held grants before phones had levels gains their table.
    /// No row means no level, so nothing is granted by it.
    pub fn devices_upgrade(&mut self) -> Result<()> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        if tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='enrollment_grants')",
            [],
            |r| r.get::<_, bool>(0),
        )? {
            tx.execute_batch(include_str!("../devices.sql"))?;
        }
        tx.commit()?;
        Ok(())
    }

    /// An owner's new choice for one exact grant, in force at its next use.
    pub fn set_device_level(
        &mut self,
        a: &Authority,
        session: &[u8; 32],
        exchange: &[u8; 32],
        level: Level,
        now: i64,
        t: Timing,
    ) -> Result<()> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        ready(&tx, a.fence)?;
        let actor = owner(&tx, session, now, t)?;
        // A phone paired before levels has no row, and no name of its own.
        ensure!(
            tx.execute(
                "INSERT INTO enrollment_devices(locator,level,name)
                 SELECT i.locator,?1,'Phone' FROM enrollment_grants g
                 JOIN invitations i ON i.exchange=g.exchange
                 WHERE g.exchange=?2 AND g.purpose='device' AND g.state='active' AND g.site=?3
                   AND g.controller=?4 AND g.epoch=?5 AND g.generation=?6
                 ON CONFLICT(locator) DO UPDATE SET level=excluded.level",
                params![
                    level.name(),
                    exchange,
                    a.site,
                    a.controller,
                    a.fence.epoch,
                    a.fence.generation
                ]
            )? == 1,
            "device unavailable"
        );
        tx.execute(
            "INSERT INTO access_events(at,actor,kind,subject)
             SELECT ?1,?2,?3,hex(subject) FROM enrollment_grants WHERE exchange=?4",
            params![
                now,
                actor,
                format!("enrollment.level.{}", level.name()),
                exchange
            ],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// The name its owner approved it under, and when it was last heard.
    pub fn device_seen(&self, exchange: &[u8; 32]) -> Result<Option<(String, Option<i64>)>> {
        Ok(self
            .0
            .query_row(
                "SELECT d.name,d.seen FROM enrollment_devices d JOIN invitations i ON i.locator=d.locator
                 WHERE i.exchange=?",
                [exchange],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?)
    }

    /// When the phone was last heard, to the minute. Like a session's own
    /// `last_seen`, it can revive nothing, so it needs no new witness.
    pub fn touch_device(&mut self, exchange: &[u8; 32], now: i64) -> Result<()> {
        self.0.execute(
            "UPDATE enrollment_devices SET seen=?1 WHERE (seen IS NULL OR seen<=?1-60)
             AND locator=(SELECT locator FROM invitations WHERE exchange=?2)",
            params![now, exchange],
        )?;
        Ok(())
    }
}
