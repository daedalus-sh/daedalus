//! One step toward one manually assigned gateway route. An absent catalog
//! does not revoke a route. Losing a write response requires a fresh read.
//! No credentials, network calls or implicit selection from discovery order.
use crate::placement::{Assignment, Offer};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step<'a> {
    Wait,
    Conflict,
    Keep,
    /// Prepare privately. Never attach an unverified destination to the
    /// public alias. An adapter without staging must decline this step.
    Stage(Assignment<'a>),
    Verify(Assignment<'a>),
    /// Point the stable alias at the verified route only if the adapter can
    /// compare its current target and replace it atomically. Read back before
    /// retiring the previous route, including after a lost acknowledgement.
    Activate(Assignment<'a>),
    Retire(Assignment<'a>),
}

#[derive(Clone, Copy)]
pub enum Desired<'a> {
    Serve(Assignment<'a>),
    /// Explicit tombstone from the current site, strictly newer than
    /// the routes it removes. A missing document is never a withdrawal.
    Withdraw {
        gateway: &'a str,
        alias: &'a str,
        revision: u64,
    },
}

pub struct Snapshot<'a> {
    pub desired: Desired<'a>,
    /// Only owned routes for this alias from a complete gateway listing.
    pub owned: &'a [Assignment<'a>],
    pub offers: &'a [Offer<'a>],
    /// A read after the last attempted effect, including ambiguous writes.
    pub current: bool,
    /// Actual target of the stable alias. A staged destination is owned
    /// but does not serve requests. An unreadable listing sets current=false.
    pub active: Option<Assignment<'a>>,
    pub foreign_alias: bool,
    /// The independently verified replacement, observed in this snapshot.
    pub verified: Option<Assignment<'a>>,
}

