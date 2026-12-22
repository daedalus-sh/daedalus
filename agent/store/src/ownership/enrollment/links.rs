//! A one-time exception for keys already approved at transfer. The source
//! is the compared machine registry, never a network address or token.
//! Any subsequent withdrawal or enrollment permanently ends the exception.
use super::*;

// Only the host witness (Linux) hands a store over.
#[cfg(target_os = "linux")]
pub(in crate::ownership) fn freeze(tx: &Connection) -> Result<()> {
    tx.execute_batch(
        "CREATE TABLE enrollment_legacy_links(
        id TEXT PRIMARY KEY, public_key TEXT NOT NULL UNIQUE CHECK(length(public_key)=64),
        withdrawn INTEGER NOT NULL DEFAULT 0 CHECK(withdrawn IN (0,1))
    ) STRICT;",
    )?;
    if !tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='machines' AND type='table')",
        [],
        |r| r.get::<_, bool>(0),
    )? {
        return Ok(());
    }
    machines::installed(tx)?;
    ensure!(tx.query_row("SELECT EXISTS(SELECT 1 FROM owners WHERE family='machines' AND executor='rust' AND paused=0)",[],|r|r.get::<_,bool>(0))?,"machine owner not ready");
    tx.execute_batch(include_str!("links.sql"))?;
    Ok(())
}

impl Store {
    /// A fresh, non-creating connection on each authorization. Never keep an
    /// open handle to an old database after a restore.
    pub fn enrollment_reader(path: &Path) -> Result<Self> {
        let db = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )?;
        db.busy_timeout(Duration::from_millis(100))?;
        db.pragma_update(None, "trusted_schema", false)?;
        ensure!(
            db.pragma_query_value(None, "application_id", |r| r.get::<_, i64>(0))? == APP_ID
                && db.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))? == 1,
            "incompatible enrollment store"
        );
        Ok(Self(db))
    }

    pub fn preserved_link(&self, f: Fence, id: &str, key: &[u8; 32]) -> Result<bool> {
        let tx = self.0.unchecked_transaction()?;
        invitations::ready(&tx, f)?;
        let kept = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM enrollment_legacy_links l
             WHERE l.id=?1 AND l.public_key=lower(hex(?2)) AND l.withdrawn=0
             AND NOT EXISTS(SELECT 1 FROM enrollment_grants WHERE subject=?2))",
            params![id, key],
            |r| r.get::<_, bool>(0),
        )?;
        if !kept {
            return Ok(false);
        }
        machines::installed(&tx)?;
        Ok(tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM machines m JOIN owners o ON o.family='machines'
              WHERE o.executor='rust' AND o.paused=0 AND m.id=?1
              AND lower(json_extract(m.image,'$.public_key'))=lower(hex(?2))
              AND json_extract(m.image,'$.state')='approved')",
            params![id, key],
            |r| r.get(0),
        )?)
    }
}
