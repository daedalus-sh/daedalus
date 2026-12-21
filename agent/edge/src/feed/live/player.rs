//! A roster name to its Java account (wave 6.5.6, `players.add_player`):
//! the app's `core/site/players.ts` `lookupMojang`. One GET of Mojang's
//! profile lookup for a name checked first, within the provider's allowance,
//! and nothing else; never cached, since a name can change hands.
use super::{Live, Method};
use daedalus_queries::release::wire::{PlayerLookup, PlayerQuery};
use std::time::{Duration, Instant};

const URL: &str = "https://api.mojang.com/users/profiles/minecraft/";
/// A profile is a few dozen bytes.
const MAX: usize = 4096;
const TIME: Duration = Duration::from_secs(4);

/// 32 hex digits → the dashed, lower-case form the document and servers use.
fn dashed(id: &str) -> String {
    let h = id.to_ascii_lowercase();
    format!(
        "{}-{}-{}-{}-{}",
        &h[..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..]
    )
}

/// Mojang's answer read as the app reads it. `None` is no answer.
pub(super) fn read(status: u16, body: &[u8]) -> Option<PlayerLookup> {
    match status {
        404 | 204 => Some(PlayerLookup::NoAccount),
        200..=299 => {
            let v: serde_json::Value = match serde_json::from_slice(body) {
                Ok(v) => v,
                // The app's `res.json()` throws: no answer.
                Err(_) => return None,
            };
            let id = v["id"]
                .as_str()
                .filter(|id| id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()));
            Some(match (id, v["name"].as_str()) {
                (Some(id), Some(name)) => PlayerLookup::Found {
                    name: name.to_owned(),
                    uuid: dashed(id),
                },
                _ => PlayerLookup::NotAnAccount,
            })
        }
        _ => None,
    }
}

impl Live {
    pub(super) fn player(&self, q: &PlayerQuery) -> Result<PlayerLookup, ()> {
        if !q.valid() {
            return Err(());
        }
        let raw = self
            .raw(
                Method::Get(MAX),
                &format!("{URL}{}", q.name),
                Instant::now() + TIME,
            )
            .map_err(|_| ())?;
        read(raw.status, &raw.body).ok_or(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mojang_answers_are_read_as_the_app_reads_them() {
        assert_eq!(
            read(
                200,
                br#"{"id":"0123ABCD00001111222233334444ffff","name":"Notch"}"#
            ),
            Some(PlayerLookup::Found {
                name: "Notch".into(),
                uuid: "0123abcd-0000-1111-2222-33334444ffff".into()
            })
        );
        assert_eq!(read(404, b""), Some(PlayerLookup::NoAccount));
        assert_eq!(read(204, b""), Some(PlayerLookup::NoAccount));
        assert_eq!(
            read(200, br#"{"id":"x","name":"a"}"#),
            Some(PlayerLookup::NotAnAccount)
        );
        assert_eq!(read(200, b"<html>"), None);
        assert_eq!(read(429, b""), None);
        assert!(!PlayerQuery { name: "a b".into() }.valid());
        assert!(!PlayerQuery {
            name: "x".repeat(17)
        }
        .valid());
        assert!(PlayerQuery {
            name: "Steve_1".into()
        }
        .valid());
    }
}
