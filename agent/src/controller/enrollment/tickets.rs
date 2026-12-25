//! The tickets behind "Add a device": made by an owner's session, claimed once
//! by the phone that scanned it (daedalus_core::joining), approved by that
//! same session. A claim is a request and carries no right at all: the
//! invitation does, issued at the approval for exactly the key that claimed.
//! A phone met by a code (controller/meeting.rs) has its owner's yes already:
//! its ticket is for its one key (`open_met`) and is approved as it is claimed.
//!
//! They live in this process and nowhere else. A restart forgets them, a
//! restored store cannot bring one back, and nothing a stranger sends before
//! an approval is written down.
use super::*;
use daedalus_core::{
    joining::{Answer, Claim, Claimed, PickUp, TICKET_SECONDS},
    pairing_code::pairing_code,
};
use rand_core::{OsRng, RngCore};
use std::collections::HashMap;

/// Tickets alive at once, over every session. A session has one.
const TOTAL: usize = 16;
/// Requests one address may make in a minute: a phone waiting asks every two
/// seconds, so two of them fit.
const PER_MINUTE: u32 = 60;
const ADDRESSES: usize = 1024;
/// An approval at the last second still leaves the phone this long.
const PICK_UP_SECONDS: i64 = 60;

struct Joiner {
    key: [u8; 32],
    peer: Option<String>,
    name: String,
    nonce: [u8; 32],
    digits: String,
}
enum State {
    Open,
    Waiting(Joiner),
    Approved(Joiner, String),
    Joined(Joiner),
    Declined(Joiner),
}
struct Entry {
    /// What the page calls it. Not the ticket's hash, which a phone sends.
    id: String,
    session: [u8; 32],
    person: i64,
    role: Role,
    level: Level,
    expires: i64,
    state: State,
    /// Approved, and its phone is being let in right now: too late for a no.
    entering: bool,
    /// Met by a code: only this key may claim it, and no page shows it.
    met: Option<[u8; 32]>,
}

/// Whom the ticket is for and what the phone may do, chosen when it is made.
pub struct For {
    pub person: i64,
    pub role: Role,
    pub level: Level,
}
/// Who claimed it, as the approval hands them on.
pub struct Claimant<'a> {
    pub key: &'a [u8; 32],
    pub name: &'a str,
    /// It asked for a tunnel of its own.
    pub tunnel: bool,
}
/// What the page that made a ticket may see of it.
#[derive(Debug, PartialEq)]
pub struct View {
    pub id: String,
    pub person: i64,
    pub level: Level,
    pub expires: i64,
    pub state: &'static str,
    pub joiner: Option<(String, String, String)>,
}

#[derive(Default)]
pub struct Tickets {
    /// By the hash of the ticket's secret.
    open: HashMap<[u8; 32], Entry>,
    asked: HashMap<String, (i64, u32)>,
}

impl State {
    fn joiner(&self) -> Option<&Joiner> {
        match self {
            Self::Open => None,
            Self::Waiting(j) | Self::Approved(j, _) | Self::Joined(j) | Self::Declined(j) => {
                Some(j)
            }
        }
    }
    fn name(&self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Waiting(_) => "waiting",
            Self::Approved(..) => "approved",
            Self::Joined(_) => "joined",
            Self::Declined(_) => "declined",
        }
    }
}

impl Tickets {
    fn expire(&mut self, now: i64) {
        // A clock set back ends them too: no ticket outlives its five minutes.
        self.open
            .retain(|_, e| now < e.expires && e.expires - now <= TICKET_SECONDS);
    }

    /// Whether this address may ask again now.
    pub fn admit(&mut self, address: &str, now: i64) -> bool {
        self.asked
            .retain(|_, (since, _)| (0..60).contains(&(now - *since)));
        if !self.asked.contains_key(address) && self.asked.len() >= ADDRESSES {
            // Full: the one counted longest makes room. Many addresses at
            // once must not shut out a phone that has asked for nothing yet.
            let oldest = self.asked.iter().min_by_key(|(_, (since, _))| *since);
            if let Some(oldest) = oldest.map(|(a, _)| a.clone()) {
                self.asked.remove(&oldest);
            }
        }
        let count = &mut self.asked.entry(address.into()).or_insert((now, 0)).1;
        *count = count.saturating_add(1);
        *count <= PER_MINUTE
    }

