//! Who may do what, for every action and every client, as the doors decide it
//! now. `fixtures/actions.json` was written from the tables the declarations
//! replaced (Daedalus 1.0, wave 7.1): a line that changes there is a
//! permission that changed. `DAEDALUS_ACTIONS_WRITE=1` writes it.
use super::*;
use crate::controller::admission::{admits, Caller};
use daedalus_controller_core::operations::{all, Action, Mode};
use daedalus_people::Role;
use daedalus_store::ownership::enrollment::grants::devices::Level;
use serde_json::{json, Value};

const ROLES: [(Role, &str); 3] = [
    (Role::Guest, "guest"),
    (Role::Member, "member"),
    (Role::Owner, "owner"),
];

fn row(action: &Action) -> Value {
    let id = action.id;
    let mut row = json!({ "who": action.who.label(), "level": action.mode.label() });
    let mut browser = vec![];
    if admits(action, Caller::Stranger) {
        browser.push("anyone");
    }
    browser.extend(
        ROLES
            .iter()
            .filter(|(role, _)| admits(action, Caller::Person(*role)))
            .map(|(_, name)| *name),
    );
    if admits(action, Caller::Reader) {
        browser.push("reader");
    }
    // The route a page and the reader ask by agrees.
    let at = |method| match route(&method, &format!("/operations/{id}")) {
        Route::Operation(a) => Some(("page", a.id)),
        Route::Reader(a) => Some(("reader", a.id)),
        _ => None,
    };
    let page = action.browser.is_some();
    assert_eq!(at(hyper::Method::POST), page.then_some(("page", id)));
    let reader = browser.contains(&"reader");
    assert_eq!(at(hyper::Method::GET), reader.then_some(("reader", id)));
    if page {
        assert!(operations::handler(id).is_some(), "{id}");
        row["browser"] = json!(browser);
    } else {
        assert!(browser.is_empty(), "{id}");
    }

    let mut device = vec![];
    for (role, name) in ROLES {
        for (level, said) in [
            (None, "no level"),
            (Some(Level::Look), "look"),
            (Some(Level::Act), "act"),
        ] {
            if admits(action, Caller::Device { role, level }) {
                device.push(format!("{name}, {said}"));
            }
        }
    }
    row["device"] = json!(device);
    if let Some((method, path)) = action.phone {
        row["phone"] = json!(format!("{method} /api/v1{path}"));
    }

    let holds = |group| -> Vec<&str> {
        [("read", false), ("write", true)]
            .into_iter()
            .filter(|(_, writes)| {
                let writes = *writes;
                admits(action, Caller::Token { group, writes })
            })
            .map(|(scope, _)| scope)
            .collect()
    };
    for group in mcp::groups() {
        let own = action.ai.as_ref().is_some_and(|t| t.path == group);
        assert!(own || holds(group).is_empty(), "{id} at {group}");
    }
    if let Some(tool) = &action.ai {
        let tokens = holds(tool.path);
        assert!(mcp::names(tool.path).contains(&id.to_owned()), "{id}");
        assert!(mcp::handler(id).is_some(), "{id}");
        row["ai"] = json!([{ "endpoint": tool.path, "tokens": tokens }]);
    }
    row
}

/// The rows of the core's own actions, or of those of the integration `of`,
/// which each start with its id and are held in its folder.
pub(crate) async fn table(of: Option<&'static str>) -> String {
    let ctx = operations::Context::configured();
    let mut lines = vec![];
    let owner = |name: &str| crate::integrations::find(name).map(|i| i.id);
    for action in all() {
        let id = action.id;
        if owner(id.split('.').next().unwrap()) != of {
            continue;
        }
        lines.push(format!("  {}: {}", json!(id), row(action)));
        // What the door does with a read token's write, before its handler.
        if action.ai.is_some() && action.mode == Mode::Write {
            assert_eq!(
                mcp::refused_to_a_read_token(&ctx, id).await,
                format!("{id} needs a write token; this token is read-only, so nothing was done.")
            );
        }
    }
    // Every byte a client reads as a tool list.
    let paths: Vec<String> = match of {
        None => mcp::PATHS.iter().map(|p| (*p).to_owned()).collect(),
        Some(id) => vec![format!("/mcp/{id}")],
    };
    for path in &paths {
        use sha2::{Digest, Sha256};
        let sum = hex::encode(Sha256::digest(mcp::list(path).as_bytes()));
        lines.push(format!(
            "  {}: {}",
            json!(format!("tools of {path}")),
            json!(sum)
        ));
    }
    format!("{{\n{}\n}}\n", lines.join(",\n"))
}

#[tokio::test]
async fn every_client_may_do_what_the_file_says() {
    let text = table(None).await;
    if std::env::var_os("DAEDALUS_ACTIONS_WRITE").is_some() {
        let file = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/src/service/web/fixtures/actions.json"
        );
        std::fs::write(file, &text).unwrap();
        return;
    }
    let was = include_str!("fixtures/actions.json");
    for (now, was) in text.lines().zip(was.lines()) {
        assert_eq!(now, was);
    }
    assert_eq!(text, was);
}
