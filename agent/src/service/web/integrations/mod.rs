//! What the box does with the integrations (crate::integrations), shared by
//! all of them: which are on, their tables by their manifests, the tools
//! door of each (`/mcp/<id>`), their writes, and the owner's "delete the
//! history". Receiving is integrations/accept.rs; the newest state is kept
//! by the frames reader (frames.rs) and the history by the game loop
//! (games.rs), which hand each message to its integration's `Part`.
//!
//! The rest of this file is what a folder may use of the controller.
use crate::integrations::{find, Integration, ALL};
use anyhow::{Context as _, Result};
use daedalus_store::{history::Table, Store};
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

#[cfg(test)]
pub(crate) mod sample;

pub(crate) use super::frames::picture::{self, Region, Shot};
pub(crate) use super::frames::{display_name, screen_meta, seen, vendor, Screen, Seen};
#[cfg(test)]
pub(crate) use super::frames::{feed, reset};
#[cfg(test)]
pub(crate) use super::games::tests::Memory;
pub(crate) use super::games::{at, jsonb, set, Tables, Write};
pub(crate) use super::machine_writes::decide;
pub(crate) use super::machines::{
    assign, iso, js_space, member, micros, node_id, s16, with_reader,
};
#[cfg(test)]
pub(crate) use super::machines::{recorded::own_fields, Fake, FAKE};
pub(crate) use super::mcp::pictures::{newest, none_kept, region_arg, view_arg};
pub(crate) use super::mcp::tools::{compact, input, minutes, obj, or_null, put, round, s, string};
pub(crate) use super::mcp::tools::{number as to_number, truthy, value, Run};
pub(crate) use super::mcp::{get, text, Outcome, Tool};
pub(crate) use super::nodes::{all_rows, locale_cmp};
#[cfg(test)]
pub(crate) use super::operations::{envelope, handler};
pub(crate) use super::operations::{ignored, Context, Handler, OpError, Reply};
pub(crate) use super::reports::{date_parse, index_key, number, parse, stringify, J};
#[cfg(test)]
pub(crate) use super::{actions::table as allowed, mcp::tests::answered};
pub(crate) use crate::controller::decisions::{integer, record, text as words, units};

/// What an operation's handler gives back.
pub(crate) type Answer<'a> =
    std::pin::Pin<Box<dyn std::future::Future<Output = Reply> + Send + 'a>>;

/// What the box does with one integration.
pub struct Part {
    /// Whether a body is one of its messages, before anything reads it.
    pub(crate) check: fn(&Value) -> Result<(), String>,
    /// One accepted message, for its newest state in memory. Here and in the
    /// keeper a null body says the box no longer asks this machine for it:
    /// what it was doing ends.
    pub(crate) heard: fn(node: &str, body: &Value, now: Instant),
    /// Drops that memory (its history was deleted).
    pub(crate) forget: fn(),
    /// What writes its history: one for the life of the loop.
    pub(crate) keeper: fn() -> Box<dyn Keeper>,
    /// Its tables, as its manifest's `keeps` names them.
    pub(crate) tables: &'static [Table],
    pub(crate) operations: &'static [(&'static str, Handler)],
    /// Its writes to its own tables, each run as one of the box's decisions
    /// (controller/decisions.rs).
    pub(crate) writes: &'static [(&'static str, WriteOp)],
    pub(crate) door: Option<Door>,
    pub(crate) page: Option<Page>,
}

/// The page its folder draws (`page/<category>.<tab>.page.tsx`) and what it reads.
pub(crate) struct Page {
    pub(crate) category: &'static str,
    pub(crate) tab: &'static str,
    pub(crate) read: Handler,
}

/// Writes one integration's history.
pub(crate) trait Keeper: Send {
    fn keep(&mut self, t: &mut dyn Tables, node: &str, body: &J, now: f64) -> Result<()>;
}

/// One write: its input checked, as it is then kept in the record and run.
pub(crate) struct WriteOp {
    pub(crate) check: fn(&Value) -> Result<Value, String>,
    pub(crate) run: fn(&mut dyn Tables, &Value) -> Result<()>,
}

/// Its tools (`/mcp/<id>`).
pub(crate) struct Door {
    pub(crate) path: &'static str,
    /// Its `initialize` result but the protocol version.
    pub(crate) server: &'static str,
    pub(crate) tools: &'static [(&'static str, Tool)],
}

// ── which are on ────────────────────────────────────────────────────────────

#[cfg(test)]
tokio::task_local! {
    /// What is on, in a test.
    pub(crate) static ON: Vec<&'static Integration>;
}

/// The integrations whose module this box runs, by the `modules.json`
/// export; none when there is no export.
pub(in crate::service) fn on() -> Vec<&'static Integration> {
    #[cfg(test)]
    if let Ok(on) = ON.try_with(Clone::clone) {
        return on;
    }
    let export = std::env::var_os("DAEDALUS_CONTROLLER_EXPORT")
        .map(|dir| std::path::PathBuf::from(dir).join("modules.json"))
        .and_then(|file| std::fs::read(file).ok())
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok());
    running(export.as_ref())
}

