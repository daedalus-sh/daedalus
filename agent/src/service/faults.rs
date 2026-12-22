//! What goes wrong inside the controller and shows on no page: its store not
//! answering, a machine's link closed, a machine write whose outcome is not
//! known. Counted since the process started, on its metrics page
//! (controller/metrics_page.rs); the monitoring module's rules read them.
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::Mutex;

/// Who asked the store: a link's check, the reconciler of runs in doubt, the
/// machines' owner, the enrollment cleanup. Each series exists from the
/// start, so a first failure is an increase.
const PLACES: [&str; 4] = ["link", "doubts", "owner", "cleanup"];
static STORE_ERRORS: [AtomicU64; PLACES.len()] = [const { AtomicU64::new(0) }; PLACES.len()];
/// By why a connection ended: accept.rs's own words, a fixed set.
static LINK_CLOSES: Mutex<BTreeMap<&'static str, u64>> = Mutex::new(BTreeMap::new());
static RUNS_UNKNOWN: AtomicU64 = AtomicU64::new(0);
static RUNS_WAITING: AtomicU64 = AtomicU64::new(0);

/// The store did not answer `place`.
pub fn store_error(place: &str) {
    if let Some(i) = PLACES.iter().position(|p| *p == place) {
        STORE_ERRORS[i].fetch_add(1, Relaxed);
    }
}

pub fn link_closed(why: &'static str) {
    let mut closes = LINK_CLOSES.lock().unwrap_or_else(|p| p.into_inner());
    *closes.entry(why).or_default() += 1;
}

/// A run settled `unknown`: the operator's to look at.
pub fn run_unknown() {
    RUNS_UNKNOWN.fetch_add(1, Relaxed);
}

/// How many runs in doubt the last pass left waiting for evidence.
pub fn runs_waiting(n: usize) {
    RUNS_WAITING.store(n as u64, Relaxed);
}

/// All of it as Prometheus text.
pub fn text() -> String {
    let mut out = String::new();
    for (place, n) in PLACES.iter().zip(&STORE_ERRORS) {
        let n = n.load(Relaxed);
        out += &format!("daedalus_store_errors_total{{where=\"{place}\"}} {n}\n");
    }
    let closes = LINK_CLOSES.lock().unwrap_or_else(|p| p.into_inner());
    for (why, n) in closes.iter() {
        out += &format!("daedalus_link_closes_total{{reason=\"{why}\"}} {n}\n");
    }
    out += &format!(
        "daedalus_runs_unknown_total {}\ndaedalus_runs_in_doubt {}\n",
        RUNS_UNKNOWN.load(Relaxed),
        RUNS_WAITING.load(Relaxed)
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_series_stands_from_the_start_and_moves() {
        let at = |series: &str| -> Option<u64> {
            let text = text();
            let line = text.lines().find(|l| l.starts_with(series))?;
            line.rsplit(' ').next()?.parse().ok()
        };
        for place in PLACES {
            assert!(at(&format!("daedalus_store_errors_total{{where=\"{place}\"}}")).is_some());
        }
        let (errors, runs) = (
            "daedalus_store_errors_total{where=\"cleanup\"}",
            "daedalus_runs_unknown_total",
        );
        let before = (at(errors).unwrap(), at(runs).unwrap());
        store_error("cleanup");
        store_error("nowhere");
        run_unknown();
        link_closed("a test's reason");
        assert!(at(errors).unwrap() > before.0 && at(runs).unwrap() > before.1);
        assert_eq!(
            at("daedalus_link_closes_total{reason=\"a test's reason\"}"),
            Some(1)
        );
        assert!(at("daedalus_runs_in_doubt").is_some());
    }
}
