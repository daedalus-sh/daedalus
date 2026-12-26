//! The two ways back in after losing every device (spec 5, "Joining and
//! leaving" 5; wave 6.4.4): an owner's recovery key, and a code the box
//! prints on its own console. Area `recovery`, version 1,
//! beside `people` (people.rs).
//!
//! A **recovery key** belongs to one owner. At most one is live per owner
//! (`recovery_keys_live`); making another ends the last (`rotated`). It is
//! spent by its use (`used`), ended by its owner (`revoked`), and by the
//! person ceasing to be an owner (`role`) or recovering by console code
//! (`replaced`). Its use, in one transaction: a new password, every open
//! session of that person ended (`recovered`), a new key and a new session.
//!
//! A **console code** is the box's: one at a time, minted by whoever can
//! open the store on the host, valid ten minutes, gone at its use. It
//! restores a named owner the same way and replaces their key.
//!
//! Every secret arrives already reduced, as with the rest of the area: the
//! key and the code as SHA-256 digests, the password as its PHC string.
use super::*;

/// What a key's or a code's use did.
#[derive(Debug, PartialEq, Eq)]
pub enum Recovered {
    /// That owner, signed in with the new password and the new key.
    Owner(Person),
    /// No live key or code of that digest (unknown, spent, replaced,
    /// revoked or expired): one answer for all of them.
    NoSecret,
    /// A live console code, but the name is not an enabled owner's. The code
    /// is not spent.
    NotOwner,
}

/// An owner's recovery as it stands: when their live key was made, and
/// until when the box's console code is good.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    pub key_made_at: Option<i64>,
    pub console_until: Option<i64>,
}

/// Ends the live key of `username`, if any: `reason` says why.
pub(super) fn end_keys_of(tx: &Transaction, username: &str, now: i64, reason: &str) -> Result<()> {
    let n = tx.execute(
        "UPDATE recovery_keys SET ended_at=?, ended_reason=?
         WHERE ended_at IS NULL AND person=(SELECT id FROM people WHERE username=?)",
        params![now, reason, username],
    )?;
    if n > 0 {
        event(tx, now, None, &format!("recovery-key-{reason}"), username)?;
    }
    Ok(())
}

/// Until when an outstanding console code is good, if one is.
fn console_until(tx: &Transaction, now: i64) -> Result<Option<i64>> {
    Ok(tx.query_row(
        "SELECT max(expires_at) FROM console_codes WHERE expires_at > ?",
        [now],
        |r| r.get(0),
    )?)
}

/// The enabled owner named so, if they are one.
fn owner_named(tx: &Transaction, username: &str) -> Result<Option<Person>> {
    Ok(tx
        .query_row(
            "SELECT id,username,role,disabled_at FROM people
             WHERE username=? AND role='owner' AND disabled_at IS NULL",
            [username],
            |r| person_of(r, 0),
        )
        .optional()?)
}

/// The rest of a recovery, in the caller's transaction: the new password,
/// every passkey and open session ended, the new key, the new session.
fn restore(
    tx: &Transaction,
    person: &Person,
    password: &str,
    key: &[u8; 32],
    session: &[u8; 32],
    now: i64,
    t: Timing,
) -> Result<()> {
    tx.execute(
        "UPDATE people SET password=? WHERE id=?",
        params![password, person.id],
    )?;
    passkeys::end_of(tx, person.id)?;
    tx.execute(
        "UPDATE sessions SET revoked_at=?, revoked_reason='recovered'
         WHERE person=? AND revoked_at IS NULL",
        params![now, person.id],
    )?;
    tx.execute(
        "INSERT INTO recovery_keys(digest,person,created_at) VALUES(?,?,?)",
        params![&key[..], person.id, now],
    )?;
    insert_session(tx, session, person.id, now, t)?;
    Ok(())
}

impl Store {
    /// A new key for an enabled owner, ending their last one. False when
    /// refused.
    pub fn recovery_key_make(
        &mut self,
        username: &str,
        digest: &[u8; 32],
        now: i64,
    ) -> Result<bool> {
        let tx = self.people_tx()?;
        let Some(person) = owner_named(&tx, username)? else {
            return Ok(false);
        };
        end_keys_of(&tx, username, now, "rotated")?;
        tx.execute(
            "INSERT INTO recovery_keys(digest,person,created_at) VALUES(?,?,?)",
            params![&digest[..], person.id, now],
        )?;
        event(&tx, now, Some(username), "recovery-key-made", username)?;
        tx.commit()?;
        Ok(true)
    }

    /// The owner's live key ends now. False when they hold none.
    pub fn recovery_key_revoke(&mut self, username: &str, now: i64) -> Result<bool> {
        let tx = self.people_tx()?;
        let n = tx.execute(
            "UPDATE recovery_keys SET ended_at=?, ended_reason='revoked'
             WHERE ended_at IS NULL AND person=(SELECT id FROM people WHERE username=?)",
            params![now, username],
        )?;
        if n == 0 {
            return Ok(false);
        }
        event(&tx, now, Some(username), "recovery-key-revoked", username)?;
        tx.commit()?;
        Ok(true)
    }