    /// A new ticket for this session, in place of the one it had.
    pub fn open(
        &mut self,
        session: [u8; 32],
        whom: For,
        ticket: [u8; 32],
        now: i64,
    ) -> Result<String> {
        self.expire(now);
        self.open
            .retain(|_, e| e.session != session || e.met.is_some());
        self.insert(session, whom, ticket, None, now)
    }
    /// A ticket for the one phone with `key`, met by a code, whose owner has
    /// said yes.
    pub fn open_met(
        &mut self,
        session: [u8; 32],
        whom: For,
        ticket: [u8; 32],
        key: [u8; 32],
        now: i64,
    ) -> Result<String> {
        self.expire(now);
        self.insert(session, whom, ticket, Some(key), now)
    }
    fn insert(
        &mut self,
        session: [u8; 32],
        whom: For,
        ticket: [u8; 32],
        met: Option<[u8; 32]>,
        now: i64,
    ) -> Result<String> {
        ensure!(self.open.len() < TOTAL, "too many phones are waiting");
        let mut id = [0; 16];
        OsRng.fill_bytes(&mut id);
        let id = hex::encode(id);
        self.open.insert(
            ticket,
            Entry {
                id: id.clone(),
                session,
                person: whom.person,
                role: whom.role,
                level: whom.level,
                expires: now + TICKET_SECONDS,
                state: State::Open,
                entering: false,
                met,
            },
        );
        Ok(id)
    }
    /// The session and the ticket to approve at once, for one met by a code.
    pub fn met(&self, ticket: &[u8; 32]) -> Option<([u8; 32], String)> {
        let entry = self.open.get(ticket).filter(|e| e.met.is_some())?;
        Some((entry.session, entry.id.clone()))
    }

    /// Whether the box may prove its key to whoever names this ticket.
    pub fn unclaimed(&mut self, ticket: &[u8; 32], now: i64) -> bool {
        self.expire(now);
        self.open
            .get(ticket)
            .is_some_and(|e| matches!(e.state, State::Open))
    }

    /// The first use, for good. A claim whose signature or keys are wrong is
    /// no use: it leaves the ticket to the phone that holds it.
    pub fn claim(&mut self, c: &Claim, controller: &Identity, now: i64) -> Result<Claimed> {
        self.expire(now);
        let entry = self
            .open
            .get_mut(&c.ticket())
            .filter(|e| matches!(e.state, State::Open))
            .ok_or_else(|| anyhow::anyhow!("no such ticket"))?;
        ensure!(entry.met.is_none_or(|key| key == c.key), "another phone");
        c.verify(controller)?;
        if let Some(peer) = &c.peer {
            check_peer(peer, &c.key)?;
        }
        let (claimed, nonce) = c.accept(controller)?;
        entry.state = State::Waiting(Joiner {
            key: c.key,
            peer: c.peer.clone(),
            name: c.name.clone(),
            nonce,
            digits: pairing_code(&controller.public_key().to_bytes(), &c.key, &nonce),
        });
        Ok(claimed)
    }

    /// The owner's answer, for the key that claimed the ticket and no other.
    pub fn pick_up(&mut self, p: &PickUp, controller: &Identity, now: i64) -> Result<Answer> {
        self.expire(now);
        let entry = self
            .open
            .get(&p.ticket)
            .ok_or_else(|| anyhow::anyhow!("no such ticket"))?;
        let joiner = entry
            .state
            .joiner()
            .ok_or_else(|| anyhow::anyhow!("not claimed"))?;
        p.verify(controller, &joiner.key, &joiner.nonce)?;
        match &entry.state {
            State::Waiting(_) => Ok(Answer::Waiting),
            State::Declined(_) => Ok(Answer::Declined),
            State::Approved(_, invitation) => Ok(Answer::Approved {
                invitation: invitation.clone(),
            }),
            State::Open | State::Joined(_) => anyhow::bail!("spent"),
        }
    }

    pub fn view(&mut self, session: &[u8; 32], now: i64) -> Option<View> {
        self.expire(now);
        let mut shown = self.open.values().filter(|e| e.met.is_none());
        let e = shown.find(|e| e.session == *session)?;
        Some(View {
            id: e.id.clone(),
            person: e.person,
            level: e.level,
            expires: e.expires,
            state: e.state.name(),
            joiner: e
                .state
                .joiner()
                .map(|j| (hex::encode(j.key), j.name.clone(), j.digits.clone())),
        })
    }

