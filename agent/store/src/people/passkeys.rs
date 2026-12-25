//! A person's passkeys: a public key each, never a secret. Area `passkeys`,
//! version 1, beside `people` (people.rs). What a browser answers with is
//! checked in agent/people/src/passkey.rs.
//!
//! A recovery ends every passkey of that person: the device it was made on
//! may be the lost one. A person switched off keeps theirs, and cannot use
//! them: signing in reads the person now.
use super::*;

/// In place of a password's hash: this person has none. It parses as no
/// hash, so no password matches it.
pub const NO_PASSWORD: &str = "$argon2id$none";

/// One passkey as an answer of the browser is checked against it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Passkey {
    pub person: Person,
    pub key: Vec<u8>,
    pub count: u32,
}
/// One passkey on its person's own list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    pub id: Vec<u8>,
    pub created_at: i64,
    pub used_at: Option<i64>,
}
/// A new passkey: its id and its public key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct New<'a> {
    pub id: &'a [u8],
    pub key: &'a [u8],
    pub count: u32,
}

pub(super) fn insert(tx: &Transaction, person: i64, new: &New, now: i64) -> Result<()> {
    tx.execute(
        "INSERT INTO passkeys(id,person,key,count,created_at) VALUES(?,?,?,?,?)",
        params![new.id, person, new.key, new.count, now],
    )?;
    Ok(())
}
pub(super) fn end_of(tx: &Transaction, person: i64) -> Result<()> {
    tx.execute("DELETE FROM passkeys WHERE person=?", [person])?;
    Ok(())
}

impl Store {
    /// Whether anybody signs in with one.
    pub fn passkeys_any(&mut self) -> Result<bool> {
        let tx = self.people_tx()?;
        Ok(tx.query_row("SELECT EXISTS(SELECT 1 FROM passkeys)", [], |r| r.get(0))?)
    }
    /// The passkey with this id, and whose it is.
    pub fn passkey(&mut self, id: &[u8]) -> Result<Option<Passkey>> {
        let tx = self.people_tx()?;
        let found = tx
            .query_row(
                "SELECT p.id,p.username,p.role,p.disabled_at,k.key,k.count
                 FROM passkeys k JOIN people p ON p.id=k.person WHERE k.id=?",
                [id],
                |r| {
                    Ok(Passkey {
                        person: person_of(r, 0)?,
                        key: r.get(4)?,
                        count: r.get(5)?,
                    })
                },
            )
            .optional()?;
        Ok(found)
    }
    /// It was used, and has counted to `count`. False when another use got
    /// there first, or it is gone.
    pub fn passkey_used(&mut self, id: &[u8], count: u32, now: i64) -> Result<bool> {
        let tx = self.people_tx()?;
        let n = tx.execute(
            "UPDATE passkeys SET count=?1, used_at=?2
             WHERE id=?3 AND (?1 > count OR (?1 = 0 AND count = 0))",
            params![count, now, id],
        )?;
        tx.commit()?;
        Ok(n == 1)
    }
    /// One more for `person`. False when that passkey is known already.
    pub fn passkey_add(&mut self, person: &Person, new: &New, now: i64) -> Result<bool> {
        let tx = self.people_tx()?;
        let known: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM passkeys WHERE id=?)",
            [new.id],
            |r| r.get(0),
        )?;
        if known {
            return Ok(false);
        }
        insert(&tx, person.id, new, now)?;
        let name = &person.username;
        event(&tx, now, Some(name), "passkey-added", name)?;
        tx.commit()?;
        Ok(true)
    }
    /// Takes one of `person`'s away. Refused (false) for one that is not
    /// theirs, and for the last way in they have.
    pub fn passkey_remove(&mut self, person: &Person, id: &[u8], now: i64) -> Result<bool> {
        let tx = self.people_tx()?;
        let n = tx.execute(
            "DELETE FROM passkeys WHERE id=?1 AND person=?2 AND (
               (SELECT count(*) FROM passkeys WHERE person=?2) > 1
               OR (SELECT password FROM people WHERE id=?2) <> ?3)",
            params![id, person.id, NO_PASSWORD],
        )?;
        if n == 1 {
            let name = &person.username;
            event(&tx, now, Some(name), "passkey-removed", name)?;
            tx.commit()?;
        }
        Ok(n == 1)
    }
    /// Whether this person has a password, and their passkeys.
    pub fn ways_in(&mut self, person: i64) -> Result<(bool, Vec<Listed>)> {
        let tx = self.people_tx()?;
        let password = tx
            .query_row(
                "SELECT password <> ? FROM people WHERE id=?",
                params![NO_PASSWORD, person],
                |r| r.get(0),
            )
            .optional()?;
        let mut stmt = tx.prepare(
            "SELECT id,created_at,used_at FROM passkeys WHERE person=? ORDER BY created_at,id",
        )?;
        let keys = stmt
            .query_map([person], |r| {
                Ok(Listed {
                    id: r.get(0)?,
                    created_at: r.get(1)?,
                    used_at: r.get(2)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok((password.unwrap_or(false), keys))
    }
}
