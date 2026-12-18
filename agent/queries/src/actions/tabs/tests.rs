//! The tabs against Node's own assembly of the same collection:
//! `expected.json` is what `runs.ts`, `workflows.ts` and `minutes.ts` answer
//! for `collection.json` at `NOW` (recorded by `node-harness.mjs`, which
//! stubs `collect` with the collection and leaves out `budget` and the
//! workflow rows' `access`, neither of which this module assembles).
use super::*;

const NOW: &str = "2026-12-17T12:00:00Z";

fn now() -> i64 {
    parse_ms(NOW).unwrap()
}
fn collection() -> Collection {
    serde_json::from_str(include_str!("collection.json")).unwrap()
}
fn expected() -> Value {
    serde_json::from_str(include_str!("expected.json")).unwrap()
}

#[test]
fn runs_match_node() {
    assert_eq!(runs(&collection().repos, now()), expected()["runs"]);
}

#[test]
fn workflows_match_node_without_files() {
    assert_eq!(workflows(&collection().repos), expected()["workflows"]);
}

#[test]
fn minutes_match_node() {
    assert_eq!(
        minutes(&collection().repos, now()),
        Some(expected()["minutes"].clone())
    );
}

#[test]
fn numbers_are_written_as_javascript_writes_them() {
    assert_eq!(js(223.0), json!(223));
    assert_eq!(js(311.975), json!(311.975));
    assert_eq!(js(f64::NAN), Value::Null);
}

#[test]
fn an_empty_collection_is_an_empty_tab() {
    let r = runs(&[], now());
    assert_eq!(r["totals"]["watched"], 0);
    assert_eq!(r["days"].as_array().unwrap().len(), 30);
    assert_eq!(workflows(&[])["totals"]["workflows"], 0);
}
