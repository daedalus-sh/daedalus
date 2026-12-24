//! The gateway's one writer. A sync follows the offers for every alias
//! nothing binds (`litellm::reconcile`) and moves each bound alias to the
//! machine site/nodes.json names, one step of `controller_core::gateway` at
//! a time. Every turn reads the gateway fresh, records what serves the alias
//! under the current binding revision, and settles an effect left without an
//! answer from that read before it takes another.
use anyhow::Result;
use daedalus_controller_core::{
    gateway::{next, Held, Step, Target},
    litellm::{self, Gateway, Policies, Provider, Read, Row, Skipped, Summary},
    render::nodes::Bindings,
};
use daedalus_store::{
    ownership::{
        machines::FAMILY,
        routes::{Begun, Effect},
        Observation,
    },
    Store,
};
use std::collections::BTreeSet;

/// The most turns one alias takes in one sync; the next sync goes on.
const TURNS: usize = 8;

/// What the writer knows of the providers in one sync.
pub struct Offers<'a> {
    pub reads: &'a [Read],
    pub policies: &'a dyn Fn(&Provider) -> Option<Policies>,
}

fn provider_key(p: &Provider) -> String {
    format!("{}/{}", p.machine, p.kind)
}

impl Offers<'_> {
    /// The provider, if its machine is one the box has approved.
    fn read(&self, provider: &str) -> Option<&Read> {
        self.reads
            .iter()
            .find(|r| provider_key(&r.provider) == provider)
    }

    fn permits(&self, provider: &str, model: &str, alias: &str) -> bool {
        self.read(provider).is_some_and(|r| {
            let policies = (self.policies)(&r.provider);
            litellm::permits(&r.provider, policies.as_ref(), model, alias)
        })
    }
}

/// One whole sync at `now` (milliseconds). `file` is the committed bindings,
/// None when they could not be read: the ones already followed stand.
pub fn sync(
    store: &mut Store,
    gw: &mut dyn Gateway,
    file: Option<&Bindings>,
    offers: &Offers,
    now: i64,
) -> Result<Summary> {
    let drift = match file {
        Some(b) => store.adopt_routes(b)?,
        None => vec![],
    };
    let bound: BTreeSet<String> = store.routes()?.into_iter().map(|(a, _)| a).collect();
    let mut out = litellm::reconcile(gw, offers.reads, offers.policies, &bound, now)
        .unwrap_or_else(|e| Summary::failed(now, e));
    for (alias, held, live) in drift {
        out.skipped.push(Skipped {
            alias,
            why: format!(
                "site/nodes.json holds revision {held} of its assignment, not revision {live} in \
                 force: assign it again"
            ),
        });
    }
    // Only the store or the gateway failing stops it: a target that cannot
    // serve holds its own alias alone.
    for alias in &bound {
        if let Err(e) = settle(store, gw, alias, offers, now, &mut out) {
            out.error.get_or_insert(format!("{alias}: {e:#}"));
            break;
        }
    }
    Ok(out)
}

/// Whether the rows show the effect of a lease done: `add <rev>` or
/// `retire <row>`.
fn landed(step: &str, rows: &[&Row]) -> bool {
    match step.split_once(' ') {
        Some(("add", rev)) => rows
            .iter()
            .filter_map(|r| r.tag.as_ref())
            .any(|t| t.rev.as_deref() == Some(rev)),
        Some(("retire", id)) => !rows.iter().any(|r| r.id == id),
        _ => false,
    }
}

