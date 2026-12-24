//! AI › Outside the house (wave 7.10): the services and addresses whose
//! models LiteLLM serves beside the house's own computers.
//!
//! What a source is, is the controller's record (`daedalus_store::sources`);
//! the gateway's writer puts it into LiteLLM (`exec::sources`), and every
//! press here ends by waiting for a sync that began after it. The key is
//! asked for once: the sealed reader proves it at the source
//! (`agent/edge/src/sources.rs`), LiteLLM keeps it, encrypted, and nothing
//! here stores, logs or answers it.
use super::gateway::{with_store, Http};
use crate::controller::decisions::exec::gateway as slot;
use crate::service::web::machine_writes::GRANT;
use crate::service::web::operations::{input, output, Context, OpError, Reply};
use daedalus_controller_core::litellm::outside::{
    asked, credential, slug, tidy, trial, Chosen, Kind, Offered, Outside as _, Source, MOST,
};
use daedalus_queries::sources::{self as reader, Answer, Ask, Key};
use daedalus_store::{sources::Kept, Store};
use serde::Deserialize;
use serde_json::{json, Value};
use std::io::{Read as _, Write as _};
use std::{
    future::Future,
    pin::Pin,
    time::{Duration, Instant},
};

type Entry<'a> = Pin<Box<dyn Future<Output = Reply> + Send + 'a>>;

/// The page waits fifteen seconds for an answer (ui/src/lib/operation.ts), so
/// a press waits for LiteLLM to follow until here; the sync goes on past it,
/// and the list says when it is done.
const PRESS: Duration = Duration::from_secs(12);
/// The reader ends its two questions sooner (agent/edge/src/sources.rs).
const ASK: Duration = Duration::from_secs(11);
/// LiteLLM taking a key.
const GIVE: Duration = Duration::from_secs(3);
/// One of its models answering a short question.
const TRY: Duration = Duration::from_secs(12);
/// The list waits this long for whose keys use what.
const KEYS: Duration = Duration::from_secs(4);
/// What LiteLLM holds for an address that asks for no key: it needs a value.
const NO_KEY: &str = "no-key";
const NO_ANSWER: &str = "Daedalus could not ask it. Try again in a minute.";
const GONE: &str = "It is no longer there.";

/// A person's answer: what they asked for, or the sentence why not.
type Said<T> = Result<T, String>;

fn said<T>(answer: Said<T>, value: impl FnOnce(T) -> Value) -> Value {
    match answer {
        Ok(v) => json!({"ok": true, "value": value(v)}),
        Err(reason) => json!({"ok": false, "reason": reason}),
    }
}

/// The record's word for a kind, as the reader's.
fn asks(kind: Kind) -> reader::Kind {
    match kind {
        Kind::Vercel => reader::Kind::Vercel,
        Kind::Openrouter => reader::Kind::Openrouter,
        Kind::Openai => reader::Kind::Openai,
        Kind::Anthropic => reader::Kind::Anthropic,
        Kind::Compatible => reader::Kind::Compatible,
    }
}

/// One question through the sealed reader.
fn ask_reader(ask: &Ask) -> Answer {
    let exchange = || -> Option<Answer> {
        let socket = std::env::var_os("DAEDALUS_SOURCES_SOCKET").filter(|v| !v.is_empty())?;
        let uid = crate::service::edge::adapter_uid("SOURCES")?;
        let mut s = crate::os::neighbours::blocking::UnixStream::connect(socket).ok()?;
        if crate::os::neighbours::peer_uid(&s) != Some(uid) {
            return None;
        }
        s.set_read_timeout(Some(ASK)).ok()?;
        s.set_write_timeout(Some(ASK)).ok()?;
        s.write_all(&ask.frame()).ok()?;
        s.shutdown(std::net::Shutdown::Write).ok()?;
        let mut back = Vec::new();
        s.take(reader::REPLY as u64 + 1)
            .read_to_end(&mut back)
            .ok()?;
        serde_json::from_slice(&back).ok()
    };
    exchange().unwrap_or_else(|| Err(NO_ANSWER.into()))
}