fn running(export: Option<&Value>) -> Vec<&'static Integration> {
    ALL.iter()
        .copied()
        .filter(|i| export.is_some_and(|r| r["data"][i.id] == Value::Bool(true)))
        .collect()
}

// ── the doors ───────────────────────────────────────────────────────────────

pub(super) fn doors() -> impl Iterator<Item = (&'static Integration, &'static Door)> {
    ALL.iter()
        .filter_map(|i| i.controller.door.as_ref().map(|d| (*i, d)))
}

/// Whether `path` is the door of an integration that is on.
pub(super) fn open(path: &str) -> bool {
    doors().any(|(i, d)| d.path == path && on().iter().any(|o| o.id == i.id))
}

pub(super) fn tool(name: &str) -> Option<Tool> {
    doors()
        .flat_map(|(_, d)| d.tools)
        .find(|(n, _)| *n == name)
        .map(|(_, t)| *t)
}

pub(super) fn operation(id: &str) -> Option<Handler> {
    ALL.iter()
        .flat_map(|i| i.controller.operations)
        .find(|(n, _)| *n == id)
        .map(|(_, h)| *h)
}

/// What the module's own page on this tab reads, when it is an integration's.
pub(super) fn page(module: &str, category: &str, tab: &str) -> Option<Handler> {
    let page = find(module)?.controller.page.as_ref()?;
    (page.category == category && page.tab == tab).then_some(page.read)
}

// ── the writes ──────────────────────────────────────────────────────────────

/// The write `op`, by the name its declaration gives it.
pub(crate) fn write_op(op: &str) -> Option<(&'static str, &'static WriteOp)> {
    ALL.iter()
        .flat_map(|i| i.controller.writes)
        .find(|(n, _)| *n == op)
        .map(|(n, w)| (*n, w))
}

pub(super) fn run_write(store: &mut Store, op: &str, input: &Value) -> Result<()> {
    let (_, w) = write_op(op).context("not a write of an integration")?;
    (w.run)(&mut super::games::Copy { store, feeds: None }, input)
}

/// How often a history was deleted: the game loop drops what it holds in
/// memory when this moves.
static FORGOTTEN: AtomicU64 = AtomicU64::new(0);

pub(super) fn forgotten() -> u64 {
    FORGOTTEN.load(Ordering::Acquire)
}

/// The owner's "delete everything kept" of one integration, on or off.
pub(super) fn forget(store: &mut Store, id: &str) -> Result<()> {
    let i = find(id).context("no such integration")?;
    let gone = store.forget_kept(i.controller.tables)?;
    (i.controller.forget)();
    FORGOTTEN.fetch_add(1, Ordering::Release);
    tracing::info!(
        integration = id,
        rows = gone,
        "an integration's history was deleted"
    );
    Ok(())
}

/// The tables that grow with use: a table of detail and the one it belongs
/// to, as each manifest says.
pub(super) fn histories() -> impl Iterator<Item = Table> {
    ALL.iter().flat_map(|i| {
        let keeps = &i.declared().keeps;
        i.controller.tables.iter().copied().filter(|t| {
            keeps.iter().any(|(name, k)| {
                k.detail_of.as_deref() == Some(t.name())
                    || (name == t.name() && k.detail_of.is_some())
            })
        })
    })
}

// ── the history's end ───────────────────────────────────────────────────────

/// Deletes the detail each manifest keeps for so many days only, whether or
/// not the integration is on: how many rows went.
pub(crate) fn expire(store: &mut Store, now: chrono::DateTime<chrono::Utc>) -> Result<usize> {
    let mut gone = 0;
    for i in ALL {
        for (table, k) in &i.declared().keeps {
            let (Some(of), Some(by), Some(days)) = (&k.detail_of, &k.by, k.days) else {
                continue;
            };
            let before = now - chrono::Duration::days(i64::from(days));
            let before = before.format("%Y-%m-%dT%H:%M:%S").to_string();
            gone += store.expire_kept(&before, table, of, by, k.count.as_deref())?;
        }
    }
    Ok(gone)
}

/// What each machine's row says: `integrations`, id → whether it is read
/// there. The ids asked of a machine of system `os` whose row says `said`.
pub(crate) fn wanted(
    on: &[&'static Integration],
    os: &str,
    said: &BTreeMap<String, bool>,
) -> Vec<String> {
    on.iter()
        .filter(|i| {
            let d = i.declared();
            d.agent.systems.iter().any(|s| s == os)
                && said
                    .get(i.id)
                    .copied()
                    .unwrap_or(d.settings.machines.default)
        })
        .map(|i| i.id.to_string())
        .collect()
}

#[cfg(test)]
mod tests;
