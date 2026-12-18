//! The 6.7.2 comparisons, counted: how often the Rust updaters' plan matched
//! what each bash update verb did. `host/updates-compare.sh` (the verbs'
//! ExecStopPost while `fleet.daedalus.updatesPlan = "compare"`) keeps the
//! counts by kind and verdict in a root-owned JSON file; the controller's
//! metrics page exports them beside the dispatch comparisons as
//! `daedalus_updates_plan_comparisons_total{verb,verdict}`. The file is
//! `DAEDALUS_UPDATES_PLAN_COUNTS`; unset or unreadable, nothing is printed.
//!
//! Kinds and verdict words only: the file holds no run, pin or detail.
use serde_json::Value;

/// Every verdict `daedalus-updates` `compare::Verdict` names, so each
/// series exists from a verb's first comparison, at zero.
pub const VERDICTS: [&str; 4] = ["match", "differ", "cut", "invalid"];

/// The kinds the verbs are, by the name each verb's unit carries.
const VERBS: [(&str, &str); 4] = [
    ("image", "image-update"),
    ("version", "version-update"),
    ("engine", "engine-update"),
    ("claude-code", "claude-code-update"),
];

/// The counts as Prometheus text, read from the file the env names.
pub fn text() -> String {
    let Some(path) = std::env::var_os("DAEDALUS_UPDATES_PLAN_COUNTS") else {
        return String::new();
    };
    match std::fs::read(&path) {
        Ok(raw) => serde_json::from_slice(&raw)
            .map(|v| render(&v))
            .unwrap_or_default(),
        Err(_) => String::new(),
    }
}

/// `{"<kind>": {"<verdict>": n}}` as the counter. A kind or a verdict this
/// does not know (a trace too broken to name its kind) is counted under
/// `unknown` and `invalid`; anything that is not a count is skipped.
fn render(counts: &Value) -> String {
    let Some(kinds) = counts.as_object().filter(|k| !k.is_empty()) else {
        return String::new();
    };
    let mut rows: std::collections::BTreeMap<&str, [u64; VERDICTS.len()]> = Default::default();
    for (kind, verdicts) in kinds {
        let verb = VERBS
            .iter()
            .find(|(k, _)| k == kind)
            .map_or("unknown", |(_, v)| v);
        let row = rows.entry(verb).or_default();
        for (word, n) in verdicts.as_object().into_iter().flatten() {
            let Some(n) = n.as_u64() else { continue };
            let i = VERDICTS
                .iter()
                .position(|v| v == word)
                .unwrap_or(VERDICTS.len() - 1);
            row[i] += n;
        }
    }
    let mut out = String::from(
        "# HELP daedalus_updates_plan_comparisons_total The Rust updaters' plan beside each bash update verb's run, by verdict.\n\
         # TYPE daedalus_updates_plan_comparisons_total counter\n",
    );
    for (verb, row) in rows {
        for (verdict, n) in VERDICTS.iter().zip(row) {
            out.push_str(&format!(
                "daedalus_updates_plan_comparisons_total{{verb=\"{verb}\",verdict=\"{verdict}\"}} {n}\n"
            ));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_by_verb_and_verdict() {
        let counts = serde_json::json!({
            "image": {"match": 3, "differ": 1},
            "claude-code": {"cut": 2},
            "": {"invalid": 1},
            "engine": {"match": "x", "odd": 2},
        });
        let text = render(&counts);
        assert!(text.contains(
            "daedalus_updates_plan_comparisons_total{verb=\"image-update\",verdict=\"match\"} 3\n"
        ));
        assert!(text.contains("{verb=\"image-update\",verdict=\"differ\"} 1\n"));
        assert!(text.contains("{verb=\"image-update\",verdict=\"cut\"} 0\n"));
        assert!(text.contains("{verb=\"claude-code-update\",verdict=\"cut\"} 2\n"));
        assert!(text.contains("{verb=\"unknown\",verdict=\"invalid\"} 1\n"));
        // A word it does not know is an invalid comparison; a non-count is skipped.
        assert!(text.contains("{verb=\"engine-update\",verdict=\"invalid\"} 2\n"));
        assert!(text.contains("{verb=\"engine-update\",verdict=\"match\"} 0\n"));
        assert_eq!(render(&serde_json::json!({})), "");
        assert_eq!(render(&serde_json::json!([1])), "");
    }
}
