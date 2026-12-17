//! 6.3.4, dormant: one turn of the single route writer for one alias.
//!
//! The turn reads the gateway fresh, records what the stable alias actually
//! points at under the current binding revision, settles an effect left in
//! doubt from that read, and then takes at most one step of
//! `controller_core::gateway`'s plan, under the provider's lease. An effect
//! that fails without an answer is never sent again: its lease holds until
//! a later read shows whether it happened.
use anyhow::{bail, Result};
use daedalus_controller_core::{
    gateway::{Desired, Snapshot, Step},
    placement::{Assignment, Offer, Origin},
};
use daedalus_store::{
    ownership::{
        routes::{Lease, Recorded},
        Admission, Fence, Observation, Request,
    },
    Store,
};

/// One owned route as the gateway lists it, by machine id (never address).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Route {
    pub node: String,
    pub model: String,
    pub revision: u64,
}

/// What a provider says of one model: the binding revision it holds, and
/// whether its report is fresh, its permission valid and the model loaded.
#[derive(Clone, Debug)]
pub struct Reported {
    pub route: Route,
    pub fresh: bool,
    pub allowed: bool,
    pub ready: bool,
}

/// A complete read of one alias at the gateway.
#[derive(Clone, Debug, Default)]
pub struct Listing {
    pub owned: Vec<Route>,
    pub active: Option<Route>,
    pub verified: Option<Route>,
    pub foreign_alias: bool,
    pub offers: Vec<Reported>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Stage,
    Verify,
    Activate,
    Retire,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Effect {
    pub kind: Kind,
    pub gateway: String,
    pub alias: String,
    pub route: Route,
}

pub trait Gateway {
    /// A fresh, complete read. An error is an unreadable listing.
    fn read(&mut self, gateway: &str, alias: &str) -> Result<Listing>;
    /// One effect. An error means no answer: it may have happened.
    fn apply(&mut self, effect: &Effect) -> Result<()>;
}

#[derive(Debug, PartialEq, Eq)]
pub enum Turned {
    Unbound,
    /// The gateway could not be read: nothing recorded, nothing done.
    Unreadable,
    Wait,
    Conflict,
    Keep,
    /// Another route holds the provider: no work spills elsewhere.
    Busy {
        node: String,
        run: i64,
    },
    /// An effect in doubt, settled by this read.
    Settled {
        kind: Kind,
        applied: bool,
    },
    Applied(Effect),
    /// Sent, no answer: the provider's lease holds until a read settles it.
    InDoubt(Effect),
}

fn kind_name(k: Kind) -> &'static str {
    match k {
        Kind::Stage => "stage",
        Kind::Verify => "verify",
        Kind::Activate => "activate",
        Kind::Retire => "retire",
    }
}

fn lease_text(e: &Effect) -> String {
    format!(
        "{}|{}|{}|{}",
        kind_name(e.kind),
        e.route.node,
        e.route.model,
        e.route.revision
    )
}

fn parse_lease(l: &Lease) -> Option<(Kind, Route)> {
    let mut it = l.step.split('|');
    let kind = match it.next()? {
        "stage" => Kind::Stage,
        "verify" => Kind::Verify,
        "activate" => Kind::Activate,
        "retire" => Kind::Retire,
        _ => return None,
    };
    Some((
        kind,
        Route {
            node: it.next()?.into(),
            model: it.next()?.into(),
            revision: it.next()?.parse().ok()?,
        },
    ))
}

/// Whether a read shows the effect done.
fn visible(kind: Kind, route: &Route, l: &Listing) -> bool {
    match kind {
        Kind::Stage => l.owned.contains(route),
        Kind::Verify => l.verified.as_ref() == Some(route),
        Kind::Activate => l.active.as_ref() == Some(route),
        Kind::Retire => !l.owned.contains(route),
    }
}

fn assignment<'a>(alias: &'a str, gateway: &'a str, r: &'a Route) -> Assignment<'a> {
    Assignment {
        alias,
        node: &r.node,
        model: &r.model,
        revision: r.revision,
        gateway: Some(gateway),
    }
}

