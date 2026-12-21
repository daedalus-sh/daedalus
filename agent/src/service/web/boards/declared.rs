//! A host module's page data, declared (`fleet.daedalus.calls.<module>.tabs`,
//! nix/stacks/daedalus/modules-reader.nix): the slice a module that is not the
//! engine's answers for one tab, written as data the controller evaluates
//! rather than as a `<category>.<tab>.data.ts` only the app can run. No code
//! of the host's runs here: a declaration names facts the controller already
//! holds (the env nix hands it, the image pins and labels), the gap the feed
//! reader fills over, and the module's own declared calls, which the modules
//! reader makes (`modules.call`: its egress, its keys, its fence, its
//! timeouts), cut to their declared fields.
//!
//! nix renders every module's declarations into one file
//! (`DAEDALUS_CONTROLLER_PAGE_DATA`): `{ "<module>": { "<category>.<tab>":
//! { "input": <id> | null, "data": <template> } } }`. A template is JSON. An
//! object whose keys all begin with `$` is a source, any other value is
//! itself (an object's members and an array's elements evaluated in turn):
//!
//! - `{"$env": "NAME"}`: `ctx.env(NAME) || null`, which the controller gets
//!   as `DAEDALUS_NAME`;
//! - `{"$imageTag": "<container>"}`: `imageTag(container)`;
//! - `{"$imageVersion": "<container>"}`: `imageVersion(container)`,
//!   `{ version, source, revision }`;
//! - `{"$pendingGap": <template>}`: the gap the feed reader fills over,
//!   `{ ...EMPTY_GAP, installed: <template>, note: 'the release feed did not
//!   answer' }`;
//! - `{"$pendingBuild": <template>}`: a commit-pinned build the feed reader
//!   fills over, `{ running, builtOn: null, behind: [], note }`, the note the
//!   pending one while something runs and null when nothing does;
//! - `{"$call": "<name>", "$inputs": { "<input>": "<value>" }}`: the
//!   module's declared call `<name>`, its answer as the reader cut it, or
//!   null when unanswered. While the controller fills the slice's `input`,
//!   it dials nothing and answers null, as the app's `meta.call` does
//!   (host/modules.ts `loadSlice`).
//!
//! `"$at": "/a/b"` beside any of them picks one field of what it answers.
//! Anything else beginning with `$` is refused: the tab fails closed (a 500),
//! never a partial board.
use super::super::operations::OpError;
use super::super::reports::J;
use super::{arr, o, pending_gap, s, with, Facts, Load, NULL, PENDING};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;

#[cfg(test)]
mod tests;

/// One declared slice: the input that fills it, and its template.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Slice {
    input: Option<String>,
    data: Value,
}

/// Every module's declared slices, by module and `<category>.<tab>`.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Table {
    by_module: BTreeMap<String, BTreeMap<String, Slice>>,
}

impl Table {
    /// The file nix writes; none is an empty table, one that does not parse
    /// is a failed read.
    pub(super) fn parse(bytes: &[u8]) -> Option<Self> {
        let raw: BTreeMap<String, BTreeMap<String, Value>> = serde_json::from_slice(bytes).ok()?;
        let mut by_module = BTreeMap::new();
        for (module, tabs) in raw {
            let mut slices = BTreeMap::new();
            for (key, slice) in tabs {
                let o = slice.as_object()?;
                let input = match o.get("input") {
                    None | Some(Value::Null) => None,
                    Some(Value::String(i)) => Some(i.clone()),
                    Some(_) => return None,
                };
                let data = o.get("data")?.clone();
                if !data.is_object() || !valid(&data) {
                    return None;
                }
                slices.insert(key, Slice { input, data });
            }
            by_module.insert(module, slices);
        }
        Some(Self { by_module })
    }
    /// The file `DAEDALUS_CONTROLLER_PAGE_DATA` names: an empty table where
    /// none is named, none where it cannot be read.
    pub(super) async fn configured() -> Option<Self> {
        match std::env::var_os("DAEDALUS_CONTROLLER_PAGE_DATA") {
            None => Some(Self::default()),
            Some(path) => Self::parse(&tokio::fs::read(path).await.ok()?),
        }
    }
    pub(super) fn get(&self, module: &str, category: &str, tab: &str) -> Option<&Slice> {
        self.by_module
            .get(module)?
            .get(&format!("{category}.{tab}"))
    }
    /// `(<category>/<tab>, module)` for every declared slice.
    pub(super) fn entries(&self) -> impl Iterator<Item = (String, &str)> {
        self.by_module.iter().flat_map(|(module, tabs)| {
            tabs.keys()
                .filter_map(|key| key.split_once('.'))
                .map(move |(c, t)| (format!("{c}/{t}"), module.as_str()))
        })
    }
}

/// Every source in a template is one the controller knows how to answer.
fn valid(v: &Value) -> bool {
    match v {
        Value::Array(a) => a.iter().all(valid),
        Value::Object(m) if is_source(m) => source(m).is_some(),
        Value::Object(m) => m.values().all(valid),
        _ => true,
    }
}
fn is_source(m: &Map<String, Value>) -> bool {
    !m.is_empty() && m.keys().all(|k| k.starts_with('$'))
}

