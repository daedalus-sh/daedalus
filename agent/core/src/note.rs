//! A session as a short signed note, so any computer of a home can check who
//! a person is while the computer that does sign-in is off.
//!
//! **Not used yet.** Sign-in is `agent/people` and its store. The front inside
//! the agent (wave 10.4) is the caller this is written for.
//!
//! **The note.** The sign-in computer checks the real session and signs, with
//! the key it already has (identity.rs), who the person is, for one app of one
//! home, for at most [`LIFE`]. The app's computer needs only the public key.
//! A note holds no secret, but whoever carries one is let in: a front keeps it
//! in a cookie scripts cannot read, and never hands it on to the app. What it
//! says can be read by whoever can read the visit.
//!
//! **The list of what ended.** The sign-in computer also signs a list of the
//! sessions that ended while a note of theirs could still be good ([`Cut`]).
//! It is sent when something ends and whenever two computers connect. It is
//! signed, so any computer of the home may pass it on. Lists only add up: an
//! old one, heard again, never lets anybody back in.
//!
//! **Not having heard for a while** is no reason to refuse: people already
//! signed in go on when the sign-in computer is off. A computer that is cut
//! off lets a removed person in until their note ends, [`LIFE`] at the worst
//! (and [`SKEW`] more, if its clock is that much behind).
//! [`Ended::heard`] is what a screen says "last heard" from.
//!
//! **Clocks.** Both computers use their own. Up to [`SKEW`] apart goes
//! unnoticed; a clock further behind the sign-in computer's is refused by name
//! ([`Refused::Clock`]). One far ahead finds every note expired, new ones too:
//! a caller that just fetched a note and is told `Expired` says that the clocks
//! differ, and does not send the browser round again.
//!
//! **A new key.** One key is good at a time. Once a computer trusts the new
//! one, every note of the old one is refused, and a browser gets a new note
//! from the session it still has.

use std::collections::BTreeMap;

use anyhow::{ensure, Context, Result};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use serde::{de::DeserializeOwned, Deserialize, Serialize};

use crate::identity::Identity;
use crate::invitation::{check as verify, sign};

/// The longest a note is good, in seconds: how long a removed person can
/// linger on a computer that hears nothing.
pub const LIFE: i64 = 12 * 60 * 60;
/// How far apart two computers' clocks may be, in seconds.
pub const SKEW: i64 = 5 * 60;

const NOTE: &[u8] = b"session note";
const LIST: &[u8] = b"ended sessions";
/// The longest text looked at. A browser's cookie is at most 4 KiB.
const NOTE_MAX: usize = 4 * 1024;
const LIST_MAX: usize = 1024 * 1024;

/// What a note says. A field this version does not know is refused, never
/// ignored: it could be a restriction.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Note {
    /// The home it is for: the word its invitations carry (`Scope::site`).
    pub home: String,
    /// The one app it opens, so an app that gets hold of it opens no other.
    pub app: String,
    /// The person's number, which never changes and is never given again.
    pub person: i64,
    /// Their username, for the app to show.
    pub name: String,
    /// Which session it was made from, as a list names it. It opens nothing.
    pub session: String,
    /// When it was made and when it ends, by the sign-in computer's clock.
    pub issued: i64,
    pub expires: i64,
}

/// A session some or all of whose notes are no longer good.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cut {
    pub session: String,
    /// None: the session is over, and so is every note of it. A time: it goes
    /// on, but what its person may do changed then, so a note made up to that
    /// second has to be made again.
    pub up_to: Option<i64>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct List {
    home: String,
    made: i64,
    cuts: Vec<Cut>,
}

/// Why a note does not let its bearer in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// Not a note, or longer than one may be.
    Unreadable,
    /// Altered, or signed by another key than the one trusted now.
    Signature,
    /// For another home.
    Home,
    /// For another app.
    App,
    /// This computer's clock and the sign-in computer's are too far apart.
    Clock,
    Expired,
    /// Its session ended, or its person's rights changed.
    Ended,
}