/// What a press works with, so a test can stand in for the world.
struct Desk<'a> {
    store: &'a mut Store,
    ask: &'a dyn Fn(&Ask) -> Answer,
    /// Give LiteLLM a key under a name.
    keep: &'a mut dyn FnMut(&str, &str) -> Result<(), String>,
    actor: &'a str,
    now: i64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Check {
    kind: Kind,
    base: Option<String>,
    key: Key,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Add {
    kind: Kind,
    name: String,
    base: Option<String>,
    key: Key,
    every: bool,
    chosen: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Change {
    id: String,
    name: String,
    every: bool,
    chosen: Vec<String>,
}

fn offered(models: Vec<reader::Model>) -> Vec<Offered> {
    let one = |m: reader::Model| Offered {
        id: m.id,
        name: m.name,
        mode: m.mode,
    };
    models.into_iter().map(one).collect()
}

/// The address as it is kept, and what answers there.
fn found(ask: &dyn Fn(&Ask) -> Answer, c: &Check) -> Said<(Option<String>, Vec<Offered>)> {
    let kind = asks(c.kind);
    let base = match (&c.base, c.kind.prefix()) {
        (Some(text), None) => Some(reader::address(text)?),
        (None, Some(_)) => None,
        (None, None) => return Err("Give its address.".into()),
        (Some(_), Some(_)) => return Err("This service has its own address.".into()),
    };
    if let Some(why) = reader::key_error(kind, &c.key.0) {
        return Err(why.into());
    }
    let key = Some(Key(c.key.0.trim().into())).filter(|k| !k.0.is_empty());
    let models = ask(&Ask {
        kind,
        base: base.clone(),
        key,
    })?;
    Ok((base, offered(models)))
}

fn named(store: &Store, name: &str, but: Option<&str>) -> Said<String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 40 || name.chars().any(char::is_control) {
        return Err("Give it a name of up to 40 letters.".into());
    }
    let held = store.sources().map_err(broken)?;
    let taken = |k: &Kept| {
        Some(&*k.source.id) != but && k.source.name.to_lowercase() == name.to_lowercase()
    };
    match held.iter().any(taken) {
        true => Err(format!("There is already one called {name}.")),
        false => Ok(name.to_owned()),
    }
}

fn broken(e: anyhow::Error) -> String {
    tracing::warn!(error = %format!("{e:#}"), "a source outside was not kept");
    "Daedalus could not save it. Nothing was changed.".into()
}

/// `every` and `chosen` put on `source`: a model that already had a name
/// keeps it, and every other is called by its source and its own id.
fn pick(source: &mut Source, every: bool, chosen: &[String]) -> Said<()> {
    if every && source.kind == Kind::Compatible && source.models.len() > MOST {
        return Err(format!(
            "It has {} models. Choose the ones you want, up to {MOST}.",
            source.models.len()
        ));
    }
    if !every && chosen.is_empty() {
        return Err("Choose at least one model.".into());
    }
    if chosen.len() > MOST {
        return Err(format!("Choose up to {MOST} models, or all of them."));
    }
    let mut out: Vec<Chosen> = vec![];
    let held = std::mem::take(&mut source.chosen);
    if every {
        out = held;
    } else {
        for id in chosen {
            let before: Vec<Chosen> = held.iter().filter(|c| c.id == *id).cloned().collect();
            if !before.is_empty() {
                out.extend(before);
            } else if source.models.iter().any(|m| m.id == *id) {
                out.push(Chosen {
                    id: id.clone(),
                    name: source.called(id),
                });
            } else {
                return Err(format!("It has no model called {id}."));
            }
        }
        out.dedup();
    }
    source.every = every;
    source.chosen = out;
    tidy(source);
    Ok(())
}

impl Desk<'_> {
    /// An id no other source has: the service's own, or the name as one word.
    fn id(&self, kind: Kind, name: &str) -> Said<String> {
        let held = |id: &str| self.store.source(id).map_err(broken).map(|s| s.is_some());
        if let Some(id) = kind.prefix() {
            return match held(id)? {
                true => Err(format!("{} is already here.", kind.name())),
                false => Ok(id.into()),
            };
        }
        let word = slug(name);
        let word = if word.is_empty() { "source" } else { &word };
        for n in 1..100 {
            let id = match n {
                1 => word.to_owned(),
                _ => format!("{}-{n}", &word[..word.len().min(28)]),
            };
            if Kind::of_prefix(&id).is_none() && !held(&id)? {
                return Ok(id);
            }
        }
        Err("Give it another name.".into())
    }

    /// Kept switched off, then its key given to LiteLLM, then on: a sync in
    /// between finds nothing to do, and a key that is not taken leaves nothing.
    fn add(&mut self, a: Add) -> Said<String> {
        let name = named(self.store, &a.name, None)?;
        let id = self.id(a.kind, &name)?;
        let ask = Check {
            kind: a.kind,
            base: a.base,
            key: a.key,
        };
        let (base, models) = found(self.ask, &ask)?;
        let mut source = Source {
            id: id.clone(),
            kind: a.kind,
            name,
            base,
            on: false,
            every: false,
            chosen: vec![],
            models,
            leaving: false,
        };
        pick(&mut source, a.every, &a.chosen)?;
        if !self.store.add_source(&source, self.actor).map_err(broken)? {
            return Err("It is already here.".into());
        }
        if let Err(why) = self.give(&id, &ask.key) {
            self.store.drop_source(&id).map_err(broken)?;
            return Err(why);
        }
        self.store
            .change_source(&id, self.actor, Some(self.now), |s| s.on = true)
            .map_err(broken)?;
        Ok(id)
    }

    fn give(&mut self, id: &str, key: &Key) -> Said<()> {
        let key = match key.0.trim() {
            "" => NO_KEY,
            key => key,
        };
        (self.keep)(&credential(id), key).map_err(|error| {
            tracing::warn!(error, source = id, "LiteLLM did not take a key");
            "LiteLLM did not take the key, so nothing was changed.".into()
        })
    }

    fn held(&self, id: &str) -> Said<Kept> {
        let held = self.store.source(id).map_err(broken)?;
        held.filter(|k| !k.source.leaving).ok_or(GONE.into())
    }

    fn key(&mut self, id: &str, key: Key) -> Said<()> {
        let source = self.held(id)?.source;
        let ask = Check {
            kind: source.kind,
            base: source.base,
            key,
        };
        let (_, models) = found(self.ask, &ask)?;
        self.give(id, &ask.key)?;
        let set = |s: &mut Source| s.models = models;
        self.change_held(id, Some(self.now), set)
    }

    fn change_held(
        &mut self,
        id: &str,
        keyed: Option<i64>,
        set: impl FnOnce(&mut Source),
    ) -> Said<()> {
        let done = self.store.change_source(id, self.actor, keyed, set);
        done.map_err(broken)?.then_some(()).ok_or(GONE.into())
    }

    fn change(&mut self, c: &Change) -> Said<()> {
        let source = self.held(&c.id)?.source;
        let name = named(self.store, &c.name, Some(&c.id))?;
        let models = current(self.ask, &source);
        let mut why = Ok(());
        self.change_held(&c.id, None, |s| {
            let mut next = s.clone();
            next.models = models;
            next.name = name;
            why = pick(&mut next, c.every, &c.chosen);
            if why.is_ok() {
                *s = next;
            }
        })?;
        why
    }
}