    /// The digest of the live key of the person with `id`, while they are an
    /// enabled owner.
    pub fn recovery_key_of(&mut self, id: i64) -> Result<Option<[u8; 32]>> {
        let tx = self.people_tx()?;
        Ok(tx
            .query_row(
                "SELECT k.digest FROM recovery_keys k JOIN people p ON p.id=k.person
                 WHERE p.id=? AND p.role='owner' AND p.disabled_at IS NULL AND k.ended_at IS NULL",
                [id],
                |r| r.get(0),
            )
            .optional()?)
    }

    pub fn recovery_status(&mut self, username: &str, now: i64) -> Result<Status> {
        let tx = self.people_tx()?;
        let key_made_at = tx
            .query_row(
                "SELECT k.created_at FROM recovery_keys k JOIN people p ON p.id=k.person
                 WHERE p.username=? AND k.ended_at IS NULL",
                [username],
                |r| r.get(0),
            )
            .optional()?;
        let console_until = console_until(&tx, now)?;
        Ok(Status {
            key_made_at,
            console_until,
        })
    }

    /// A recovery key's use: its owner restored, the key spent, a new one in
    /// its place. Nothing changes unless all of it does.
    #[allow(clippy::too_many_arguments)]
    pub fn recover_with_key(
        &mut self,
        key: &[u8; 32],
        password: &str,
        next_key: &[u8; 32],
        session: &[u8; 32],
        now: i64,
        t: Timing,
    ) -> Result<Recovered> {
        let tx = self.people_tx()?;
        let person = tx
            .query_row(
                "SELECT p.id,p.username,p.role,p.disabled_at FROM recovery_keys k
                 JOIN people p ON p.id=k.person
                 WHERE k.digest=? AND k.ended_at IS NULL AND p.role='owner' AND p.disabled_at IS NULL",
                [&key[..]],
                |r| person_of(r, 0),
            )
            .optional()?;
        let Some(person) = person else {
            return Ok(Recovered::NoSecret);
        };
        tx.execute(
            "UPDATE recovery_keys SET ended_at=?, ended_reason='used' WHERE digest=?",
            params![now, &key[..]],
        )?;
        restore(&tx, &person, password, next_key, session, now, t)?;
        event(
            &tx,
            now,
            Some(&person.username),
            "recovered-with-key",
            &person.username,
        )?;
        tx.commit()?;
        Ok(Recovered::Owner(person))
    }

    /// Until when an outstanding console code is good, if one is.
    pub fn console_code_until(&mut self, now: i64) -> Result<Option<i64>> {
        console_until(&self.people_tx()?, now)
    }

    /// A new console code, replacing any earlier one, and the enabled owners'
    /// names to print beside it. None while the site has no owner: the
    /// first-owner code is for that.
    pub fn console_code_mint(
        &mut self,
        digest: &[u8; 32],
        now: i64,
        ttl: i64,
    ) -> Result<Option<Vec<String>>> {
        let tx = self.people_tx()?;
        let owners: Vec<String> = tx
            .prepare(
                "SELECT username FROM people WHERE role='owner' AND disabled_at IS NULL ORDER BY username",
            )?
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        if owners.is_empty() {
            return Ok(None);
        }
        tx.execute("DELETE FROM console_codes", [])?;
        tx.execute(
            "INSERT INTO console_codes(digest,created_at,expires_at) VALUES(?,?,?)",
            params![&digest[..], now, now + ttl],
        )?;
        event(&tx, now, None, "console-code-minted", "")?;
        tx.commit()?;
        Ok(Some(owners))
    }

    /// Every outstanding console code ends now (an owner's cancel).
    pub fn console_code_cancel(&mut self, actor: &str, now: i64) -> Result<bool> {
        let tx = self.people_tx()?;
        let n = tx.execute("DELETE FROM console_codes", [])?;
        if n == 0 {
            return Ok(false);
        }
        event(&tx, now, Some(actor), "console-code-cancelled", "")?;
        tx.commit()?;
        Ok(true)
    }

    /// A console code's use for the owner named: restored, the code spent,
    /// their key replaced. A wrong name spends nothing.
    #[allow(clippy::too_many_arguments)]
    pub fn recover_with_console(
        &mut self,
        code: &[u8; 32],
        username: &str,
        password: &str,
        next_key: &[u8; 32],
        session: &[u8; 32],
        now: i64,
        t: Timing,
    ) -> Result<Recovered> {
        let tx = self.people_tx()?;
        let live: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM console_codes WHERE digest=? AND expires_at > ?)",
            params![&code[..], now],
            |r| r.get(0),
        )?;
        if !live {
            return Ok(Recovered::NoSecret);
        }
        let Some(person) = owner_named(&tx, username)? else {
            return Ok(Recovered::NotOwner);
        };
        tx.execute("DELETE FROM console_codes", [])?;
        end_keys_of(&tx, username, now, "replaced")?;
        restore(&tx, &person, password, next_key, session, now, t)?;
        event(&tx, now, Some(username), "recovered-with-console", username)?;
        tx.commit()?;
        Ok(Recovered::Owner(person))
    }
}

#[cfg(test)]
mod tests;
