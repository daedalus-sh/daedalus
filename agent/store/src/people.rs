//! People, their browser sessions, the first-owner setup code, the recovery
//! key and the console code (people/recovery.rs, wave 6.4.4) and the record
//! of every grant and revocation (spec 5, D6). Area `people`, version 2
//! (version 1 plus the optional Pocket ID links), and beside it areas
//! `recovery` and `passkeys`, version 1 each: their own, so the people schema
//! and the invitations that check it are untouched by them.
//!
//! The schema exists only once browser sign-in is switched on: opening the
//! store never creates it (`people_enable` does, explicitly). Every secret
//! arrives here already reduced: a password as its argon2id PHC string, a
//! session token and a setup code as SHA-256 digests. Nothing here reads a
//! clock; each call takes `now` in unix seconds.
//!
//! Authority is read at use. A session row names a person, never a role, so
//! a role reduced or a person disabled reaches every open session at its
//! next check. No call takes a peer uid, an address or another sign-in's
//! identity: holding the host's store file (the setup code) or a password is
//! the only way to a person.
//!
//! **Pocket ID links** (version 2). A person may be linked to one Pocket ID
//! account, by that account's id (its OIDC subject), never by a name or an
//! email: the one thing the Profile page needs to know whose IdP account to
//! edit. The link is optional and its own table, so a person with none, and
//! a site with no Pocket ID at all, is unchanged; and it is set and removed
//! only as an explicit act, recorded beside every grant.
use super::*;
use rusqlite::{params, OptionalExtension, Transaction};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Role {
    Guest,
    Member,
    Owner,
}
impl Role {
    pub fn name(self) -> &'static str {
        match self {
            Self::Owner => "owner",
            Self::Member => "member",
            Self::Guest => "guest",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "owner" => Self::Owner,
            "member" => Self::Member,
            "guest" => Self::Guest,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Person {
    pub id: i64,
    pub username: String,
    pub role: Role,
    pub disabled: bool,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Credential {
    pub person: Person,
    pub password: String,
}
/// One live session as its check found it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    pub person: Person,
    pub created_at: i64,
    pub last_seen: i64,
    pub expires_at: i64,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timing {
    /// Absolute life from sign-in.
    pub max: i64,
    /// Longest gap between two uses.
    pub idle: i64,
    /// `last_seen` is written at most this often.
    pub touch: i64,
}
/// One line of the record: who did what to whom, when.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    pub at: i64,
    pub actor: Option<String>,
    pub kind: String,
    pub subject: String,
}
#[derive(Debug, PartialEq, Eq)]
pub enum Setup {
    Created(Person),
    /// No such code, or it expired: one answer for both.
    NoCode,
    OwnerExists,
    UsernameTaken,
}
#[derive(Debug, PartialEq, Eq)]
pub enum Change {
    Done,
    NotFound,
    /// Refused: it would leave the site with no owner.
    LastOwner,
    UsernameTaken,
}

/// A person's link to one Pocket ID account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    /// The account's id: Pocket ID's user id, the OIDC `sub`.
    pub subject: String,
    pub linked_at: i64,
    /// Who made it: the owner, or the person themself.
    pub linked_by: String,
}
#[derive(Debug, PartialEq, Eq)]
pub enum Linking {
    Done,
    NotFound,
    /// Another person is linked to that account already.
    SubjectTaken,
}

const SCHEMA: i64 = 2;
const RECOVERY: i64 = 1;
const PASSKEYS: i64 = 1;
fn version(db: &Connection, area: &str) -> Result<Option<i64>> {
    Ok(db.query_row(
        "SELECT max(version) FROM migrations WHERE area=?",
        [area],
        |r| r.get(0),
    )?)
}
fn schema(db: &Connection) -> Result<Option<i64>> {
    version(db, "people")
}
/// The recovery and passkey tables on a store that has people: created when
/// absent, another version refused.
fn beside_ensure(tx: &Transaction) -> Result<()> {
    match version(tx, "recovery")? {
        None => tx.execute_batch(include_str!("people-recovery.sql"))?,
        Some(RECOVERY) => (),
        _ => anyhow::bail!("incompatible recovery schema"),
    }
    match version(tx, "passkeys")? {
        None => tx.execute_batch(include_str!("people-passkeys.sql"))?,
        Some(PASSKEYS) => (),
        _ => anyhow::bail!("incompatible passkeys schema"),
    }
    Ok(())
}
fn person_of(r: &rusqlite::Row, at: usize) -> rusqlite::Result<Person> {
    let role: String = r.get(at + 2)?;
    Ok(Person {
        id: r.get(at)?,
        username: r.get(at + 1)?,
        role: Role::parse(&role).ok_or(rusqlite::Error::InvalidQuery)?,
        disabled: r.get::<_, Option<i64>>(at + 3)?.is_some(),
    })
}
fn event(tx: &Transaction, now: i64, actor: Option<&str>, kind: &str, subject: &str) -> Result<()> {
    tx.execute(
        "INSERT INTO access_events(at,actor,kind,subject) VALUES(?,?,?,?)",
        params![now, actor, kind, subject],
    )?;
    Ok(())
}
fn owners(tx: &Transaction) -> Result<i64> {
    Ok(tx.query_row(
        "SELECT count(*) FROM people WHERE role='owner' AND disabled_at IS NULL",
        [],
        |r| r.get(0),
    )?)
}
fn code_live(tx: &Transaction, code: &[u8; 32], now: i64) -> Result<bool> {
    Ok(tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM setup_codes WHERE digest=? AND purpose='first-owner' AND expires_at > ?)",
        params![&code[..], now],
        |r| r.get(0),
    )?)
}
fn insert_session(
    tx: &Transaction,
    digest: &[u8; 32],
    person: i64,
    now: i64,
    t: Timing,
) -> Result<()> {
    // Rows past their end are kept a day for the record, then go.
    tx.execute(
        "DELETE FROM sessions WHERE expires_at < ?",
        params![now - 86_400],
    )?;
    tx.execute(
        "INSERT INTO sessions(digest,person,created_at,last_seen,expires_at) VALUES(?,?,?,?,?)",
        params![&digest[..], person, now, now, now + t.max],
    )?;
    Ok(())
}

