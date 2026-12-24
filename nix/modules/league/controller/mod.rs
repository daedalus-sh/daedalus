//! What the box does with the readings: heard (the newest, in memory),
//! kept (`keep.rs`), read by the page (`reads.rs`, `history.rs`) and by the
//! tools (`tools.rs`).
use crate::service::web::integrations::*;
use daedalus_queries::release::wire::VendorQuery;
use daedalus_store::history::Table;
use serde_json::{value::RawValue, Value};

mod diff;
mod heard;
mod history;
mod keep;
mod reads;
mod stored;
mod summary;
mod tools;
mod tracks;

#[cfg(test)]
mod tests;

const LATEST: Table = Table::Kept("league_latest", &["node_id", "kind", "key"]);
const GAMES: Table = Table::Kept("league_games", &["game_id"]);
const FRAMES: Table = Table::Kept("league_frames", &["game_id", "n"]);

pub const PART: Part = Part {
    check: |body| {
        serde_json::from_value::<super::wire::Frame>(body.clone())
            .map_err(|e| e.to_string())?
            .check()
    },
    heard: |node, body, _| heard::take(node, body),
    forget: heard::forget,
    keeper: || Box::<keep::League>::default(),
    tables: &[LATEST, GAMES, FRAMES],
    operations: &[
        ("league.now", now),
        ("league.history", list),
        ("league.match", one),
        ("league.league_key", key),
    ],
    writes: &[],
    door: Some(Door {
        path: "/mcp/league",
        server: include_str!("door.json"),
        tools: tools::TOOLS,
    }),
    page: Some(Page {
        category: "gaming",
        tab: "league",
        read: page,
    }),
};

/// The item list of a client's patch (the newest without one) in a
/// language, as `datasets.rs` gives it.
fn datasets(patch: Option<&str>, locale: &str) -> VendorQuery {
    let ask = [("patch", patch), ("locale", Some(locale))];
    VendorQuery::Datasets {
        integration: "league".into(),
        ask: ask
            .into_iter()
            .filter_map(|(k, v)| Some((k.to_owned(), v?.to_owned())))
            .collect(),
    }
}

/// `{ live, games, storage }`: both reads in one.
fn page(ctx: &Context, _: Value) -> Answer<'_> {
    Box::pin(async move {
        let live = reads::league_now(ctx.feeds.as_deref()).await?;
        let known = reads::known(ctx.feeds.as_deref()).await;
        let games = history::listed(known).await?;
        let rest = games.get().strip_prefix('{').ok_or(OpError::Failed)?;
        RawValue::from_string(format!(r#"{{"live":{},{rest}"#, live.get()))
            .map_err(|_| OpError::Failed)
    })
}

fn now(ctx: &Context, v: Value) -> Answer<'_> {
    Box::pin(async move {
        ignored(v);
        reads::league_now(ctx.feeds.as_deref()).await
    })
}
fn list(ctx: &Context, v: Value) -> Answer<'_> {
    Box::pin(async move {
        ignored(v);
        history::listed(reads::known(ctx.feeds.as_deref()).await).await
    })
}
/// `obj({ gameId: int })`.
fn one(ctx: &Context, v: Value) -> Answer<'_> {
    Box::pin(async move {
        let id = v.as_object().and_then(|o| o.get("gameId"));
        let id = id.and_then(reads::game_id).ok_or(OpError::Invalid)?;
        reads::league_match(ctx.feeds.as_deref(), id).await
    })
}
/// The key the client names: `{ node, kind, key }`.
fn key(_: &Context, v: Value) -> Answer<'_> {
    Box::pin(async move {
        let word = |k: &str| v.get(k).and_then(Value::as_str).ok_or(OpError::Invalid);
        let (node, kind, key) = (word("node")?, word("kind")?, word("key")?);
        if !node_id(node) || !matches!(kind, "client" | "lcu" | "live") {
            return Err(OpError::Invalid);
        }
        reads::league_key(node, kind, key).await
    })
}
