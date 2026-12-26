//! Area 6.4: people sign in from a browser, independently of Pocket ID, of
//! Node and of any paired device (spec 5, D6).
//!
//! **Mechanism.** A username and a password, verified against an argon2id
//! hash (RustCrypto's `argon2`, its default OWASP parameters), opening a
//! server-side session: a 256-bit random token in an HttpOnly cookie whose
//! SHA-256 digest is the session's row in the controller's store. It needs
//! no domain, no certificate the browser must trust for WebAuthn, no
//! outside provider and no database server, so the same door serves a local
//! site without a domain and private HTTPS. A passkey (passkey.rs) does in the
//! password's place wherever the browser has them.
//!
//! **The first owner** is made by an explicit ceremony on the host: someone
//! who can read the controller's store mints a one-time code
//! (`daedalus-agent access setup`), valid ten minutes, and enters it in the
//! browser with the owner's name and password. Nothing else makes an owner:
//! not a loopback address, not the peer's uid, not a Pocket ID or Node
//! session, not a paired device or a machine's key. No function here takes
//! any of them.
//!
//! **Recovery** (recovery.rs, wave 6.4.4): an owner's recovery key, shown
//! once, and a one-time code the box prints on its own console. Each
//! restores an owner in a fresh browser with no other credential.
//!
//! **Sessions** last thirty days at most and end after seven days
//! unused. Each use is checked against the store: the person's current role
//! (a reduction applies at the next request), whether they are disabled,
//! whether the session was signed out or revoked.
#![forbid(unsafe_code)]
use anyhow::{Context, Result};
use argon2::password_hash::{rand_core::OsRng as SaltRng, PasswordHash, SaltString};
use argon2::{Argon2, PasswordHasher, PasswordVerifier};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use daedalus_controller_core::operations::Access;
use daedalus_store::people::{Change, Linking, Setup, Timing};
pub use daedalus_store::people::{Link, Person, Role};
use daedalus_store::Store;
use rand_core::{OsRng, RngCore};
use sha2::{Digest, Sha256};
use std::path::Path;
use std::sync::Mutex;

/// The operator's limits (2026-12-22), in place of the eight hours and thirty
/// minutes spec 5 proposed.
pub const TIMING: Timing = Timing {
    max: 30 * 24 * 60 * 60,
    idle: 7 * 24 * 60 * 60,
    touch: 60,
};
/// How long a first-owner code stays good.
pub const SETUP_TTL: i64 = 10 * 60;
pub const PASSWORD_MIN: usize = 12;
pub const PASSWORD_MAX: usize = 1024;

/// What a session may do: the operation's minimum against the person's role
/// as it stands now. A guest holds no operation of the catalog: guests get
/// named shared services, and no service grant exists yet.
pub fn permits(role: Role, access: Access) -> bool {
    match access {
        Access::SignIn => true,
        Access::OwnProfile => role >= Role::Member,
        Access::Owner => role == Role::Owner,
    }
}

/// `^[a-z0-9][a-z0-9._-]{1,31}$`, the legacy local login's rule.
pub fn valid_username(s: &str) -> bool {
    (2..=32).contains(&s.len())
        && s.bytes()
            .next()
            .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        && s.bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || b"._-".contains(&c))
}
pub fn valid_password(s: &str) -> bool {
    s.chars().count() >= PASSWORD_MIN && s.len() <= PASSWORD_MAX
}

pub fn hash_password(password: &str) -> Result<String> {
    let salt = SaltString::generate(&mut SaltRng);
    Ok(Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map_err(|e| anyhow::anyhow!("hashing: {e}"))?
        .to_string())
}
fn verify_password(phc: &str, password: &str) -> bool {
    PasswordHash::new(phc).is_ok_and(|h| {
        Argon2::default()
            .verify_password(password.as_bytes(), &h)
            .is_ok()
    })
}

