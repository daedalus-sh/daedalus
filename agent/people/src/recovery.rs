//! Wave 6.4.4: back in after losing every device, with no outside sign-in
//! (spec 5, "Joining and leaving" 5; D6).
//!
//! **The recovery key** is an owner's: 200 random bits, shown once, when its
//! owner makes one with their password (the pages offer it from the second
//! computer on), kept by them in a password manager. Its use, in a fresh
//! browser, sets a new password, ends every open session of theirs (those
//! of the lost devices included), signs them in and shows the next key in
//! its place: it works once, and is never left spent with no successor.
//!
//! **The console code** is the box's, for when the key is lost too: 128
//! random bits minted by whoever can open the controller's store on the
//! host (`daedalus-agent access console`, which the box's own console
//! prints on request), good for ten minutes and once. It restores one named
//! owner the same way and replaces their key.
//!
//! **The same key names the computer that holds the home's settings**
//! ([`TypedKey`]): it is the seed of a signing key whose public half stands
//! in the list every computer keeps (core/who.rs). One key, two uses, and
//! the private half exists only while somebody types it.
//!
//! Neither needs Pocket ID, Postgres, Node, a paired device or a session.
//! Both are plain bearer secrets, so the store keeps only their SHA-256
//! digests, each with its own prefix, and a use is all or nothing.
use super::*;
use daedalus_core::identity::Identity;
use daedalus_store::people::recovery::{Recovered, Status};

/// How long a console code stays good.
pub const CONSOLE_TTL: i64 = 10 * 60;

/// Crockford's base32: no I, L, O or U, so a key read aloud or retyped from
/// paper survives.
const CROCKFORD: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const KEY_BYTES: usize = 25;
const KEY_CHARS: usize = KEY_BYTES * 8 / 5;

/// A new recovery key: eight groups of five, `XXXXX-XXXXX-…`.
fn recovery_key() -> String {
    let bytes = random::<KEY_BYTES>();
    let mut chars = String::with_capacity(KEY_CHARS + 7);
    let (mut acc, mut bits) = (0u32, 0);
    for b in bytes {
        acc = (acc << 8) | u32::from(b);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            if !chars.is_empty() && chars.len() % 6 == 5 {
                chars.push('-');
            }
            chars.push(CROCKFORD[((acc >> bits) & 31) as usize] as char);
        }
    }
    chars
}
/// A recovery key as somebody typed it, or as it was just made. It is not
/// kept, printed or logged: only what is made of it is.
pub struct TypedKey(zeroize::Zeroizing<String>);

impl TypedKey {
    /// Case, spaces and dashes forgiven, and Crockford's look-alikes read as
    /// the digits they stand for.
    pub fn read(typed: &str) -> Option<Self> {
        normal(typed).map(|n| Self(n.into()))
    }
    /// What the store knows it by.
    pub fn digest(&self) -> [u8; 32] {
        self.under("daedalus-recovery-key:")
    }
    /// What signs, in the list every computer keeps, which computer holds
    /// the settings.
    pub fn signer(&self) -> Identity {
        Identity::from_seed(self.under("daedalus-recovery-signer:"))
    }
    fn under(&self, prefix: &str) -> [u8; 32] {
        let whole = zeroize::Zeroizing::new(format!("{prefix}{}", *self.0));
        sha256(whole.as_bytes())
    }
}

fn key_digest(typed: &str) -> Option<[u8; 32]> {
    TypedKey::read(typed).map(|k| k.digest())
}
fn normal(typed: &str) -> Option<String> {
    let mut norm = String::with_capacity(KEY_CHARS);
    for c in typed.chars() {
        if c.is_whitespace() || c == '-' {
            continue;
        }
        let c = match c.to_ascii_uppercase() {
            'O' => '0',
            'I' | 'L' => '1',
            c => c,
        };
        if !c.is_ascii() || !CROCKFORD.contains(&(c as u8)) {
            return None;
        }
        norm.push(c);
    }
    (norm.len() == KEY_CHARS).then_some(norm)
}
/// A console code is typed like the first-owner code (four groups of eight
/// hex digits), and kept under its own prefix: one never passes for the other.
fn console_digest(typed: &str) -> Option<[u8; 32]> {
    let hex: String = typed
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .map(|c| c.to_ascii_lowercase())
        .collect();
    (hex.len() == 32 && hex.bytes().all(|c| c.is_ascii_hexdigit()))
        .then(|| sha256(format!("daedalus-console-code:{hex}").as_bytes()))
}

