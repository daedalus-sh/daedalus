//! Controller side of a one-use invitation. No network listener or implicit
//! authority. The caller supplies the outside epoch and currently owned fence,
//! never a generation, clock, session or site read from the request body.
use anyhow::{ensure, Result};
use daedalus_core::{
    identity::Identity,
    invitation::{Challenge, Hello, Invitation, Proof, Purpose, Scope},
};
use daedalus_people::TIMING;
use daedalus_store::{
    ownership::{
        enrollment::{
            grants::devices::Level,
            invitations::{Consent, Reservation},
        },
        Fence,
    },
    people::Role,
    Store,
};

#[cfg(target_os = "linux")]
pub mod cleanup;
pub mod grants;
#[cfg(target_os = "linux")]
pub mod host;
#[cfg(target_os = "linux")]
pub mod issuance;
pub mod tickets;

pub struct Controller<'a> {
    pub store: &'a mut Store,
    pub identity: &'a Identity,
    pub fence: Fence<'a>,
    pub site: &'a str,
}

/// Confirmed in a signed-in owner session. Only a full public key is accepted.
pub struct Approval {
    pub person: i64,
    pub role: Role,
    pub purpose: Purpose,
    pub key: [u8; 32],
    pub remote: bool,
}

/// Proof of possession, not a service grant or a browser credential.
pub struct Proven {
    proof: Proof,
}
impl Proven {
    pub fn subject(&self) -> &Scope {
        &self.proof.challenge.hello.scope
    }
    pub fn tunnel_peer(&self) -> Option<&str> {
        self.proof.challenge.hello.peer.as_deref()
    }
    pub fn receipt<T: serde::Serialize>(
        self,
        controller: &Identity,
        body: T,
    ) -> Result<daedalus_core::invitation::Receipt<T>> {
        self.proof.receipt(controller, body)
    }
}
/// A WireGuard key in its one spelling, and not the application key again.
fn check_peer(peer: &str, key: &[u8; 32]) -> Result<()> {
    ensure!(peer.len() == 44, "invalid tunnel peer");
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        use daedalus_core::tunnel::{parse_wg_key, wg_key};
        let bytes = parse_wg_key(peer).map_err(|_| anyhow::anyhow!("invalid tunnel peer"))?;
        ensure!(
            wg_key(&bytes) == *peer && bytes != [0; 32] && bytes != *key,
            "invalid tunnel peer"
        );
    }
    Ok(())
}
impl Controller<'_> {
    pub fn issue(
        &mut self,
        session: &[u8; 32],
        approval: Approval,
        now: i64,
    ) -> Result<Invitation> {
        self.issue_with(session, approval, None, now)
    }
    /// An invitation for a phone, with the level and the name its owner
    /// approved. They take force with its grant and never before.
    pub fn issue_device(
        &mut self,
        session: &[u8; 32],
        approval: Approval,
        level: Level,
        name: &str,
        now: i64,
    ) -> Result<Invitation> {
        ensure!(approval.purpose == Purpose::Device, "not a device");
        self.issue_with(session, approval, Some((level, name)), now)
    }
    fn issue_with(
        &mut self,
        session: &[u8; 32],
        approval: Approval,
        device: Option<(Level, &str)>,
        now: i64,
    ) -> Result<Invitation> {
        ensure!(
            !self.site.is_empty()
                && self.site.len() <= 256
                && !ed25519_dalek::VerifyingKey::from_bytes(&approval.key)?.is_weak()
                && approval.key != self.identity.public_key().to_bytes(),
            "invalid enrollment identity"
        );
        let expires = now
            .checked_add(600)
            .ok_or_else(|| anyhow::anyhow!("invalid clock"))?;
        let scope = Scope {
            site: self.site.into(),
            epoch: self.fence.epoch.into(),
            generation: self.fence.generation,
            person: approval.person,
            role: approval.role.name().into(),
            purpose: approval.purpose,
            key: approval.key,
            remote: approval.remote,
            expires,
        };
        let invite = Invitation::new(self.identity, scope);
        self.store.issue_invitation(
            self.fence,
            &invite.locator(),
            &invite.binding()?,
            Consent {
                device,
                key: &approval.key,
                session,
                person: approval.person,
                role: approval.role.name(),
                expires,
            },
            now,
            TIMING,
        )?;
        Ok(invite)
    }

    fn check(&self, h: &Hello, purpose: Purpose) -> Result<()> {
        ensure!(
            h.scope.site == self.site
                && h.scope.epoch == self.fence.epoch
                && h.scope.generation == self.fence.generation
                && h.scope.purpose == purpose
                && h.scope.remote == h.peer.is_some(),
            "wrong enrollment authority or purpose"
        );
        if let Some(peer) = &h.peer {
            check_peer(peer, &h.scope.key)?;
        }
        Ok(())
    }

    pub fn challenge(&mut self, hello: Hello, purpose: Purpose, now: i64) -> Result<Challenge> {
        self.check(&hello, purpose)?;
        let challenge = hello.challenge(self.identity)?;
        let hello = &challenge.hello;
        self.store.reserve_invitation(
            self.fence,
            Reservation {
                locator: &hello.locator,
                binding: &hello.binding(self.identity)?,
                exchange: &challenge.exchange()?,
            },
            now,
            TIMING,
        )?;
        Ok(challenge)
    }

    pub fn redeem(&mut self, proof: Proof, purpose: Purpose, now: i64) -> Result<Proven> {
        let hello = &proof.challenge.hello;
        self.check(hello, purpose)?;
        self.store.spend_invitation(
            self.fence,
            Reservation {
                locator: &hello.locator,
                binding: &hello.binding(self.identity)?,
                exchange: &proof.challenge.exchange()?,
            },
            now,
            TIMING,
        )?;
        proof.verify(self.identity, now)?;
        Ok(Proven { proof })
    }
}
#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
mod tests;