/// Whose notes a computer accepts: its home, and the public key of the
/// computer that does sign-in there.
#[derive(Debug, Clone, Copy)]
pub struct Trust<'a> {
    pub home: &'a str,
    pub key: &'a [u8; 32],
}

fn seal(id: &Identity, domain: &[u8], value: &impl Serialize, max: usize) -> Result<String> {
    let text = format!(
        "{}.{}",
        URL_SAFE_NO_PAD.encode(serde_json::to_vec(value)?),
        URL_SAFE_NO_PAD.encode(sign(id, domain, value)?)
    );
    ensure!(text.len() <= max, "too long to be read back");
    Ok(text)
}

/// The value and whether `key` signed it.
fn open<T: Serialize + DeserializeOwned>(
    key: &[u8; 32],
    domain: &[u8],
    text: &str,
    max: usize,
) -> Option<(T, bool)> {
    let (body, signature) = (text.len() <= max).then(|| text.split_once('.'))??;
    let value: T = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(body).ok()?).ok()?;
    let signature = URL_SAFE_NO_PAD.decode(signature).ok()?;
    let good = verify(key, domain, &value, &signature).is_ok();
    Some((value, good))
}

impl Note {
    /// The note as a cookie carries it. Only the sign-in computer makes one,
    /// for a session it has just checked (`daedalus_people::People::note`).
    pub fn sign(&self, id: &Identity) -> Result<String> {
        ensure!(
            self.issued < self.expires && self.expires - self.issued <= LIFE,
            "a note lasts at most {LIFE} seconds"
        );
        seal(id, NOTE, self, NOTE_MAX)
    }
}

/// The list as it travels, made at `made` by the sign-in computer.
pub fn sign_list(id: &Identity, home: &str, made: i64, cuts: Vec<Cut>) -> Result<String> {
    let home = home.into();
    seal(id, LIST, &List { home, made, cuts }, LIST_MAX)
}

/// What this computer has heard about ended sessions. Its host keeps it on
/// disk (it is not secret): one that forgot it would let a removed person back
/// in until their note ends.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ended {
    /// When the last list heard was made, by the sign-in computer's clock.
    pub heard: Option<i64>,
    cuts: BTreeMap<String, Known>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Known {
    up_to: Option<i64>,
    /// When the newest list that named it was made. A note it is about was
    /// made before that, so this says when the cut can be forgotten.
    listed: i64,
}

impl Ended {
    /// Takes in a list, from whoever passed it on. One that is not this
    /// home's, or not signed by the key trusted now, changes nothing.
    pub fn hear(&mut self, trust: Trust, text: &str) -> Result<()> {
        let (list, good): (List, bool) =
            open(trust.key, LIST, text, LIST_MAX).context("not a list of ended sessions")?;
        ensure!(good, "the list is not signed by this home's sign-in");
        ensure!(list.home == trust.home, "the list is another home's");
        for cut in list.cuts {
            let known = self.cuts.entry(cut.session).or_insert(Known {
                up_to: cut.up_to,
                listed: list.made,
            });
            // Over stays over, and a later time replaces an earlier one.
            known.up_to = known.up_to.zip(cut.up_to).map(|(a, b)| a.max(b));
            known.listed = known.listed.max(list.made);
        }
        // Forgotten by the sign-in computer's clock, never by this one's: a
        // clock that jumped ahead for a moment must not empty the list.
        self.cuts.retain(|_, k| k.listed + LIFE + SKEW >= list.made);
        // The last one heard, not the newest: a list made while that clock was
        // wrong must not count for ever.
        self.heard = Some(list.made);
        Ok(())
    }

