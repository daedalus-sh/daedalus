//! A declared slice answers what the host's `.data.ts` it replaces wrote
//! (a host module's `page/<category>.<tab>.data.ts`), with the
//! keys in the declaration's order, which is nix's.
use super::super::reports::{stringify, J};
use super::super::{category, facts::Facts, load_module, Inventory, Selected};
use super::*;
use std::collections::{BTreeMap, BTreeSet};

fn rt() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
}
fn table(json: &str) -> Table {
    Table::parse(json.as_bytes()).expect("a table")
}
fn listing(rows: &[(&str, &[&str])]) -> BTreeMap<String, Vec<String>> {
    rows.iter()
        .map(|(m, files)| {
            (
                (*m).to_owned(),
                files.iter().map(|f| (*f).to_owned()).collect(),
            )
        })
        .collect()
}
fn text(j: &J) -> String {
    stringify(Some(j))
}

/// A tab only the host draws (a module of its own, a page of its own).
const TRAINING: &str = r#"{"workout-log":{"health.training":{"input":"health.training.feeds","data":{"feed":"workout-log-server","gap":{"$pendingGap":{"$imageTag":"workout-log-server"}},"version":{"$imageTag":"workout-log-server"}}}}}"#;

#[test]
fn a_host_only_tab_is_its_declared_slice() {
    let pages = Inventory::of(&listing(&[("workout-log", &["health.training.page.tsx"])]))
        .with_declared(table(TRAINING));
    let f = Facts::fixed(
        &[("workout-log", true)],
        &[("workout-log-server", "1.4.0")],
        None,
        Selected::default(),
    );
    let c = category("health").unwrap();
    let got = rt()
        .block_on(load_module(&f, &pages, c, "training"))
        .unwrap();
    assert_eq!(
        text(&got),
        r#"{"kind":"health","data":{"feed":"workout-log-server","gap":{"installed":"1.4.0","latest":null,"behind":[],"releases":[],"note":"the release feed did not answer"},"version":"1.4.0","tab":"training"},"pages":["workout-log"]}"#
    );
    // Its module off: the tab is off, as Node's.
    let off = Facts::fixed(&[("workout-log", false)], &[], None, Selected::default());
    let got = rt()
        .block_on(load_module(&off, &pages, c, "training"))
        .unwrap();
    assert_eq!(
        text(&got),
        r#"{"kind":"health","data":{"tab":"training"},"off":true}"#
    );
}

/// A host module's slice beside the catalog's calibre-web page.
#[test]
fn a_declared_slice_merges_after_the_catalog_page() {
    let pages = Inventory::of(&listing(&[
        ("calibre-web", &["media.calibre.data.ts", "media.calibre.page.tsx"]),
        ("shelf-tools", &["media.calibre.page.tsx"]),
    ]))
    .with_declared(table(
        r#"{"shelf-tools":{"media.calibre":{"input":"media.calibre.feeds","data":{"calibreMcp":{"feed":"shelf-tools-server","gap":{"$pendingGap":{"$env":"D_TEST_UNSET_SHELF_VERSION"}},"version":{"$env":"D_TEST_UNSET_SHELF_VERSION"}}}}}}"#,
    ));
    let f = Facts::fixed(
        &[("calibre-web", true), ("shelf-tools", true)],
        &[("calibre-web", "0.6.24")],
        None,
        Selected::default(),
    );
    let c = category("media").unwrap();
    let got = rt()
        .block_on(load_module(&f, &pages, c, "calibre"))
        .unwrap();
    assert_eq!(
        text(&got),
        r#"{"kind":"media","data":{"metricsState":"pending","version":"0.6.24","gap":{"installed":"0.6.24","latest":null,"behind":[],"releases":[],"note":"the release feed did not answer"},"books":null,"authors":null,"series":null,"categories":null,"disk":{"usedBytes":null,"freeBytes":null},"calibreMcp":{"feed":"shelf-tools-server","gap":{"installed":null,"latest":null,"behind":[],"releases":[],"note":"the release feed did not answer"},"version":null},"tab":"calibre"},"pages":["calibre-web","shelf-tools"]}"#
    );
}