impl<'a> Snapshot<'a> {
    pub fn next(&self) -> Step<'a> {
        if !self.current {
            return Step::Wait;
        }
        if self.foreign_alias
            || self.active.is_some_and(|a| !self.owned.contains(&a))
            || self.owned.len() > 2
            || self.owned.windows(2).any(|pair| pair[0] == pair[1])
            || self.owned.iter().any(|r| {
                r.gateway.is_none_or(str::is_empty)
                    || r.alias.is_empty()
                    || r.node.is_empty()
                    || r.model.is_empty()
                    || r.revision == 0
            })
        {
            return Step::Conflict;
        }
        let want = match self.desired {
            Desired::Serve(want) => want,
            Desired::Withdraw {
                gateway,
                alias,
                revision,
            } => {
                if gateway.is_empty()
                    || alias.is_empty()
                    || revision == 0
                    || self.owned.iter().any(|r| {
                        r.gateway != Some(gateway) || r.alias != alias || r.revision >= revision
                    })
                {
                    return Step::Conflict;
                }
                return match self.owned {
                    [] => Step::Keep,
                    [one] => Step::Retire(*one),
                    [a, b] if a.revision != b.revision => Step::Retire(self.active.unwrap_or(*a)),
                    _ => Step::Conflict,
                };
            }
        };
        if want.node.is_empty()
            || want.model.is_empty()
            || want.alias.is_empty()
            || want.revision == 0
            || want.gateway.is_none_or(str::is_empty)
            || self.owned.iter().any(|r| {
                r.alias != want.alias
                    || r.gateway != want.gateway
                    || (r != &want && r.revision >= want.revision)
            })
        {
            return Step::Conflict;
        }
        // While preparing a replacement, the old target can still be
        // serving. A fresh refusal by that exact target takes priority,
        // even when the replacement is missing. Sleep alone is not refusal.
        if let Some(active) = self.active.filter(|a| *a != want) {
            let mut prior = self.offers.iter().filter(|o| o.current_for(active));
            if let Some(offer) = prior.next() {
                if prior.next().is_some() {
                    return Step::Conflict;
                }
                if !offer.allowed {
                    return Step::Retire(active);
                }
            }
        }
        let mut matching = self.offers.iter().filter(|o| o.current_for(want));
        let Some(offer) = matching.next() else {
            return Step::Wait;
        };
        if matching.next().is_some() {
            return Step::Conflict;
        }
        let installed = self.owned.contains(&want);
        if !offer.allowed {
            return if installed {
                Step::Retire(want)
            } else {
                Step::Wait
            };
        }
        if !offer.ready {
            return Step::Wait;
        }
        if !installed {
            return if self.owned.len() > 1 {
                Step::Conflict
            } else {
                Step::Stage(want)
            };
        }
        if self.verified != Some(want) {
            return Step::Verify(want);
        }
        if self.active != Some(want) {
            return Step::Activate(want);
        }
        self.owned
            .iter()
            .find(|r| **r != want)
            .map_or(Step::Keep, |r| Step::Retire(*r))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::placement::Origin;
    #[test]
    fn manual_move_survives_sleep_reordering_and_lost_replies() {
        let old = Assignment {
            alias: "chat",
            node: "pc",
            model: "m",
            revision: 1,
            gateway: Some("gw"),
        };
        let new = Assignment {
            node: "mac",
            revision: 2,
            ..old
        };
        let mac = Offer {
            node: "mac",
            model: "m",
            revision: 2,
            allowed: true,
            fresh: true,
            ready: true,
            origin: Origin::Unknown,
        };
        let pc = Offer { node: "pc", ..mac };
        let old_routes = [old];
        let mut s = Snapshot {
            desired: Desired::Serve(new),
            owned: &old_routes,
            offers: &[],
            current: true,
            active: Some(old),
            foreign_alias: false,
            verified: Some(old),
        };
        assert_eq!(s.next(), Step::Wait);
        for (gateway, alias, revision) in [
            ("other", "chat", 2),
            ("gw", "other", 2),
            ("gw", "chat", 1),
            ("gw", "chat", 0),
        ] {
            assert_eq!(
                Snapshot {
                    desired: Desired::Withdraw {
                        gateway,
                        alias,
                        revision
                    },
                    ..s
                }
                .next(),
                Step::Conflict
            );
        }
        // Two offers with one public name. Silence cannot select the other
        // provider. If staging fails, observing the old route retries only
        // private preparation, never removal or a public alias change.
        let serving = Offer { revision: 1, ..pc };
        let assigned = Snapshot {
            desired: Desired::Serve(old),
            ..s
        };
        for offers in [&[serving, mac][..], &[mac][..], &[mac, serving][..]] {
            let view = Snapshot { offers, ..assigned };
            assert_eq!(
                view.next(),
                if offers.len() == 1 {
                    Step::Wait
                } else {
                    Step::Keep
                }
            );
        }
        let failed = Snapshot {
            offers: &[mac],
            ..s
        };
        assert_eq!(failed.next(), Step::Stage(new));
        assert_eq!(
            Snapshot {
                current: false,
                ..failed
            }
            .next(),
            Step::Wait
        );
        assert_eq!(failed.next(), Step::Stage(new));
        let denied_old = Offer {
            revision: 1,
            allowed: false,
            ..pc
        };
        assert_eq!(
            Snapshot {
                offers: &[denied_old],
                ..s
            }
            .next(),
            Step::Retire(old)
        );
        assert_eq!(
            Snapshot {
                offers: &[Offer {
                    fresh: false,
                    ..denied_old
                }],
                ..s
            }
            .next(),
            Step::Wait
        );
        for offers in [[mac, pc], [pc, mac]] {
            let view = Snapshot {
                offers: &offers,
                ..s
            };
            assert_eq!(view.next(), Step::Stage(new));
        }
        let offers = [mac];
        s.offers = &offers;
        s.current = false;
        assert_eq!(s.next(), Step::Wait);
        s.current = true;
        let both = [new, old];
        s.owned = &both;
        assert_eq!(s.next(), Step::Verify(new));
        s.verified = Some(new);
        assert_eq!(s.next(), Step::Activate(new));
        let withdrawn = Snapshot {
            desired: Desired::Withdraw {
                gateway: "gw",
                alias: "chat",
                revision: 3,
            },
            ..s
        };
        assert_eq!(withdrawn.next(), Step::Retire(old));
        s.current = false;
        assert_eq!(s.next(), Step::Wait);
        s.current = true;
        // Even a successful probe does not imply that the public alias moved.
        assert_eq!(s.next(), Step::Activate(new));
        s.active = Some(new);
        let withdrawn = Snapshot {
            desired: Desired::Withdraw {
                gateway: "gw",
                alias: "chat",
                revision: 3,
            },
            ..s
        };
        assert_eq!(withdrawn.next(), Step::Retire(new));
        assert_eq!(s.next(), Step::Retire(old));
        let stable = [new];
        s.owned = &stable;
        assert_eq!(s.next(), Step::Keep);
        let reconnected = [pc, mac];
        s.offers = &reconnected;
        assert_eq!(s.next(), Step::Keep);
        s.active = Some(old);
        assert_eq!(s.next(), Step::Conflict);
        s.active = Some(new);
        let denied = [Offer {
            allowed: false,
            ..mac
        }];
        s.offers = &denied;
        assert_eq!(s.next(), Step::Retire(new));
        let duplicates = [new, new];
        s.owned = &duplicates;
        assert_eq!(s.next(), Step::Conflict);
        s.owned = &stable;
        s.foreign_alias = true;
        assert_eq!(s.next(), Step::Conflict);
    }