fn random<const N: usize>() -> [u8; N] {
    let mut bytes = [0; N];
    OsRng.fill_bytes(&mut bytes);
    bytes
}
fn sha256(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

/// A session token as the cookie carries it: 32 random bytes, base64url.
#[derive(Clone, PartialEq, Eq)]
pub struct Token(String);
impl Token {
    fn mint() -> Self {
        Self(URL_SAFE_NO_PAD.encode(random::<32>()))
    }
    /// A cookie's value, if it has the shape of one of ours.
    pub fn parse(s: &str) -> Option<Self> {
        (s.len() == 43
            && s.bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
            && URL_SAFE_NO_PAD.decode(s).is_ok_and(|b| b.len() == 32))
        .then(|| Self(s.into()))
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
    /// What the store keeps of it, and what an invitation is bound to.
    pub fn digest(&self) -> [u8; 32] {
        sha256(self.0.as_bytes())
    }
}
impl std::fmt::Debug for Token {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Token(..)")
    }
}

/// A first-owner code: 128 random bits as four groups of eight hex digits.
/// Typed by a person, so case, spaces and dashes are forgiven.
fn setup_code() -> String {
    let hex: String = random::<16>().iter().map(|b| format!("{b:02x}")).collect();
    hex.as_bytes()
        .chunks(8)
        .map(|c| std::str::from_utf8(c).unwrap())
        .collect::<Vec<_>>()
        .join("-")
}
fn setup_digest(typed: &str) -> Option<[u8; 32]> {
    let hex: String = typed
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .map(|c| c.to_ascii_lowercase())
        .collect();
    (hex.len() == 32 && hex.bytes().all(|c| c.is_ascii_hexdigit())).then(|| sha256(hex.as_bytes()))
}

/// Who a request's session names, as the store has them now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Principal {
    pub person: Person,
    pub expires_at: i64,
    /// When the session ends if it is not used again.
    pub idle_at: i64,
}
#[derive(Debug, PartialEq, Eq)]
pub enum Refusal {
    /// One answer for an unknown name and a wrong password.
    Credentials,
    /// No such code, an expired one or a spent one.
    Code,
    OwnerExists,
    UsernameTaken,
    InvalidUsername,
    WeakPassword,
    LastOwner,
    NotFound,
    /// The caller's own role does not allow it.
    Forbidden,
    /// Not the shape of a Pocket ID account id.
    InvalidSubject,
    /// Another person is linked to that Pocket ID account.
    SubjectTaken,
    /// Not one of theirs, or its answer was not right.
    Passkey,
    /// Nothing else would let them in.
    LastWayIn,
}
impl Refusal {
    /// The word a client branches on; `sentence` is what a person reads.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Credentials => "credentials",
            Self::Code => "code",
            Self::OwnerExists => "owner-exists",
            Self::UsernameTaken => "username-taken",
            Self::InvalidUsername => "invalid-username",
            Self::WeakPassword => "weak-password",
            Self::LastOwner => "last-owner",
            Self::NotFound => "not-found",
            Self::Forbidden => "forbidden",
            Self::InvalidSubject => "invalid-subject",
            Self::SubjectTaken => "subject-taken",
            Self::Passkey => "passkey",
            Self::LastWayIn => "last-way-in",
        }
    }
    pub fn sentence(&self) -> &'static str {
        match self {
            Self::Credentials => "Wrong username or password.",
            Self::Code => "This code has ended. On the home computer, open your home from Daedalus again, or make a new code.",
            Self::OwnerExists => "This home has an owner already. Sign in instead.",
            Self::UsernameTaken => "That username is taken.",
            Self::InvalidUsername => "A username is 2 to 32 characters: a-z, 0-9, dot, dash or underscore, starting with a letter or digit.",
            Self::WeakPassword => "A password is at least 12 characters.",
            Self::LastOwner => "The site would have no owner left, so nothing was changed.",
            Self::NotFound => "There is no such person.",
            Self::Forbidden => "Only an owner can do that.",
            Self::InvalidSubject => "A Pocket ID account id is the id Pocket ID shows for the account: 1 to 64 letters, digits or dashes.",
            Self::SubjectTaken => "Another person is linked to that Pocket ID account.",
            Self::Passkey => "That passkey did not work here. Try again.",
            Self::LastWayIn => "You would have no way left to sign in. Set a password or add another passkey first.",
        }
    }
}

/// The host holds its authority lock while the people gate is active.
/// A restored database cannot select its own epoch or witness directory.
pub trait EnrollmentAuthority: Send + Sync {
    fn epoch(&self) -> &str;
    fn witness(&self) -> &Path;
}

