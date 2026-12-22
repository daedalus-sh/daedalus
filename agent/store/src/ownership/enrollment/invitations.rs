//! Issuer consent and one-use challenge reservations for the Rust writer.
//! Times are Unix seconds like sessions, not the imported PostgreSQL rows.
//! A proven invitation is not a grant. Provisioning must separately reconcile
//! current policy, revocation and the device's external effects.
use super::grants::devices::Level;
use super::*;
use crate::people::Timing;

pub struct Consent<'a> {
    /// A phone's level and name, as its owner approved them.
    pub device: Option<(Level, &'a str)>,
    pub key: &'a [u8; 32],
    pub session: &'a [u8; 32],
    pub person: i64,
    pub role: &'a str,
    pub expires: i64,
}
pub struct Reservation<'a> {
    pub locator: &'a [u8; 32],
    pub binding: &'a [u8; 32],
    pub exchange: &'a [u8; 32],
}

pub(in crate::ownership) fn ready(tx: &Connection, f: Fence) -> Result<()> {
    active(tx, f)?;
    // People 2 only adds the optional Pocket ID links beside the people.
    for (area, newest) in [("people", 2), ("invitations", 1), ("enrollment_grants", 1)] {
        ensure!(
            matches!(
                tx.query_row(
                    "SELECT max(version) FROM migrations WHERE area=?",
                    [area],
                    |r| r.get::<_, Option<i64>>(0)
                )?,
                Some(v) if (1..=newest).contains(&v)
            ),
            "incompatible invitation store"
        );
    }
    Ok(())
}

/// The invitation and grant tables, in the caller's transaction.
pub(in crate::ownership) fn install(tx: &Connection, f: Fence) -> Result<()> {
    active(tx, f)?;
    if !tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM migrations WHERE area='invitations')",
        [],
        |r| r.get::<_, bool>(0),
    )? {
        tx.execute_batch(
            "CREATE TABLE invitations(
          locator BLOB PRIMARY KEY CHECK(length(locator)=32),
          binding BLOB NOT NULL CHECK(length(binding)=32),
          issuer_session BLOB NOT NULL CHECK(length(issuer_session)=32),
          person INTEGER NOT NULL REFERENCES people(id),
          role TEXT NOT NULL, issued INTEGER NOT NULL, expires INTEGER NOT NULL,
          exchange BLOB UNIQUE CHECK(length(exchange)=32),
          spent INTEGER, revoked INTEGER, invalidated INTEGER NOT NULL DEFAULT 0
        ) STRICT;
        CREATE TRIGGER invalidate_invitations AFTER UPDATE OF role,disabled_at ON people
        WHEN old.role IS NOT new.role OR old.disabled_at IS NOT new.disabled_at
        BEGIN
          UPDATE invitations SET invalidated=1 WHERE spent IS NULL AND
            (person=new.id OR issuer_session IN (SELECT digest FROM sessions WHERE person=new.id));
        END;
        INSERT INTO migrations(area,version) VALUES('invitations',1);",
        )?;
    }
    if !tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM migrations WHERE area='enrollment_grants')",
        [],
        |r| r.get::<_, bool>(0),
    )? {
        tx.execute_batch(include_str!("grants.sql"))?;
    }
    tx.execute_batch(include_str!("device_tokens.sql"))?;
    tx.execute_batch(include_str!("devices.sql"))?;
    ready(tx, f)
}