    /// An in-memory gateway that carries out the planner's steps, with the
    /// failures a real one has: an add that fails, an acknowledgement lost
    /// after the change was made (the next snapshot is then not current
    /// until a fresh read).
    type A = Assignment<'static>;

    struct Gateway {
        /// Every assignment the scenario names: a planned step is mapped
        /// back to one of them.
        known: [A; 2],
        routes: Vec<A>,
        active: Option<A>,
        verified: Option<A>,
        current: bool,
    }

    #[derive(Clone, Copy, PartialEq)]
    enum Fault {
        None,
        FailAdd,
        LostAck,
    }

    impl Gateway {
        fn serving(a: A, known: [A; 2]) -> Self {
            Gateway {
                known,
                routes: vec![a],
                active: Some(a),
                verified: Some(a),
                current: true,
            }
        }

        fn plan(&self, desired: Desired<'static>, offers: &[Offer<'static>]) -> Step<'static> {
            let step = Snapshot {
                desired,
                owned: &self.routes,
                offers,
                current: self.current,
                active: self.active,
                foreign_alias: false,
                verified: self.verified,
            }
            .next();
            let own = |x: Assignment<'_>| {
                *self
                    .known
                    .iter()
                    .find(|k| **k == x)
                    .expect("a known assignment")
            };
            match step {
                Step::Wait => Step::Wait,
                Step::Conflict => Step::Conflict,
                Step::Keep => Step::Keep,
                Step::Stage(x) => Step::Stage(own(x)),
                Step::Verify(x) => Step::Verify(own(x)),
                Step::Activate(x) => Step::Activate(own(x)),
                Step::Retire(x) => Step::Retire(own(x)),
            }
        }

        fn apply(&mut self, step: Step<'static>, fault: Fault) {
            match step {
                Step::Stage(a) if fault != Fault::FailAdd => self.routes.push(a),
                Step::Verify(a) => self.verified = Some(a),
                Step::Activate(a) => self.active = Some(a),
                Step::Retire(a) => {
                    self.routes.retain(|r| *r != a);
                    if self.active == Some(a) {
                        self.active = None;
                    }
                    if self.verified == Some(a) {
                        self.verified = None;
                    }
                }
                _ => {}
            }
            self.current = fault != Fault::LostAck;
        }

        /// Plans and applies until the planner rests, `faults` taken in order
        /// by the effects (a fresh read follows each lost acknowledgement).
        /// After every step: the public alias never points at a machine the
        /// operator did not assign (`assigned`), and while the desired target
        /// is not active, a permitted prior route is never retired unless its
        /// own machine refused it.
        fn settle(
            &mut self,
            desired: Desired<'static>,
            offers: &[Offer<'static>],
            assigned: &[&str],
            faults: &[Fault],
        ) -> Vec<Step<'static>> {
            let mut faults = faults.iter().copied();
            let mut trace = Vec::new();
            for _ in 0..16 {
                let step = self.plan(desired, offers);
                trace.push(step);
                match step {
                    Step::Keep | Step::Conflict => return trace,
                    Step::Wait if self.current => return trace,
                    Step::Wait => self.current = true,
                    Step::Retire(r) => {
                        let refused = offers.iter().any(|o| o.current_for(r) && !o.allowed);
                        let replaced = matches!(desired, Desired::Serve(w) if self.active == Some(w) && r != w);
                        let withdrawn = matches!(desired, Desired::Withdraw { .. });
                        assert!(refused || replaced || withdrawn, "retired {r:?} early");
                        self.apply(step, faults.next().unwrap_or(Fault::None));
                    }
                    _ => self.apply(step, faults.next().unwrap_or(Fault::None)),
                }
                if let Some(a) = self.active {
                    assert!(assigned.contains(&a.node), "routed to unassigned {a:?}");
                }
            }
            panic!("no rest: {trace:?}");
        }
    }

    #[test]
    fn follow_up_cases_and_manual_placement_replayed_against_a_gateway() {
        let a = Assignment {
            alias: "personal-chat",
            node: "id-a",
            model: "m",
            revision: 1,
            gateway: Some("gw"),
        };
        let b = Assignment {
            node: "id-b",
            revision: 2,
            ..a
        };
        let offer = |node, revision| Offer {
            node,
            model: "m",
            revision,
            fresh: true,
            allowed: true,
            ready: true,
            origin: Origin::Unknown,
        };
        let (a1, b1, b2, a2) = (
            offer("id-a", 1),
            offer("id-b", 1),
            offer("id-b", 2),
            offer("id-a", 2),
        );
        let only_a = ["id-a"];

        // Follow-up case 1: the same alias offered by A and B. The 5ea25483
        // gateway produced A, then A and B when A fell silent, then A. Here:
        // A, still only A while A is silent (sleep keeps the assignment and
        // sends nothing to B), A again when it returns.
        let mut gw = Gateway::serving(a, [a, b]);
        let desired = Desired::Serve(a);
        assert_eq!(gw.settle(desired, &[a1, b1], &only_a, &[]), [Step::Keep]);
        let asleep = Offer { fresh: false, ..a1 };
        for offers in [&[b1][..], &[asleep, b1][..], &[b1, asleep][..]] {
            assert_eq!(gw.settle(desired, offers, &only_a, &[]), [Step::Wait]);
            assert_eq!(gw.routes, [a]);
            assert_eq!(gw.active, Some(a));
        }
        assert_eq!(gw.settle(desired, &[b1, a1], &only_a, &[]), [Step::Keep]);
        assert_eq!(gw.routes, [a]);

        // Duplicate offers: two current reports for the assigned machine are
        // a conflict, never a choice, and change nothing.
        assert_eq!(
            gw.settle(desired, &[a1, a1, b1], &only_a, &[]),
            [Step::Conflict]
        );
        assert_eq!(gw.routes, [a]);

        // Follow-up case 2: the 5ea25483 gateway removed the prior route
        // before adding the new one, and a failed add left zero routes.
        // Here the operator moves the name to B; the add fails twice and an
        // acknowledgement is lost; A serves throughout, and is retired only
        // once B is verified and active.
        let ab = ["id-a", "id-b"];
        let desired = Desired::Serve(b);
        let offers = [a1, b2];
        let trace = gw.settle(desired, &offers, &ab, &[Fault::FailAdd]);
        assert_eq!(
            trace,
            [
                Step::Stage(b),
                Step::Stage(b),
                Step::Verify(b),
                Step::Activate(b),
                Step::Retire(a),
                Step::Keep
            ]
        );
        assert_eq!((gw.routes.as_slice(), gw.active), (&[b][..], Some(b)));
        let mut gw = Gateway::serving(a, [a, b]);
        let trace = gw.settle(
            desired,
            &offers,
            &ab,
            &[
                Fault::FailAdd,
                Fault::FailAdd,
                Fault::None,
                Fault::None,
                Fault::LostAck,
            ],
        );
        assert_eq!(
            trace,
            [
                Step::Stage(b),
                Step::Stage(b),
                Step::Stage(b),
                Step::Verify(b),
                Step::Activate(b),
                Step::Wait,
                Step::Retire(a),
                Step::Keep
            ]
        );
        // B not ready yet: staged privately at most, the alias stays on A.
        let mut gw = Gateway::serving(a, [a, b]);
        let unready = [a1, Offer { ready: false, ..b2 }];
        assert_eq!(gw.settle(desired, &unready, &ab, &[]), [Step::Wait]);
        assert_eq!((gw.routes.as_slice(), gw.active), (&[a][..], Some(a)));

        // Late reconnect: A comes back after the move, even reporting the
        // revision it was assigned at or claiming the new one. A late
        // report cannot undo the move.
        let mut gw = Gateway::serving(b, [a, b]);
        for offers in [&[a1, b2][..], &[b2, a1][..], &[a2, b2][..]] {
            assert_eq!(gw.settle(desired, offers, &ab, &[]), [Step::Keep]);
            assert_eq!((gw.routes.as_slice(), gw.active), (&[b][..], Some(b)));
        }

        // Local refusal: B declines. Stop using B, and recovery does not
        // restore A, which is no longer assigned, however ready it is.
        let refused = Offer {
            allowed: false,
            ..b2
        };
        assert_eq!(
            gw.settle(desired, &[a1, refused], &ab, &[]),
            [Step::Retire(b), Step::Wait]
        );
        assert_eq!((gw.routes.as_slice(), gw.active), (&[][..], None));
        assert_eq!(
            gw.settle(desired, &[a1, a2, refused], &ab, &[]),
            [Step::Wait]
        );
        assert!(gw.routes.is_empty());
        // B allows it again: back on B, never on A.
        assert_eq!(
            gw.settle(desired, &[a1, b2], &ab, &[]),
            [
                Step::Stage(b),
                Step::Verify(b),
                Step::Activate(b),
                Step::Keep
            ]
        );

        // A refusal by the serving machine while the move is under way:
        // the refused route goes at once, even before B is ready.
        let mut gw = Gateway::serving(a, [a, b]);
        let declined = [
            Offer {
                allowed: false,
                ..a1
            },
            Offer { ready: false, ..b2 },
        ];
        assert_eq!(
            gw.settle(desired, &declined, &ab, &[]),
            [Step::Retire(a), Step::Wait]
        );

        // The operator withdraws the service: retired, and never restored.
        let mut gw = Gateway::serving(b, [a, b]);
        let withdraw = Desired::Withdraw {
            gateway: "gw",
            alias: "personal-chat",
            revision: 3,
        };
        assert_eq!(
            gw.settle(withdraw, &[a1, b2], &ab, &[]),
            [Step::Retire(b), Step::Keep]
        );
        assert_eq!(gw.settle(withdraw, &[a1, b2], &ab, &[]), [Step::Keep]);
        assert!(gw.routes.is_empty() && gw.active.is_none());
    }
}
