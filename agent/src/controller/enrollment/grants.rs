//! Join only after proof of possession. The link adapter supplies the full
//! application key proved by the handshake. A link is a reference to one
//! enrollment, never cached permission. Every use needs the current authority.
use super::*;
use crate::node::enroll::Remote;
use daedalus_controller_core::operations::{Access, Catalog, Endpoint, Mode};
use daedalus_core::invitation::Receipt;
use daedalus_store::ownership::enrollment::grants::{Authority, Claim, Grant};

pub struct Link {
    key: [u8; 32],
    exchange: [u8; 32],
    purpose: Purpose,
}
impl Link {
    pub fn exchange(&self) -> [u8; 32] {
        self.exchange
    }
}

fn purpose_name(p: Purpose) -> &'static str {
    match p {
        Purpose::Machine => "machine",
        Purpose::Device => "device",
    }
}

/// The only accepted machine subjects are the machine itself. This check
/// gives no right to act as a person, run a service, or start assigned work
/// without checking the assignment and local policy separately.
pub enum MachineMessage {
    Report,
    AcknowledgePolicy,
    AcceptAssignment,
    DeclineAssignment,
}

fn phone_access(catalog: &Catalog, endpoint: &Endpoint, op: &str) -> Result<(Access, Mode)> {
    ensure!(
        matches!(endpoint, Endpoint::Phone { .. }),
        "not a phone route"
    );
    let mode = catalog
        .lookup(endpoint, op)
        .ok_or_else(|| anyhow::anyhow!("unknown device operation"))?
        .mode;
    let access = catalog
        .access(op)
        .filter(|a| *a != Access::SignIn)
        .ok_or_else(|| anyhow::anyhow!("invalid device access"))?;
    Ok((access, mode))
}

/// Whether a device of `role` at `level` may ask `op` of `endpoint`.
pub(crate) fn admits(
    catalog: &Catalog,
    endpoint: &Endpoint,
    op: &str,
    role: Role,
    level: Option<Level>,
) -> Result<()> {
    let (access, mode) = phone_access(catalog, endpoint, op)?;
    ensure!(within(level, mode), "level refused");
    ensure!(
        matches!(
            (access, role),
            (Access::Owner, Role::Owner) | (Access::OwnProfile, Role::Owner | Role::Member)
        ),
        "role refused"
    );
    Ok(())
}

/// A level is read against the catalog compiled into this controller, at
/// every use: a read added later is inside "look", a write never is.
fn within(level: Option<Level>, mode: Mode) -> bool {
    match level {
        Some(Level::Act) => true,
        Some(Level::Look) => mode == Mode::Read,
        None => false,
    }
}