/// One turn for `alias`. `now` stamps the observation and keys the run.
pub fn turn(
    store: &mut Store,
    f: Fence,
    alias: &str,
    gw: &mut dyn Gateway,
    now: &str,
) -> Result<Turned> {
    store.holds(f)?;
    let Some(binding) = store.route(alias)? else {
        return Ok(Turned::Unbound);
    };
    let Ok(listing) = gw.read(&binding.gateway, alias) else {
        return Ok(Turned::Unreadable);
    };
    let actual = listing
        .active
        .as_ref()
        .map(|r| (r.node.as_str(), r.model.as_str(), r.revision as i64));
    if let Recorded::Stale { .. } = store.observe_route(f, alias, binding.revision, actual, now)? {
        return Ok(Turned::Wait);
    }
    // Settle what this alias left in doubt, from this read.
    if let Some(lease) = store.alias_lease(alias)? {
        let Some((kind, route)) = parse_lease(&lease) else {
            bail!("an unreadable lease for {alias}");
        };
        let applied = visible(kind, &route, &listing);
        store.observe(
            f,
            lease.run,
            if applied {
                Observation::Applied
            } else {
                Observation::NotApplied
            },
        )?;
        return Ok(Turned::Settled { kind, applied });
    }
    let gateway = binding.gateway.as_str();
    let assign = |r| assignment(alias, gateway, r);
    let owned: Vec<Assignment> = listing.owned.iter().map(assign).collect();
    let offers: Vec<Offer> = listing
        .offers
        .iter()
        .map(|o| Offer {
            node: &o.route.node,
            model: &o.route.model,
            revision: o.route.revision,
            fresh: o.fresh,
            allowed: o.allowed,
            ready: o.ready,
            origin: Origin::Unknown,
        })
        .collect();
    let revision = binding.revision as u64;
    let desired = match &binding.target {
        Some((node, model)) => Desired::Serve(Assignment {
            alias,
            node,
            model,
            revision,
            gateway: Some(gateway),
        }),
        None => Desired::Withdraw {
            gateway,
            alias,
            revision,
        },
    };
    let step = Snapshot {
        desired,
        owned: &owned,
        offers: &offers,
        current: true,
        active: listing.active.as_ref().map(assign),
        foreign_alias: listing.foreign_alias,
        verified: listing.verified.as_ref().map(assign),
    }
    .next();
    let (kind, a) = match step {
        Step::Wait => return Ok(Turned::Wait),
        Step::Conflict => return Ok(Turned::Conflict),
        Step::Keep => return Ok(Turned::Keep),
        Step::Stage(a) => (Kind::Stage, a),
        Step::Verify(a) => (Kind::Verify, a),
        Step::Activate(a) => (Kind::Activate, a),
        Step::Retire(a) => (Kind::Retire, a),
    };
    let effect = Effect {
        kind,
        gateway: gateway.into(),
        alias: alias.into(),
        route: Route {
            node: a.node.into(),
            model: a.model.into(),
            revision: a.revision,
        },
    };
    if let Some(l) = store.route_lease(&effect.route.node)? {
        return Ok(Turned::Busy {
            node: effect.route.node,
            run: l.run,
        });
    }
    let text = lease_text(&effect);
    let key = format!("{text}@{now}");
    let operation = format!("route.{}", kind_name(kind));
    let request = Request {
        principal: "route-writer",
        operation: &operation,
        target: alias,
        key: &key,
        intent: &[0; 32],
    };
    let run = match store.admit(f, request, true)? {
        Admission::New(run) => run,
        Admission::Existing(_) => return Ok(Turned::Wait),
    };
    store.begin_effect(f, run, request, true)?;
    store.lease_route(f, run, &effect.route.node, alias, binding.revision, &text)?;
    if gw.apply(&effect).is_err() {
        return Ok(Turned::InDoubt(effect));
    }
    store.observe(f, run, Observation::Applied)?;
    Ok(Turned::Applied(effect))
}

#[cfg(test)]
mod tests;
