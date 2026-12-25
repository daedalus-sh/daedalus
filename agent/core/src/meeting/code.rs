//! The code: `K7QF-M00N42`. The first four name a room and the server hands
//! them out; the last six are the secret, drawn here, and the server never
//! hears them. A QR code holds a link instead: the same two parts, a longer
//! secret and the server's name.
//!
//! The letters are Crockford's 32: no I, L, O or U, and a reader takes O for
//! 0 and I or L for 1, so a person cannot mistype one for the other.

use anyhow::{ensure, Context, Result};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use rand_core::{OsRng, RngCore};
use zeroize::Zeroizing;

const LETTERS: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
pub const ROOM: usize = 4;
const TYPED: usize = 6;
const LINK: &str = "meet:1/";

/// `n` letters, all equally likely.
pub fn letters(n: usize) -> String {
    let mut bytes = Zeroizing::new(vec![0; n]);
    OsRng.fill_bytes(&mut bytes);
    // 256 is a multiple of 32: no letter comes up more than another.
    bytes
        .iter()
        .map(|b| char::from(LETTERS[usize::from(b & 31)]))
        .collect()
}

/// The letters a person meant, or nothing if one is none of ours.
fn read(typed: &str) -> Option<Zeroizing<String>> {
    let mut out = Zeroizing::new(String::with_capacity(typed.len()));
    for c in typed.chars().filter(|c| !c.is_whitespace() && *c != '-') {
        let c = match c.to_ascii_uppercase() {
            'O' => '0',
            'I' | 'L' => '1',
            c => c,
        };
        out.push(LETTERS.contains(&u8::try_from(c).ok()?).then_some(c)?);
    }
    Some(out)
}

pub fn is_room(text: &str) -> bool {
    text.len() == ROOM && text.bytes().all(|b| LETTERS.contains(&b))
}

/// `host` or `host:port`; always reached over https.
pub fn is_server(text: &str) -> bool {
    let (host, port) = text.split_once(':').unwrap_or((text, "443"));
    (1..=253).contains(&host.len())
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
        && port.parse::<u16>().is_ok_and(|p| p > 0)
}

/// Both parts, from either form: one room, one secret. A screen that shows a
/// typed code and a QR code opens two rooms. No `Debug`, and the secret is
/// gone from memory with it.
pub struct Code {
    room: String,
    /// `code:` or `link:` and the secret as written, so that one is never the
    /// other.
    secret: Zeroizing<String>,
}

impl Code {
    /// A new code to read aloud, for a room the server gave.
    pub fn typed(room: &str) -> Result<Self> {
        ensure!(is_room(room), "not a room");
        Ok(Self {
            room: room.into(),
            secret: Zeroizing::new(format!("code:{}", *Zeroizing::new(letters(TYPED)))),
        })
    }

    /// A new code to put in a QR code.
    pub fn linked(room: &str) -> Result<Self> {
        ensure!(is_room(room), "not a room");
        let mut bytes = Zeroizing::new([0; 16]);
        OsRng.fill_bytes(&mut *bytes);
        let text = Zeroizing::new(URL_SAFE_NO_PAD.encode(*bytes));
        Ok(Self {
            room: room.into(),
            secret: Zeroizing::new(format!("link:{}", *text)),
        })
    }

    /// What a person typed, however they spaced it.
    pub fn read(typed: &str) -> Result<Self> {
        let text = (typed.len() <= 64)
            .then(|| read(typed))
            .flatten()
            .context("not a code")?;
        ensure!(text.len() == ROOM + TYPED, "not a code");
        let (room, secret) = text.split_at(ROOM);
        Ok(Self {
            room: room.into(),
            secret: Zeroizing::new(format!("code:{secret}")),
        })
    }

    /// The server and the code in a link.
    pub fn read_link(link: &str) -> Result<(String, Self)> {
        let mut parts = (link.len() <= 512)
            .then(|| link.trim().strip_prefix(LINK))
            .flatten()
            .context("not a link to meet by")?
            .split('/');
        let (Some(server), Some(room), Some(secret), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            anyhow::bail!("not a link to meet by");
        };
        let long = URL_SAFE_NO_PAD
            .decode(secret)
            .map(Zeroizing::new)
            .is_ok_and(|b| b.len() == 16);
        ensure!(
            is_server(server) && is_room(room) && long,
            "not a link to meet by"
        );
        Ok((
            server.into(),
            Self {
                room: room.into(),
                secret: Zeroizing::new(format!("link:{secret}")),
            },
        ))
    }

    pub fn room(&self) -> &str {
        &self.room
    }

    pub(super) fn secret(&self) -> &[u8] {
        self.secret.as_bytes()
    }

    /// As a person or a QR code gets it. `server` goes into a link only: a
    /// typed code is for the server both are set to.
    pub fn show(&self, server: &str) -> Zeroizing<String> {
        let (kind, secret) = self.secret.split_at(5);
        Zeroizing::new(if kind == "link:" {
            format!("{LINK}{server}/{}/{secret}", self.room)
        } else {
            format!("{}-{secret}", self.room)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_typed_code_reads_back_however_it_was_typed() {
        let code = Code::read("K7QF-MOON42").unwrap();
        assert_eq!(*code.show(""), "K7QF-M00N42");
        for typed in [
            "k7qf moon42",
            " K7QF—".trim_end_matches('—'),
            "K7QFM00N42",
            "k-7-q-f-m-0-o-n-4-2",
        ] {
            match Code::read(typed) {
                Ok(c) => assert!(c.room() == "K7QF" && c.secret() == code.secret()),
                Err(_) => assert_eq!(typed.trim(), "K7QF"),
            }
        }
        for bad in [
            "",
            "K7QF",
            "K7QF-MOON4",
            "K7QF-MOON422",
            "K7QF-MOON4U",
            "K7QF-MOÖN42",
        ] {
            assert!(Code::read(bad).is_err(), "{bad}");
        }
        let new = Code::typed("K7QF").unwrap();
        assert!(Code::read(&new.show("")).unwrap().secret() == new.secret());
        assert!(Code::typed("K7QF").unwrap().secret() != new.secret());
        assert!(Code::typed("K7Q").is_err());
    }

    #[test]
    fn a_link_reads_back_and_is_never_a_typed_code() {
        let code = Code::linked("K7QF").unwrap();
        let link = code.show("meet.example.org:8443");
        let (server, read) = Code::read_link(&link).unwrap();
        assert_eq!(server, "meet.example.org:8443");
        assert!(read.room() == "K7QF" && read.secret() == code.secret());
        assert!(Code::read(&link).is_err());
        for bad in [
            "meet:2/meet.example.org/K7QF/AAAAAAAAAAAAAAAAAAAAAA",
            "meet:1/meet.example.org/K7QF/AAAA",
            "meet:1/meet.example.org/K7QF/AAAAAAAAAAAAAAAAAAAAAA/x",
            "meet:1/user@evil/K7QF/AAAAAAAAAAAAAAAAAAAAAA",
            "meet:1/meet.example.org/k7qf/AAAAAAAAAAAAAAAAAAAAAA",
        ] {
            assert!(Code::read_link(bad).is_err(), "{bad}");
        }
    }
}