impl<'a> Controller<'a> {
    pub(super) fn authority(&self) -> Authority<'a> {
        Authority {
            epoch: self.epoch,
            site: self.site,
            controller: self.identity.public_key().to_bytes(),
        }
    }

    fn provision<T: serde::Serialize>(
        &mut self,
        p: Proven,
        mut clock: impl FnMut() -> i64,
        perform: impl FnOnce(Option<&str>) -> Result<T>,
    ) -> Result<Receipt<T>> {
        let ch = &p.proof.challenge;
        let subject = p.subject();
        self.check(&ch.hello, subject.purpose)?;
        let now = clock();
        p.proof.verify(self.identity, now)?;
        let c = Claim {
            exchange: ch.exchange()?,
            binding: ch.hello.binding(self.identity)?,
            key: subject.key,
            purpose: purpose_name(subject.purpose),
            device_digest: ch.hello.device_token_digest(),
            peer: p.tunnel_peer(),
        };
        self.store
            .prepare_enrollment(&self.authority(), &c, now, TIMING)?;
        // No store transaction across VPN work. Any uncertain effect stays
        // discoverable after a crash. Do not retry an external create.
        let body = perform(c.peer)?;
        self.store
            .activate_enrollment(&self.authority(), &c, clock(), TIMING)?;
        p.receipt(self.identity, body)
    }

    pub fn enroll_local(&mut self, p: Proven, clock: impl FnMut() -> i64) -> Result<Receipt<()>> {
        ensure!(p.tunnel_peer().is_none(), "remote enrollment requires VPN");
        self.provision(p, clock, |_| Ok(()))
    }

    /// The serialized provider adapter must read back the configured peer
    /// and confinement before returning. A mismatched peer never gets a
    /// receipt or an application grant.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    pub fn enroll_remote(
        &mut self,
        p: Proven,
        clock: impl FnMut() -> i64,
        configure: impl FnOnce(&[u8; 32], &str) -> Result<crate::node::enroll::Remote>,
    ) -> Result<Receipt<crate::node::enroll::Remote>> {
        ensure!(p.tunnel_peer().is_some(), "local enrollment forbids VPN");
        let exchange = p.proof.challenge.exchange()?;
        self.provision(p, clock, |peer| {
            let key = peer.ok_or_else(|| anyhow::anyhow!("missing peer"))?;
            let remote = configure(&exchange, key)?;
            ensure!(
                remote.peer.client_public_key == key,
                "provider returned another peer"
            );
            Ok(remote)
        })
    }

    /// The adapter must obtain this key from the authenticated application
    /// handshake. Never accept a key field from an operation's body.
    pub fn open_link(
        &mut self,
        verified_key: [u8; 32],
        purpose: Purpose,
        now: i64,
    ) -> Result<Link> {
        let g = self.store.current_enrollment(
            &self.authority(),
            &verified_key,
            purpose_name(purpose),
            now,
        )?;
        Ok(Link {
            key: verified_key,
            exchange: g.exchange,
            purpose,
        })
    }

    fn current(&mut self, link: &Link, now: i64) -> Result<Grant> {
        let g = self.store.current_enrollment(
            &self.authority(),
            &link.key,
            purpose_name(link.purpose),
            now,
        )?;
        ensure!(g.exchange == link.exchange, "obsolete enrollment");
        Ok(g)
    }

    pub fn machine_message(
        &mut self,
        link: &Link,
        subject: &[u8; 32],
        _message: MachineMessage,
        now: i64,
    ) -> Result<()> {
        ensure!(
            link.purpose == Purpose::Machine && subject == &link.key,
            "wrong machine"
        );
        self.current(link, now)?;
        Ok(())
    }

    /// An owner's new choice for one phone, in force at its next request.
    pub fn set_level(
        &mut self,
        session: &[u8; 32],
        exchange: &[u8; 32],
        level: Level,
        now: i64,
    ) -> Result<()> {
        self.store
            .set_device_level(&self.authority(), session, exchange, level, now, TIMING)
    }

    /// The key and the grant behind a device's token, allowed `op` now.
    pub fn device_operation(
        &mut self,
        digest: &[u8; 32],
        catalog: &Catalog,
        endpoint: &Endpoint,
        op: &str,
        now: i64,
    ) -> Result<([u8; 32], [u8; 32])> {
        let (key, exchange) = self.store.device_subject(self.epoch, digest)?;
        let link = Link {
            key,
            exchange,
            purpose: Purpose::Device,
        };
        self.phone_operation(&link, catalog, endpoint, op, now)?;
        Ok((key, exchange))
    }

    /// Return only the subject id, never a browser session. Own-profile
    /// handlers must derive their target from this result.
    pub fn phone_operation(
        &mut self,
        link: &Link,
        catalog: &Catalog,
        endpoint: &Endpoint,
        op: &str,
        now: i64,
    ) -> Result<i64> {
        ensure!(link.purpose == Purpose::Device, "not a paired device");
        let g = self.current(link, now)?;
        admits(catalog, endpoint, op, g.role, g.level)?;
        Ok(g.person)
    }

    pub fn revoke_enrollment(
        &mut self,
        session: &[u8; 32],
        exchange: &[u8; 32],
        now: i64,
    ) -> Result<()> {
        self.store
            .revoke_enrollment(&self.authority(), session, exchange, now, TIMING)
    }

    /// A tunnel for a machine already approved, asked for over its own link:
    /// `link` is that link's, `peer` the WireGuard key the machine made.
    /// The peer is written on the grant before the provider is asked, so a
    /// crash leaves nothing a withdrawal cannot remove. A peer already held
    /// (an answer that was lost) goes first, confirmed.
    pub fn machine_tunnel(
        &mut self,
        link: &Link,
        peer: &str,
        now: i64,
        remove_and_confirm: impl FnOnce(&[u8; 32], &str) -> Result<()>,
        configure: impl FnOnce(&[u8; 32], &str) -> Result<Remote>,
    ) -> Result<Remote> {
        ensure!(link.purpose == Purpose::Machine, "not a machine");
        // Before it is written: no provider could ever take a key that is
        // none away again.
        check_peer(peer, &link.key)?;
        self.current(link, now)?;
        let a = self.authority();
        let held = self.store.machine_peer(&a, &link.exchange, &link.key)?;
        if let Some(old) = held.as_deref() {
            remove_and_confirm(&link.exchange, old)?;
        }
        self.store
            .set_machine_peer(&a, &link.exchange, &link.key, held.as_deref(), peer, now)?;
        let remote = configure(&link.exchange, peer)?;
        ensure!(
            remote.peer.client_public_key == peer,
            "provider returned another peer"
        );
        Ok(remote)
    }

    /// Run only after draining provisioning. Never infer absence from a
    /// timeout or an address. Read back the full peer key after removal.
    /// One peer the provider cannot take away keeps its own record open and
    /// no other's; the first such failure is the answer, once all were tried.
    pub fn reconcile_enrollments(
        &mut self,
        mut remove_and_confirm: impl FnMut(&[u8; 32], &str) -> Result<()>,
    ) -> Result<usize> {
        let a = self.authority();
        let rows = self.store.outstanding_enrollments(&a)?;
        let mut failed = None;
        for row in &rows {
            let gone = match row.peer.as_deref() {
                Some(peer) => remove_and_confirm(&row.exchange, peer),
                None => Ok(()),
            };
            match gone {
                Ok(()) => self.store.finish_enrollment_cleanup(&a, row)?,
                Err(e) => {
                    failed.get_or_insert(e);
                }
            }
        }
        failed.map_or(Ok(rows.len()), Err)
    }
}
