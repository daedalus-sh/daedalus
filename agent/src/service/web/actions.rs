//! Who may do what, for every action and every client, as the doors decide it
//! now. `fixtures/actions.json` was written from the tables this replaced
//! (Daedalus 1.0, wave 7.1): a line that changes there is a permission that
//! changed. `DAEDALUS_ACTIONS_WRITE=1` writes it.
use super::*;
use crate::controller::enrollment::grants::admits;
use daedalus_controller_core::operations::{Endpoint, Mode, Policy};
use daedalus_people::Role;
use daedalus_store::ownership::enrollment::grants::devices::Level;
use serde_json::json;
use std::collections::BTreeMap;

const ROLES: [(Role, &str); 3] = [
    (Role::Guest, "guest"),
    (Role::Member, "member"),
    (Role::Owner, "owner"),
];

fn actions(catalog: &Catalog) -> BTreeMap<String, serde_json::Value> {
    let mut all = BTreeMap::new();
    let mut row = |id: &str, mode: Mode, place: &str, value: serde_json::Value| {
        let row = all
            .entry(id.to_owned())
            .or_insert_with(|| json!({ "who": catalog.access(id).unwrap().label() }));
        let writes = mode == Mode::Write;
        assert!(row.get("writes").is_none_or(|w| *w == writes), "{id}");
        row["writes"] = writes.into();
        match row.get_mut(place) {
            Some(serde_json::Value::Array(more)) => {
                more.extend(value.as_array().unwrap().iter().cloned())
            }
            _ => row[place] = value,
        }
    };
    for (id, a) in catalog.browser() {
        let access = catalog.access(id).unwrap();
        let mut may = vec![];
        if access == Access::SignIn {
            may.push("anyone");
        }
        for (role, name) in ROLES {
            if daedalus_people::permits(role, access) {
                may.push(name);
            }
        }
        let path = format!("/operations/{id}");
        let reader = route(catalog, &hyper::Method::GET, &path) == Route::Reader(id);
        assert_eq!(reader, sole::readable(catalog, id), "{id}");
        if reader {
            may.push("reader");
        }
        assert_eq!(
            route(catalog, &hyper::Method::POST, &path),
            Route::Operation(id)
        );
        assert!(operations::handler(id).is_some(), "{id}");
        assert_eq!(
            a.policy == Policy::Admin && a.mode == Mode::Read,
            may == ["owner"] && a.mode == Mode::Read,
            "{id}"
        );
        row(id, a.mode, "browser", json!(may));
    }
    for (endpoint, id) in catalog.phone_operations() {
        let Endpoint::Phone { method, route } = endpoint else {
            unreachable!()
        };
        let mut may = vec![];
        for (role, name) in ROLES {
            for (level, said) in [
                (None, "no level"),
                (Some(Level::Look), "look"),
                (Some(Level::Act), "act"),
            ] {
                if admits(catalog, endpoint, id, role, level).is_ok() {
                    may.push(format!("{name}, {said}"));
                }
            }
        }
        let mode = catalog.lookup(endpoint, id).unwrap().mode;
        row(
            id,
            mode,
            "phone",
            json!([{ "route": format!("{method} {route}"), "may": may }]),
        );
    }
    for path in mcp::PATHS {
        for tool in mcp::names(path) {
            let (endpoint, a) = catalog.mcp_tool(&tool).unwrap();
            assert!(matches!(&endpoint, Endpoint::Mcp { path: p, .. } if p == path));
            assert!(catalog.lookup(&endpoint, &tool).is_some());
            assert!(mcp::handler(&tool).is_some(), "{tool}");
            let scopes: &[&str] = match a.mode {
                Mode::Read => &["read", "write"],
                Mode::Write => &["write"],
            };
            row(
                &tool,
                a.mode,
                "ai",
                json!([{ "endpoint": path, "tokens": scopes }]),
            );
        }
    }
    assert_eq!(all.len(), catalog.operation_count());
    all
}

#[tokio::test]
async fn every_client_may_do_what_it_could_before() {
    let catalog = Catalog::load().unwrap();
    let actions = actions(&catalog);
    // The scope is what the door does, not what a table says: a read token's
    // write is refused before its handler.
    let ctx = operations::Context::configured();
    for (id, row) in &actions {
        if row.get("ai").is_some() && row["writes"] == true {
            let said = mcp::refused_to_a_read_token(&ctx, &catalog, id).await;
            assert_eq!(
                said,
                format!("{id} needs a write token; this token is read-only, so nothing was done.")
            );
        }
    }
    let mut lines: Vec<String> = actions
        .iter()
        .map(|(id, row)| format!("  {}: {row}", json!(id)))
        .collect();
    // Every byte a client reads as a tool list.
    for path in mcp::PATHS {
        use sha2::{Digest, Sha256};
        let sum = hex::encode(Sha256::digest(mcp::list(path).as_bytes()));
        lines.push(format!(
            "  {}: {}",
            json!(format!("tools of {path}")),
            json!(sum)
        ));
    }
    let text = format!("{{\n{}\n}}\n", lines.join(",\n"));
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