/// The people store: one connection, held for one statement's transaction
/// at a time. Every call blocks (argon2, SQLite): run it off the reactor.
pub struct People {
    store: Mutex<Store>,
    authority: Option<Box<dyn EnrollmentAuthority>>,
    /// Verified against when a name is unknown, so both refusals cost the same.
    dummy: String,
    passkeys: passkey::Passkeys,
}
impl People {
    /// Opens the controller's store and creates the area's tables if absent:
    /// only when browser sign-in is switched on.
    pub fn open(file: &Path) -> Result<Self> {
        Self::open_inner(file, None)
    }
    pub fn open_guarded(file: &Path, authority: Box<dyn EnrollmentAuthority>) -> Result<Self> {
        Self::open_inner(file, Some(authority))
    }
    fn open_inner(file: &Path, authority: Option<Box<dyn EnrollmentAuthority>>) -> Result<Self> {
        if authority.is_some() {
            anyhow::ensure!(file.is_file(), "missing guarded store");
        }
        let mut store = Store::open(file).context("controller store")?;
        // The recovery tables (wave 6.4.4) join a store that already has
        // people before the guarded check below reads them.
        store.people_upgrade()?;
        // The phones' levels, the same way (wave 6.11.3).
        store.devices_upgrade()?;
        match &authority {
            // A new site has no owner yet, and the witness says it is this
            // store: one whose owner was lost is refused here.
            Some(a) => store.with_current_sessions(a.witness(), a.epoch(), |_| Ok(()))?,
            None => anyhow::ensure!(
                !store.has_enrollment_witness()?,
                "enrollment authority required"
            ),
        }
        store.people_enable()?;
        Ok(Self {
            store: Mutex::new(store),
            authority,
            dummy: hash_password(&URL_SAFE_NO_PAD.encode(random::<32>()))?,
            passkeys: Default::default(),
        })
    }
    fn store(&self) -> std::sync::MutexGuard<'_, Store> {
        self.store.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn access<T>(&self, change: bool, action: impl FnOnce(&mut Store) -> Result<T>) -> Result<T> {
        let mut store = self.store();
        if let Some(a) = &self.authority {
            return if change {
                store.witnessed_enrollment(a.witness(), a.epoch(), action)
            } else {
                store.with_current_sessions(a.witness(), a.epoch(), action)
            };
        }
        action(&mut store)
    }

    pub fn owner_exists(&self) -> Result<bool> {
        self.access(false, |s| s.people_owner_exists())
    }

    /// Whether anybody here signs in with a passkey, for the page that offers it.
    pub fn passkeys_any(&self) -> Result<bool> {
        self.access(false, |s| s.passkeys_any())
    }

    /// The host's half of the first-owner ceremony: a fresh code, shown
    /// once to whoever ran it. None once the site has an owner.
    pub fn mint_setup_code(&self, now: i64) -> Result<Option<String>> {
        let code = setup_code();
        let digest = setup_digest(&code).expect("a minted code parses");
        Ok(self
            .access(true, |s| s.setup_code_mint(&digest, now, SETUP_TTL))?
            .then_some(code))
    }

    /// The browser's half: the code, the owner's name and password. The
    /// code is spent only when the owner is made.
    pub fn setup(
        &self,
        code: &str,
        username: &str,
        password: &str,
        now: i64,
    ) -> Result<Result<(Token, Principal), Refusal>> {
        let Some(code) = setup_digest(code) else {
            return Ok(Err(if self.owner_exists()? {
                Refusal::OwnerExists
            } else {
                Refusal::Code
            }));
        };
        if !valid_username(username) {
            return Ok(Err(Refusal::InvalidUsername));
        }
        if !valid_password(password) {
            return Ok(Err(Refusal::WeakPassword));
        }
        let phc = hash_password(password)?;
        let token = Token::mint();
        let made = self.access(true, |s| {
            s.setup_first_owner(&code, username, &phc, &token.digest(), now, TIMING)
        })?;
        Ok(set_up(made, token, now))
    }

