//! Resolve one explicitly assigned service. Discovery is evidence, never
//! placement. The returned route stays internal. Client responses must not
//! disclose a provider address or credential.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Assignment<'a> {
    pub alias: &'a str,
    pub node: &'a str,
    pub model: &'a str,
    pub revision: u64,
    pub gateway: Option<&'a str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin<'a> {
    Unknown,
    Verified(&'a str),
}
#[derive(Clone, Copy, Debug)]
pub struct Offer<'a> {
    pub node: &'a str,
    pub model: &'a str,
    pub revision: u64,
    pub fresh: bool,
    pub allowed: bool,
    pub ready: bool,
    pub origin: Origin<'a>,
}
impl Offer<'_> {
    pub(crate) fn current_for(&self, target: Assignment<'_>) -> bool {
        self.fresh
            && self.node == target.node
            && self.model == target.model
            && self.revision == target.revision
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route<'a> {
    Direct,
    Gateway(&'a str),
}

#[derive(Clone, Copy, Debug)]
pub struct Grant<'a> {
    /// Bind the entire assignment, even if two snapshots reuse a revision.
    pub assignment: Assignment<'a>,
    pub expires_at: u64,
}

/// A gateway probe must name the observed backend, not just a healthy host.
#[derive(Clone, Copy, Debug)]
pub struct Probe<'a> {
    pub active: Assignment<'a>,
    pub reachable: bool,
    pub fresh: bool,
}
#[derive(Debug, PartialEq, Eq)]
pub enum Access<'a> {
    Denied,
    Waiting,
    Available {
        provider: &'a str,
        origin: Origin<'a>,
        route: Route<'a>,
    },
}

pub fn resolve<'a>(
    binding: Assignment<'a>,
    offers: &[Offer<'a>],
    grant: Option<Grant<'a>>,
    probe: Option<Probe>,
    now: u64,
    exact: bool,
) -> Access<'a> {
    let Some(grant) = grant else {
        return Access::Denied;
    };
    let route = binding.gateway.map_or(Route::Direct, Route::Gateway);
    if binding.alias.is_empty()
        || binding.node.is_empty()
        || binding.model.is_empty()
        || binding.gateway == Some("")
        || binding.revision == 0
        || grant.assignment != binding
        || now >= grant.expires_at
    {
        return Access::Denied;
    }
    let mut matches = offers.iter().filter(|o| o.current_for(binding));
    let Some(offer) = matches.next() else {
        return Access::Waiting;
    };
    if matches.next().is_some()
        || !offer.allowed
        || (exact && offer.origin != Origin::Verified(binding.node))
    {
        return Access::Denied;
    }
    if !offer.ready
        || (binding.gateway.is_some()
            && !probe.is_some_and(|p| p.fresh && p.reachable && p.active == binding))
    {
        return Access::Waiting;
    }
    Access::Available {
        provider: offer.node,
        origin: offer.origin,
        route,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn route_and_origin_are_separate() {
        let route = Route::Gateway("b");
        let binding = Assignment {
            alias: "chat",
            node: "a",
            model: "m",
            revision: 7,
            gateway: Some("b"),
        };
        let grant = Grant {
            assignment: binding,
            expires_at: 12,
        };
        let unknown = Offer {
            node: "a",
            model: "m",
            revision: 7,
            fresh: true,
            allowed: true,
            ready: true,
            origin: Origin::Unknown,
        };
        let probe = Probe {
            active: binding,
            reachable: true,
            fresh: true,
        };
        let check =
            |grant, probe, exact| resolve(binding, &[unknown], Some(grant), Some(probe), 11, exact);
        assert_eq!(
            check(grant, probe, false),
            Access::Available {
                provider: "a",
                origin: Origin::Unknown,
                route
            }
        );
        assert_eq!(check(grant, probe, true), Access::Denied);
        for assignment in [
            Assignment {
                node: "other",
                ..binding
            },
            Assignment {
                model: "other",
                ..binding
            },
            Assignment {
                alias: "other",
                ..binding
            },
        ] {
            assert_eq!(
                check(
                    Grant {
                        assignment,
                        ..grant
                    },
                    probe,
                    false
                ),
                Access::Denied
            );
        }
        assert_eq!(
            check(
                Grant {
                    assignment: Assignment {
                        gateway: None,
                        ..binding
                    },
                    ..grant
                },
                probe,
                false
            ),
            Access::Denied
        );
        assert_eq!(
            check(
                Grant {
                    expires_at: 11,
                    ..grant
                },
                probe,
                false
            ),
            Access::Denied
        );
        assert_eq!(
            check(
                Grant {
                    assignment: Assignment {
                        revision: 6,
                        ..binding
                    },
                    ..grant
                },
                probe,
                false
            ),
            Access::Denied
        );
        assert_eq!(
            check(
                grant,
                Probe {
                    active: Assignment {
                        node: "c",
                        ..binding
                    },
                    ..probe
                },
                false
            ),
            Access::Waiting
        );
        assert_eq!(
            resolve(
                binding,
                &[unknown, unknown],
                Some(grant),
                Some(probe),
                11,
                false
            ),
            Access::Denied
        );
        assert_eq!(
            resolve(
                binding,
                &[Offer {
                    origin: Origin::Verified("c"),
                    ..unknown
                }],
                Some(grant),
                Some(probe),
                11,
                true
            ),
            Access::Denied
        );
    }
}