enum Source<'a> {
    Env(&'a str),
    ImageTag(&'a str),
    ImageVersion(&'a str),
    PendingGap(&'a Value),
    PendingBuild(&'a Value),
    Call(&'a str, BTreeMap<String, String>),
}
/// A source object read: the one operator, and the field `$at` picks.
fn source(m: &Map<String, Value>) -> Option<(Source<'_>, Option<&str>)> {
    let at = match m.get("$at") {
        None => None,
        Some(Value::String(p)) if p.starts_with('/') => Some(p.as_str()),
        Some(_) => return None,
    };
    let ops: Vec<(&String, &Value)> = m
        .iter()
        .filter(|(k, _)| *k != "$at" && *k != "$inputs")
        .collect();
    let [(op, arg)] = ops.as_slice() else {
        return None;
    };
    let text = || arg.as_str().filter(|v| !v.is_empty());
    let source = match op.as_str() {
        "$env" => Source::Env(text()?),
        "$imageTag" => Source::ImageTag(text()?),
        "$imageVersion" => Source::ImageVersion(text()?),
        "$pendingGap" if valid(arg) => Source::PendingGap(arg),
        "$pendingBuild" if valid(arg) => Source::PendingBuild(arg),
        "$call" => {
            let inputs = match m.get("$inputs") {
                None => BTreeMap::new(),
                Some(Value::Object(i)) => i
                    .iter()
                    .map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
                    .collect::<Option<_>>()?,
                Some(_) => return None,
            };
            Source::Call(text()?, inputs)
        }
        _ => return None,
    };
    // `$inputs` belongs to a call alone.
    if m.contains_key("$inputs") && !matches!(source, Source::Call(..)) {
        return None;
    }
    Some((source, at))
}

/// The slice `module` declares for `category.tab`, as its `load` would write
/// it.
pub(super) async fn slice(f: &Facts, module: &str, declared: &Slice) -> Load {
    let held = declared
        .input
        .as_deref()
        .is_some_and(|input| f.selected.owns(input));
    eval(f, module, &declared.data, held).await
}

type Boxed<'a> = Pin<Box<dyn Future<Output = Load> + Send + 'a>>;

fn eval<'a>(f: &'a Facts, module: &'a str, v: &'a Value, held: bool) -> Boxed<'a> {
    Box::pin(async move {
        Ok(match v {
            Value::Object(m) if is_source(m) => {
                let (source, at) = source(m).ok_or(OpError::Failed)?;
                let value = answer(f, module, source, held).await?;
                match at {
                    None => value,
                    Some(pointer) => pick(&value, pointer),
                }
            }
            Value::Object(m) => {
                let mut fields = Vec::with_capacity(m.len());
                for (k, v) in m {
                    fields.push((k.as_str(), eval(f, module, v, held).await?));
                }
                o(fields)
            }
            Value::Array(a) => {
                let mut out = Vec::with_capacity(a.len());
                for v in a {
                    out.push(eval(f, module, v, held).await?);
                }
                J::Arr(out)
            }
            other => j(other),
        })
    })
}

async fn answer(f: &Facts, module: &str, source: Source<'_>, held: bool) -> Load {
    Ok(match source {
        Source::Env(name) => f.env_j(name),
        Source::ImageTag(container) => f.image_tag_j(container),
        Source::ImageVersion(container) => f.image_version(container),
        Source::PendingGap(installed) => pending_gap(eval(f, module, installed, held).await?),
        Source::PendingBuild(running) => {
            let running = eval(f, module, running, held).await?;
            let note = if running == NULL { NULL } else { s(PENDING) };
            o(vec![
                ("running", running),
                ("builtOn", NULL),
                ("behind", arr()),
                ("note", note),
            ])
        }
        Source::Call(_, _) if held => NULL,
        Source::Call(call, inputs) => {
            let (module, call) = (module.to_owned(), call.to_owned());
            tokio::task::spawn_blocking(move || {
                crate::controller::api::declared_call(module, call, inputs)
            })
            .await
            .ok()
            .flatten()
            .map_or(NULL, |v| j(&v))
        }
    })
}

/// `$at`: one field of an answer, or null where it has none.
fn pick(v: &J, pointer: &str) -> J {
    let mut at = v;
    for token in pointer.split('/').skip(1) {
        let token = token.replace("~1", "/").replace("~0", "~");
        let next = match at {
            J::Obj(_) => super::field(at, &token),
            J::Arr(a) => token.parse::<usize>().ok().and_then(|i| a.get(i)),
            _ => None,
        };
        match next {
            Some(n) => at = n,
            None => return NULL,
        }
    }
    at.clone()
}

/// A JSON value as the app holds it.
fn j(v: &Value) -> J {
    match v {
        Value::Null => NULL,
        Value::Bool(b) => J::Bool(*b),
        Value::Number(n) => J::Num(n.as_f64().unwrap_or(f64::NAN)),
        Value::String(t) => s(t),
        Value::Array(a) => J::Arr(a.iter().map(j).collect()),
        Value::Object(m) => m.iter().fold(o(vec![]), |acc, (k, v)| with(acc, k, j(v))),
    }
}