impl Store {
    /// Explicit opt-in after the legacy comparison and ownership switch.
    pub fn enable_invitations(&mut self, f: Fence) -> Result<()> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        install(&tx, f)?;
        tx.commit()?;
        Ok(())
    }

    pub fn issue_invitation(
        &mut self,
        f: Fence,
        locator: &[u8; 32],
        binding: &[u8; 32],
        c: Consent<'_>,
        now: i64,
        t: Timing,
    ) -> Result<()> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        ready(&tx, f)?;
        ensure!(
            now >= 0 && c.expires > now && c.expires - now <= 600,
            "invalid invitation lifetime"
        );
        let changed = tx.execute(
            "INSERT INTO invitations(locator,binding,issuer_session,person,role,issued,expires)
            SELECT ?1,?2,s.digest,p.id,p.role,?3,?4 FROM sessions s JOIN people a ON a.id=s.person
            JOIN people p ON p.id=?5 AND p.role=?6 AND p.disabled_at IS NULL
            WHERE s.digest=?7 AND a.role='owner' AND a.disabled_at IS NULL AND s.revoked_at IS NULL
            AND s.last_seen<=?3 AND s.last_seen>=?3-?8 AND s.expires_at>?3",
            params![locator, binding, now, c.expires, c.person, c.role, c.session, t.idle],
        )?;
        ensure!(changed == 1, "invitation refused");
        ensure!(tx.execute("INSERT INTO invitation_keys(locator,subject) SELECT ?1,?2 WHERE NOT EXISTS (SELECT 1 FROM enrollment_grants WHERE subject=?2 AND state!='ended')", params![locator,c.key])?==1,"key already enrolled");
        if let Some((level, name)) = c.device {
            tx.execute(
                "INSERT INTO enrollment_devices(locator,level,name) VALUES(?,?,?)",
                params![locator, level.name(), name],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// One challenge per invitation. Never replace the exchange on retry.
    pub fn reserve_invitation(
        &mut self,
        f: Fence,
        r: Reservation<'_>,
        now: i64,
        t: Timing,
    ) -> Result<()> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        ready(&tx, f)?;
        ensure!(
            current(&tx, &r, now, t)?
                && tx.execute(
                    "UPDATE invitations SET exchange=? WHERE locator=? AND exchange IS NULL",
                    params![r.exchange, r.locator]
                )? == 1,
            "challenge refused"
        );
        tx.commit()?;
        Ok(())
    }

    /// Commit the spend even if consent has expired or proof later fails.
    pub fn spend_invitation(
        &mut self,
        f: Fence,
        r: Reservation<'_>,
        now: i64,
        t: Timing,
    ) -> Result<()> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        ready(&tx, f)?;
        let approved = current(&tx, &r, now, t)?;
        let spent=tx.execute("UPDATE invitations SET spent=? WHERE locator=? AND binding=? AND exchange=? AND spent IS NULL",params![now,r.locator,r.binding,r.exchange])?;
        tx.commit()?;
        ensure!(approved && spent == 1, "invitation refused");
        Ok(())
    }
    pub fn cancel_invitation(
        &mut self,
        f: Fence,
        locator: &[u8; 32],
        session: &[u8; 32],
        now: i64,
        t: Timing,
    ) -> Result<()> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        ready(&tx, f)?;
        ensure!(tx.execute("UPDATE invitations SET revoked=?1 WHERE locator=?2 AND revoked IS NULL AND spent IS NULL AND EXISTS(
        SELECT 1 FROM sessions s JOIN people p ON p.id=s.person WHERE s.digest=?3 AND p.role='owner'
        AND p.disabled_at IS NULL AND s.revoked_at IS NULL AND s.expires_at>?1 AND s.last_seen BETWEEN ?1-?4 AND ?1)",
        params![now,locator,session,t.idle])?==1,"invitation cancellation refused");
        tx.commit()?;
        Ok(())
    }
}
fn current(tx: &Connection, r: &Reservation, now: i64, t: Timing) -> Result<bool> {
    Ok(tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM invitations i
        JOIN sessions s ON s.digest=i.issuer_session JOIN people a ON a.id=s.person
        JOIN people p ON p.id=i.person AND p.role=i.role
        WHERE i.locator=?1 AND i.binding=?2 AND i.issued<=?3 AND i.expires>?3
        AND i.invalidated=0 AND i.spent IS NULL AND i.revoked IS NULL AND p.disabled_at IS NULL
        AND a.role='owner' AND a.disabled_at IS NULL AND s.revoked_at IS NULL
        AND s.expires_at>?3 AND s.last_seen BETWEEN ?3-?4 AND ?3)",
        params![r.locator, r.binding, now, t.idle],
        |r| r.get(0),
    )?)
}
