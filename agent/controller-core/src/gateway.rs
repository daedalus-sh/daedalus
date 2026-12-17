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
}
