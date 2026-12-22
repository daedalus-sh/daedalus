//! One step toward the machine an alias is bound to (site/nodes.json). Pure:
//! given the alias's rows at the gateway and what the bound machine offers,
//! what to do next. LiteLLM decides the shape:
//!
//! - A row serves the moment it is added under an alias, and nothing repoints
//!   a row. So nothing is staged: the bound target is asked from the gateway
//!   first ([`Step::Probe`], which changes nothing), then its row is added,
//!   then the previous one goes. The previous one serves until then.
//! - Several rows of one alias all serve. Anything but the bound target is
//!   retired, a second copy of its row included (an add whose reply was lost
//!   can land late).
//! - Rows carry the binding's revision in their tag. Providers never see
//!   it, so an offer is judged by its freshness, never by a revision.

/// A row the writer owns under the alias.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Held {
    /// The row's id at the gateway.
    pub id: String,
    /// `machine/kind`.
    pub provider: String,
    pub model: String,
    /// The binding revision it was written under; 0 before any.
    pub revision: u64,
    /// Written from exactly the route wanted now.
    pub exact: bool,
    /// Its provider may still serve it: offered, and not refused.
    pub allowed: bool,
    /// At the endpoint wanted now.
    pub here: bool,
}

/// The machine an alias is bound to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub provider: String,
    pub model: String,
    pub allowed: bool,
    /// Its provider answers with the model downloaded, on a fresh report.
    pub ready: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Step<'a> {
    Keep,
    /// Nothing to do until something changes, and why.
    Wait(&'static str),
    /// Ask the target for an answer from the gateway, before any traffic.
    Probe,
    Add,
    Retire(&'a Held),
}

/// `target` None: withdrawn. `foreign`: a row under the alias that is not
/// the writer's. `probed`: the target answered from the gateway this turn.
pub fn next<'a>(
    revision: u64,
    target: Option<&Target>,
    held: &'a [Held],
    foreign: bool,
    probed: bool,
) -> Step<'a> {
    if held.iter().any(|h| h.revision > revision) {
        return Step::Wait("the gateway holds a newer assignment");
    }
    // Withdrawn, or refused by the machine that serves it: no rollback and
    // no replacement comes before that. Sleep is not a refusal.
    if let Some(h) = held.iter().find(|h| target.is_none() || !h.allowed) {
        return Step::Retire(h);
    }
    let Some(t) = target else { return Step::Keep };
    if foreign {
        return Step::Wait("the gateway's own configuration holds this alias");
    }
    let same = |h: &Held| h.provider == t.provider && h.model == t.model;
    let bound = |h: &Held| same(h) && h.revision == revision;
    if !t.allowed {
        return Step::Wait("the assigned machine does not offer it");
    }
    if t.ready && !held.iter().any(|h| bound(h) && h.exact) {
        // Asked only when traffic would move: a row rewritten for the
        // endpoint that already serves it needs no inference.
        return if probed || held.iter().any(|h| same(h) && h.here) {
            Step::Add
        } else {
            Step::Probe
        };
    }
    let keep = held
        .iter()
        .find(|h| bound(h) && h.exact)
        .or_else(|| held.iter().find(|h| bound(h)));
    let Some(keep) = keep else {
        return Step::Wait("the assigned machine is not answering");
    };
    // Asleep, its own rows cannot be told apart: only the others go.
    held.iter()
        .find(|h| h.id != keep.id && (t.ready || !bound(h)))
        .map_or(Step::Keep, Step::Retire)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn held(id: &str, provider: &str, revision: u64) -> Held {
        Held {
            id: id.into(),
            provider: provider.into(),
            model: "m".into(),
            revision,
            exact: true,
            allowed: true,
            here: true,
        }
    }

    #[test]
    fn a_move_asks_adds_and_only_then_retires() {
        let mac = Target {
            provider: "mac/l".into(),
            model: "m".into(),
            allowed: true,
            ready: true,
        };
        let asleep = Target {
            ready: false,
            ..mac.clone()
        };
        let refused = Target {
            allowed: false,
            ..mac.clone()
        };
        let (old, new) = (held("1", "pc/l", 1), held("2", "mac/l", 2));
        let step = |t, rows, probed| next(2, t, rows, false, probed);
        let one = [old.clone()];
        assert_eq!(step(Some(&mac), &one, false), Step::Probe);
        assert_eq!(step(Some(&mac), &one, true), Step::Add);
        assert!(matches!(step(Some(&asleep), &one, false), Step::Wait(_)));
        assert!(matches!(step(Some(&refused), &one, true), Step::Wait(_)));
        let both = [old.clone(), new.clone()];
        assert_eq!(step(Some(&mac), &both, false), Step::Retire(&old));
        // Added, then asleep: the move still finishes.
        assert_eq!(step(Some(&asleep), &both, false), Step::Retire(&old));
        assert_eq!(step(Some(&asleep), &both[1..], false), Step::Keep);
        // The serving machine refuses before the new one is ready.
        let gone = [Held {
            allowed: false,
            ..old.clone()
        }];
        assert_eq!(step(Some(&asleep), &gone, false), Step::Retire(&gone[0]));
        // Withdrawn: everything goes. A newer row is never touched.
        assert_eq!(step(None, &both, false), Step::Retire(&old));
        assert_eq!(step(None, &[], false), Step::Keep);
        assert!(matches!(next(1, None, &both, false, false), Step::Wait(_)));
        // A late second copy, and a route whose body changed.
        let twice = [new.clone(), held("3", "mac/l", 2)];
        assert_eq!(step(Some(&mac), &twice, false), Step::Retire(&twice[1]));
        let drifted = [Held {
            exact: false,
            ..new.clone()
        }];
        assert_eq!(step(Some(&mac), &drifted, false), Step::Add);
        let moved = [Held {
            here: false,
            ..drifted[0].clone()
        }];
        assert_eq!(step(Some(&mac), &moved, false), Step::Probe);
        assert!(matches!(
            next(2, Some(&mac), &one, true, true),
            Step::Wait(_)
        ));
    }
}
