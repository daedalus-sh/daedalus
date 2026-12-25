//! How a device, a phone or a computer's app, asks to join: a ticket from the owner's browser, claimed once,
//! then an invitation (invitation.rs) for exactly the key that claimed it.
//!
//! ```text
//! QR: Ticket {app, pin, secret}
//! phone ─ Ask {ticket, nonce} ─────────────▶ box    the secret is not sent yet
//!       ◀─ Shown {controller, signature} ──         checked against the QR's pin
//!       ─ Claim {secret, key, peer, name, signature} ─▶   first use, for good
//!       ◀─ Claimed {nonce, signature} ─────         both sides show the digits
//!       ─ PickUp {ticket, signature} ──────▶        by the key that claimed it
//!       ◀─ Answer: waiting | declined | approved {invitation}
//! ```
//!
//! The box stores only the secret's hash (`Ticket::id`), which is also what
//! names the ticket on the wire. Knowing it claims nothing. None of these
//! messages grants anything: the invitation does, after the owner's password.
//! `peer` is the WireGuard key of the tunnel the device wants, or null: it
//! then joins for the box's own network. talk.rs is the device's side, whole.
pub mod link;
pub mod talk;

use crate::{
    identity::{digest, format_fingerprint, parse_fingerprint, Identity},
    invitation::{check, sign},
    pairing_code::pairing_code,
};
use anyhow::{ensure, Context, Result};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zeroize::{Zeroize, Zeroizing};

pub const ASK: &str = "/api/device/pair/ask";
pub const CLAIM: &str = "/api/device/pair/claim";
pub const PICK_UP: &str = "/api/device/pair/pickup";
/// Then the invitation's own two steps (invitation.rs).
pub const CHALLENGE: &str = "/api/device/pair/challenge";
pub const REDEEM: &str = "/api/device/pair/redeem";
/// How long a ticket lives, from its making to the approval.
pub const TICKET_SECONDS: i64 = 300;

const PREFIX: &str = "daedalus://pair?p=";
const VERSION: u8 = 2;

/// What the QR code and the link say. No Debug: it holds the secret.
pub struct Ticket {
    /// The control plane's origin, `https://host`.
    pub app: String,
    /// The box's key, by digest.
    pub pin: [u8; 32],
    secret: Zeroizing<[u8; 32]>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Content {
    v: u8,
    app: String,
    pin: String,
    secret: String,
}
impl Drop for Content {
    fn drop(&mut self) {
        self.secret.zeroize();
    }
}

fn id_of(secret: &[u8; 32]) -> [u8; 32] {
    Sha256::new()
        .chain_update(b"daedalus-ticket-v1\0")
        .chain_update(secret)
        .finalize()
        .into()
}

/// An https origin and nothing else: no path, user, query or spelling that
/// another reader of the link could take for a different host.
fn origin(app: &str) -> bool {
    app.len() <= 256
        && app.strip_prefix("https://").is_some_and(|host| {
            let (name, port) = host.split_once(':').unwrap_or((host, "443"));
            !name.is_empty()
                && name
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'.' || c == b'-')
                && port.parse::<u16>().is_ok_and(|p| p > 0)
        })
}

/// The pages of a home without a domain, `http://<name>.localhost`. No address
/// to send anything to: they are reached over the link, by the home's key.
pub fn over_the_link(app: &str) -> bool {
    app.strip_prefix("http://")
        .map(|host| host.split_once(':').map_or(host, |(name, _)| name))
        .and_then(|name| name.strip_suffix(".localhost"))
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-'))
}

