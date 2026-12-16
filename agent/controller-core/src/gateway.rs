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

pub struct Snapshot<'a> {
    /// Current site binding. None means an explicit removal, never an
    /// unreadable site document. The caller checks the site revision.
    pub desired: Option<Assignment<'a>>,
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
        let Some(want) = self.desired else {
            return match self.owned {
                [] => Step::Keep,
                [one] => Step::Retire(*one),
                [a, b]
                    if a.alias == b.alias && a.gateway == b.gateway && a.revision != b.revision =>
                {
                    // Withdrawal during a move must stop the serving route
                    // first. Re-read before removing the remaining stage.
                    Step::Retire(self.active.unwrap_or(*a))
                }
                _ => Step::Conflict,
            };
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
        let mut matching = self.offers.iter().filter(|o| {
            o.node == want.node && o.model == want.model && o.revision == want.revision && o.fresh
        });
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
            desired: Some(new),
            owned: &old_routes,
            offers: &[],
            current: true,
            active: Some(old),
            foreign_alias: false,
            verified: Some(old),
        };
        assert_eq!(s.next(), Step::Wait);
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
        let withdrawn = Snapshot { desired: None, ..s };
        assert_eq!(withdrawn.next(), Step::Retire(old));
        s.current = false;
        assert_eq!(s.next(), Step::Wait);
        s.current = true;
        // Even a successful probe does not imply that the public alias moved.
        assert_eq!(s.next(), Step::Activate(new));
        s.active = Some(new);
        let withdrawn = Snapshot { desired: None, ..s };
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
