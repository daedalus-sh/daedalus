//! The tabs against Node's own assembly of the same collection:
//! `expected.json` is what `runs.ts`, `workflows.ts` and `minutes.ts` answer
//! for `collection.json` with the workflow files of `files.json` at `NOW`,
//! and what `scanWorkflow` and `cronWords` answer alone (recorded by
//! `node-harness.mjs`, which stubs `collect` with the collection, builds
//! the workflow rows as `readWorkflows` does, and leaves out `budget`,
//! which this module does not assemble).
use super::*;

const NOW: &str = "2026-12-17T12:00:00Z";

fn now() -> i64 {
    parse_ms(NOW).unwrap()
}
fn collection() -> Collection {
    let mut c: Collection = serde_json::from_str(include_str!("collection.json")).unwrap();
    with_files(&mut c.repos, &files());
    c
}
fn files() -> FilesDoc {
    serde_json::from_str(include_str!("files.json")).unwrap()
}
fn expected() -> Value {
    serde_json::from_str(include_str!("expected.json")).unwrap()
}

#[test]
fn runs_match_node() {
    assert_eq!(runs(&collection().repos, now()), expected()["runs"]);
}

#[test]
fn workflows_match_node() {
    assert_eq!(
        workflows(&collection().repos),
        Some(expected()["workflows"].clone())
    );
}

#[test]
fn scans_match_node() {
    let doc = files();
    let got: Vec<Value> = doc
        .repos
        .iter()
        .flat_map(|d| {
            d.files.iter().map(move |f| {
                json!({"path": format!("{}:{}", d.full_name, f.path), "file": scan::scan_workflow(&f.text)})
            })
        })
        .collect();
    assert_eq!(Value::from(got), expected()["scans"]);
    for pair in expected()["crons"].as_array().unwrap() {
        let (cron, words) = (pair[0].as_str().unwrap(), pair[1].as_str().unwrap());
        assert_eq!(scan::cron_words(cron), words, "{cron:?}");
    }
}

#[test]
fn without_published_files_there_is_no_workflows_tab() {
    let mut c: Collection = serde_json::from_str(include_str!("collection.json")).unwrap();
    assert_eq!(workflows(&c.repos), None);
    // A document naming every repository but one still leaves the tab out.
    let mut doc = files();
    doc.repos.pop();
    with_files(&mut c.repos, &doc);
    assert_eq!(workflows(&c.repos), None);
    // Nor does a document of another version, or an access never answered.
    let mut c: Collection = serde_json::from_str(include_str!("collection.json")).unwrap();
    let mut doc = files();
    doc.version = 2;
    with_files(&mut c.repos, &doc);
    assert!(c.repos.iter().all(|r| r.files.is_none()));
    let mut doc = files();
    doc.repos[0].access = "public!".into();
    with_files(&mut c.repos, &doc);
    assert!(c.repos[0].files.is_none() && c.repos[1].files.is_some());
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
    assert_eq!(workflows(&[]).unwrap()["totals"]["workflows"], 0);
}