impl Ticket {
    pub fn new(app: &str, controller: &Identity) -> Result<Self> {
        ensure!(origin(app), "not an https origin");
        let mut secret = Zeroizing::new([0; 32]);
        OsRng.fill_bytes(&mut *secret);
        Ok(Self {
            app: app.into(),
            pin: digest(controller.public_key().as_bytes()),
            secret,
        })
    }
    /// The ticket two computers already share after meeting by a code
    /// (`meeting::talk::Met::secret`): it was never written down.
    pub fn shared(app: &str, pin: [u8; 32], secret: Zeroizing<[u8; 32]>) -> Result<Self> {
        ensure!(origin(app) || over_the_link(app), "not an https origin");
        Ok(Self {
            app: app.into(),
            pin,
            secret,
        })
    }
    /// The secret's hash: all the box keeps of it.
    pub fn id(&self) -> [u8; 32] {
        id_of(&self.secret)
    }
    pub fn link(&self) -> Result<Zeroizing<String>> {
        let content = Content {
            v: VERSION,
            app: self.app.clone(),
            pin: format_fingerprint(&self.pin),
            secret: URL_SAFE_NO_PAD.encode(*self.secret),
        };
        let json = Zeroizing::new(serde_json::to_string(&content)?);
        let mut link = Zeroizing::new(String::with_capacity(PREFIX.len() + json.len() * 2));
        link.push_str(PREFIX);
        URL_SAFE_NO_PAD.encode_string(json.as_bytes(), &mut link);
        Ok(link)
    }
    pub fn parse(link: &str) -> Result<Self> {
        ensure!(link.len() <= 2048, "not a pairing link");
        let payload = link
            .trim()
            .strip_prefix(PREFIX)
            .context("not a pairing link")?;
        let json = Zeroizing::new(URL_SAFE_NO_PAD.decode(payload)?);
        let content: Content =
            serde_json::from_slice(&json).map_err(|_| anyhow::anyhow!("not a pairing link"))?;
        ensure!(
            content.v == VERSION && origin(&content.app),
            "not a pairing link"
        );
        let mut secret = Zeroizing::new([0; 32]);
        let raw = Zeroizing::new(URL_SAFE_NO_PAD.decode(&content.secret)?);
        ensure!(raw.len() == 32, "not a pairing link");
        secret.copy_from_slice(&raw);
        Ok(Self {
            app: content.app.clone(),
            pin: parse_fingerprint(&content.pin).map_err(|_| anyhow::anyhow!("bad pin"))?,
            secret,
        })
    }
}

/// `given` as a page may show it: one line, trimmed, with nothing that hides
/// or reorders text.
pub fn visible(given: &str) -> String {
    let text: String = given
        .chars()
        .filter(|c| {
            !c.is_control()
                && !matches!(*c, '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}'..='\u{200f}'
                    | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}'
                    | '\u{fff9}'..='\u{fffb}' | '\u{e0000}'..='\u{e007f}')
        })
        .collect();
    text.trim().to_owned()
}

