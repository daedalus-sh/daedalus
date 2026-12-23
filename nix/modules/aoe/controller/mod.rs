//! What the box does with the readings: heard (the newest, in memory),
//! kept (`keep.rs`), read by the page (`reads.rs`) and by the tools
//! (`tools.rs`), and the one write, a name the player teaches.
use crate::service::web::integrations::*;
use daedalus_queries::release::wire::VendorQuery;
use daedalus_store::history::Table;
use serde_json::{json, value::RawValue, Value};
use std::collections::BTreeMap;

mod heard;
mod keep;
mod reads;
mod tools;

#[cfg(test)]
mod tests;

const CLIENTS: Table = Table::Kept("aoe_clients", &["node_id"]);
const GAMES: Table = Table::Kept("aoe_games", &["key"]);
const OPS: Table = Table::Kept("aoe_ops", &["key", "first"]);
const NAMES: Table = Table::Kept("aoe_names", &["kind", "id"]);

pub const PART: Part = Part {
    check: |body| {
        serde_json::from_value::<super::wire::Frame>(body.clone())
            .map_err(|e| e.to_string())?
            .check()
    },
    heard: heard::take,
    forget: heard::forget,
    keeper: || Box::<keep::Aoe>::default(),
    tables: &[CLIENTS, GAMES, OPS, NAMES],
    operations: &[
        ("aoe.now", now),
        ("aoe.history", history),
        ("aoe.match", one),
        ("aoe.name", |_, v| Box::pin(decide("aoe.name", v))),
    ],
    writes: &[(
        "aoe.name",
        WriteOp {
            check: name,
            run: |t, v| {
                let word = |k: &str| v[k].as_str().unwrap_or_default();
                let id = v["id"].as_u64().unwrap_or_default();
                #[allow(clippy::cast_precision_loss)]
                keep::teach(t, word("kind"), id as f64, word("name"))
            },
        },
    )],
    door: Some(Door {
        path: "/mcp/aoe",
        server: include_str!("door.json"),
        tools: tools::TOOLS,
    }),
    page: Some(Page {
        category: "gaming",
        tab: "aoe",
        read: page,
    }),
};

/// The question the edge answers with `datasets.rs`'s tables.
fn datasets() -> VendorQuery {
    VendorQuery::Datasets {
        integration: "aoe".into(),
        ask: BTreeMap::new(),
    }
}

/// `{ live, games, storage }`: both reads in one.
fn page(ctx: &Context, _: Value) -> Answer<'_> {
    Box::pin(async move {
        let feeds = ctx.feeds.as_deref();
        let live = reads::aoe_now(feeds).await?;
        let games = reads::aoe_history(feeds).await?;
        let rest = games.get().strip_prefix('{').ok_or(OpError::Failed)?;
        RawValue::from_string(format!(r#"{{"live":{},{rest}"#, live.get()))
            .map_err(|_| OpError::Failed)
    })
}

fn now(ctx: &Context, v: Value) -> Answer<'_> {
    Box::pin(async move {
        ignored(v);
        reads::aoe_now(ctx.feeds.as_deref()).await
    })
}
fn history(ctx: &Context, v: Value) -> Answer<'_> {
    Box::pin(async move {
        ignored(v);
        reads::aoe_history(ctx.feeds.as_deref()).await
    })
}
fn one(ctx: &Context, v: Value) -> Answer<'_> {
    Box::pin(async move { reads::aoe_match(ctx.feeds.as_deref(), game(&v)?).await })
}
/// `obj({ key: str })`.
fn game(v: &Value) -> Result<String, OpError> {
    v.as_object()
        .and_then(|o| o.get("key"))
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or(OpError::Invalid)
}

/// `aoe.name`'s input, `obj({kind, id: int, name: str})`: an id the public
/// datasets do not name; an empty name forgets the one saved.
fn name(data: &Value) -> Result<Value, String> {
    let o = record(data).ok_or("expected { kind, id, name }")?;
    let kind = match o.get("kind").and_then(Value::as_str) {
        Some(k @ ("unit" | "building" | "tech" | "civ" | "map")) => k,
        _ => return Err("expected { kind, id, name }".into()),
    };
    // `int`: a safe integer, -0 read as 0; the handler refuses a negative.
    let id = o
        .get("id")
        .and_then(integer)
        .filter(|n| n.abs() <= 9_007_199_254_740_991.0)
        .ok_or("expected { kind, id, name }")?;
    let name = words(o.get("name"), "name")?;
    if id < 0.0 || units(name) > 80 {
        return Err("an id and a name up to 80 letters".into());
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    Ok(json!({ "kind": kind, "id": id as u64, "name": name }))
}