    /// A password sign-in: a new session, or the one refusal for every
    /// failure. A disabled person and a guest sign in like anyone; what
    /// they may do is the operations' business.
    pub fn sign_in(
        &self,
        username: &str,
        password: &str,
        now: i64,
    ) -> Result<Result<(Token, Principal), Refusal>> {
        let found = if valid_username(username) && password.len() <= PASSWORD_MAX {
            self.access(false, |s| s.person_credential(username))?
        } else {
            None
        };
        let Some(found) = found else {
            let _ = verify_password(&self.dummy, password);
            return Ok(Err(Refusal::Credentials));
        };
        if !verify_password(&found.password, password) || found.person.disabled {
            return Ok(Err(Refusal::Credentials));
        }
        let token = Token::mint();
        if !self.access(true, |s| {
            s.session_open(found.person.id, &token.digest(), now, TIMING)
        })? {
            return Ok(Err(Refusal::Credentials));
        }
        Ok(Ok((token, principal(found.person, now, now + TIMING.max))))
    }

    /// The request's person now, or None.
    pub fn check(&self, token: &Token, now: i64) -> Result<Option<Principal>> {
        Ok(self
            .access(false, |s| s.session_check(&token.digest(), now, TIMING))?
            .map(|s| principal(s.person, s.last_seen, s.expires_at)))
    }

    pub fn sign_out(&self, token: &Token, now: i64) -> Result<()> {
        self.access(true, |s| s.session_revoke(&token.digest(), now, "sign-out"))?;
        Ok(())
    }

    /// Anyone's own new password, the current one asked again. Their other
    /// sessions end; `token`'s, which asked, stays.
    pub fn change_password(
        &self,
        actor: &Principal,
        token: &Token,
        current: &str,
        next: &str,
        now: i64,
    ) -> Result<Result<(), RecoveryRefusal>> {
        if !valid_password(next) {
            return Ok(Err(RecoveryRefusal::WeakPassword));
        }
        if !self.verify_own_password(actor, current, now)? {
            return Ok(Err(RecoveryRefusal::Password));
        }
        let phc = hash_password(next)?;
        let username = &actor.person.username;
        Ok(self
            .access(true, |s| {
                s.person_set_password(username, &phc, &token.digest(), now)
            })?
            .then_some(())
            .ok_or(RecoveryRefusal::Password))
    }

    // ── an owner's management of people ──────────────────────────────────

