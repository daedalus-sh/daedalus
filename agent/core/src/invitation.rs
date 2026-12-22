//! Enrollment over a confidential transport. Discovery can suggest a host,
//! never a pin. Only the invitation locator and public keys precede the
//! controller's signed challenge. No credential-bearing type implements Debug.
use crate::identity::{digest, Identity};
use anyhow::{ensure, Result};
use ed25519_dalek::{Signature, Signer, VerifyingKey};
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zeroize::{Zeroize, Zeroizing};

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Purpose {
    Machine,
    Device,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scope {
    pub site: String,
    pub epoch: String,
    pub generation: i64,
    pub person: i64,
    pub role: String,
    pub purpose: Purpose,
    pub key: [u8; 32],
    pub remote: bool,
    pub expires: i64,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Invitation {
    secret: [u8; 16],
    pin: [u8; 32],
    scope: Scope,
}
impl Drop for Invitation {
    fn drop(&mut self) {
        self.secret.zeroize()
    }
}
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hello {
    pub locator: [u8; 32],
    pub scope: Scope,
    pub peer: Option<String>,
    client_nonce: [u8; 32],
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Challenge {
    pub hello: Hello,
    pub controller: [u8; 32],
    nonce: [u8; 32],
    signature: Vec<u8>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Proof {
    pub challenge: Challenge,
    secret: [u8; 16],
    signature: Vec<u8>,
}
impl Drop for Proof {
    fn drop(&mut self) {
        self.secret.zeroize()
    }
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Receipt<T> {
    body: T,
    signature: Vec<u8>,
}

fn hash(label: &[u8], value: &impl Serialize) -> Result<[u8; 32]> {
    let mut h = Sha256::new();
    h.update(b"daedalus enrollment v1\0");
    h.update(label);
    h.update([0]);
    h.update(Zeroizing::new(serde_json::to_vec(value)?).as_slice());
    Ok(h.finalize().into())
}
pub(crate) fn sign(id: &Identity, domain: &[u8], value: &impl Serialize) -> Result<Vec<u8>> {
    let mut bytes = b"daedalus enrollment signature v1\0".to_vec();
    bytes.extend(hash(domain, value)?);
    Ok(id.signing_key().sign(&bytes).to_bytes().to_vec())
}
pub(crate) fn check(
    key: &[u8; 32],
    domain: &[u8],
    value: &impl Serialize,
    sig: &[u8],
) -> Result<()> {
    let mut bytes = b"daedalus enrollment signature v1\0".to_vec();
    bytes.extend(hash(domain, value)?);
    VerifyingKey::from_bytes(key)?.verify_strict(&bytes, &Signature::from_slice(sig)?)?;
    Ok(())
}
impl Invitation {
    /// Site supplied by the owner via the confidential invitation channel.
    /// Discovery supplies only an address.
    pub fn site(&self) -> &str {
        &self.scope.site
    }
    pub fn new(controller: &Identity, scope: Scope) -> Self {
        let mut secret = [0; 16];
        OsRng.fill_bytes(&mut secret);
        Self {
            secret,
            pin: digest(controller.public_key().as_bytes()),
            scope,
        }
    }
    pub fn locator(&self) -> [u8; 32] {
        Sha256::digest(self.secret).into()
    }
    pub fn binding(&self) -> Result<[u8; 32]> {
        hash(b"invitation", &(self.pin, &self.scope))
    }
    pub fn encode(&self) -> Result<Zeroizing<String>> {
        Ok(Zeroizing::new(serde_json::to_string(self)?))
    }
    pub fn begin(
        self,
        id: &Identity,
        purpose: Purpose,
        site: &str,
        pin: Option<&[u8; 32]>,
        peer: Option<String>,
        now: i64,
    ) -> Result<Attempt> {
        ensure!(
            self.scope.site == site
                && !site.is_empty()
                && self.scope.purpose == purpose
                && self.scope.key == id.public_key().to_bytes()
                && self.scope.remote == peer.is_some()
                && pin.is_none_or(|p| p == &self.pin)
                && now < self.scope.expires,
            "invitation refused"
        );
        let mut client_nonce = [0; 32];
        OsRng.fill_bytes(&mut client_nonce);
        let hello = Hello {
            locator: self.locator(),
            scope: self.scope.clone(),
            peer,
            client_nonce,
        };
        Ok(Attempt {
            invite: self,
            hello,
        })
    }
}
pub struct Attempt {
    invite: Invitation,
    hello: Hello,
}
pub struct Pending {
    controller: [u8; 32],
    exchange: [u8; 32],
    expires: i64,
}
impl Attempt {
    /// For a phone, the digest of a fresh random capability is also the
    /// client nonce. The signed challenge and possession proof cover it.
    /// Bind before transmitting hello. The bearer never enters the exchange.
    pub fn bind_device_token(&mut self, token_digest: [u8; 32]) -> Result<()> {
        ensure!(
            self.hello.scope.purpose == Purpose::Device && token_digest != [0; 32],
            "invalid device token binding"
        );
        self.hello.client_nonce = token_digest;
        Ok(())
    }

    pub fn hello(&self) -> Hello {
        self.hello.clone()
    }
    pub fn prove(self, id: &Identity, challenge: Challenge, now: i64) -> Result<(Proof, Pending)> {
        ensure!(
            self.hello == challenge.hello
                && self.hello.scope.key == id.public_key().to_bytes()
                && digest(&challenge.controller) == self.invite.pin,
            "untrusted challenge"
        );
        challenge.verify(now)?;
        let exchange = challenge.exchange()?;
        let signature = sign(id, b"possession", &exchange)?;
        let pending = Pending {
            controller: challenge.controller,
            exchange,
            expires: self.hello.scope.expires,
        };
        Ok((
            Proof {
                challenge,
                secret: self.invite.secret,
                signature,
            },
            pending,
        ))
    }
}
impl Hello {
    /// Only a verified device exchange can bind its digest to a grant.
    /// A machine nonce never authorizes a phone request.
    pub fn device_token_digest(&self) -> Option<[u8; 32]> {
        (self.scope.purpose == Purpose::Device && self.client_nonce != [0; 32])
            .then_some(self.client_nonce)
    }

    pub fn binding(&self, controller: &Identity) -> Result<[u8; 32]> {
        hash(
            b"invitation",
            &(digest(controller.public_key().as_bytes()), &self.scope),
        )
    }
    pub fn challenge(self, controller: &Identity) -> Result<Challenge> {
        let mut nonce = [0; 32];
        OsRng.fill_bytes(&mut nonce);
        let signature = sign(controller, b"challenge", &(&self, nonce))?;
        Ok(Challenge {
            hello: self,
            controller: controller.public_key().to_bytes(),
            nonce,
            signature,
        })
    }
}
impl Challenge {
    pub fn exchange(&self) -> Result<[u8; 32]> {
        hash(b"exchange", self)
    }
    fn verify(&self, now: i64) -> Result<()> {
        ensure!(now < self.hello.scope.expires, "expired invitation");
        check(
            &self.controller,
            b"challenge",
            &(&self.hello, self.nonce),
            &self.signature,
        )
    }
}
impl Proof {
    pub fn verify(&self, controller: &Identity, now: i64) -> Result<()> {
        let ch = &self.challenge;
        ensure!(
            ch.controller == controller.public_key().to_bytes()
                && ch.hello.locator == <[u8; 32]>::from(Sha256::digest(self.secret)),
            "wrong invitation"
        );
        ch.verify(now)?;
        check(
            &ch.hello.scope.key,
            b"possession",
            &ch.exchange()?,
            &self.signature,
        )
    }
    pub fn receipt<T: Serialize>(&self, controller: &Identity, body: T) -> Result<Receipt<T>> {
        let signature = sign(controller, b"receipt", &(self.challenge.exchange()?, &body))?;
        Ok(Receipt { body, signature })
    }
}
impl Pending {
    pub fn accept<T: Serialize>(self, receipt: Receipt<T>, now: i64) -> Result<(String, T)> {
        ensure!(now < self.expires, "expired exchange");
        check(
            &self.controller,
            b"receipt",
            &(self.exchange, &receipt.body),
            &receipt.signature,
        )?;
        Ok((crate::identity::fingerprint(&self.controller), receipt.body))
    }
}

#[cfg(test)]
mod device_bindings {
    use super::*;

    #[test]
    fn only_a_device_can_bind_an_authenticated_digest() {
        let controller = Identity::generate();
        let client = Identity::generate();
        for purpose in [Purpose::Machine, Purpose::Device] {
            let scope = Scope {
                site: "site".into(),
                epoch: "epoch".into(),
                generation: 1,
                person: 1,
                role: "member".into(),
                purpose,
                key: client.public_key().to_bytes(),
                remote: false,
                expires: 20,
            };
            let mut attempt = Invitation::new(&controller, scope)
                .begin(&client, purpose, "site", None, None, 1)
                .unwrap();
            assert!(attempt.bind_device_token([0; 32]).is_err());
            if purpose == Purpose::Machine {
                assert!(attempt.bind_device_token([1; 32]).is_err());
                assert!(attempt.hello().device_token_digest().is_none());
                continue;
            }
            attempt.bind_device_token([1; 32]).unwrap();
            let challenge = attempt.hello().challenge(&controller).unwrap();
            let (mut proof, _) = attempt.prove(&client, challenge, 2).unwrap();
            proof.verify(&controller, 3).unwrap();
            assert!(proof.challenge.hello.device_token_digest() == Some([1; 32]));
            proof.challenge.hello.client_nonce = [2; 32];
            assert!(proof.verify(&controller, 3).is_err());
        }
    }
}
