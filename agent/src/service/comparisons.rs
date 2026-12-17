//! The `both` verdicts, counted. The web front compares a Rust handler with
//! Node's reply for every operation `site/dispatch.json` runs `both`
//! (web/mod.rs `compared`); each verdict word lands here, per operation id,
//! and the controller's metrics page (controller/metrics_page.rs) exports the
//! counts so a comparison can be read from Prometheus instead of a log line.
//!
//! Ids and verdict words only: never an input, a value or either reply. An
//! id only reaches this after the catalog resolved it to `both`, so the
//! label set is the catalog's, bounded.
use std::collections::BTreeMap;
use std::sync::Mutex;

/// Every verdict `web/operations.rs` `verdict` can return, so each series
/// exists from the first comparison of an operation, at zero.
/// `stale`: the handler answered from a copy still behind Node after its
/// bounded catch-up (the deploy platform, wave 6.8.2), so no verdict on it.
pub const VERDICTS: [&str; 5] = [
    "match",
    "mismatch",
    "rust-refused-input",
    "rust-failed",
    "stale",
];

static COUNTS: Mutex<BTreeMap<String, [u64; VERDICTS.len()]>> = Mutex::new(BTreeMap::new());

/// One verdict for one operation. An unknown word is not counted.
pub fn record(operation: &str, verdict: &str) {
    let Some(i) = VERDICTS.iter().position(|v| *v == verdict) else {
        return;
    };
    if let Ok(mut counts) = COUNTS.lock() {
        counts.entry(operation.to_owned()).or_default()[i] += 1;
    }
}

/// One operation's counts, by verdict, in [`VERDICTS`] order: what the
/// dispatch view (web/dispatch.rs) shows beside a `both` row.
pub fn counts(operation: &str) -> Option<[u64; VERDICTS.len()]> {
    COUNTS.lock().ok()?.get(operation).copied()
}

/// The counts as Prometheus text: `daedalus_dispatch_comparisons_total`
/// with `operation` and `verdict`. Empty until a first comparison ran.
pub fn text() -> String {
    let Ok(counts) = COUNTS.lock() else {
        return String::new();
    };
    render(&counts)
}

fn render(counts: &BTreeMap<String, [u64; VERDICTS.len()]>) -> String {
    if counts.is_empty() {
        return String::new();
    }
    let mut out = String::from(
        "# HELP daedalus_dispatch_comparisons_total Rust-beside-Node comparisons of `both` operations, by verdict.\n\
         # TYPE daedalus_dispatch_comparisons_total counter\n",
    );
    for (operation, row) in counts {
        // Catalog ids are [a-z0-9._-]; anything else is never printed.
        if !operation
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b))
        {
            continue;
        }
        for (verdict, n) in VERDICTS.iter().zip(row) {
            out.push_str(&format!(
                "daedalus_dispatch_comparisons_total{{operation=\"{operation}\",verdict=\"{verdict}\"}} {n}\n"
            ));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_by_operation_and_verdict() {
        let mut counts = BTreeMap::new();
        let mut add = |op: &str, v: &str| {
            let i = VERDICTS.iter().position(|x| *x == v).unwrap();
            counts.entry(op.to_owned()).or_insert([0; VERDICTS.len()])[i] += 1;
        };
        add("updates.changelog", "match");
        add("updates.changelog", "match");
        add("updates.changelog", "mismatch");
        add("bad\"id", "match");
        let text = render(&counts);
        assert!(text.contains(
            "daedalus_dispatch_comparisons_total{operation=\"updates.changelog\",verdict=\"match\"} 2\n"
        ));
        assert!(text.contains("verdict=\"mismatch\"} 1\n"));
        assert!(text.contains("verdict=\"rust-failed\"} 0\n"));
        assert!(!text.contains("bad"));
        assert_eq!(render(&BTreeMap::new()), "");
    }

    #[test]
    fn unknown_words_are_dropped() {
        record("test.op", "maybe");
        assert!(!text().contains("test.op"));
        record("test.op", "rust-failed");
        assert!(text().contains("operation=\"test.op\",verdict=\"rust-failed\"} 1"));
    }
}