/// What `source` has now, where it says so to anyone; else what it had.
fn current(ask: &dyn Fn(&Ask) -> Answer, source: &Source) -> Vec<Offered> {
    let kind = asks(source.kind);
    if !kind.open() {
        return source.models.clone();
    }
    let now = ask(&Ask {
        kind,
        base: None,
        key: None,
    });
    now.map_or_else(|_| source.models.clone(), offered)
}

/// The list as the page shows it. `keys` is what each app's key may ask for,
/// None when LiteLLM did not say.
fn listed(held: &[Kept], keys: Option<&[(String, Vec<String>)]>) -> Value {
    let one = |k: &Kept| {
        let s = &k.source;
        let users = keys.map(|keys| {
            let uses = |(who, models): &(String, Vec<String>)| {
                let mine: Vec<&String> = models.iter().filter(|m| s.answers(m)).collect();
                (!mine.is_empty()).then(|| json!({"key": who, "models": mine}))
            };
            keys.iter().filter_map(uses).collect::<Vec<Value>>()
        });
        // A gateway's refusal names the path it was sent to.
        let problem = k.problem.as_ref().map(|p| match p.strip_prefix('/') {
            Some(rest) => format!("LiteLLM did not take a change ({rest})."),
            None => p.clone(),
        });
        json!({
            "id": s.id, "kind": s.kind, "name": s.name, "base": s.base, "on": s.on,
            "every": s.every, "chosen": s.chosen, "leaving": s.leaving,
            "keyedAt": k.keyed_at.map(|t| t * 1000), "problem": problem,
            "followedAt": k.followed_at.map(|t| t * 1000), "users": users,
        })
    };
    held.iter().map(one).collect()
}

fn actor() -> Result<String, OpError> {
    let own = GRANT.try_with(|g| g.actor.clone()).ok().flatten();
    own.ok_or(OpError::Failed)
}

/// `work` off the async threads: the store, the reader and LiteLLM all block.
async fn blocking(work: impl FnOnce() -> Result<Value, OpError> + Send + 'static) -> Reply {
    let value = tokio::task::spawn_blocking(work)
        .await
        .map_err(|_| OpError::Failed)??;
    output(&value)
}

