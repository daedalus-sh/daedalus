//! Who belongs now, all of them at once, by the rules one link is asked with
//! (`current_enrollment`, `preserved_link`): what the home signs.
use super::*;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Belongs {
    pub key: [u8; 32],
    /// A person's phone, not a computer.
    pub device: bool,
    /// What the pages call it.
    pub name: String,
    /// The person who let it in. One from before invitations is the home's
    /// first owner's.
    pub owner: Option<i64>,
}

/// A computer belongs once its first hello made its row, and while that row
/// says approved.
const ALL: &str = "
WITH named(id,key,phone,name) AS (
  SELECT id,lower(json_extract(image,'$.public_key')),
    json_extract(image,'$.os') IN ('ios','ipados'),
    coalesce(nullif(trim(json_extract(image,'$.policy.displayName')),''),json_extract(image,'$.hostname'),id)
  FROM machines WHERE json_extract(image,'$.state')='approved')
SELECT g.subject,g.purpose='device',
  coalesce(n.name,(SELECT name FROM enrollment_devices WHERE locator=i.locator),'Phone'),
  i.person
FROM enrollment_grants g
JOIN invitations i ON i.exchange=g.exchange AND i.invalidated=0 AND i.revoked IS NULL
JOIN people p ON p.id=i.person AND p.role=i.role AND p.disabled_at IS NULL
LEFT JOIN named n ON n.key=lower(hex(g.subject))
WHERE g.state='active' AND g.site=?1 AND g.controller=?2 AND g.epoch=?3 AND g.activated<=?4
  AND (g.purpose='device' OR n.key IS NOT NULL)
UNION
SELECT unhex(l.public_key),n.phone,n.name,
  (SELECT min(id) FROM people WHERE role='owner' AND disabled_at IS NULL)
FROM enrollment_legacy_links l
JOIN named n ON n.id=l.id AND n.key=l.public_key
WHERE l.withdrawn=0
  AND NOT EXISTS(SELECT 1 FROM enrollment_grants WHERE lower(hex(subject))=l.public_key)
ORDER BY 1";

impl Store {
    /// The person who signs in with this name, as `Belongs::owner` has them.
    pub fn person_named(&mut self, username: &str) -> Result<Option<i64>> {
        let sql = "SELECT id FROM people WHERE username=?1 AND disabled_at IS NULL";
        Ok((self.0.query_row(sql, [username], |r| r.get(0))).optional()?)
    }

    pub fn belonging(&mut self, a: &Authority, now: i64) -> Result<Vec<Belongs>> {
        let tx = self.0.transaction()?;
        ready(&tx, a.epoch)?;
        machines::installed(&tx)?;
        let mut stmt = tx.prepare(ALL)?;
        let rows = stmt.query_map(params![a.site, a.controller, a.epoch, now], |r| {
            Ok(Belongs {
                key: r.get(0)?,
                device: r.get(1)?,
                name: r.get(2)?,
                owner: r.get(3)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}