/// Why a recovery was refused: one word for a client to branch on, one
/// sentence for a person.
#[derive(Debug, PartialEq, Eq)]
pub enum RecoveryRefusal {
    /// No such key: unknown, used, replaced, revoked, or its owner is no
    /// longer one.
    Key,
    /// No such console code: unknown, expired, replaced or spent.
    Code,
    /// The code is good, the name is not an owner's. Nothing was spent.
    NotOwner,
    WeakPassword,
    /// An owner's own password, asked again before their key changes.
    Password,
    /// The caller is not an owner.
    Forbidden,
}
impl RecoveryRefusal {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Key => "recovery-key",
            Self::Code => "console-code",
            Self::NotOwner => "not-owner",
            Self::WeakPassword => "weak-password",
            Self::Password => "password",
            Self::Forbidden => "forbidden",
        }
    }
    pub fn sentence(&self) -> &'static str {
        match self {
            Self::Key => "That recovery key does not work: it is wrong, already used, replaced or revoked.",
            Self::Code => "That code does not work: it is wrong, expired, replaced or already used. Ask your home for a new one.",
            Self::NotOwner => "That name is not an owner here. Use the name of the owner to restore (the home computer's screen lists them).",
            Self::WeakPassword => "A password is at least 12 characters.",
            Self::Password => "That is not your password.",
            Self::Forbidden => "Only an owner can do that.",
        }
    }
}

/// A recovery that worked: the new session, who it is, and the next key to
/// show once.
#[derive(Debug)]
pub struct Restored {
    pub token: Token,
    pub principal: Principal,
    pub next_key: String,
}

/// What an owner's account page says about their recovery.
pub use daedalus_store::people::recovery::Status as RecoveryStatus;

impl People {
    /// Whether this is still their password: asked again before an act that
    /// a borrowed open browser must not do.
    /// A passkey's word does as well (passkey.rs).
    pub fn verify_own_password(&self, actor: &Principal, password: &str, now: i64) -> Result<bool> {
        if self.passkeys.stands(actor.person.id, password, now) {
            return Ok(true);
        }
        if password.len() > PASSWORD_MAX {
            return Ok(false);
        }
        let username = actor.person.username.clone();
        Ok(self
            .access(false, |s| s.person_credential(&username))?
            .is_some_and(|c| !c.person.disabled && verify_password(&c.password, password)))
    }

    /// Whether `key` is the live one of this owner, their password asked
    /// again: they use the key they have for the computers too.
    pub fn own_recovery_key(
        &self,
        actor: &Principal,
        password: &str,
        key: &str,
        now: i64,
    ) -> Result<Result<TypedKey, RecoveryRefusal>> {
        if actor.person.role != Role::Owner {
            return Ok(Err(RecoveryRefusal::Forbidden));
        }
        if !self.verify_own_password(actor, password, now)? {
            return Ok(Err(RecoveryRefusal::Password));
        }
        let live = self.recovery_key_of(actor.person.id)?;
        Ok(TypedKey::read(key)
            .filter(|k| live == Some(k.digest()))
            .ok_or(RecoveryRefusal::Key))
    }

    /// The digest of the live key of the person with `id`, while they are an
    /// owner.
    pub fn recovery_key_of(&self, id: i64) -> Result<Option<[u8; 32]>> {
        self.access(false, |s| s.recovery_key_of(id))
    }

    /// A new key for an owner, their password asked again; the last one
    /// stops working.
    pub fn rotate_recovery_key(
        &self,
        actor: &Principal,
        password: &str,
        now: i64,
    ) -> Result<Result<String, RecoveryRefusal>> {
        if actor.person.role != Role::Owner {
            return Ok(Err(RecoveryRefusal::Forbidden));
        }
        if !self.verify_own_password(actor, password, now)? {
            return Ok(Err(RecoveryRefusal::Password));
        }
        let key = recovery_key();
        let digest = key_digest(&key).expect("a made key parses");
        Ok(
            if self.access(true, |s| {
                s.recovery_key_make(&actor.person.username, &digest, now)
            })? {
                Ok(key)
            } else {
                Err(RecoveryRefusal::Forbidden)
            },
        )
    }