/// One press at the desk; when it changed something, LiteLLM is given a
/// moment to follow before it is answered.
async fn press<T: 'static>(
    act: impl FnOnce(&mut Desk) -> Said<T> + Send + 'static,
    value: impl FnOnce(T) -> Value + Send + 'static,
) -> Reply {
    let actor = actor()?;
    let began = Instant::now();
    blocking(move || {
        let mut gw = Http::from_env().ok_or(OpError::Unavailable)?.within(GIVE);
        let done = with_store(|store| {
            let mut desk = Desk {
                store,
                ask: &ask_reader,
                keep: &mut |name, key| gw.keep_credential(name, key),
                actor: &actor,
                now: chrono::Utc::now().timestamp(),
            };
            Ok(act(&mut desk))
        })
        .map_err(|_| OpError::Failed)?;
        if done.is_ok() {
            slot::sync_after(PRESS.saturating_sub(began.elapsed()));
        }
        Ok(said(done, value))
    })
    .await
}

fn none<T>(_: T) -> Value {
    Value::Null
}

pub(in crate::service::web) fn list_entry(_: &Context, _: Value) -> Entry<'_> {
    Box::pin(blocking(|| {
        let Some(gw) = Http::from_env() else {
            return Ok(Value::Null);
        };
        let held = with_store(|s| s.sources()).map_err(|_| OpError::Failed)?;
        let keys = match held.is_empty() {
            true => None,
            false => gw.within(KEYS).allowed().ok(),
        };
        Ok(listed(&held, keys.as_deref()))
    }))
}

pub(in crate::service::web) fn models_entry(_: &Context, v: Value) -> Entry<'_> {
    Box::pin(async move {
        let One { id } = input(v)?;
        blocking(move || {
            let held = with_store(|s| s.source(&id)).map_err(|_| OpError::Failed)?;
            let source = held.ok_or(OpError::Missing)?.source;
            Ok(json!(current(&ask_reader, &source)))
        })
        .await
    })
}

pub(in crate::service::web) fn check_entry(_: &Context, v: Value) -> Entry<'_> {
    Box::pin(async move {
        let check: Check = input(v)?;
        blocking(move || {
            let answer = found(&ask_reader, &check);
            Ok(said(
                answer,
                |(base, models)| json!({"base": base, "models": models}),
            ))
        })
        .await
    })
}

pub(in crate::service::web) fn add_entry(_: &Context, v: Value) -> Entry<'_> {
    Box::pin(async move {
        let add: Add = input(v)?;
        press(move |d| d.add(add), |id| json!({ "id": id })).await
    })
}

pub(in crate::service::web) fn change_entry(_: &Context, v: Value) -> Entry<'_> {
    Box::pin(async move {
        let change: Change = input(v)?;
        press(move |d| d.change(&change), none).await
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct One {
    id: String,
}

pub(in crate::service::web) fn key_entry(_: &Context, v: Value) -> Entry<'_> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct In {
        id: String,
        key: Key,
    }
    Box::pin(async move {
        let In { id, key } = input(v)?;
        press(move |d| d.key(&id, key), none).await
    })
}

pub(in crate::service::web) fn switch_entry(_: &Context, v: Value) -> Entry<'_> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct In {
        id: String,
        on: bool,
    }
    Box::pin(async move {
        let In { id, on } = input(v)?;
        press(move |d| d.change_held(&id, None, |s| s.on = on), none).await
    })
}

pub(in crate::service::web) fn remove_entry(_: &Context, v: Value) -> Entry<'_> {
    Box::pin(async move {
        let One { id } = input(v)?;
        press(
            move |d| d.change_held(&id, None, |s| s.leaving = true),
            none,
        )
        .await
    })
}

pub(in crate::service::web) fn try_entry(_: &Context, v: Value) -> Entry<'_> {
    Box::pin(async move {
        let One { id } = input(v)?;
        blocking(move || {
            let gw = Http::from_env().ok_or(OpError::Unavailable)?;
            let held = with_store(|s| s.source(&id)).map_err(|_| OpError::Failed)?;
            let source = held.ok_or(OpError::Missing)?.source;
            let answer = match trial(&source) {
                None => Err("It has no model that answers in words to try.".into()),
                Some(model) => match gw.probe_within(&asked(&source, &model), TRY) {
                    Ok(()) => Ok(model),
                    Err(why) if why.ends_with("gateway timed out") => Err(format!(
                        "{model} did not answer in {} seconds.",
                        TRY.as_secs()
                    )),
                    Err(why) => Err(format!("{model} did not answer: {why}")),
                },
            };
            Ok(said(answer, |model| json!({ "model": model })))
        })
        .await
    })
}

#[cfg(test)]
mod tests;