    /// Who the bearer of `text` is, for a visit to `app` at `now`.
    pub fn check(&self, trust: Trust, app: &str, text: &str, now: i64) -> Result<Note, Refused> {
        let (note, good): (Note, bool) =
            open(trust.key, NOTE, text, NOTE_MAX).ok_or(Refused::Unreadable)?;
        if !good {
            return Err(Refused::Signature);
        }
        if note.home != trust.home {
            return Err(Refused::Home);
        }
        if note.app != app {
            return Err(Refused::App);
        }
        // A session that ended is said first: no clock changes that.
        if let Some(known) = self.cuts.get(&note.session) {
            if known.up_to.is_none_or(|t| note.issued <= t) {
                return Err(Refused::Ended);
            }
        }
        // Something was signed later than it is here: this clock is behind,
        // and would let a note live too long.
        if note.issued.max(self.heard.unwrap_or(i64::MIN)) > now.saturating_add(SKEW) {
            return Err(Refused::Clock);
        }
        // The second half holds even if a sign-in computer signs longer notes.
        if now >= note.expires || now.saturating_sub(note.issued) >= LIFE {
            return Err(Refused::Expired);
        }
        Ok(note)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_800_000_000;

    fn note() -> Note {
        Note {
            home: "casa".into(),
            app: "photos".into(),
            person: 2,
            name: "ben".into(),
            session: "s1".into(),
            issued: NOW,
            expires: NOW + LIFE,
        }
    }
    fn cut(session: &str, up_to: Option<i64>) -> Cut {
        let session = session.into();
        Cut { session, up_to }
    }

    struct Home {
        id: Identity,
        key: [u8; 32],
    }
    impl Home {
        fn new(seed: u8) -> Self {
            let id = Identity::from_seed([seed; 32]);
            let key = id.public_key().to_bytes();
            Self { id, key }
        }
        fn trust(&self) -> Trust<'_> {
            Trust {
                home: "casa",
                key: &self.key,
            }
        }
        fn list(&self, made: i64, cuts: Vec<Cut>) -> String {
            sign_list(&self.id, "casa", made, cuts).unwrap()
        }
    }