    /// An owner's key ends now, their password asked again. False when they
    /// held none.
    pub fn revoke_recovery_key(
        &self,
        actor: &Principal,
        password: &str,
        now: i64,
    ) -> Result<Result<bool, RecoveryRefusal>> {
        if actor.person.role != Role::Owner {
            return Ok(Err(RecoveryRefusal::Forbidden));
        }
        if !self.verify_own_password(actor, password, now)? {
            return Ok(Err(RecoveryRefusal::Password));
        }
        let username = actor.person.username.clone();
        Ok(Ok(
            self.access(true, |s| s.recovery_key_revoke(&username, now))?
        ))
    }

    /// An owner's view of their recovery: whether they hold a key, and
    /// whether a console code is outstanding.
    pub fn recovery_status(
        &self,
        actor: &Principal,
        now: i64,
    ) -> Result<Result<Status, RecoveryRefusal>> {
        if actor.person.role != Role::Owner {
            return Ok(Err(RecoveryRefusal::Forbidden));
        }
        let username = actor.person.username.clone();
        Ok(Ok(
            self.access(false, |s| s.recovery_status(&username, now))?
        ))
    }

    /// An owner ends any outstanding console code.
    pub fn cancel_console_code(
        &self,
        actor: &Principal,
        now: i64,
    ) -> Result<Result<bool, RecoveryRefusal>> {
        if actor.person.role != Role::Owner {
            return Ok(Err(RecoveryRefusal::Forbidden));
        }
        let username = actor.person.username.clone();
        Ok(Ok(
            self.access(true, |s| s.console_code_cancel(&username, now))?
        ))
    }

    /// The recovery key's use, from a fresh browser: the owner restored with
    /// `password`, and the next key.
    pub fn recover_with_key(
        &self,
        key: &str,
        password: &str,
        now: i64,
    ) -> Result<Result<Restored, RecoveryRefusal>> {
        let Some(digest) = key_digest(key) else {
            return Ok(Err(RecoveryRefusal::Key));
        };
        if !valid_password(password) {
            return Ok(Err(RecoveryRefusal::WeakPassword));
        }
        let phc = hash_password(password)?;
        let (next_key, token) = (recovery_key(), Token::mint());
        let next = key_digest(&next_key).expect("a made key parses");
        let got = self.access(true, |s| {
            s.recover_with_key(&digest, &phc, &next, &token.digest(), now, TIMING)
        })?;
        Ok(restored(got, token, next_key, now, RecoveryRefusal::Key))
    }

    /// Until when an outstanding console code is good, if one is.
    pub fn console_code_until(&self, now: i64) -> Result<Option<i64>> {
        self.access(false, |s| s.console_code_until(now))
    }

    /// The box's half of the console code: a fresh code and the owners'
    /// names, shown once on the console. None while the site has no owner.
    pub fn mint_console_code(&self, now: i64) -> Result<Option<(String, Vec<String>)>> {
        let code = setup_code();
        let digest = console_digest(&code).expect("a minted code parses");
        Ok(self
            .access(true, |s| s.console_code_mint(&digest, now, CONSOLE_TTL))?
            .map(|owners| (code, owners)))
    }

    /// The console code's use, from a fresh browser: `username` (an owner)
    /// restored with `password`, and their next key.
    pub fn recover_with_console(
        &self,
        code: &str,
        username: &str,
        password: &str,
        now: i64,
    ) -> Result<Result<Restored, RecoveryRefusal>> {
        let Some(digest) = console_digest(code) else {
            return Ok(Err(RecoveryRefusal::Code));
        };
        if !valid_username(username) {
            return Ok(Err(RecoveryRefusal::NotOwner));
        }
        if !valid_password(password) {
            return Ok(Err(RecoveryRefusal::WeakPassword));
        }
        let phc = hash_password(password)?;
        let (next_key, token) = (recovery_key(), Token::mint());
        let next = key_digest(&next_key).expect("a made key parses");
        let got = self.access(true, |s| {
            s.recover_with_console(&digest, username, &phc, &next, &token.digest(), now, TIMING)
        })?;
        Ok(restored(got, token, next_key, now, RecoveryRefusal::Code))
    }
}

fn restored(
    got: Recovered,
    token: Token,
    next_key: String,
    now: i64,
    missing: RecoveryRefusal,
) -> Result<Restored, RecoveryRefusal> {
    match got {
        Recovered::Owner(person) => Ok(Restored {
            token,
            principal: principal(person, now, now + TIMING.max),
            next_key,
        }),
        Recovered::NoSecret => Err(missing),
        Recovered::NotOwner => Err(RecoveryRefusal::NotOwner),
    }
}

#[cfg(test)]
mod tests;
