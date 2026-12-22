//! Linux endpoint boundary. The host config supplies paths, the reviewed
//! writer generation and the controller identity. Each call independently
//! checks the outside record and holds both locks through the entire action.
//! A failure does not fall back to local transport or a previous decision.
use super::{
    grants::{Link, MachineMessage},
    *,
};
use crate::{controller::authority::Authority, node::enroll::Remote};
use daedalus_controller_core::operations::{Catalog, Endpoint};
use daedalus_core::invitation::Receipt;
use daedalus_store::ownership::{enrollment::grants::manager::Record, Executor};
use std::{
    path::Path,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub struct Host<'a> {
    pub authority: &'a Path,
    pub witness: &'a Path,
    pub identity: &'a Identity,
    pub generation: i64,
    pub store: &'a mut Store,
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|v| i64::try_from(v.as_secs()).ok())
        .unwrap_or(-1)
}

impl Host<'_> {
    pub(super) fn run<T>(
        &mut self,
        action: impl FnOnce(&mut Controller, i64) -> Result<T>,
    ) -> Result<T> {
        let a = Authority::load(self.authority, self.identity)?;
        let fence = a.fence(Executor::Rust, self.generation);
        self.store
            .witnessed_enrollment(self.witness, fence, |store| {
                let at = now();
                ensure!(at >= 0, "invalid enrollment clock");
                action(
                    &mut Controller {
                        store,
                        identity: self.identity,
                        fence,
                        site: &a.site,
                    },
                    at,
                )
            })
    }

    pub(crate) fn inspect<T>(
        &mut self,
        action: impl FnOnce(&mut Controller, i64) -> Result<T>,
    ) -> Result<T> {
        let a = Authority::load(self.authority, self.identity)?;
        let fence = a.fence(Executor::Rust, self.generation);
        self.store
            .with_current_sessions(self.witness, fence, |store| {
                let at = now();
                ensure!(at >= 0, "invalid enrollment clock");
                action(
                    &mut Controller {
                        store,
                        identity: self.identity,
                        fence,
                        site: &a.site,
                    },
                    at,
                )
            })
    }

    pub fn issue(&mut self, session: &[u8; 32], approval: Approval) -> Result<Invitation> {
        self.run(|c, at| c.issue(session, approval, at))
    }
    pub fn cancel(&mut self, session: &[u8; 32], locator: &[u8; 32]) -> Result<()> {
        self.run(|c, at| {
            c.store
                .cancel_invitation(c.fence, locator, session, at, TIMING)
        })
    }
    pub fn challenge(&mut self, hello: Hello, purpose: Purpose) -> Result<Challenge> {
        self.run(|c, at| c.challenge(hello, purpose, at))
    }
    pub fn redeem_local(&mut self, proof: Proof, purpose: Purpose) -> Result<Receipt<()>> {
        self.run(|c, at| {
            let p = c.redeem(proof, purpose, at)?;
            c.enroll_local(p, now)
        })
    }
    /// Provider must tag the disabled peer with the exchange before
    /// enabling it, then verify confinement and key by readback.
    pub fn redeem_remote(
        &mut self,
        proof: Proof,
        purpose: Purpose,
        configure: impl FnOnce(&[u8; 32], &str) -> Result<Remote>,
    ) -> Result<Receipt<Remote>> {
        self.run(|c, at| {
            let p = c.redeem(proof, purpose, at)?;
            c.enroll_remote(p, now, configure)
        })
    }
    pub fn open_link(&mut self, verified_key: [u8; 32], purpose: Purpose) -> Result<Link> {
        self.inspect(|c, at| c.open_link(verified_key, purpose, at))
    }
    pub fn machine_message(
        &mut self,
        link: &Link,
        subject: &[u8; 32],
        message: MachineMessage,
    ) -> Result<()> {
        self.inspect(|c, at| c.machine_message(link, subject, message, at))
    }
    pub fn issue_device(
        &mut self,
        session: &[u8; 32],
        approval: Approval,
        level: Level,
        name: &str,
    ) -> Result<Invitation> {
        self.run(|c, at| c.issue_device(session, approval, level, name, at))
    }
    pub fn set_level(
        &mut self,
        session: &[u8; 32],
        exchange: &[u8; 32],
        level: Level,
    ) -> Result<()> {
        self.run(|c, at| c.set_level(session, exchange, level, at))
    }
    /// Every open grant, for a live owner session.
    pub fn grants(&mut self, session: &[u8; 32]) -> Result<Vec<Record>> {
        self.inspect(|c, at| c.store.owner_grants(&c.authority(), session, at, TIMING))
    }
    pub fn phone_operation(
        &mut self,
        link: &Link,
        catalog: &Catalog,
        endpoint: &Endpoint,
        op: &str,
    ) -> Result<i64> {
        self.inspect(|c, at| c.phone_operation(link, catalog, endpoint, op, at))
    }
    pub fn revoke(&mut self, session: &[u8; 32], exchange: &[u8; 32]) -> Result<()> {
        self.run(|c, at| c.revoke_enrollment(session, exchange, at))
    }
    /// The key and exchange a live machine link was admitted under, and the
    /// WireGuard key it sent over that link.
    pub(in crate::controller) fn machine_tunnel(
        &mut self,
        key: &[u8; 32],
        exchange: &[u8; 32],
        peer: &str,
        provider: &crate::controller::vpn::Provider,
    ) -> Result<Remote> {
        // The machine waits 8 s for its answer. Taking the old peer away and
        // making the new one share them, and an answer nobody waits for is
        // none: the next request takes that peer away first.
        let until = Instant::now() + Duration::from_secs(8);
        self.run(|c, at| {
            let link = c.open_link(*key, Purpose::Machine, at)?;
            ensure!(link.exchange() == *exchange, "obsolete machine enrollment");
            c.machine_tunnel(
                &link,
                peer,
                at,
                |exchange, old| provider.remove_by(until, exchange, old),
                |exchange, peer| {
                    let remote = provider.provision_by(until, Purpose::Machine, exchange, peer)?;
                    ensure!(Instant::now() < until, "late VPN readback");
                    Ok(remote)
                },
            )
        })
    }
    /// The provider must confirm ownership by exchange and key before
    /// deletion. A duplicate key on a legacy profile must remain untouched.
    pub fn reconcile(
        &mut self,
        remove_and_confirm: impl FnMut(&[u8; 32], &str) -> Result<()>,
    ) -> Result<usize> {
        self.run(|c, _| c.reconcile_enrollments(remove_and_confirm))
    }
}

impl Host<'_> {
    /// Only the TLS peer's proved key and the exchange captured at admission.
    /// The worker confirms any pending VPN cleanup independently.
    pub(in crate::controller) fn leave_device(
        &mut self,
        key: &[u8; 32],
        exchange: &[u8; 32],
    ) -> Result<()> {
        self.run(|c, at| c.store.leave_device(&c.authority(), key, exchange, at))
    }
}
