//! "Run it on this computer" (Daedalus 1.0 card 11.6): where an app of the
//! catalog is, which computers can have it and why the others cannot, and the
//! orders a person gives for it. What is known of an app comes from its own
//! files (controller/placing.rs); where it is, from the home's record
//! (controller/placed.rs).
//!
//! An app has one home. One that is on at the server, or whose data is there,
//! or that another computer has, is put nowhere else: moving is not built.
//!
//! What a person enters is checked here, handed to the record, and in no
//! answer and no log.
use super::operations::{ignored, input, output, read_bounded, Context, OpError, Reply};
use super::site::actor;
use crate::api::wire::{NodeKind, NodeSummary};
use crate::controller::link::Registry;
use crate::controller::placed::{mark, Computer, Now, Placed, Places, Put};
use crate::controller::placing::{Asks, Placing, There};
use crate::link::wire::NodeState;
use daedalus_core::meeting::signed::Bytes32;
use daedalus_store::Store;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::{future::Future, pin::Pin};

type Boxed<'a> = Pin<Box<dyn Future<Output = Reply> + Send + 'a>>;

/// The longest value a person enters.
const VALUE: usize = 64 * 1024;
const LIMIT: u64 = 8 * 1024 * 1024;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Export {
    domain: String,
    schema_version: u32,
    data: Placing,
}

async fn placing(ctx: &Context) -> Option<Placing> {
    if super::own_home::here() {
        let read = tokio::task::spawn_blocking(crate::controller::home::apps::placing);
        return read
            .await
            .ok()?
            .map_err(|e| tracing::warn!(error = format!("{e:#}"), "placing: the first apps"))
            .ok();
    }
    let path = ctx.export.as_ref()?.join("placing.json");
    let bytes = read_bounded(&path, LIMIT).await?;
    let export: Export = serde_json::from_slice(&bytes)
        .map_err(|e| tracing::warn!(error = %e, "placing: the export cannot be read"))
        .ok()?;
    (export.domain == "placing" && export.schema_version == 1).then_some(export.data)
}

fn registry() -> Result<Arc<Registry>, OpError> {
    let api = super::machines::api().ok_or(OpError::Unavailable)?;
    api.registry().cloned().ok_or(OpError::Unavailable)
}

/// One piece of work with the record, off the page's own thread.
async fn work<T: Send + 'static>(
    f: impl FnOnce(&Registry, &Arc<Places>) -> Result<T, OpError> + Send + 'static,
) -> Result<T, OpError> {
    let registry = registry()?;
    tokio::task::spawn_blocking(move || {
        let places = registry.placed().ok_or(OpError::Unavailable)?;
        f(&registry, places)
    })
    .await
    .map_err(|_| OpError::Failed)?
}

/// `{ ok: true }`, or why not.
fn done(did: Result<(), String>) -> Reply {
    output(&match did {
        Ok(()) => json!({ "ok": true }),
        Err(reason) => json!({ "ok": false, "reason": reason }),
    })
}

/// A computer of the home as the page offers it.
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(rename = "PlaceComputer"))]
#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Offered {
    id: String,
    name: String,
    /// It is on its line now; else it is asked when it is back.
    reached: bool,
    /// Why it cannot have the app.
    why: Option<String>,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AppPlaces {
    app: String,
    name: String,
    private: bool,
    /// The server, by name.
    server: String,
    /// What of it is at the server.
    there: Option<There>,
    /// Another computer has it, and the home did not put it there.
    elsewhere: Option<String>,
    /// Why no other computer can run it.
    cannot: Vec<String>,
    /// What it does without, on another computer.
    without: Vec<String>,
    asks: Vec<Asks>,
    placed: Option<Placed>,
    /// The catalog has another version than the one that runs there.
    newer: bool,
    computers: Vec<Offered>,
}