/// `people_enable` in the caller's transaction.
pub(crate) fn install(tx: &Transaction) -> Result<()> {
    match schema(tx)? {
        None => {
            tx.execute_batch(include_str!("people.sql"))?;
            tx.execute_batch(include_str!("people-2.sql"))?;
            beside_ensure(tx)
        }
        // Version 1 gains the Pocket ID links; nothing in it changes.
        Some(1) => {
            tx.execute_batch(include_str!("people-2.sql"))?;
            beside_ensure(tx)
        }
        Some(SCHEMA) => beside_ensure(tx),
        _ => anyhow::bail!("incompatible people schema"),
    }
}

impl Store {
    /// The Pocket ID links and the recovery tables (empty) on a store that
    /// already has people, and nothing on one that has none: a guarded open
    /// upgrades before it asks for the owner, without creating either area.
    pub fn people_upgrade(&mut self) -> Result<()> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        match schema(&tx)? {
            // Version 1 gains the Pocket ID links; nothing in it changes.
            Some(1) => {
                tx.execute_batch(include_str!("people-2.sql"))?;
                beside_ensure(&tx)?;
            }
            Some(SCHEMA) => beside_ensure(&tx)?,
            _ => (),
        }
        tx.commit()?;
        Ok(())
    }
    /// Create the area's tables if absent; refuse another version. Only the
    /// switch that turns browser sign-in on calls this.
    pub fn people_enable(&mut self) -> Result<()> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        install(&tx)?;
        tx.commit()?;
        Ok(())
    }
    fn people_tx(&mut self) -> Result<Transaction<'_>> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        ensure!(schema(&tx)? == Some(SCHEMA), "people schema absent");
        ensure!(
            version(&tx, "recovery")? == Some(RECOVERY),
            "recovery schema absent"
        );
        ensure!(
            version(&tx, "passkeys")? == Some(PASSKEYS),
            "passkeys schema absent"
        );
        Ok(tx)
    }

    pub fn people_owner_exists(&mut self) -> Result<bool> {
        let tx = self.people_tx()?;
        Ok(owners(&tx)? > 0)
    }

    /// A new first-owner code, replacing any earlier one. Refused once the
    /// site has an owner: there is nothing left for it to authorise.
    pub fn setup_code_mint(&mut self, digest: &[u8; 32], now: i64, ttl: i64) -> Result<bool> {
        let tx = self.people_tx()?;
        if owners(&tx)? > 0 {
            return Ok(false);
        }
        tx.execute("DELETE FROM setup_codes", [])?;
        tx.execute(
            "INSERT INTO setup_codes(digest,purpose,created_at,expires_at) VALUES(?,'first-owner',?,?)",
            params![&digest[..], now, now + ttl],
        )?;
        event(&tx, now, None, "setup-code-minted", "")?;
        tx.commit()?;
        Ok(true)
    }

    /// Whether this code would make the first owner at `now`.
    pub fn setup_code_live(&mut self, code: &[u8; 32], now: i64) -> Result<bool> {
        code_live(&self.people_tx()?, code, now)
    }

    /// The first owner, in one transaction with the code's consumption and
    /// their first session. A wrong code spends nothing.
    pub fn setup_first_owner(
        &mut self,
        code: &[u8; 32],
        username: &str,
        password: &str,
        session: &[u8; 32],
        now: i64,
        t: Timing,
    ) -> Result<Setup> {
        self.setup_owner(code, username, password, None, session, now, t)
    }
    /// The same with a passkey, and no password.
    pub fn setup_first_owner_with_passkey(
        &mut self,
        code: &[u8; 32],
        username: &str,
        passkey: &passkeys::New,
        session: &[u8; 32],
        now: i64,
        t: Timing,
    ) -> Result<Setup> {
        let none = passkeys::NO_PASSWORD;
        self.setup_owner(code, username, none, Some(passkey), session, now, t)
    }
    #[allow(clippy::too_many_arguments)]
    fn setup_owner(
        &mut self,
        code: &[u8; 32],
        username: &str,
        password: &str,
        passkey: Option<&passkeys::New>,
        session: &[u8; 32],
        now: i64,
        t: Timing,
    ) -> Result<Setup> {
        let tx = self.people_tx()?;
        if owners(&tx)? > 0 {
            return Ok(Setup::OwnerExists);
        }
        if !code_live(&tx, code, now)? {
            return Ok(Setup::NoCode);
        }
        let taken: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM people WHERE username=?)",
            [username],
            |r| r.get(0),
        )?;
        if taken {
            return Ok(Setup::UsernameTaken);
        }
        tx.execute("DELETE FROM setup_codes", [])?;
        tx.execute(
            "INSERT INTO people(username,role,password,created_at) VALUES(?,'owner',?,?)",
            params![username, password, now],
        )?;
        let id = tx.last_insert_rowid();
        if let Some(passkey) = passkey {
            passkeys::insert(&tx, id, passkey, now)?;
        }
        insert_session(&tx, session, id, now, t)?;
        event(&tx, now, Some(username), "first-owner", username)?;
        tx.commit()?;
        Ok(Setup::Created(Person {
            id,
            username: username.into(),
            role: Role::Owner,
            disabled: false,
        }))
    }

    pub fn person_credential(&mut self, username: &str) -> Result<Option<Credential>> {
        let tx = self.people_tx()?;
        let row = tx
            .query_row(
                "SELECT id,username,role,disabled_at,password FROM people WHERE username=?",
                [username],
                |r| {
                    Ok(Credential {
                        person: person_of(r, 0)?,
                        password: r.get(4)?,
                    })
                },
            )
            .optional()?;
        Ok(row)
    }

    /// A session for a person whose password was just verified. Refused for
    /// a person disabled meanwhile.
    pub fn session_open(
        &mut self,
        person: i64,
        digest: &[u8; 32],
        now: i64,
        t: Timing,
    ) -> Result<bool> {
        let tx = self.people_tx()?;
        let name: Option<String> = tx
            .query_row(
                "SELECT username FROM people WHERE id=? AND disabled_at IS NULL",
                [person],
                |r| r.get(0),
            )
            .optional()?;
        let Some(name) = name else {
            return Ok(false);
        };
        insert_session(&tx, digest, person, now, t)?;
        event(&tx, now, Some(&name), "sign-in", &name)?;
        tx.commit()?;
        Ok(true)
    }

    /// The session's person as they stand now, or None: unknown, signed
    /// out, revoked, past its end, idle too long, or its person disabled.
    /// An idle session found here is marked so; a used one is touched.
    pub fn session_check(
        &mut self,
        digest: &[u8; 32],
        now: i64,
        t: Timing,
    ) -> Result<Option<Session>> {
        let tx = self.people_tx()?;
        let row = tx
            .query_row(
                "SELECT p.id,p.username,p.role,p.disabled_at,s.created_at,s.last_seen,s.expires_at,s.revoked_at
                 FROM sessions s JOIN people p ON p.id=s.person WHERE s.digest=?",
                [&digest[..]],
                |r| {
                    Ok((
                        Session {
                            person: person_of(r, 0)?,
                            created_at: r.get(4)?,
                            last_seen: r.get(5)?,
                            expires_at: r.get(6)?,
                        },
                        r.get::<_, Option<i64>>(7)?.is_some(),
                    ))
                },
            )
            .optional()?;
        let Some((mut session, revoked)) = row else {
            return Ok(None);
        };
        if revoked || session.person.disabled || now >= session.expires_at {
            return Ok(None);
        }
        if now - session.last_seen > t.idle {
            tx.execute(
                "UPDATE sessions SET revoked_at=?, revoked_reason='idle' WHERE digest=?",
                params![now, &digest[..]],
            )?;
            tx.commit()?;
            return Ok(None);
        }
        if now - session.last_seen >= t.touch {
            tx.execute(
                "UPDATE sessions SET last_seen=? WHERE digest=?",
                params![now, &digest[..]],
            )?;
            session.last_seen = now;
            tx.commit()?;
        }
        Ok(Some(session))
    }

    /// Sign-out: the one session ends now. Unknown digests change nothing.
    pub fn session_revoke(&mut self, digest: &[u8; 32], now: i64, reason: &str) -> Result<bool> {
        let tx = self.people_tx()?;
        let name: Option<String> = tx
            .query_row(
                "SELECT p.username FROM sessions s JOIN people p ON p.id=s.person
                 WHERE s.digest=? AND s.revoked_at IS NULL",
                [&digest[..]],
                |r| r.get(0),
            )
            .optional()?;
        let Some(name) = name else {
            return Ok(false);
        };
        tx.execute(
            "UPDATE sessions SET revoked_at=?, revoked_reason=? WHERE digest=?",
            params![now, reason, &digest[..]],
        )?;
        event(&tx, now, Some(&name), reason, &name)?;
        tx.commit()?;
        Ok(true)
    }

    /// The sessions used after `since` whose signed notes (core/src/note.rs)
    /// are no longer all good: None for one that is over, the time for one
    /// whose person got another role then. Chosen by when they were last used,
    /// not by when they ended: a note is as old as that use, and the end may
    /// have been written while this clock was wrong.
    pub fn sessions_cut(&mut self, since: i64) -> Result<Vec<([u8; 32], Option<i64>)>> {
        let tx = self.people_tx()?;
        let mut stmt = tx.prepare(
            "SELECT digest, CASE WHEN over THEN NULL ELSE role_at END FROM (
               SELECT s.digest, s.revoked_at IS NOT NULL OR p.disabled_at IS NOT NULL AS over,
                 (SELECT max(e.at) FROM access_events e WHERE e.subject=p.username
                   AND e.kind LIKE 'role-%' AND e.at >= max(s.created_at, ?1)) AS role_at
               FROM sessions s JOIN people p ON p.id=s.person WHERE s.last_seen >= ?1)
             WHERE over OR role_at IS NOT NULL",
        )?;
        let rows = stmt
            .query_map([since], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(rows)
    }

    /// Everyone, with how many sessions each holds live at `now`.
    pub fn people_list(&mut self, now: i64, t: Timing) -> Result<Vec<(Person, i64)>> {
        let tx = self.people_tx()?;
        let mut stmt = tx.prepare(
            "SELECT p.id,p.username,p.role,p.disabled_at,
               (SELECT count(*) FROM sessions s WHERE s.person=p.id AND s.revoked_at IS NULL
                 AND s.expires_at > ?1 AND s.last_seen >= ?1 - ?2)
             FROM people p ORDER BY p.username",
        )?;
        let rows = stmt
            .query_map(params![now, t.idle], |r| Ok((person_of(r, 0)?, r.get(4)?)))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(rows)
    }

    pub fn person_add(
        &mut self,
        actor: &str,
        username: &str,
        role: Role,
        password: &str,
        now: i64,
    ) -> Result<Change> {
        let tx = self.people_tx()?;
        let taken: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM people WHERE username=?)",
            [username],
            |r| r.get(0),
        )?;
        if taken {
            return Ok(Change::UsernameTaken);
        }
        tx.execute(
            "INSERT INTO people(username,role,password,created_at) VALUES(?,?,?,?)",
            params![username, role.name(), password, now],
        )?;
        event(
            &tx,
            now,
            Some(actor),
            &format!("added-{}", role.name()),
            username,
        )?;
        tx.commit()?;
        Ok(Change::Done)
    }

    /// A new role, effective at every open session's next check. The last
    /// enabled owner keeps theirs.
    pub fn person_set_role(
        &mut self,
        actor: &str,
        username: &str,
        role: Role,
        now: i64,
    ) -> Result<Change> {
        let tx = self.people_tx()?;
        let current: Option<(String, bool)> = tx
            .query_row(
                "SELECT role, disabled_at IS NULL FROM people WHERE username=?",
                [username],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((current, enabled)) = current else {
            return Ok(Change::NotFound);
        };
        if current == "owner" && enabled && role != Role::Owner && owners(&tx)? <= 1 {
            return Ok(Change::LastOwner);
        }
        tx.execute(
            "UPDATE people SET role=? WHERE username=?",
            params![role.name(), username],
        )?;
        // A recovery key restores an owner: one who is no longer one keeps none.
        if role != Role::Owner {
            recovery::end_keys_of(&tx, username, now, "role")?;
        }
        event(
            &tx,
            now,
            Some(actor),
            &format!("role-{}", role.name()),
            username,
        )?;
        tx.commit()?;
        Ok(Change::Done)
    }

    /// Switches a person off or back on. Off: every open session and their
    /// recovery key end with it, and the enrollments they hold (the
    /// triggers on `disabled_at`). On gives back none of those. The last
    /// enabled owner stays.
    pub fn person_set_disabled(
        &mut self,
        actor: &str,
        username: &str,
        disabled: bool,
        now: i64,
    ) -> Result<Change> {
        let tx = self.people_tx()?;
        let current: Option<(i64, String, bool)> = tx
            .query_row(
                "SELECT id, role, disabled_at IS NOT NULL FROM people WHERE username=?",
                [username],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let Some((id, role, was)) = current else {
            return Ok(Change::NotFound);
        };
        if was == disabled {
            return Ok(Change::Done);
        }
        if disabled && role == "owner" && owners(&tx)? <= 1 {
            return Ok(Change::LastOwner);
        }
        tx.execute(
            "UPDATE people SET disabled_at=? WHERE id=?",
            params![disabled.then_some(now), id],
        )?;
        if disabled {
            tx.execute(
                "UPDATE sessions SET revoked_at=?, revoked_reason='disabled'
                 WHERE person=? AND revoked_at IS NULL",
                params![now, id],
            )?;
            recovery::end_keys_of(&tx, username, now, "revoked")?;
        }
        let kind = if disabled { "disabled" } else { "enabled" };
        event(&tx, now, Some(actor), kind, username)?;
        tx.commit()?;
        Ok(Change::Done)
    }

    /// A person's own new password. Every session of theirs but `keep`, the
    /// one that asked, ends. False for a person disabled meanwhile.
    pub fn person_set_password(
        &mut self,
        username: &str,
        password: &str,
        keep: &[u8; 32],
        now: i64,
    ) -> Result<bool> {
        let tx = self.people_tx()?;
        if tx.execute(
            "UPDATE people SET password=? WHERE username=? AND disabled_at IS NULL",
            params![password, username],
        )? == 0
        {
            return Ok(false);
        }
        tx.execute(
            "UPDATE sessions SET revoked_at=?, revoked_reason='password'
             WHERE person=(SELECT id FROM people WHERE username=?)
               AND revoked_at IS NULL AND digest IS NOT ?",
            params![now, username, &keep[..]],
        )?;
        event(&tx, now, Some(username), "password-changed", username)?;
        tx.commit()?;
        Ok(true)
    }

    /// Every open session of one person ends now.
    pub fn person_revoke_sessions(
        &mut self,
        actor: &str,
        username: &str,
        now: i64,
    ) -> Result<Option<usize>> {
        let tx = self.people_tx()?;
        let id: Option<i64> = tx
            .query_row("SELECT id FROM people WHERE username=?", [username], |r| {
                r.get(0)
            })
            .optional()?;
        let Some(id) = id else {
            return Ok(None);
        };
        let n = tx.execute(
            "UPDATE sessions SET revoked_at=?, revoked_reason='revoked' WHERE person=? AND revoked_at IS NULL",
            params![now, id],
        )?;
        event(&tx, now, Some(actor), "revoked-sessions", username)?;
        tx.commit()?;
        Ok(Some(n))
    }

    /// One person's Pocket ID link, by their id.
    pub fn pocket_id_link(&mut self, person: i64) -> Result<Option<Link>> {
        let tx = self.people_tx()?;
        let row = tx
            .query_row(
                "SELECT subject,linked_at,linked_by FROM pocket_id_links WHERE person=?",
                [person],
                |r| {
                    Ok(Link {
                        subject: r.get(0)?,
                        linked_at: r.get(1)?,
                        linked_by: r.get(2)?,
                    })
                },
            )
            .optional()?;
        Ok(row)
    }

    /// Every link, by username.
    pub fn pocket_id_links(&mut self) -> Result<Vec<(String, Link)>> {
        let tx = self.people_tx()?;
        let mut stmt = tx.prepare(
            "SELECT p.username,l.subject,l.linked_at,l.linked_by
             FROM pocket_id_links l JOIN people p ON p.id=l.person ORDER BY p.username",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get(0)?,
                    Link {
                        subject: r.get(1)?,
                        linked_at: r.get(2)?,
                        linked_by: r.get(3)?,
                    },
                ))
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(rows)
    }

    /// Links `username` to the account `subject`, replacing a link they had.
    /// Refused when another person holds that account: one account, one
    /// person, or a member could edit the owner's.
    pub fn pocket_id_set(
        &mut self,
        actor: &str,
        username: &str,
        subject: &str,
        now: i64,
    ) -> Result<Linking> {
        let tx = self.people_tx()?;
        let id: Option<i64> = tx
            .query_row("SELECT id FROM people WHERE username=?", [username], |r| {
                r.get(0)
            })
            .optional()?;
        let Some(id) = id else {
            return Ok(Linking::NotFound);
        };
        let holder: Option<i64> = tx
            .query_row(
                "SELECT person FROM pocket_id_links WHERE subject=?",
                [subject],
                |r| r.get(0),
            )
            .optional()?;
        if holder.is_some_and(|h| h != id) {
            return Ok(Linking::SubjectTaken);
        }
        tx.execute(
            "INSERT INTO pocket_id_links(person,subject,linked_at,linked_by) VALUES(?,?,?,?)
             ON CONFLICT(person) DO UPDATE SET subject=excluded.subject,
               linked_at=excluded.linked_at, linked_by=excluded.linked_by",
            params![id, subject, now, actor],
        )?;
        event(&tx, now, Some(actor), "pocket-id-linked", username)?;
        tx.commit()?;
        Ok(Linking::Done)
    }

    /// Removes `username`'s link. Done when they had none, too.
    pub fn pocket_id_unset(&mut self, actor: &str, username: &str, now: i64) -> Result<Linking> {
        let tx = self.people_tx()?;
        let id: Option<i64> = tx
            .query_row("SELECT id FROM people WHERE username=?", [username], |r| {
                r.get(0)
            })
            .optional()?;
        let Some(id) = id else {
            return Ok(Linking::NotFound);
        };
        if tx.execute("DELETE FROM pocket_id_links WHERE person=?", [id])? > 0 {
            event(&tx, now, Some(actor), "pocket-id-unlinked", username)?;
        }
        tx.commit()?;
        Ok(Linking::Done)
    }

    /// The record, newest first.
    pub fn access_events(&mut self, limit: u32) -> Result<Vec<Event>> {
        let tx = self.people_tx()?;
        let mut stmt = tx.prepare(
            "SELECT at,actor,kind,coalesce(subject,'') FROM access_events ORDER BY id DESC LIMIT ?",
        )?;
        let rows = stmt
            .query_map([limit], |r| {
                Ok(Event {
                    at: r.get(0)?,
                    actor: r.get(1)?,
                    kind: r.get(2)?,
                    subject: r.get(3)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(rows)
    }
}

pub mod passkeys;
pub mod recovery;
#[cfg(test)]
mod tests;