    fn owner<'a>(&self, actor: &'a Principal) -> Result<&'a str, Refusal> {
        (actor.person.role == Role::Owner)
            .then_some(actor.person.username.as_str())
            .ok_or(Refusal::Forbidden)
    }

    pub fn list(&self, actor: &Principal, now: i64) -> Result<Result<Vec<(Person, i64)>, Refusal>> {
        if let Err(r) = self.owner(actor) {
            return Ok(Err(r));
        }
        Ok(Ok(self.access(false, |s| s.people_list(now, TIMING))?))
    }

    pub fn add(
        &self,
        actor: &Principal,
        username: &str,
        role: Role,
        password: &str,
        now: i64,
    ) -> Result<Result<(), Refusal>> {
        let actor = match self.owner(actor) {
            Ok(a) => a,
            Err(r) => return Ok(Err(r)),
        };
        if !valid_username(username) {
            return Ok(Err(Refusal::InvalidUsername));
        }
        if !valid_password(password) {
            return Ok(Err(Refusal::WeakPassword));
        }
        let phc = hash_password(password)?;
        Ok(refusal(self.access(true, |s| {
            s.person_add(actor, username, role, &phc, now)
        })?))
    }

    pub fn set_role(
        &self,
        actor: &Principal,
        username: &str,
        role: Role,
        now: i64,
    ) -> Result<Result<(), Refusal>> {
        let actor = match self.owner(actor) {
            Ok(a) => a,
            Err(r) => return Ok(Err(r)),
        };
        Ok(refusal(self.access(true, |s| {
            s.person_set_role(actor, username, role, now)
        })?))
    }

    /// An owner switches `username` off (their sessions, recovery key and
    /// enrollments end) or back on.
    pub fn set_disabled(
        &self,
        actor: &Principal,
        username: &str,
        disabled: bool,
        now: i64,
    ) -> Result<Result<(), Refusal>> {
        let actor = match self.owner(actor) {
            Ok(a) => a,
            Err(r) => return Ok(Err(r)),
        };
        Ok(refusal(self.access(true, |s| {
            s.person_set_disabled(actor, username, disabled, now)
        })?))
    }

    pub fn revoke_sessions(
        &self,
        actor: &Principal,
        username: &str,
        now: i64,
    ) -> Result<Result<usize, Refusal>> {
        let actor = match self.owner(actor) {
            Ok(a) => a,
            Err(r) => return Ok(Err(r)),
        };
        Ok(self
            .access(true, |s| s.person_revoke_sessions(actor, username, now))?
            .ok_or(Refusal::NotFound))
    }

    // ── Pocket ID links ──────────────────────────────────────────────────
    //
    // The one dependency on Pocket ID a person can carry: which account the
    // Profile page edits for them. Explicit and by the account's id, never
    // matched by a name or an email, and only an owner sets one: a typed id
    // proves nothing about who holds the account, so a person linking
    // themself could claim the owner's. Removing one is safe for anyone to
    // do to themself: it only takes the Profile page's account away.

    /// Everyone's link, for an owner's list: username → link.
    pub fn links(&self, actor: &Principal) -> Result<Result<Vec<(String, Link)>, Refusal>> {
        if let Err(r) = self.owner(actor) {
            return Ok(Err(r));
        }
        Ok(Ok(self.access(false, |s| s.pocket_id_links())?))
    }

    /// The person's own link, for the Profile operations: none without one.
    pub fn link_of(&self, person: i64) -> Result<Option<Link>> {
        self.access(false, |s| s.pocket_id_link(person))
    }

    /// An owner links `username` to the Pocket ID account `subject`.
    pub fn link(
        &self,
        actor: &Principal,
        username: &str,
        subject: &str,
        now: i64,
    ) -> Result<Result<(), Refusal>> {
        let actor = match self.owner(actor) {
            Ok(a) => a,
            Err(r) => return Ok(Err(r)),
        };
        if !valid_subject(subject) {
            return Ok(Err(Refusal::InvalidSubject));
        }
        Ok(linking(self.access(true, |s| {
            s.pocket_id_set(actor, username, subject, now)
        })?))
    }

    /// Removes `username`'s link: an owner's act, or the person's own.
    pub fn unlink(
        &self,
        actor: &Principal,
        username: &str,
        now: i64,
    ) -> Result<Result<(), Refusal>> {
        let me = actor.person.username.as_str();
        if actor.person.role != Role::Owner && me != username {
            return Ok(Err(Refusal::Forbidden));
        }
        Ok(linking(
            self.access(true, |s| s.pocket_id_unset(me, username, now))?,
        ))
    }
}

/// A Pocket ID account id: what Pocket ID names a user by (a UUID today),
/// 1 to 64 letters, digits or dashes, so it goes into a URL path as it is.
pub fn valid_subject(s: &str) -> bool {
    (1..=64).contains(&s.len()) && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
}
fn linking(change: Linking) -> Result<(), Refusal> {
    match change {
        Linking::Done => Ok(()),
        Linking::NotFound => Err(Refusal::NotFound),
        Linking::SubjectTaken => Err(Refusal::SubjectTaken),
    }
}
fn set_up(made: Setup, token: Token, now: i64) -> Result<(Token, Principal), Refusal> {
    match made {
        Setup::Created(person) => Ok((token, principal(person, now, now + TIMING.max))),
        Setup::NoCode => Err(Refusal::Code),
        Setup::OwnerExists => Err(Refusal::OwnerExists),
        Setup::UsernameTaken => Err(Refusal::UsernameTaken),
    }
}
fn principal(person: Person, last_seen: i64, expires_at: i64) -> Principal {
    Principal {
        person,
        expires_at,
        idle_at: (last_seen + TIMING.idle).min(expires_at),
    }
}
fn refusal(change: Change) -> Result<(), Refusal> {
    match change {
        Change::Done => Ok(()),
        Change::NotFound => Err(Refusal::NotFound),
        Change::LastOwner => Err(Refusal::LastOwner),
        Change::UsernameTaken => Err(Refusal::UsernameTaken),
    }
}

mod note;
pub mod passkey;
pub use note::NoNote;
mod recovery;
pub use recovery::{RecoveryRefusal, RecoveryStatus, Restored, TypedKey, CONSOLE_TTL};

#[cfg(test)]
mod tests;