    #[test]
    fn a_public_key_is_enough_and_the_text_fits_a_cookie() {
        let h = Home::new(1);
        let text = note().sign(&h.id).unwrap();
        assert!(text.len() < 1024);
        assert!(text
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c)));
        let here = Ended::default();
        assert_eq!(here.check(h.trust(), "photos", &text, NOW), Ok(note()));
        assert_eq!(
            here.check(h.trust(), "photos", &text, NOW + LIFE - 1),
            Ok(note())
        );
    }

    #[test]
    fn a_note_ends() {
        let h = Home::new(1);
        let here = Ended::default();
        let text = note().sign(&h.id).unwrap();
        let at = |now| here.check(h.trust(), "photos", &text, now);
        assert_eq!(at(NOW + LIFE), Err(Refused::Expired));
        assert_eq!(at(i64::MAX), Err(Refused::Expired));
        // A longer one is not signed, and not believed if it were.
        let mut long = note();
        long.expires = NOW + LIFE + 1;
        assert!(long.sign(&h.id).is_err());
        long.expires = i64::MAX;
        let text = seal(&h.id, NOTE, &long, NOTE_MAX).unwrap();
        assert_eq!(
            here.check(h.trust(), "photos", &text, NOW + LIFE),
            Err(Refused::Expired)
        );
        let mut backwards = note();
        backwards.expires = NOW;
        assert!(backwards.sign(&h.id).is_err());
    }

    #[test]
    fn another_app_and_another_home_refuse_it() {
        let h = Home::new(1);
        let here = Ended::default();
        let text = note().sign(&h.id).unwrap();
        for app in ["notes", "Photos", "photos ", ""] {
            assert_eq!(
                here.check(h.trust(), app, &text, NOW),
                Err(Refused::App),
                "{app:?}"
            );
        }
        // One computer doing sign-in for two homes: the name tells them apart.
        let other = Trust {
            home: "beach",
            key: &h.key,
        };
        assert_eq!(here.check(other, "photos", &text, NOW), Err(Refused::Home));
        // Two homes that chose the same name: the key does.
        assert_eq!(
            here.check(Home::new(2).trust(), "photos", &text, NOW),
            Err(Refused::Signature)
        );
    }

    #[test]
    fn an_altered_note_is_refused() {
        let h = Home::new(1);
        let here = Ended::default();
        let text = note().sign(&h.id).unwrap();
        let (_, signature) = text.split_once('.').unwrap();
        let changes: [fn(&mut Note); 7] = [
            |n| n.home = "beach".into(),
            |n| n.app = "notes".into(),
            |n| n.person = 1,
            |n| n.name = "ana".into(),
            |n| n.session = "s2".into(),
            |n| n.issued -= 1,
            |n| n.expires -= 1,
        ];
        for change in changes {
            let mut n = note();
            change(&mut n);
            let body = URL_SAFE_NO_PAD.encode(serde_json::to_vec(&n).unwrap());
            assert_eq!(
                here.check(h.trust(), "photos", &format!("{body}.{signature}"), NOW),
                Err(Refused::Signature)
            );
        }
        // A list's signature is not a note's, whatever it covers.
        let as_list = seal(&h.id, LIST, &note(), NOTE_MAX).unwrap();
        assert_eq!(
            here.check(h.trust(), "photos", &as_list, NOW),
            Err(Refused::Signature)
        );
    }

    #[test]
    fn what_is_no_note_is_refused() {
        let h = Home::new(1);
        let here = Ended::default();
        let text = note().sign(&h.id).unwrap();
        // A field this version does not know, properly signed.
        let mut more = serde_json::to_value(note()).unwrap();
        more["only"] = "reading".into();
        let more = seal(&h.id, NOTE, &more, NOTE_MAX).unwrap();
        for bad in [
            "",
            ".",
            "photos",
            &text[..text.find('.').unwrap()],
            &format!("{text}="),
            &format!("{text}.{text}"),
            &"a".repeat(NOTE_MAX + 1),
            &more,
        ] {
            assert_eq!(
                here.check(h.trust(), "photos", bad, NOW),
                Err(Refused::Unreadable),
                "{bad:.20}"
            );
        }
    }

    #[test]
    fn an_old_key_stops_when_the_new_one_is_trusted() {
        let (old, new) = (Home::new(1), Home::new(2));
        let mut here = Ended::default();
        let before = note().sign(&old.id).unwrap();
        let after = note().sign(&new.id).unwrap();
        let check = |here: &Ended, h: &Home, text: &str| here.check(h.trust(), "photos", text, NOW);
        assert_eq!(check(&here, &old, &before), Ok(note()));
        assert_eq!(check(&here, &new, &before), Err(Refused::Signature));
        assert_eq!(check(&here, &new, &after), Ok(note()));
        // The old key's lists stop too; what they said is kept.
        here.hear(old.trust(), &old.list(NOW, vec![cut("s1", None)]))
            .unwrap();
        assert!(here.hear(new.trust(), &old.list(NOW, vec![])).is_err());
        assert_eq!(check(&here, &new, &after), Err(Refused::Ended));
    }

    #[test]
    fn a_wrong_clock_is_named() {
        let h = Home::new(1);
        let mut here = Ended::default();
        let text = note().sign(&h.id).unwrap();
        let at = |here: &Ended, now| here.check(h.trust(), "photos", &text, now);
        // Behind: a little is fine, more is not.
        assert_eq!(at(&here, NOW - SKEW), Ok(note()));
        assert_eq!(at(&here, NOW - SKEW - 1), Err(Refused::Clock));
        assert_eq!(at(&here, 0), Err(Refused::Clock));
        assert_eq!(at(&here, i64::MIN), Err(Refused::Clock));
        // Nine hours behind, an old note looks fresh; the last list says not.
        let later = NOW + 11 * 3600;
        let behind = later - 9 * 3600;
        assert_eq!(at(&here, behind), Ok(note()));
        here.hear(h.trust(), &h.list(later, vec![])).unwrap();
        assert_eq!(at(&here, behind), Err(Refused::Clock));
        assert_eq!(at(&here, later), Ok(note()));
        // The sign-in computer's own clock was ahead, and was put right: its
        // next list mends it.
        here.hear(h.trust(), &h.list(NOW + 90 * 86_400, vec![]))
            .unwrap();
        assert_eq!(at(&here, NOW), Err(Refused::Clock));
        here.hear(h.trust(), &h.list(NOW, vec![])).unwrap();
        assert_eq!(at(&here, NOW), Ok(note()));
    }

    #[test]
    fn an_ended_session_is_refused_at_once_and_stays_so() {
        let h = Home::new(1);
        let mut here = Ended::default();
        let text = note().sign(&h.id).unwrap();
        let mut other = note();
        other.session = "s2".into();
        let other_text = other.sign(&h.id).unwrap();
        let before = h.list(NOW, vec![]);
        here.hear(h.trust(), &h.list(NOW + 10, vec![cut("s1", None)]))
            .unwrap();
        let ended = |here: &Ended, now| here.check(h.trust(), "photos", &text, now);
        assert_eq!(ended(&here, NOW + 10), Err(Refused::Ended));
        // Nobody else is touched.
        assert_eq!(
            here.check(h.trust(), "photos", &other_text, NOW + 10),
            Ok(other)
        );
        // An older list heard again, a weaker cut, a restart: still refused.
        here.hear(h.trust(), &before).unwrap();
        here.hear(h.trust(), &h.list(NOW + 11, vec![cut("s1", Some(0))]))
            .unwrap();
        let saved = serde_json::to_string(&here).unwrap();
        let here: Ended = serde_json::from_str(&saved).unwrap();
        assert_eq!(here.heard, Some(NOW + 11));
        assert_eq!(ended(&here, NOW + 12), Err(Refused::Ended));
    }

    #[test]
    fn a_cut_is_forgotten_only_after_every_note_it_is_about() {
        let h = Home::new(1);
        let mut here = Ended::default();
        here.hear(h.trust(), &h.list(NOW, vec![cut("s1", None)]))
            .unwrap();
        here.hear(h.trust(), &h.list(NOW + LIFE + SKEW, vec![]))
            .unwrap();
        assert_eq!(here.cuts.len(), 1);
        here.hear(h.trust(), &h.list(NOW + LIFE + SKEW + 1, vec![]))
            .unwrap();
        assert_eq!(here.cuts.len(), 0);
        // The note is refused without it, by a clock as late as it may be.
        let text = note().sign(&h.id).unwrap();
        assert_eq!(
            here.check(h.trust(), "photos", &text, NOW + LIFE + 1),
            Err(Refused::Expired)
        );
    }

    #[test]
    fn changed_rights_ask_for_a_new_note_not_a_new_sign_in() {
        let h = Home::new(1);
        let mut here = Ended::default();
        for up_to in [NOW + 20, NOW + 5] {
            here.hear(h.trust(), &h.list(NOW + 20, vec![cut("s1", Some(up_to))]))
                .unwrap();
        }
        let made = |issued| {
            let mut n = note();
            n.issued = issued;
            let text = n.sign(&h.id).unwrap();
            here.check(h.trust(), "photos", &text, NOW + 30).is_ok()
        };
        assert!(!made(NOW + 20));
        assert!(made(NOW + 21));
    }

    #[test]
    fn only_this_homes_list_counts() {
        let h = Home::new(1);
        let mut here = Ended::default();
        let beach = sign_list(&h.id, "beach", NOW, vec![cut("s1", None)]).unwrap();
        let good = h.list(NOW, vec![cut("s1", None)]);
        let altered = format!(
            "{}.{}",
            h.list(NOW, vec![]).split_once('.').unwrap().0,
            good.split_once('.').unwrap().1
        );
        let forged = Home::new(2).list(NOW, vec![cut("s1", None)]);
        let a_note = note().sign(&h.id).unwrap();
        for bad in ["", &beach, &altered, &forged, &a_note] {
            assert!(here.hear(h.trust(), bad).is_err());
        }
        assert_eq!(here, Ended::default());
        here.hear(h.trust(), &good).unwrap();
        assert_ne!(here, Ended::default());
    }
}