fn settle(
    store: &mut Store,
    gw: &mut dyn Gateway,
    alias: &str,
    offers: &Offers,
    now: i64,
    out: &mut Summary,
) -> Result<()> {
    let at = chrono::DateTime::from_timestamp_millis(now)
        .unwrap_or_default()
        .to_rfc3339();
    let (mut before, mut wrote, mut probed) = (None, false, None);
    let mut unanswered = None;
    let wait = |why: String, out: &mut Summary| {
        out.skipped.push(Skipped {
            alias: alias.into(),
            why,
        })
    };
    for n in 0..TURNS {
        let Some(binding) = store.route(alias)? else {
            return Ok(());
        };
        let revision = binding.revision as u64;
        let all = gw.info().map_err(anyhow::Error::msg)?;
        let mine: Vec<&Row> = all.iter().filter(|r| r.model_name == alias).collect();
        let had = *before.get_or_insert(!mine.is_empty());
        if let Some(lease) = store.route_doubt(alias)? {
            if landed(&lease.step, &mine) {
                store.observe(FAMILY, lease.run, Observation::Applied)?;
            } else {
                store.observe(FAMILY, lease.run, Observation::NotApplied)?;
                // Sent in this sync and not there: the next one tries again.
                if let Some(e) = unanswered {
                    wait(format!("the gateway did not take a change: {e}"), out);
                    return Ok(());
                }
            }
        }
        unanswered = None;
        let route = binding.target.as_ref().and_then(|(provider, model)| {
            let read = offers.read(provider)?;
            let policies = (offers.policies)(&read.provider);
            litellm::bound_route(read, policies.as_ref(), model, alias, revision, &all)
        });
        let target = binding.target.map(|(provider, model)| Target {
            allowed: offers.permits(&provider, &model, alias),
            ready: route.is_some(),
            provider,
            model,
        });
        let held: Vec<Held> = mine
            .iter()
            .filter(|r| r.db_model)
            .filter_map(|r| {
                // One from outside the house is nobody's machine: not ours.
                let t = r
                    .tag
                    .as_ref()
                    .filter(|t| t.node != litellm::outside::NODE)?;
                let provider = format!("{}/{}", t.node, t.kind);
                Some(Held {
                    id: r.id.clone(),
                    allowed: offers.permits(&provider, &t.id, alias),
                    provider,
                    model: t.id.clone(),
                    revision: r.model_info["daedalus"]["binding"].as_u64().unwrap_or(0),
                    exact: route.as_ref().is_some_and(|w| litellm::same_route(r, w)),
                    here: route.as_ref().is_some_and(|w| {
                        r.api_base.as_deref() == w["litellm_params"]["api_base"].as_str()
                    }),
                })
            })
            .collect();
        // While two rows serve, the previous one is the actual target: a
        // pending one is never recorded as serving.
        let other = |h: &&Held| {
            target
                .as_ref()
                .is_none_or(|t| h.provider != t.provider || h.model != t.model)
        };
        let actual = held.iter().find(other).or(held.first());
        let actual = actual.map(|h| (&*h.provider, &*h.model, h.revision as i64));
        if !store.observe_route(alias, binding.revision, actual, &at)? {
            continue;
        }
        let foreign = held.len() != mine.len();
        let asked = probed == Some(binding.revision);
        let step = next(revision, target.as_ref(), &held, foreign, asked);
        let (provider, text) = match (&step, &target, &route) {
            (Step::Keep, ..) => {
                match (mine.is_empty(), wrote, had) {
                    (true, true, _) => &mut out.deleted,
                    (true, false, _) => return Ok(()),
                    (false, false, _) => &mut out.kept,
                    (false, true, true) => &mut out.updated,
                    (false, true, false) => &mut out.created,
                }
                .push(alias.into());
                return Ok(());
            }
            (Step::Probe, Some(t), Some(route)) => {
                if let Err(e) = gw.probe(route) {
                    let why = format!("{} did not answer from the gateway: {e}", t.provider);
                    wait(why, out);
                    return Ok(());
                }
                probed = Some(binding.revision);
                continue;
            }
            (Step::Add, Some(t), Some(route)) => {
                (&t.provider, format!("add {}", litellm::rev_of(route)))
            }
            (Step::Retire(h), ..) => (&h.provider, format!("retire {}", h.id)),
            (Step::Wait(why), ..) => {
                if wrote && mine.is_empty() {
                    out.deleted.push(alias.into());
                }
                wait((*why).into(), out);
                return Ok(());
            }
            (Step::Probe | Step::Add, ..) => unreachable!("only a ready target is asked or added"),
        };
        let effect = Effect {
            alias,
            revision: binding.revision,
            provider,
            step: &text,
            key: &format!("{now}.{n}"),
        };
        let run = match store.begin_route(effect)? {
            Begun::Run(run) => run,
            Begun::Moved => continue,
            Begun::Busy => {
                wait(
                    format!("{provider} has a change without an answer yet"),
                    out,
                );
                return Ok(());
            }
        };
        wrote = true;
        let sent = match (&step, &route) {
            (Step::Retire(h), _) => gw.remove(&h.id),
            (_, Some(route)) => gw.add(&litellm::stamped(route)),
            _ => unreachable!("an add has a route"),
        };
        // No answer: it may have happened, so the lease stays and it is not
        // sent again. The next read settles it, now or after a restart.
        match sent {
            Ok(()) => store.observe(FAMILY, run, Observation::Applied)?,
            Err(e) => unanswered = Some(e),
        }
    }
    wait("still moving: the next sync goes on".into(), out);
    Ok(())
}

#[cfg(test)]
mod tests;
