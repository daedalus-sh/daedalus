//! What the integrations share, proven with the sample one: it is its two
//! files and its line in `ALL`, and nothing here names a game.
use super::sample::{heard, DETAIL, ROWS};
use super::*;
use crate::controller::decisions::exec::upkeep;
use crate::integrations::sample::{ID, INTEGRATION};
use serde_json::json;

fn line(id: &str, body: Value) -> String {
    json!({"e": "nodes.integration", "p": {"id": "m", "integration": id, "body": body}}).to_string()
}

#[tokio::test]
async fn a_message_reaches_its_own_folder_and_no_other() {
    let _one = reset();
    feed(&line("nobody", json!({"key": "a"})));
    assert_eq!(heard(), None);
    feed(&line(ID, json!({"key": "a"})));
    assert_eq!(heard(), Some(json!({"key": "a"})));
    assert!(operation("sample.now").is_some() && operation("sample.gone").is_none());
}

/// The manifest says which are detail and for how long; the rest stays until
/// the owner deletes it.
#[test]
fn detail_ends_by_the_manifest_and_the_owner_deletes_the_rest() -> Result<()> {
    let _one = reset();
    let dir = std::env::temp_dir().join(format!("integrations-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let mut store = Store::open(&dir.join("core.sqlite"))?;
    upkeep::history_for_tests(&mut store, &[])?;
    let mut keeper = (INTEGRATION.controller.keeper)();
    let mut copy = super::super::games::Copy {
        store: &mut store,
        feeds: None,
    };
    let body = parse(r#"{"key":"k","n":1}"#).unwrap();
    keeper.keep(&mut copy, "m", &body, 0.0)?;
    run_write(&mut store, "sample.name", &json!({"key": "named"}))?;
    let rows = |s: &Store, t| s.game_fields(t, None, &["$.key"]).map(|r| r.len());
    assert_eq!((rows(&store, ROWS)?, rows(&store, DETAIL)?), (2, 1));

    let today = chrono::Utc::now();
    let day = chrono::Duration::days(1);
    assert_eq!(expire(&mut store, today + day * 6)?, 0);
    assert_eq!(expire(&mut store, today + day * 8)?, 1);
    assert_eq!((rows(&store, ROWS)?, rows(&store, DETAIL)?), (2, 0));

    let before = forgotten();
    forget(&mut store, ID)?;
    assert_eq!(rows(&store, ROWS)?, 0);
    assert!(heard().is_none() && forgotten() > before);
    assert!(forget(&mut store, "nobody").is_err());
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}

#[test]
fn a_machine_is_asked_by_its_system_and_its_row() {
    let on = [&INTEGRATION];
    let said = |v: bool| BTreeMap::from([(ID.to_owned(), v)]);
    let none = BTreeMap::new();
    assert_eq!(wanted(&on, "macos", &none), [ID]);
    assert!(wanted(&on, "macos", &said(false)).is_empty());
    assert!(wanted(&on, "ios", &said(true)).is_empty());
    assert!(wanted(&[], "macos", &said(true)).is_empty());
}

/// Its page is found by the module, the category and the tab.
#[test]
fn a_page_is_its_own_modules() {
    assert!(page(ID, "gaming", "sample").is_some());
    assert!(page(ID, "gaming", "league").is_none());
    assert!(page("nobody", "gaming", "sample").is_none());
}

/// No export says it runs, so its door is closed.
#[test]
fn a_door_is_open_only_while_its_module_runs() {
    let known: Vec<_> = doors().map(|(i, _)| i.id).collect();
    assert_eq!(known.len(), ALL.len());
    let runs = json!({"data": {ID: true}});
    assert!(running(Some(&runs)).iter().any(|i| i.id == ID));
    assert!(running(Some(&json!({"data": {ID: false}}))).is_empty());
    assert!(running(None).is_empty());
    assert!(!open("/mcp/sample"));
    ON.sync_scope(vec![&INTEGRATION], || {
        assert!(open("/mcp/sample") && !open("/mcp/nobody"));
    });
}
