//! A session made into notes that other computers check without this one
//! (`daedalus_core::note`, wave 9.7). Nothing calls this yet; the front inside
//! the agent (wave 10.4) will. The session stays the only thing that lasts:
//! each note is made from it, and making one counts as using it. So thirty
//! days at most and seven unused stay true, and "unused" can only come early,
//! by as much as one note's life.
use super::*;
use daedalus_core::identity::Identity;
use daedalus_core::note::{sign_list, Cut, Note, LIFE, SKEW};

#[derive(Debug, PartialEq, Eq)]
pub enum NoNote {
    /// No live session: sign in first.
    SignedOut,
    /// Signed in, and this person may not open this app.
    NotAllowed,
}

/// What a note and a list call a session. The store finds one by the digest,
/// which stays here.
fn session_name(digest: &[u8; 32]) -> String {
    let name = sha256(&[b"daedalus session name v1\0", &digest[..]].concat());
    name[..16].iter().map(|b| format!("{b:02x}")).collect()
}

impl People {
    /// A note for one app, for the person `token` signs in now. `may` says
    /// whether they may open it: the app's computer does not ask again.
    pub fn note(
        &self,
        signer: &Identity,
        home: &str,
        app: &str,
        token: &Token,
        now: i64,
        may: impl FnOnce(&Person) -> bool,
    ) -> Result<Result<String, NoNote>> {
        let Some(who) = self.check(token, now)? else {
            return Ok(Err(NoNote::SignedOut));
        };
        if !may(&who.person) {
            return Ok(Err(NoNote::NotAllowed));
        }
        let note = Note {
            home: home.into(),
            app: app.into(),
            person: who.person.id,
            name: who.person.username,
            session: session_name(&token.digest()),
            issued: now,
            expires: who.expires_at.min(now + LIFE),
        };
        Ok(Ok(note.sign(signer)?))
    }

    /// The signed list of sessions that ended, or whose person got another
    /// role, while a note of theirs could still be good. For every computer of
    /// the home, after each such change and whenever one connects.
    pub fn ended(&self, signer: &Identity, home: &str, now: i64) -> Result<String> {
        let cuts = self
            .access(false, |s| s.sessions_cut(now - LIFE - SKEW))?
            .into_iter()
            .map(|(digest, up_to)| Cut {
                session: session_name(&digest),
                up_to,
            })
            .collect();
        sign_list(signer, home, now, cuts)
    }
}

#[cfg(test)]
mod tests;