/// What is known of a computer when an app is put on it.
struct Known {
    node: NodeSummary,
    name: String,
    owner: Option<i64>,
    reached: bool,
}

fn known(registry: &Registry) -> Vec<Known> {
    let line = registry.line();
    let all = registry.list().into_iter();
    let mine = all.filter(|n| n.kind == NodeKind::Agent && n.state == NodeState::Approved);
    let known = mine.filter_map(|node| {
        let key = key(&node)?;
        Some(Known {
            name: registry.node_name(&node.id).unwrap_or(node.id.clone()),
            owner: registry.owner_of(&key),
            reached: line.as_ref().is_some_and(|l| l.held(&key).is_some()),
            node,
        })
    });
    known.collect()
}

fn key(node: &NodeSummary) -> Option<[u8; 32]> {
    hex::decode(&node.public_key).ok()?.try_into().ok()
}

/// Why this computer cannot have an app now. One that never said how it is
/// may be asked: it answers for itself.
fn why_not(k: &Known, only: Option<Option<i64>>) -> Option<String> {
    let name = &k.name;
    if let Some(person) = only {
        if person.is_none() || k.owner != person {
            return Some("The app is private, and this computer is someone else’s.".into());
        }
    }
    if k.node.os.as_deref() == Some("windows") {
        return Some("Daedalus does not run apps on Windows yet.".into());
    }
    let status = k.node.status.as_ref()?;
    match &status.containers {
        None => Some(format!(
            "{name} is not allowed to run apps. Turn that on in Daedalus on {name}."
        )),
        Some(c) if !c.on => Some(format!(
            "{name} is not allowed to run apps. Turn that on in Daedalus on {name}."
        )),
        Some(c) if !c.takes_orders => Some(format!("Update Daedalus on {name} first.")),
        Some(_) => None,
    }
}

/// A computer that runs the app without the home having put it there.
fn runs_at(all: &[Known], app: &str, placed: Option<&Placed>) -> Option<String> {
    let has = |k: &&Known| {
        let apps = k.node.status.as_ref().and_then(|s| s.containers.as_ref());
        apps.is_some_and(|c| c.apps.iter().any(|a| a.id == app))
    };
    let mut there = all.iter().filter(has);
    let other = there.find(|k| placed.is_none_or(|p| p.computer != k.node.id))?;
    Some(other.name.clone())
}

fn places(
    app: &str,
    placing: &Placing,
    all: &[Known],
    placed: Option<Placed>,
    person: Option<i64>,
) -> Option<AppPlaces> {
    let entry = placing.apps.get(app)?;
    let asks = entry.asks();
    let every: Vec<String> = asks.iter().map(|a| a.id.clone()).collect();
    let plan = placing.plan(app, "another-computer", &every);
    let without = plan.as_ref().ok();
    let without = without.and_then(|p| p.apps.get(app).map(|a| a.goes_without()));
    // As it would be put there today, with what that computer has.
    let today = placed.as_ref().and_then(|p| {
        let entered: Vec<String> = p.entered.iter().cloned().collect();
        placing.plan(app, &p.computer_name, &entered).ok()
    });
    let newer = match (&placed, today) {
        (Some(p), Some(plan)) => p.now == Now::Runs && p.mark != mark(&plan, app),
        _ => false,
    };
    let only = entry.private().then_some(person);
    Some(AppPlaces {
        app: app.into(),
        name: entry.name().into(),
        private: entry.private(),
        server: placing.computer.clone(),
        there: placing.at_the_server(app),
        elsewhere: runs_at(all, app, placed.as_ref()),
        cannot: plan.err().unwrap_or_default(),
        without: without.unwrap_or_default(),
        asks,
        placed,
        newer,
        computers: all
            .iter()
            .map(|k| Offered {
                id: k.node.id.clone(),
                name: k.name.clone(),
                reached: k.reached,
                why: why_not(k, only),
            })
            .collect(),
    })
}

