//! The explicit reconciliation of a witness and a store that disagree: a
//! change cut off half way, an older store restored, or a new disk with no
//! witness. The host's operator runs it with the controller stopped, after
//! reading what the store grants. Nothing here knows what was revoked since
//! an older store was written, so nothing is guessed: standing grants stay,
//! shown first, and everything short-lived ends.
use super::*;
use crate::people::{Person, Role};

/// Every standing right the store holds, names only.
pub struct Standing {
    /// When the last recorded change to people or access was, Unix seconds.
    pub as_of: Option<i64>,
    pub people: Vec<Person>,
    /// Registered machines and phones: name, system and state.
    pub machines: Vec<(String, String, String)>,
    /// Signed enrollments: whose, whether a phone's, since when.
    pub enrollments: Vec<(String, bool, i64)>,
}

impl Store {
    pub fn standing_rights(&self) -> Result<Standing> {
        let db = &self.0;
        let people = db
            .prepare("SELECT id,username,role,disabled_at FROM people ORDER BY username")?
            .query_map([], |r| {
                Ok(Person {
                    id: r.get(0)?,
                    username: r.get(1)?,
                    role: Role::parse(&r.get::<_, String>(2)?)
                        .ok_or(rusqlite::Error::InvalidQuery)?,
                    disabled: r.get::<_, Option<i64>>(3)?.is_some(),
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        let machines = db
            .prepare(
                "SELECT json_extract(image,'$.hostname'),json_extract(image,'$.os'),
                   json_extract(image,'$.state') FROM machines ORDER BY 1",
            )?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let enrollments = db
            .prepare(
                "SELECT p.username,g.purpose='device',g.started FROM enrollment_grants g
                 JOIN invitations i ON i.exchange=g.exchange JOIN people p ON p.id=i.person
                 WHERE g.state IN ('preparing','active') ORDER BY g.started",
            )?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(Standing {
            as_of: db.query_row("SELECT max(at) FROM access_events", [], |r| r.get(0))?,
            people,
            machines,
            enrollments,
        })
    }

    /// What a new host record must carry on: the epoch the store was bound
    /// to, and the site its signed enrollments name, if it has any.
    pub fn enrollment_origin(&self) -> Result<(String, Option<String>)> {
        Ok((
            self.0.query_row(
                "SELECT epoch FROM owners WHERE family=?",
                [enrollment::FAMILY],
                |r| r.get(0),
            )?,
            self.0
                .query_row(
                    "SELECT site FROM enrollment_grants ORDER BY started DESC LIMIT 1",
                    [],
                    |r| r.get(0),
                )
                .optional()?,
        ))
    }

    /// Bind the store to the host's record and give both sides one new
    /// stamp. Every session, unspent invitation and one-time code ends.
    /// `pending` stands from the first write to the last, so a crash at any
    /// point leaves the store refused and this able to run again.
    pub fn repair_enrollment_witness(
        &mut self,
        path: &Path,
        f: Fence,
        site: &str,
        controller: &[u8; 32],
        now: i64,
    ) -> Result<()> {
        ensure!(
            self.has_enrollment_witness()?,
            "this store never had a witness: it is older than enrollment"
        );
        self.people_upgrade()?;
        let lock = Locked::open(path, false)?;
        let stamp = lock.pending(OpenOptions::new().create(true).truncate(true))?;
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let old: String =
            tx.query_row("SELECT epoch FROM owners WHERE family=?", [f.family], |r| {
                r.get(0)
            })?;
        check(&tx, Fence { epoch: &old, ..f })?;
        tx.execute(
            "UPDATE owners SET epoch=? WHERE family=?",
            params![f.epoch, f.family],
        )?;
        tx.execute(
            "UPDATE enrollment_grants SET epoch=?,site=? WHERE epoch=? AND controller=?",
            params![f.epoch, site, old, controller],
        )?;
        tx.execute(
            "UPDATE sessions SET revoked_at=?,revoked_reason='repair' WHERE revoked_at IS NULL",
            [now],
        )?;
        tx.execute(
            "UPDATE invitations SET invalidated=1 WHERE spent IS NULL",
            [],
        )?;
        tx.execute_batch("DELETE FROM console_codes; DELETE FROM setup_codes;")?;
        tx.execute(
            "INSERT INTO access_events(at,actor,kind,subject) VALUES(?,NULL,'witness-repaired','')",
            [now],
        )?;
        ensure!(
            tx.execute(
                "INSERT INTO enrollment_witness VALUES(1,?1)
                 ON CONFLICT(id) DO UPDATE SET stamp=?1",
                [stamp]
            )? == 1,
            "witness row"
        );
        tx.commit()?;
        lock.publish()?;
        drop(lock);
        self.with_current_sessions(path, f, |_| Ok(()))
    }
}

#[cfg(test)]
mod tests;
