//! A read-only comparison of independent components. Cache only the public
//! response. A component's version policy and running version are applied
//! after lookup. Never use this store for installation-authorized traffic.
use super::{catalog, Cache, Failure, Page, Snapshot, Source, GARAGE};
use daedalus_queries::release::{Coverage, Release};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, VecDeque},
    io,
    sync::Mutex,
    time::Instant,
};

mod scheduled;

const MAX_COMPONENTS: usize = 8;
const HOURLY_REQUESTS: usize = 40;
#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Budget {
    requests: VecDeque<u64>,
    until: u64,
}
impl Budget {
    fn next_allowed(&self) -> u64 {
        if self.requests.len() >= HOURLY_REQUESTS {
            self.until.max(self.requests[0].saturating_add(3600))
        } else {
            self.until
        }
    }
    fn start(&mut self, now: u64) -> Result<(), Failure> {
        while self
            .requests
            .front()
            .is_some_and(|at| now.saturating_sub(*at) >= 3600)
        {
            self.requests.pop_front();
        }
        let next = self.next_allowed();
        if now < next {
            return Err(Failure::Quota(next - now));
        }
        self.requests.push_back(now);
        Ok(())
    }
    fn pause(&mut self, now: u64, delay: u64) {
        self.until = self.until.max(now.saturating_add(delay));
    }
}

// Admit a bounded set up front. No caller-selected cache keys or URLs.
struct Reader {
    sources: BTreeMap<String, Source>,
    pages: BTreeMap<(String, usize), Cache>,
    budgets: [Mutex<Budget>; 2],
}
impl Reader {
    fn new(ids: &[&str]) -> io::Result<Self> {
        if !(1..=MAX_COMPONENTS).contains(&ids.len()) {
            return Err(io::Error::other("expected 1 to 8 release IDs"));
        }
        let mut inventory = catalog::inventory()?;
        let mut sources = BTreeMap::new();
        let mut pages = BTreeMap::new();
        for &id in ids {
            let source = inventory
                .remove(id)
                .filter(|s| s.branch.is_none())
                .ok_or_else(|| io::Error::other("invalid or duplicate release ID"))?;
            pages
                .entry((source.repo.clone(), source.page_size()))
                .or_default();
            sources.insert(id.to_owned(), source);
        }
        Ok(Self {
            sources,
            pages,
            budgets: Default::default(),
        })
    }
    fn read(
        &self,
        id: &str,
        clock: impl Fn() -> u64,
        mut request: impl FnMut(&Source, u8) -> Result<Page, Failure>,
    ) -> Result<Snapshot, Failure> {
        let source = self.sources.get(id).ok_or(Failure::Invalid)?;
        let cell = self
            .pages
            .get(&(source.repo.clone(), source.page_size()))
            .ok_or(Failure::Invalid)?;
        let budget = &self.budgets[usize::from(source.repo == GARAGE)];
        cell.read(
            &clock,
            || true,
            || {
                source.window(|n| {
                    budget
                        .lock()
                        .map_err(|_| Failure::Unavailable)?
                        .start(clock())?;
                    let response = request(source, n);
                    if let Some(delay) = pause_for(&response) {
                        budget
                            .lock()
                            .map_err(|_| Failure::Unavailable)?
                            .pause(clock(), delay)
                    }
                    response
                })
            },
        )
    }
}

fn pause_for(response: &Result<Page, Failure>) -> Option<u64> {
    match response {
        Ok(p) => p.backoff,
        Err(Failure::Quota(wait)) => Some(*wait),
        _ => None,
    }
}

fn row(source: &Source, version: &str, view: Snapshot) -> Result<Value, Failure> {
    let range = view.range(source, version).map_err(|_| Failure::Invalid)?;
    let summary = |r: Release<'_>| json!({"tag":r.tag,"url":r.link,"hasNotes":r.notes.is_some()});
    Ok(
        json!({"repo":source.repo,"ageSeconds":view.age,"stale":range.stale,
 "failedRefresh":view.failed_refresh.map(failure),"partial":range.coverage==Coverage::Partial,
 "runningKnown":range.running_known,"installed":range.installed.map(summary),
 "latestSeen":range.latest_seen.map(summary),"newer":range.newer.into_iter().map(summary).collect::<Vec<_>>() }),
    )
}
fn failure(f: Failure) -> Value {
    match f {
        Failure::Quota(s) => json!({"error":"quota","retrySeconds":s}),
        Failure::Invalid => json!({"error":"invalid"}),
        Failure::Unavailable => json!({"error":"unavailable"}),
        Failure::Revoked => json!({"error":"access"}),
    }
}
pub(super) fn check(args: &[String], scheduled: bool) -> io::Result<()> {
    let pairs = args
        .iter()
        .map(|a| {
            a.split_once('=')
                .filter(|(_, v)| {
                    v.len() <= 128 && !v.is_empty() && v.bytes().all(|c| c.is_ascii_graphic())
                })
                .ok_or_else(|| io::Error::other("expected component=version"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let reader = Reader::new(&pairs.iter().map(|p| p.0).collect::<Vec<_>>())?;
    let start = Instant::now();
    let mut rows = BTreeMap::new();
    for (id, version) in pairs {
        let request = |s: &Source, n| {
            let timeout = std::time::Duration::from_secs(18)
                .checked_sub(start.elapsed())
                .filter(|t| !t.is_zero())
                .ok_or(Failure::Unavailable)?;
            s.fetch_page(n, timeout.min(std::time::Duration::from_secs(6)))
        };
        let source = &reader.sources[id];
        let result = if scheduled {
            scheduled::check(source, request).and_then(|(view, next)| {
                let mut item = row(source, version, view)?;
                item["refreshAfterSeconds"] = json!(next);
                Ok(item)
            })
        } else {
            reader
                .read(id, || start.elapsed().as_secs(), request)
                .and_then(|view| row(source, version, view))
        };
        rows.insert(id, result.unwrap_or_else(failure));
    }
    println!("{}", json!(rows));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn page() -> Page {
        Page {
            releases: vec![],
            more: false,
            backoff: None,
        }
    }
    #[test]
    fn independent_providers_and_aliases() {
        let r = Reader::new(&["immich", "immich-machine-learning", "alloy", "garage"]).unwrap();
        let cold = r
            .read(
                "immich",
                || 0,
                |_, _| {
                    Ok(Page {
                        backoff: Some(700),
                        ..page()
                    })
                },
            )
            .unwrap();
        let hit = r
            .read("immich-machine-learning", || 1, |_, _| panic!())
            .unwrap();
        assert!(std::sync::Arc::ptr_eq(&cold.page, &hit.page));
        assert!(matches!(
            r.read("alloy", || 2, |_, _| panic!()),
            Err(Failure::Quota(698))
        ));
        assert!(r.read("garage", || 3, |_, _| Ok(page())).is_ok());
        let stale = r.read("immich", || 301, |_, _| panic!()).unwrap();
        assert_eq!(stale.failed_refresh, Some(Failure::Quota(399)));
        assert!(r.read("alloy", || 700, |_, _| Ok(page())).is_ok());
    }
    #[test]
    fn local_ceiling_and_admission() {
        for ids in [&["alloy", "alloy"][..], &["gluetun"], &["unknown"], &[]] {
            assert!(Reader::new(ids).is_err())
        }
        let mut b = Budget::default();
        for _ in 0..HOURLY_REQUESTS {
            b.start(0).unwrap()
        }
        assert_eq!(b.start(3599), Err(Failure::Quota(1)));
        b.start(3600).unwrap();
    }
}