/// The person at the page, as the computers' owners are known.
fn person(actor: &str) -> Option<i64> {
    let file = std::env::var_os("DAEDALUS_CONTROLLER_STORE")?;
    let named = Store::open(file.as_ref()).and_then(|mut s| s.person_named(actor));
    named
        .map_err(|e| tracing::warn!(error = %format!("{e:#}"), "placing: who asks"))
        .ok()?
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct App {
    app: String,
}

/// `apps.places`: one app of the catalog, and where it can be. Null for what
/// is no app, or where the host says nothing of its catalog.
pub(super) fn places_entry(ctx: &Context, value: Value) -> Boxed<'_> {
    Box::pin(async move {
        let App { app } = input(value)?;
        let actor = actor()?;
        let Some(placing) = placing(ctx).await else {
            return output(&Value::Null);
        };
        let found = work(move |registry, record| {
            let rows = record.all(registry).map_err(|_| OpError::Failed)?;
            let placed = rows.into_iter().find(|p| p.app == app);
            let all = known(registry);
            Ok(places(&app, &placing, &all, placed, person(&actor)))
        });
        output(&found.await?)
    })
}

/// `apps.placed`: every app a person put on another computer.
pub(super) fn placed_entry(_: &Context, value: Value) -> Boxed<'_> {
    Box::pin(async move {
        ignored(value);
        output(&work(|registry, record| record.all(registry).map_err(|_| OpError::Failed)).await?)
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PutIn {
    app: String,
    computer: String,
    /// What was entered, by the secret's name.
    #[serde(default)]
    values: BTreeMap<String, String>,
}

/// What was entered as the lines the computer keeps, or what is wrong with
/// it. The value is in no message.
fn lines(asks: &Asks, value: &str) -> Result<String, String> {
    let what = asks.variable.as_deref().unwrap_or(&asks.id);
    if value.len() > VALUE || value.contains('\0') {
        return Err(format!("What was entered for {what} is too long."));
    }
    if let Some(variable) = &asks.variable {
        let value = value.trim();
        if value.contains(['\n', '\r']) {
            return Err(format!("{what} is one line."));
        }
        return Ok(format!("{variable}={value}\n"));
    }
    let named = |line: &str| {
        let name = line.split_once('=').map(|(name, _)| name);
        name.is_some_and(|n| {
            !n.is_empty() && n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        })
    };
    let text = value.replace("\r\n", "\n");
    let mut said = text
        .lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'));
    match said.all(named) {
        true => Ok(format!("{}\n", text.trim_end())),
        false => Err(format!("Each line for {what} is NAME=value.")),
    }
}

/// Why it can be put nowhere but where it is.
fn at_home(p: &AppPlaces) -> Option<String> {
    let AppPlaces { name, server, .. } = p;
    if let Some(there) = p.there {
        let what = match there {
            There::On => format!("{name} is on {server}, and so is its data."),
            There::Data => format!("The data of {name} is on {server}."),
        };
        return Some(format!(
            "{what} It stays there: Daedalus cannot move it yet."
        ));
    }
    let other = p.elsewhere.as_ref()?;
    Some(format!(
        "{name} runs on {other} already. It stays there: Daedalus cannot move it yet."
    ))
}

/// What a person asked, as the record takes it; or why it cannot be.
fn decide(
    PutIn {
        app,
        computer,
        values,
    }: PutIn,
    placing: &Placing,
    all: &[Known],
    had: Option<Placed>,
    person: Option<i64>,
    wanted: bool,
) -> Result<Put, String> {
    let now = places(&app, placing, all, had.clone(), person);
    let now = now.ok_or("The catalog has no such app.")?;
    if let Some(why) = at_home(&now) {
        return Err(why);
    }
    let (name, server) = (&now.name, &now.server);
    if wanted {
        return Err(format!(
            "{name} is to be added on {server} when you apply. Leave that as it was first."
        ));
    }
    if !now.cannot.is_empty() {
        return Err(now.cannot.join(" "));
    }
    let k = all.iter().find(|k| k.node.id == computer);
    let k = k.ok_or("That is not one of your computers.")?;
    let only = placing.apps[&app].private().then_some(person);
    if let Some(why) = why_not(k, only) {
        return Err(why);
    }
    let key = key(&k.node).ok_or("That is not one of your computers.")?;
    let had = had.filter(|p| p.computer == computer);
    let mut entered: Vec<String> = had
        .map(|p| p.entered.into_iter().collect())
        .unwrap_or_default();
    let mut kept = BTreeMap::new();
    for (id, value) in &values {
        let asks = now.asks.iter().find(|a| a.id == *id);
        let asks = asks.ok_or_else(|| format!("{name} asks for no {id}."))?;
        if value.trim().is_empty() {
            continue;
        }
        kept.insert(id.clone(), lines(asks, value)?);
        entered.push(id.clone());
    }
    if let Some(a) = now
        .asks
        .iter()
        .find(|a| a.required && !entered.contains(&a.id))
    {
        let what = a.variable.as_deref().unwrap_or(&a.id);
        return Err(format!("{name} needs {what}. Enter it first."));
    }
    let plan = placing
        .plan(&app, &k.name, &entered)
        .map_err(|why| why.join(" "))?;
    let on = Computer {
        id: computer,
        key: Bytes32(key),
        name: k.name.clone(),
    };
    let only = only.flatten();
    Ok(Put {
        app,
        on,
        plan,
        values: kept,
        only,
    })
}

/// `apps.put`: run it there from now on; again, with what the catalog has now.
pub(super) fn put_entry(ctx: &Context, value: Value) -> Boxed<'_> {
    Box::pin(async move {
        let asked: PutIn = input(value)?;
        let actor = actor()?;
        let Some(placing) = placing(ctx).await else {
            return Err(OpError::Unavailable);
        };
        // A home without NixOS has no change that waits for an Apply.
        let wanted = !super::own_home::here() && super::site::wanted(ctx, &asked.app).await?;
        let did = work(move |registry, record| {
            let rows = record.all(registry).map_err(|_| OpError::Failed)?;
            let had = rows.into_iter().find(|p| p.app == asked.app);
            let (all, person) = (known(registry), person(&actor));
            let put = decide(asked, &placing, &all, had, person, wanted);
            Ok(put.and_then(|put| record.put(registry, put)))
        });
        done(did.await?)
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OffIn {
    app: String,
    /// Its data goes too.
    delete: bool,
}

/// `apps.take_off`: its data stays there, or goes as well.
pub(super) fn take_off_entry(_: &Context, value: Value) -> Boxed<'_> {
    Box::pin(async move {
        let OffIn { app, delete } = input(value)?;
        actor()?;
        done(work(move |_, record| Ok(record.take_off(&app, delete))).await?)
    })
}

/// `apps.forget_place`: its computer left the home, and what it had there is
/// given up.
pub(super) fn forget_entry(_: &Context, value: Value) -> Boxed<'_> {
    Box::pin(async move {
        let App { app } = input(value)?;
        actor()?;
        done(work(move |registry, record| Ok(record.forget(registry, &app))).await?)
    })
}

/// Why an app cannot be turned on at the server: another computer has it.
pub(super) async fn elsewhere(app: &str) -> Option<String> {
    let app = app.to_owned();
    let found = work(move |registry, record| {
        let rows = record.all(registry).map_err(|_| OpError::Failed)?;
        Ok(rows
            .into_iter()
            .find(|p| p.app == app && p.now != Now::Refused))
    });
    // No record here is a home without other computers.
    let p = found.await.ok()??;
    Some(format!(
        "{} is on {}, and an app is on one computer. Delete it there first.",
        p.name, p.computer_name
    ))
}

#[cfg(test)]
mod tests;