    /// `issue` runs only for the exact claim the page showed: same session,
    /// same ticket, same key. A failure leaves the phone waiting.
    pub fn approve(
        &mut self,
        session: &[u8; 32],
        id: &str,
        key: &[u8; 32],
        now: i64,
        issue: impl FnOnce(&For, &Claimant<'_>) -> Result<Invitation>,
    ) -> Result<()> {
        self.expire(now);
        let entry = self
            .open
            .values_mut()
            .find(|e| e.session == *session && e.id == id)
            .ok_or_else(|| anyhow::anyhow!("no such ticket"))?;
        let State::Waiting(joiner) = &entry.state else {
            anyhow::bail!("nothing to approve");
        };
        ensure!(joiner.key == *key, "another phone");
        let whom = For {
            person: entry.person,
            role: entry.role,
            level: entry.level,
        };
        let invitation = issue(
            &whom,
            &Claimant {
                key: &joiner.key,
                name: &joiner.name,
                tunnel: joiner.peer.is_some(),
            },
        )?;
        let invitation = invitation.encode()?.as_str().to_owned();
        entry.expires = entry.expires.max(now + PICK_UP_SECONDS);
        let State::Waiting(joiner) = std::mem::replace(&mut entry.state, State::Open) else {
            unreachable!("waiting above");
        };
        entry.state = State::Approved(joiner, invitation);
        Ok(())
    }

    /// "Not mine", or the page put the code away before anyone scanned it.
    /// After the approval too, until the phone is let in: its invitation is
    /// worth nothing without the ticket (`enter`).
    pub fn decline(&mut self, session: &[u8; 32], id: &str, now: i64) -> bool {
        self.expire(now);
        let Some((ticket, entry)) = self
            .open
            .iter_mut()
            .find(|(_, e)| e.session == *session && e.id == id)
        else {
            return false;
        };
        match std::mem::replace(&mut entry.state, State::Open) {
            State::Waiting(joiner) => entry.state = State::Declined(joiner),
            State::Approved(joiner, _) if !entry.entering => {
                entry.state = State::Declined(joiner);
            }
            State::Open => {
                let ticket = *ticket;
                self.open.remove(&ticket);
            }
            // Too late to say no here: the list's Revoke does.
            other => {
                entry.state = other;
                return false;
            }
        }
        true
    }

    /// Whether this key, with this tunnel key, holds an approval to redeem.
    /// The tunnel key, or its absence, is the claim's: the invitation does not
    /// name one.
    pub fn approved(&mut self, key: &[u8; 32], peer: Option<&str>, now: i64) -> bool {
        self.expire(now);
        self.open.values().any(|e| {
            matches!(&e.state, State::Approved(j, _)
                if j.key == *key && peer == j.peer.as_deref())
        })
    }

    /// The phone redeems its invitation now. False when the approval is
    /// gone or was taken back; from here on, `decline` comes too late, until
    /// `joined`, or `left_out` when it was not let in.
    pub fn enter(&mut self, key: &[u8; 32], peer: Option<&str>, now: i64) -> bool {
        let approved = self.approved(key, peer, now);
        if approved {
            self.entering(key, true);
        }
        approved
    }
    pub fn left_out(&mut self, key: &[u8; 32]) {
        self.entering(key, false);
    }
    fn entering(&mut self, key: &[u8; 32], now: bool) {
        for e in self.open.values_mut() {
            if matches!(&e.state, State::Approved(j, _) if j.key == *key) {
                e.entering = now;
            }
        }
    }

    /// The grant is active: the invitation it held is spent.
    pub fn joined(&mut self, key: &[u8; 32]) {
        for e in self.open.values_mut() {
            if matches!(&e.state, State::Approved(j, _) if j.key == *key) {
                let State::Approved(j, _) = std::mem::replace(&mut e.state, State::Open) else {
                    unreachable!("approved above");
                };
                e.state = State::Joined(j);
            }
        }
    }
}

#[cfg(test)]
impl Tickets {
    /// A claim already approved, for the tests of what comes after it.
    pub fn approved_for_test(&mut self, key: [u8; 32], peer: String, expires: i64) {
        let joiner = Joiner {
            key,
            peer: Some(peer),
            name: "Phone".into(),
            nonce: [0; 32],
            digits: String::new(),
        };
        self.open.insert(
            [0; 32],
            Entry {
                id: String::new(),
                session: [0; 32],
                person: 1,
                role: Role::Owner,
                level: Level::Look,
                expires,
                state: State::Approved(joiner, String::new()),
                entering: false,
                met: None,
            },
        );
    }
}
#[cfg(test)]
mod tests;