#[test]
fn sources_answer_as_the_loaders_did() {
    let f = Facts::fixed(&[], &[("ledger", "3.13.0")], None, Selected::default());
    let rt = rt();
    let one = |t: &str| {
        let slice = Slice {
            input: None,
            data: serde_json::from_str(t).unwrap(),
        };
        text(&rt.block_on(slice_of(&f, &slice)).unwrap())
    };
    // A commit pin's build, pending while something runs.
    assert_eq!(
        one(r#"{"build":{"$pendingBuild":"abc1234"}}"#),
        r#"{"build":{"running":"abc1234","builtOn":null,"behind":[],"note":"the release feed did not answer"}}"#
    );
    assert_eq!(
        one(r#"{"build":{"$pendingBuild":{"$env":"D_TEST_UNSET_REV"}}}"#),
        r#"{"build":{"running":null,"builtOn":null,"behind":[],"note":null}}"#
    );
    // The image's version, and the gap of its `version`.
    assert_eq!(
        one(
            r#"{"running":{"$imageVersion":"ledger"},"gap":{"$pendingGap":{"$imageVersion":"ledger","$at":"/version"}}}"#
        ),
        r#"{"gap":{"installed":"3.13.0","latest":null,"behind":[],"releases":[],"note":"the release feed did not answer"},"running":{"version":"3.13.0","source":"pin","revision":null}}"#
    );
    // Literals are themselves, arrays element by element.
    assert_eq!(
        one(r#"{"a":[1,"x",null,{"$imageTag":"ledger"}],"b":{"c":true}}"#),
        r#"{"a":[1,"x",null,"3.13.0"],"b":{"c":true}}"#
    );
    // `$at` past what is there is null.
    assert_eq!(
        one(r#"{"v":{"$imageVersion":"ledger","$at":"/nothing/here"}}"#),
        r#"{"v":null}"#
    );
}

async fn slice_of(f: &Facts, s: &Slice) -> Load {
    slice(f, "a-module", s).await
}

#[test]
fn a_call_held_by_its_input_dials_nothing() {
    let held = Selected {
        metric: Some("inputs"),
        inputs: BTreeSet::from(["media.calibre.feeds".to_owned()]),
    };
    let f = Facts::fixed(&[], &[], None, held);
    let s = Slice {
        input: Some("media.calibre.feeds".into()),
        data: serde_json::from_str(r#"{"stats":{"$call":"stats"}}"#).unwrap(),
    };
    assert_eq!(
        text(&rt().block_on(slice(&f, "tracker-tools", &s)).unwrap()),
        r#"{"stats":null}"#
    );
    // Not held, on a box with no declared calls: unanswered, so null.
    let f = Facts::fixed(&[], &[], None, Selected::default());
    assert_eq!(
        text(&rt().block_on(slice(&f, "tracker-tools", &s)).unwrap()),
        r#"{"stats":null}"#
    );
}

#[test]
fn a_source_the_controller_does_not_know_refuses_the_table() {
    for bad in [
        r#"{"m":{"a.b":{"data":{"x":{"$eval":"1+1"}}}}}"#,
        r#"{"m":{"a.b":{"data":{"x":{"$env":"A","$imageTag":"b"}}}}}"#,
        r#"{"m":{"a.b":{"data":{"x":{"$env":"A","$inputs":{}}}}}}"#,
        r#"{"m":{"a.b":{"data":{"x":{"$env":""}}}}}"#,
        r#"{"m":{"a.b":{"data":{"x":{"$imageTag":"c","$at":"version"}}}}}"#,
        r#"{"m":{"a.b":{"data":{"x":{"$call":"c","$inputs":{"id":1}}}}}}"#,
        r#"{"m":{"a.b":{"data":{"x":{"$pendingGap":{"$nope":1}}}}}}"#,
        r#"{"m":{"a.b":{"data":[1]}}}"#,
        r#"{"m":{"a.b":{"input":1,"data":{}}}}"#,
    ] {
        assert!(Table::parse(bad.as_bytes()).is_none(), "{bad}");
    }
    let t = table(TRAINING);
    assert!(t.get("workout-log", "health", "training").is_some());
    assert!(t.get("workout-log", "health", "record").is_none());
    assert_eq!(
        t.entries().collect::<Vec<_>>(),
        vec![("health/training".to_owned(), "workout-log")]
    );
    // The controller-core reads the same keys for its dispatch check.
    assert_eq!(
        daedalus_controller_core::operations::declared_tabs(TRAINING.as_bytes()).unwrap(),
        vec!["health.training".to_owned()]
    );
}
