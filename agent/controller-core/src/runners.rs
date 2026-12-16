//! Plan one queue pass from an approved registry snapshot. No registration,
//! JIT credential or execution here. The worker must revalidate the grant,
//! ownership and queue revision at admission and again before each effect.
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trust {
    Waiting,
    Denied,
    Trusted,
}
pub fn trust(repository: u64, event: &str, head: Option<u64>) -> Trust {
    if repository != 0
        && head == Some(repository)
        && matches!(event, "push" | "workflow_dispatch" | "schedule" | "release")
    {
        Trust::Trusted
    } else {
        Trust::Denied
    }
}
#[derive(Clone, Copy)]
pub struct Job<'a> {
    pub id: u64,
    pub repo: &'a str,
    pub labels: &'a [&'a str],
    pub trust: Trust,
}
#[derive(Clone, Copy)]
pub struct Candidate<'a> {
    pub node: &'a str,
    pub labels: &'a [&'a str],
    pub slots: u8,
    pub permitted: bool,
    pub available: bool,
}
#[derive(Clone, Copy)]
pub struct Runner<'a> {
    pub name: &'a str,
    pub node: &'a str,
    pub repo: &'a str,
    pub labels: &'a [&'a str],
    pub state: State,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// The job is already running, even if a stale queue still includes it.
    Busy(u64),
    Waiting,
    Starting,
    /// Lost delivery response or incomplete observation. Do not free the
    /// slot or dispatch a replacement on another node until reconciled.
    Uncertain,
}
#[derive(Debug, PartialEq, Eq)]
pub struct Start<'a> {
    pub job: u64,
    pub repo: &'a str,
    pub node: &'a str,
    pub labels: &'a [&'a str],
}
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Plan<'a> {
    pub start: Vec<Start<'a>>,
    pub stop: Vec<&'a str>,
    pub reconcile: Vec<&'a str>,
}

fn valid(label: &str) -> bool {
    (1..=64).contains(&label.len())
        && label
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}
fn labels(names: &[&str]) -> bool {
    names.iter().all(|s| valid(s)) && names.iter().any(|s| s.eq_ignore_ascii_case("self-hosted"))
}
fn covers(have: &[&str], wanted: &[&str]) -> bool {
    wanted
        .iter()
        .all(|w| have.iter().any(|h| h.eq_ignore_ascii_case(w)))
}
fn repo_key(name: &str) -> Result<String, &'static str> {
    let (owner, repository) = name.split_once('/').ok_or("missing owner")?;
    if owner.is_empty()
        || repository.is_empty()
        || owner.len() > 100
        || repository.len() > 100
        || [owner, repository].iter().any(|s| {
            matches!(*s, "." | "..")
                || !s
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
        })
    {
        return Err("invalid repository");
    }
    Ok(name.to_ascii_lowercase())
}

/// Local elapsed times only. An unchanged snapshot from before the grace
/// period cannot establish that delivery failed.
#[derive(Debug, PartialEq, Eq)]
pub enum Missing {
    Reserve,
    Expired,
    Absent,
}
pub fn missing(age_secs: u64, report_secs_after_start: Option<u64>) -> Missing {
    if report_secs_after_start.is_some_and(|s| s > 180 && s <= age_secs) {
        Missing::Absent
    } else if age_secs > 6 * 3600 {
        Missing::Expired
    } else {
        Missing::Reserve
    }
}

/// Jobs are supplied in queue order (queued time then job ID). A repository
/// hold applies to the whole queue before any assignment is considered.
pub fn schedule<'a>(
    jobs: &[Job<'a>],
    machines: &[Candidate<'a>],
    active: &[Runner<'a>],
) -> Result<Plan<'a>, &'static str> {
    let mut result = Plan::default();
    let mut free = BTreeMap::new();
    for m in machines {
        let slots = if m.available && m.permitted && labels(m.labels) {
            m.slots.min(4)
        } else {
            0
        };
        if !valid(m.node) || free.insert(m.node, (m.labels, slots, slots > 0)).is_some() {
            return Err("duplicate or absent machine");
        }
    }
    let mut seen = BTreeSet::new();
    let mut held = BTreeSet::new();
    for j in jobs {
        let key = repo_key(j.repo)?;
        if j.id == 0 || !seen.insert(j.id) {
            return Err("duplicate or absent job");
        }
        if j.trust != Trust::Trusted {
            held.insert(key);
        }
    }
    let mut names = BTreeSet::new();
    let mut spare = Vec::new();
    let mut busy = BTreeSet::new();
    let mut unresolved = BTreeSet::new();
    for r in active {
        let key = repo_key(r.repo)?;
        if !valid(r.name) || !valid(r.node) || !names.insert(r.name) {
            return Err("duplicate or absent runner");
        }
        let candidate = free.get_mut(r.node);
        let live = candidate.as_ref().is_some_and(|(have, _, eligible)| {
            *eligible && labels(r.labels) && covers(have, r.labels)
        });
        if let Some((_, remaining, _)) = candidate {
            *remaining = remaining.saturating_sub(1);
        }
        match r.state {
            State::Busy(job) => {
                busy.insert(job);
            }
            State::Uncertain => {
                if held.contains(&key) {
                    result.stop.push(r.name);
                }
                result.reconcile.push(r.name);
                unresolved.insert(key);
            }
            _ if held.contains(&key) => result.stop.push(r.name),
            _ if !live => {
                result.reconcile.push(r.name);
                unresolved.insert(key);
            }
            _ => spare.push((key, r.labels)),
        }
    }
    let mut requested = BTreeMap::<String, usize>::new();
    for job in jobs {
        if job.trust == Trust::Trusted
            && labels(job.labels)
            && !held.contains(&repo_key(job.repo)?)
            && !unresolved.contains(&repo_key(job.repo)?)
            && !busy.contains(&job.id)
        {
            for label in job.labels {
                *requested.entry(label.to_ascii_lowercase()).or_default() += 1;
            }
        }
    }
    for job in jobs {
        let key = repo_key(job.repo)?;
        if held.contains(&key)
            || unresolved.contains(&key)
            || busy.contains(&job.id)
            || !labels(job.labels)
        {
            continue;
        }
        for label in job.labels {
            if let Some(n) = requested.get_mut(&label.to_ascii_lowercase()) {
                *n = n.saturating_sub(1);
            }
        }
        if let Some(pos) = spare
            .iter()
            .position(|(repo, have)| *repo == key && covers(have, job.labels))
        {
            spare.remove(pos);
            continue;
        }
        // Preserve the few nodes capable of the most specific queued jobs.
        let Some((&node, (have, remaining, _))) = free
            .iter_mut()
            .filter(|(_, (have, n, _))| *n > 0 && covers(have, job.labels))
            .min_by_key(|(node, (have, n, _))| {
                let demand: usize = have
                    .iter()
                    .map(|label| {
                        requested
                            .get(&label.to_ascii_lowercase())
                            .copied()
                            .unwrap_or(0)
                    })
                    .sum();
                (demand, std::cmp::Reverse(*n), **node)
            })
        else {
            continue;
        };
        *remaining -= 1;
        result.start.push(Start {
            job: job.id,
            repo: job.repo,
            node,
            labels: have,
        });
    }
    Ok(result)
}

#[cfg(test)]
mod tests;