/// The device's own name for itself as the approval page may show it:
/// `visible`, of at most 64 characters.
pub fn device_name(given: &str) -> Option<String> {
    let name: String = visible(given).chars().take(64).collect();
    let name = name.trim_end();
    (!name.is_empty()).then(|| name.to_owned())
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ask {
    pub ticket: [u8; 32],
    nonce: [u8; 32],
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shown {
    controller: [u8; 32],
    signature: Vec<u8>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Claim {
    secret: [u8; 32],
    pub key: [u8; 32],
    /// The device's WireGuard public key.
    pub peer: Option<String>,
    pub name: String,
    signature: Vec<u8>,
}
impl Drop for Claim {
    fn drop(&mut self) {
        self.secret.zeroize();
    }
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Claimed {
    nonce: [u8; 32],
    signature: Vec<u8>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PickUp {
    pub ticket: [u8; 32],
    signature: Vec<u8>,
}
#[derive(Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case", deny_unknown_fields)]
pub enum Answer {
    Waiting,
    Declined,
    /// The invitation's own encoding; it carries its secret.
    Approved {
        invitation: String,
    },
}

// ── the box's half ──────────────────────────────────────────────────────────

impl Ask {
    pub fn answer(&self, controller: &Identity) -> Result<Shown> {
        Ok(Shown {
            controller: controller.public_key().to_bytes(),
            signature: sign(controller, b"ticket shown", &(self.ticket, self.nonce))?,
        })
    }
}
impl Claim {
    pub fn ticket(&self) -> [u8; 32] {
        id_of(&self.secret)
    }
    /// Whether the key itself signed this claim, for this box, with this
    /// tunnel key and this name.
    pub fn verify(&self, controller: &Identity) -> Result<()> {
        ensure!(
            device_name(&self.name).as_deref() == Some(self.name.as_str())
                && self.key != controller.public_key().to_bytes(),
            "invalid claim"
        );
        let said = (
            controller.public_key().to_bytes(),
            self.ticket(),
            self.key,
            &self.peer,
            &self.name,
        );
        check(&self.key, b"ticket claim", &said, &self.signature)
    }
    /// The box draws the nonce here, once it has the key.
    pub fn accept(&self, controller: &Identity) -> Result<(Claimed, [u8; 32])> {
        let mut nonce = [0; 32];
        OsRng.fill_bytes(&mut nonce);
        let said = (self.ticket(), self.key, &self.peer, nonce);
        let signature = sign(controller, b"ticket claimed", &said)?;
        Ok((Claimed { nonce, signature }, nonce))
    }
}
impl PickUp {
    pub fn verify(&self, controller: &Identity, key: &[u8; 32], nonce: &[u8; 32]) -> Result<()> {
        let said = (controller.public_key().to_bytes(), self.ticket, nonce);
        check(key, b"ticket pick up", &said, &self.signature)
    }
}

// ── the phone's half ────────────────────────────────────────────────────────

/// Asked, the box's key not yet proved.
pub struct Asking {
    ticket: Ticket,
    nonce: [u8; 32],
}
/// Claimed, the nonce not yet heard.
pub struct Claiming {
    ticket: [u8; 32],
    controller: [u8; 32],
    peer: Option<String>,
}
/// Waiting for the owner. `digits` is what the person compares.
pub struct Waiting {
    pub digits: String,
    pub pick_up: PickUp,
}

impl Ticket {
    pub fn ask(self) -> (Ask, Asking) {
        let mut nonce = [0; 32];
        OsRng.fill_bytes(&mut nonce);
        let ask = Ask {
            ticket: self.id(),
            nonce,
        };
        let asking = Asking {
            ticket: self,
            nonce,
        };
        (ask, asking)
    }
}
impl Asking {
    /// Releases the secret only to the holder of the key the QR named.
    pub fn claim(
        self,
        id: &Identity,
        shown: &Shown,
        peer: Option<String>,
        name: String,
    ) -> Result<(Claim, Claiming)> {
        let ticket = self.ticket.id();
        ensure!(digest(&shown.controller) == self.ticket.pin, "another box");
        check(
            &shown.controller,
            b"ticket shown",
            &(ticket, self.nonce),
            &shown.signature,
        )?;
        let key = id.public_key().to_bytes();
        let said = (shown.controller, ticket, key, &peer, &name);
        let signature = sign(id, b"ticket claim", &said)?;
        let claiming = Claiming {
            ticket,
            controller: shown.controller,
            peer: peer.clone(),
        };
        Ok((
            Claim {
                secret: *self.ticket.secret,
                key,
                peer,
                name,
                signature,
            },
            claiming,
        ))
    }
}
impl Claiming {
    pub fn wait(self, id: &Identity, claimed: &Claimed) -> Result<Waiting> {
        let key = id.public_key().to_bytes();
        let said = (self.ticket, key, &self.peer, claimed.nonce);
        check(
            &self.controller,
            b"ticket claimed",
            &said,
            &claimed.signature,
        )?;
        let said = (self.controller, self.ticket, claimed.nonce);
        Ok(Waiting {
            digits: pairing_code(&self.controller, &key, &claimed.nonce),
            pick_up: PickUp {
                ticket: self.ticket,
                signature: sign(id, b"ticket pick up", &said)?,
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ticket(controller: &Identity) -> Ticket {
        Ticket::new("https://box.example.org", controller).unwrap()
    }
    fn claimed(controller: &Identity, phone: &Identity) -> (Claim, Claiming) {
        let (ask, asking) = ticket(controller).ask();
        let shown = ask.answer(controller).unwrap();
        asking
            .claim(phone, &shown, Some("peer".into()), "Phone".into())
            .unwrap()
    }

    #[test]
    fn the_link_says_the_box_and_the_secret_and_nothing_else_parses() {
        let controller = Identity::generate();
        let t = ticket(&controller);
        let link = t.link().unwrap();
        let read = Ticket::parse(&format!(" {}\n", *link)).unwrap();
        assert!(read.id() == t.id() && read.app == t.app && read.pin == t.pin);
        assert_eq!(format_fingerprint(&t.pin), controller.fingerprint());
        for app in [
            "http://box",
            "https://",
            "https://a/b",
            "https://u@a",
            "https://a?b",
            "https://a#b",
            "https://a:0",
            "https://a:x",
        ] {
            assert!(Ticket::new(app, &controller).is_err(), "{app}");
        }
        assert!(Ticket::new("https://box:8443", &controller).is_ok());
        let old = URL_SAFE_NO_PAD.encode(r#"{"v":1,"app":"https://a","pin":"","secret":""}"#);
        for bad in [
            "",
            "daedalus://pair?p=",
            "https://a",
            &format!("{PREFIX}{old}"),
        ] {
            assert!(Ticket::parse(bad).is_err());
        }
    }

    #[test]
    fn both_sides_show_the_same_digits_and_only_the_claimer_picks_up() {
        let (controller, phone) = (Identity::generate(), Identity::generate());
        let (claim, claiming) = claimed(&controller, &phone);
        claim.verify(&controller).unwrap();
        let (answer, nonce) = claim.accept(&controller).unwrap();
        let waiting = claiming.wait(&phone, &answer).unwrap();
        let key = phone.public_key().to_bytes();
        assert_eq!(
            waiting.digits,
            pairing_code(&controller.public_key().to_bytes(), &key, &nonce)
        );
        waiting.pick_up.verify(&controller, &key, &nonce).unwrap();
        let other = Identity::generate().public_key().to_bytes();
        assert!(waiting.pick_up.verify(&controller, &other, &nonce).is_err());
        assert!(waiting.pick_up.verify(&controller, &key, &[9; 32]).is_err());
    }

    #[test]
    fn the_secret_stays_until_the_named_box_proves_its_key() {
        let (controller, other, phone) = (
            Identity::generate(),
            Identity::generate(),
            Identity::generate(),
        );
        let (ask, asking) = ticket(&controller).ask();
        let shown = ask.answer(&other).unwrap();
        assert!(asking
            .claim(&phone, &shown, Some("p".into()), "n".into())
            .is_err());
        // The right key, over another question.
        let (_, asking) = ticket(&controller).ask();
        let shown = ask.answer(&controller).unwrap();
        assert!(asking
            .claim(&phone, &shown, Some("p".into()), "n".into())
            .is_err());
    }

    #[test]
    fn a_claim_is_its_keys_own_and_for_this_box() {
        let (controller, phone) = (Identity::generate(), Identity::generate());
        let change: [fn(&mut Claim); 4] = [
            |c| c.key = Identity::generate().public_key().to_bytes(),
            |c| c.peer = None,
            |c| c.name = "Other".into(),
            |c| c.secret = [1; 32],
        ];
        for f in change {
            let (mut claim, _) = claimed(&controller, &phone);
            f(&mut claim);
            assert!(claim.verify(&controller).is_err());
        }
        let (claim, claiming) = claimed(&controller, &phone);
        let other = Identity::generate();
        assert!(claim.verify(&other).is_err());
        let (forged, _) = claim.accept(&other).unwrap();
        assert!(claiming.wait(&phone, &forged).is_err());
    }

    #[test]
    fn a_name_is_one_plain_line() {
        assert_eq!(device_name(" Ana’s iPhone "), Some("Ana’s iPhone".into()));
        assert_eq!(device_name("a\u{202e}b\n\u{200b}c"), Some("abc".into()));
        assert_eq!(device_name("\u{200b} \n"), None);
        assert_eq!(visible("\u{202e}Ana’s\u{200b} Mac "), "Ana’s Mac");
        assert_eq!(device_name(&"é".repeat(80)).unwrap().chars().count(), 64);
    }
}
