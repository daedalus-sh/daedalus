//! 6.3.4: the gateway sync's choice of routes, out of `host/gateway-sync.ts`
//! (`planRoutes`) and `lib/providers/{kinds,policy}.ts` (`resolveModel`,
//! `defaultAlias`, `upstreamFor`, `apiBase`, `routeFor`). Pure: given the
//! providers' readings, the operator's model policies and what the gateway
//! holds now, the routes it should hold and the aliases that could not be
//! used. The cases in `litellm/cases.json` are checked against both this and
//! the TypeScript, so the two choose alike while both exist. The reconcile
//! that writes the choice through a [`Gateway`] is `reconcile`, checked the
//! same way against `litellm/reconciled.json`.
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

pub mod outside;

/// Reserve this much of a model's context for the reply.
const REPLY_RESERVE: i64 = 16_384;

/// A provider as the plan reads it (`FleetProvider`, the fields it uses).
#[derive(Clone, Debug, Deserialize)]
pub struct Provider {
    /// `box` for this machine, else the node's id.
    pub machine: String,
    pub kind: String,
    pub base: String,
    pub offered: bool,
}

/// One model a provider serves (`ProviderModel`, the fields the plan uses).
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Model {
    pub id: String,
    pub mode: String,
    pub supports_tools: bool,
    pub supports_vision: bool,
    pub downloaded: bool,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Loaded {
    pub id: String,
    #[serde(default)]
    pub max_context: Option<i64>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct Health {
    #[serde(default)]
    pub loaded: Vec<Loaded>,
}

/// What one provider answered (`ProviderReading`, the fields the plan uses).
#[derive(Clone, Debug, Deserialize)]
pub struct Reading {
    pub reachable: bool,
    #[serde(default)]
    pub health: Health,
    #[serde(default)]
    pub models: Vec<Model>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Read {
    pub provider: Provider,
    pub reading: Reading,
}

/// The operator's choice for one model (`ModelPolicy`).
#[derive(Clone, Debug, Default, Deserialize)]
pub struct Policy {
    pub alias: Option<String>,
    pub offer: Option<bool>,
    pub mode: Option<String>,
}
/// By the provider's model id (`ModelPolicies`).
pub type Policies = BTreeMap<String, Policy>;

/// The sync's mark on a route it wrote.
#[derive(Clone, Debug, Deserialize)]
pub struct Tag {
    pub node: String,
    pub kind: String,
    pub id: String,
}

/// A route the gateway holds (`GatewayModel`, the fields the plan uses).
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Held {
    pub model_name: String,
    pub upstream: String,
    pub api_base: Option<String>,
    #[serde(default)]
    pub model_info: Map<String, Value>,
    pub tag: Option<Tag>,
}

/// One route the gateway should hold, and whose it is.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Desired {
    pub route: Value,
    pub machine: String,
    pub kind: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Skipped {
    pub alias: String,
    pub why: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Plan {
    pub desired: Vec<Desired>,
    pub skipped: Vec<Skipped>,
}

/// `resolveModel`: the alias the operator chose or the id's plain form,
/// offered unless they said not (never when not downloaded), the mode they
/// set or the labels' one.
struct Resolved {
    alias: String,
    offer: bool,
    mode: String,
}
fn resolve(policies: Option<&Policies>, model: &Model) -> Resolved {
    let p = policies.and_then(|p| p.get(&model.id));
    Resolved {
        alias: p
            .and_then(|p| p.alias.clone())
            .unwrap_or_else(|| default_alias(&model.id)),
        offer: model.downloaded && p.and_then(|p| p.offer).unwrap_or(true),
        mode: p
            .and_then(|p| p.mode.clone())
            .unwrap_or_else(|| model.mode.clone()),
    }
}

/// `defaultAlias(id)`: the id lowercased, without its packaging words.
pub fn default_alias(id: &str) -> String {
    // /-(GGUF|MTP|it|Instruct)(?=-|$)/gi: case folds ASCII alone.
    let c: Vec<char> = id.chars().collect();
    let mut kept = String::new();
    let mut i = 0;
    'scan: while i < c.len() {
        if c[i] == '-' {
            for word in ["GGUF", "MTP", "it", "Instruct"] {
                let end = i + 1 + word.len();
                let matches = end <= c.len()
                    && word
                        .chars()
                        .zip(&c[i + 1..end])
                        .all(|(w, h)| h.is_ascii() && h.eq_ignore_ascii_case(&w));
                if matches && (end == c.len() || c[end] == '-') {
                    i = end;
                    continue 'scan;
                }
            }
        }
        kept.push(c[i]);
        i += 1;
    }
    let lower = kept.to_lowercase();
    let mut out = String::new();
    let mut run = false;
    for ch in lower.chars() {
        if ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '.' {
            out.push(ch);
            run = false;
        } else if !run {
            out.push('-');
            run = true;
        }
    }
    let out = out.strip_prefix('-').unwrap_or(&out);
    out.strip_suffix('-').unwrap_or(out).to_owned()
}

/// `apiBase`: where a kind's OpenAI-compatible surface hangs off its base.
pub fn api_base(kind: &str, base: &str) -> String {
    let b = base.trim_end_matches('/');
    if kind == "lemonade" {
        format!("{b}/api/v1")
    } else {
        format!("{b}/v1")
    }
}

/// `upstreamFor`: the LiteLLM model string a route dials.
pub fn upstream_for(mode: &str, id: &str) -> String {
    if mode == "rerank" || mode == "decisions" {
        format!("hosted_vllm/{id}")
    } else {
        format!("openai/{id}")
    }
}

/// `MODE_ENDPOINTS`: the endpoints each non-chat mode serves.
fn endpoints(mode: &str) -> &'static [&'static str] {
    match mode {
        "embedding" => &["/v1/embeddings"],
        "rerank" => &["/v1/rerank"],
        "audio_transcription" => &["/v1/audio/transcriptions"],
        "audio_speech" => &["/v1/audio/speech"],
        "image_generation" => &["/v1/images/generations"],
        "image_edit" => &["/v1/images/edits"],
        "decisions" => &["/v1/decisions", "/v1/systemone"],
        _ => &[],
    }
}

/// `routeFor`: one provider model as the LiteLLM route the sync writes.
fn route_for(
    provider: &Provider,
    model: &Model,
    mode: &str,
    alias: &str,
    max_context: Option<i64>,
) -> Value {
    let mut info = json!({
        "mode": mode,
        "input_cost_per_token": 0,
        "output_cost_per_token": 0,
        "daedalus": {"node": provider.machine, "kind": provider.kind, "id": model.id},
    });
    let m = info.as_object_mut().expect("an object");
    if mode == "chat" {
        m.insert(
            "supports_function_calling".into(),
            model.supports_tools.into(),
        );
        m.insert("supports_vision".into(), model.supports_vision.into());
        if let Some(context) = max_context.filter(|c| *c > REPLY_RESERVE * 2) {
            m.insert("max_input_tokens".into(), (context - REPLY_RESERVE).into());
            m.insert("max_output_tokens".into(), REPLY_RESERVE.into());
        }
    } else {
        m.insert("enforce_supported_endpoints".into(), true.into());
        m.insert("supported_endpoints".into(), json!(endpoints(mode)));
    }
    let timeout = if mode == "chat" || mode == "image_generation" {
        600
    } else {
        120
    };
    json!({
        "model_name": alias,
        "litellm_params": {
            "model": upstream_for(mode, &model.id),
            "api_base": api_base(&provider.kind, &provider.base),
            "api_key": "local-no-auth",
            "timeout": timeout,
        },
        "model_info": info,
    })
}

/// `contextFor`: what the provider reports while the model is loaded, else
/// what the held route already says.
fn context_for(model: &Model, reading: &Reading, held: Option<&Held>) -> Option<i64> {
    if let Some(c) = reading
        .health
        .loaded
        .iter()
        .find(|l| l.id == model.id)
        .and_then(|l| l.max_context)
    {
        return Some(c);
    }
    let held = held?;
    let n = |k: &str| held.model_info.get(k).and_then(Value::as_f64);
    // JS numbers: the sum of two integers the gateway holds.
    Some((n("max_input_tokens")? + n("max_output_tokens")?) as i64)
}

/// One model a provider reported, under the alias the plan would give it
/// and whether the plan would offer it (wave 6.6.6: the placement view lists
/// every offer, served or not). The same naming as `plan`: an alias the
/// operator typed stays; two plain names that coincide fall back to the id.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Offer {
    pub model: String,
    pub alias: String,
    pub offer: bool,
    pub downloaded: bool,
}

pub fn offers(reading: &Reading, policies: Option<&Policies>) -> Vec<Offer> {
    let mut chosen: HashMap<String, usize> = HashMap::new();
    for model in &reading.models {
        let r = resolve(policies, model);
        if r.offer {
            *chosen.entry(r.alias).or_default() += 1;
        }
    }
    reading
        .models
        .iter()
        .map(|model| {
            let r = resolve(policies, model);
            let explicit = policies
                .and_then(|p| p.get(&model.id))
                .is_some_and(|p| p.alias.is_some());
            let alias = if !explicit && chosen.get(&r.alias).copied().unwrap_or(0) > 1 {
                model.id.to_lowercase()
            } else {
                r.alias
            };
            Offer {
                model: model.id.clone(),
                alias,
                offer: r.offer,
                downloaded: model.downloaded,
            }
        })
        .collect()
}

fn key(node: &str, kind: &str, id: &str) -> String {
    format!("{node}/{kind}/{id}")
}

/// Whether a provider may serve `model` as `alias`: offered, by a policy
/// that neither switches the model off nor names it otherwise. An alias the
/// policy does not type is the binding's to give.
pub fn permits(provider: &Provider, policies: Option<&Policies>, model: &str, alias: &str) -> bool {
    provider.offered
        && policies
            .and_then(|p| p.get(model))
            .is_none_or(|p| p.offer != Some(false) && p.alias.as_deref().is_none_or(|a| a == alias))
}

/// The route a bound alias is served by: `model` of the machine it is bound
/// to, marked with the binding's revision. None while the provider does not
/// answer or does not have the model.
pub fn bound_route(
    read: &Read,
    policies: Option<&Policies>,
    model: &str,
    alias: &str,
    revision: u64,
    rows: &[Row],
) -> Option<Value> {
    let Read { provider, reading } = read;
    let model = reading
        .models
        .iter()
        .find(|m| reading.reachable && m.id == model && m.downloaded)?;
    let mine = key(&provider.machine, &provider.kind, &model.id);
    let held = rows
        .iter()
        .rfind(|r| r.tag.as_ref().is_some_and(|t| row_key(t) == mine))
        .map(Row::held);
    let context = context_for(model, reading, held.as_ref());
    let mode = resolve(policies, model).mode;
    let mut route = route_for(provider, model, &mode, alias, context);
    route["model_info"]["daedalus"]["binding"] = revision.into();
    Some(route)
}

/// `planRoutes`. `policies` is the operator's for one provider. An alias in
/// `bound` is not chosen here: its binding says who serves it (gateway.rs).
pub fn plan(
    readings: &[Read],
    policies: &dyn Fn(&Provider) -> Option<Policies>,
    existing: &[Held],
    bound: &BTreeSet<String>,
) -> Plan {
    let mut out = Plan::default();
    let by_tag: HashMap<String, &Held> = existing
        .iter()
        .filter_map(|h| h.tag.as_ref().map(|t| (key(&t.node, &t.kind, &t.id), h)))
        .collect();
    // An offline provider still owns its alias: every owner, static routes
    // included, before any discovery result.
    let mut owners: HashMap<&str, Vec<&Held>> = HashMap::new();
    for h in existing {
        owners.entry(h.model_name.as_str()).or_default().push(h);
    }
    // In the order each alias first appears, as a JS Map iterates.
    let mut candidates: Vec<(String, Vec<Desired>)> = Vec::new();
    for Read { provider, reading } in readings {
        if !provider.offered || !reading.reachable {
            continue;
        }
        let policies = policies(provider);
        // Two models whose plain names coincide: the one the operator named
        // keeps it, the other falls back to its full id. An alias someone
        // typed is never rewritten.
        let mut chosen: HashMap<String, usize> = HashMap::new();
        for model in &reading.models {
            let r = resolve(policies.as_ref(), model);
            if r.offer {
                *chosen.entry(r.alias).or_default() += 1;
            }
        }
        for model in &reading.models {
            let mut r = resolve(policies.as_ref(), model);
            let explicit = policies
                .as_ref()
                .and_then(|p| p.get(&model.id))
                .is_some_and(|p| p.alias.is_some());
            if !explicit && chosen.get(&r.alias).copied().unwrap_or(0) > 1 {
                r.alias = model.id.to_lowercase();
            }
            if !r.offer || bound.contains(&r.alias) {
                continue;
            }
            let upstream = upstream_for(&r.mode, &model.id);
            let base = api_base(&provider.kind, &provider.base);
            let mine = key(&provider.machine, &provider.kind, &model.id);
            let conflict = owners.get(r.alias.as_str()).and_then(|held| {
                held.iter().find(|h| match &h.tag {
                    None => h.upstream != upstream || h.api_base.as_deref() != Some(&base),
                    Some(t) => key(&t.node, &t.kind, &t.id) != mine,
                })
            });
            if let Some(c) = conflict {
                out.skipped.push(Skipped {
                    alias: r.alias,
                    why: match c.tag {
                        None => format!("a config.yaml route to {} on another binding", c.upstream),
                        Some(_) => "reserved by another provider or model".into(),
                    },
                });
                continue;
            }
            let context = context_for(model, reading, by_tag.get(&mine).copied());
            let route = route_for(provider, model, &r.mode, &r.alias, context);
            let desired = Desired {
                route,
                machine: provider.machine.clone(),
                kind: provider.kind.clone(),
            };
            match candidates.iter_mut().find(|(a, _)| *a == r.alias) {
                Some((_, group)) => group.push(desired),
                None => candidates.push((r.alias, vec![desired])),
            }
        }
    }
    for (alias, mut group) in candidates {
        if group.len() == 1 {
            out.desired.push(group.remove(0));
        } else {
            out.skipped.push(Skipped {
                alias,
                why: "multiple offers, select a unique alias".into(),
            });
        }
    }
    out
}

// ── the reconcile (`reconcile`, `syncInventory`, `revOf`) ─────────────────

/// The sync's mark on a route, as /model/info answers it: `rev` is the hash
/// it wrote the route with (none on a route made before revs).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RowTag {
    pub node: String,
    pub kind: String,
    pub id: String,
    pub rev: Option<String>,
}

/// A row of LiteLLM's /model/info, reduced to what the reconcile compares
/// (`GatewayModel`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub id: String,
    pub db_model: bool,
    pub model_name: String,
    pub upstream: String,
    pub api_base: Option<String>,
    pub timeout: Option<serde_json::Number>,
    pub model_info: Map<String, Value>,
    pub tag: Option<RowTag>,
}

impl Row {
    /// The row as the plan reads it.
    pub fn held(&self) -> Held {
        Held {
            model_name: self.model_name.clone(),
            upstream: self.upstream.clone(),
            api_base: self.api_base.clone(),
            model_info: self.model_info.clone(),
            tag: self.tag.as_ref().map(|t| Tag {
                node: t.node.clone(),
                kind: t.kind.clone(),
                id: t.id.clone(),
            }),
        }
    }
}

/// What one sync did (`SyncSummary`). A run that stopped carries the error
/// and empty lists: the writes before the failure stand.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Summary {
    pub at: i64,
    pub created: Vec<String>,
    pub updated: Vec<String>,
    pub deleted: Vec<String>,
    pub kept: Vec<String>,
    pub skipped: Vec<Skipped>,
    pub error: Option<String>,
}

impl Summary {
    /// A run that stopped at `error`.
    pub fn failed(at: i64, error: String) -> Self {
        Summary {
            at,
            error: Some(error),
            ..Summary::default()
        }
    }
}

/// The calls the sync makes of the gateway. An error is the message the run
/// stops with.
pub trait Gateway {
    /// Whether `route` answers from the gateway, without adding it.
    fn probe(&mut self, route: &Value) -> Result<(), String>;
    fn info(&mut self) -> Result<Vec<Row>, String>;
    fn add(&mut self, route: &Value) -> Result<(), String>;
    fn remove(&mut self, id: &str) -> Result<(), String>;
}

fn tag_of(info: &Map<String, Value>) -> Option<RowTag> {
    let d = info.get("daedalus")?.as_object()?;
    let s = |k: &str| d.get(k).and_then(Value::as_str).map(str::to_owned);
    Some(RowTag {
        node: s("node")?,
        kind: s("kind")?,
        id: s("id")?,
        rev: s("rev"),
    })
}

/// `gatewayModelsOf`: the rows of a /model/info body; a row without a name
/// or an id is left out.
pub fn rows_of(body: &Value) -> Vec<Row> {
    let Some(data) = body.get("data").and_then(Value::as_array) else {
        return vec![];
    };
    let empty = Map::new();
    data.iter()
        .filter_map(|m| {
            let m = m.as_object()?;
            let name = m.get("model_name")?.as_str()?;
            let params = m
                .get("litellm_params")
                .and_then(Value::as_object)
                .unwrap_or(&empty);
            let info = m
                .get("model_info")
                .and_then(Value::as_object)
                .unwrap_or(&empty);
            let id = info.get("id")?.as_str()?;
            Some(Row {
                id: id.to_owned(),
                db_model: info.get("db_model") == Some(&Value::Bool(true)),
                model_name: name.to_owned(),
                upstream: params
                    .get("model")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned(),
                api_base: params
                    .get("api_base")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                timeout: match params.get("timeout") {
                    Some(Value::Number(n)) => Some(n.clone()),
                    _ => None,
                },
                model_info: info.clone(),
                tag: tag_of(info),
            })
        })
        .collect()
}

/// `syncInventory`: the rows, or a refusal before any write when a row is
/// incomplete, a managed id is shared, or an external alias repeats on one id.
pub fn inventory(body: &Value) -> Result<Vec<Row>, String> {
    let invalid = || "Gateway returned an incomplete route inventory".to_owned();
    let data = body
        .get("data")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let mut rows = rows_of(body);
    if rows.len() != data.len() {
        return Err(invalid());
    }
    // A source's row for all of its models is listed as each one LiteLLM
    // knows (outside.rs): one row, by the name it was added with.
    let mut whole = HashSet::new();
    rows.retain_mut(|row| match row.tag.as_ref() {
        Some(t) if t.node == outside::NODE && t.id == "*" => {
            row.model_name = format!("{}/*", t.kind);
            whole.insert(row.id.clone())
        }
        _ => true,
    });
    // None: a managed id; Some: the external aliases on that id.
    let mut ids: HashMap<&str, Option<Vec<&str>>> = HashMap::new();
    for row in &rows {
        if row.id.trim().is_empty() || row.model_name.trim().is_empty() {
            return Err(invalid());
        }
        let prior = ids.get(row.id.as_str());
        if row.model_info.contains_key("daedalus") {
            let complete = row
                .tag
                .as_ref()
                .is_some_and(|t| !t.node.is_empty() && !t.kind.is_empty() && !t.id.is_empty());
            if !complete || prior.is_some() {
                return Err(invalid());
            }
            ids.insert(&row.id, None);
        } else {
            let mut aliases = match prior {
                Some(None) => return Err(invalid()),
                Some(Some(a)) if a.contains(&row.model_name.as_str()) => return Err(invalid()),
                Some(Some(a)) => a.clone(),
                None => vec![],
            };
            aliases.push(&row.model_name);
            ids.insert(&row.id, Some(aliases));
        }
    }
    Ok(rows)
}

/// JSON with every object's keys sorted (`canonical`), as `JSON.stringify`
/// writes each value.
fn canonical(v: &Value, out: &mut String) {
    match v {
        Value::Array(a) => {
            out.push('[');
            for (i, x) in a.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                canonical(x, out);
            }
            out.push(']');
        }
        Value::Object(o) => {
            // JS sorts by UTF-16 code units: the same as bytes for the keys a
            // route carries, which are ASCII.
            let mut keys: Vec<&String> = o.keys().collect();
            keys.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
            out.push('{');
            for (i, k) in keys.into_iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&Value::String(k.clone()).to_string());
                out.push(':');
                canonical(&o[k], out);
            }
            out.push('}');
        }
        other => out.push_str(&other.to_string()),
    }
}

/// `revOf`: the hash of a route as the sync writes it, `rev` itself left
/// out — 16 hex digits of SHA-256 over its canonical JSON.
pub fn rev_of(route: &Value) -> String {
    use sha2::{Digest, Sha256};
    let mut body = route.clone();
    if let Some(tag) = body
        .pointer_mut("/model_info/daedalus")
        .and_then(Value::as_object_mut)
    {
        tag.remove("rev");
    }
    let mut text = String::new();
    canonical(&body, &mut text);
    Sha256::digest(text.as_bytes())
        .iter()
        .take(8)
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The route with its rev stamped on the tag, as the sync sends it.
pub fn stamped(route: &Value) -> Value {
    let rev = rev_of(route);
    let mut out = route.clone();
    if let Some(tag) = out
        .pointer_mut("/model_info/daedalus")
        .and_then(Value::as_object_mut)
    {
        tag.insert("rev".into(), Value::String(rev));
    }
    out
}

/// `sameRoute`: whether a held route was written from exactly this one.
pub fn same_route(have: &Row, want: &Value) -> bool {
    have.tag.as_ref().and_then(|t| t.rev.as_deref()) == Some(rev_of(want).as_str())
        && have.model_info.get("mode") == want.pointer("/model_info/mode")
        && Some(have.model_name.as_str()) == want["model_name"].as_str()
        && Some(have.upstream.as_str())
            == want
                .pointer("/litellm_params/model")
                .and_then(Value::as_str)
        && have.api_base.as_deref()
            == want
                .pointer("/litellm_params/api_base")
                .and_then(Value::as_str)
}

fn row_key(t: &RowTag) -> String {
    key(&t.node, &t.kind, &t.id)
}

fn desired_key(d: &Desired) -> String {
    let s = |k: &str| {
        d.route
            .pointer(&format!("/model_info/daedalus/{k}"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned()
    };
    key(&s("node"), &s("kind"), &s("id"))
}

/// `reconcile`: create what is missing, remake what changed (the new route
/// added and read back before the old one goes), delete what the sync made
/// for a model that is gone or a provider switched off, and keep what
/// belongs to a provider that did not answer. Never touches a route without
/// the sync's tag, one from outside the house (outside.rs), nor one of an
/// alias in `bound`. An error stops the run
/// where it is.
pub fn reconcile(
    gw: &mut dyn Gateway,
    readings: &[Read],
    policies: &dyn Fn(&Provider) -> Option<Policies>,
    bound: &BTreeSet<String>,
    now: i64,
) -> Result<Summary, String> {
    let mut summary = Summary {
        at: now,
        ..Summary::default()
    };
    let mut existing = gw.info()?;
    existing.retain(|r| !bound.contains(&r.model_name));
    let held: Vec<Held> = existing.iter().map(Row::held).collect();
    let Plan { desired, skipped } = plan(readings, policies, &held, bound);
    let contested: HashSet<String> = skipped.iter().map(|s| s.alias.clone()).collect();
    summary.skipped = skipped;
    // In insertion order, a later duplicate replacing the earlier's value.
    let mut wanted: Vec<(String, Desired)> = vec![];
    for d in desired {
        let k = desired_key(&d);
        match wanted.iter_mut().find(|(w, _)| *w == k) {
            Some(slot) => slot.1 = d,
            None => wanted.push((k, d)),
        }
    }
    let mut reports: HashMap<String, &Read> = HashMap::new();
    for r in readings {
        reports.insert(format!("{}/{}", r.provider.machine, r.provider.kind), r);
    }
    let mut revisions: HashMap<String, Vec<&Row>> = HashMap::new();
    for row in &existing {
        let Some(tag) = &row.tag else { continue };
        if tag.node == outside::NODE {
            continue;
        }
        if !row.db_model {
            return Err("Gateway ownership tag on a static route. No writes attempted.".into());
        }
        revisions.entry(row_key(tag)).or_default().push(row);
    }
    let mut settled: HashSet<String> = HashSet::new();
    for have in &existing {
        let Some(tag) = &have.tag else { continue };
        if tag.node == outside::NODE {
            continue;
        }
        let k = row_key(tag);
        if settled.contains(&k) {
            continue;
        }
        if let Some(at) = wanted.iter().position(|(w, _)| *w == k) {
            let want = wanted[at].1.route.clone();
            // A previous add may have committed though its reply was lost:
            // every version for this exact provider model, before writing.
            let prior: Vec<&Row> = revisions.get(&k).cloned().unwrap_or_else(|| vec![have]);
            let matches: Vec<&Row> = prior
                .iter()
                .copied()
                .filter(|m| same_route(m, &want))
                .collect();
            if matches.len() > 1 || (prior.len() > 1 && matches.is_empty()) {
                return Err(
                    "Multiple conflicting gateway revisions. No replacement attempted.".into(),
                );
            }
            let replacement: Row = match matches.first() {
                Some(m) => (*m).clone(),
                None => {
                    // LiteLLM's update cannot rename a model or change its
                    // mode: the prior route stays until this reads back.
                    gw.add(&stamped(&want))?;
                    let after: Vec<Row> = gw
                        .info()?
                        .into_iter()
                        .filter(|m| {
                            m.tag.as_ref().is_some_and(|t| row_key(t) == k) && same_route(m, &want)
                        })
                        .collect();
                    match after.as_slice() {
                        [one] if one.db_model && one.id != have.id => one.clone(),
                        _ => {
                            return Err(
                                "Gateway did not confirm the replacement. Prior route retained."
                                    .into(),
                            )
                        }
                    }
                }
            };
            let stale: Vec<&Row> = prior
                .iter()
                .copied()
                .filter(|m| m.id != replacement.id)
                .collect();
            for old in &stale {
                gw.remove(&old.id)?;
            }
            let name = want["model_name"].as_str().unwrap_or("").to_owned();
            if stale.is_empty() {
                summary.kept.push(name);
            } else {
                summary.updated.push(name);
            }
            settled.insert(k);
            wanted.remove(at);
            continue;
        }
        let report = reports.get(&format!("{}/{}", tag.node, tag.kind));
        // An explicit revocation wins over a stale catalog and an alias clash.
        let retain = report.is_some_and(|r| {
            let permitted = r.provider.offered
                && policies(&r.provider).and_then(|p| p.get(&tag.id).and_then(|m| m.offer))
                    != Some(false);
            permitted
                && (!r.reading.reachable
                    || (contested.contains(&have.model_name)
                        && r.reading
                            .models
                            .iter()
                            .any(|m| m.id == tag.id && m.downloaded)))
        });
        if retain {
            summary.kept.push(have.model_name.clone());
        } else {
            gw.remove(&have.id)?;
            summary.deleted.push(have.model_name.clone());
        }
    }
    for (_, d) in wanted {
        gw.add(&stamped(&d.route))?;
        summary
            .created
            .push(d.route["model_name"].as_str().unwrap_or("").to_owned());
    }
    Ok(summary)
}

// ── the readings (`nodeReading`, `readSubgen`, host/providers/read.ts) ────

/// A report older than this reads as a machine not answering.
pub const STALE_MS: f64 = 5.0 * 60_000.0;

/// `modeOf(labels)`: a label set as a LiteLLM mode.
pub fn mode_of(labels: &[&str]) -> &'static str {
    let has = |l: &str| labels.contains(&l);
    if has("systemone") {
        "decisions"
    } else if has("embeddings") || has("embedding") {
        "embedding"
    } else if has("reranking") || has("rerank") {
        "rerank"
    } else if has("transcription") {
        "audio_transcription"
    } else if has("tts") {
        "audio_speech"
    } else if has("image") {
        "image_generation"
    } else if has("edit") {
        "image_edit"
    } else {
        "chat"
    }
}

/// `modelsOf(r)`: a report's catalog as the plan reads it; none while it
/// is unknown. A malformed entry is a malformed report.
fn models_of(r: &Value) -> Result<Vec<Model>, String> {
    let Some(list) = r.get("models").and_then(Value::as_array) else {
        return Ok(vec![]);
    };
    list.iter()
        .map(|m| {
            let labels: Vec<&str> = m
                .get("labels")
                .and_then(Value::as_array)
                .ok_or("a catalog entry without labels")?
                .iter()
                .filter_map(Value::as_str)
                .collect();
            Ok(Model {
                id: m
                    .get("id")
                    .and_then(Value::as_str)
                    .ok_or("a catalog entry without an id")?
                    .to_owned(),
                mode: mode_of(&labels).to_owned(),
                supports_tools: labels.contains(&"tool-calling"),
                supports_vision: labels.contains(&"vision"),
                downloaded: m.get("downloaded") == Some(&Value::Bool(true)),
            })
        })
        .collect()
}

/// `nodeReading(kind, base, answer, now)`: one kind of provider on a
/// machine, from the controller's `nodes.providers` answer (`Err`: the
/// message asking it failed with). `received` is the answer's
/// `received_at` in milliseconds. A report older than [`STALE_MS`], a
/// machine away, a provider not running or a catalog that could not be
/// read are all a provider not answering, so its routes are kept.
pub fn node_reading(
    kind: &str,
    answer: Result<&Value, &str>,
    now: f64,
    received: Option<f64>,
) -> Result<Reading, String> {
    let silent = |last: Option<&Value>| -> Result<Reading, String> {
        Ok(Reading {
            reachable: false,
            health: Health::default(),
            models: match last {
                Some(r) => models_of(r)?,
                None => vec![],
            },
        })
    };
    let Ok(a) = answer else {
        return silent(None);
    };
    let list = match a.get("providers") {
        Some(Value::Null) => return silent(None),
        Some(Value::Array(list)) => list,
        _ => return Err("a providers answer without providers".into()),
    };
    let Some(r) = list
        .iter()
        .find(|p| p.get("kind").and_then(Value::as_str) == Some(kind))
    else {
        return silent(None);
    };
    if a.get("connected") != Some(&Value::Bool(true))
        || received.is_some_and(|at| at.is_finite() && now - at > STALE_MS)
        || r.get("running") != Some(&Value::Bool(true))
        || matches!(r.get("models"), None | Some(Value::Null))
    {
        return silent(Some(r));
    }
    let loaded = r
        .get("loaded")
        .and_then(Value::as_array)
        .ok_or("a running provider without its loaded models")?
        .iter()
        .filter_map(|l| {
            Some(Loaded {
                id: l.get("id")?.as_str()?.to_owned(),
                max_context: l.get("max_context").and_then(Value::as_i64),
            })
        })
        .collect();
    Ok(Reading {
        reachable: true,
        health: Health { loaded },
        models: models_of(r)?,
    })
}

/// `SUBGEN_MODEL`'s id: the one model this box's subgen serves.
pub const SUBGEN_MODEL: &str = "whisper";

/// `readSubgen`: this box's subgen, from whether its `/status` answered.
pub fn subgen_reading(answered: bool) -> Reading {
    Reading {
        reachable: answered,
        health: Health {
            loaded: if answered {
                vec![Loaded {
                    id: SUBGEN_MODEL.into(),
                    max_context: None,
                }]
            } else {
                vec![]
            },
        },
        models: vec![Model {
            id: SUBGEN_MODEL.into(),
            mode: "audio_transcription".into(),
            supports_tools: false,
            supports_vision: false,
            downloaded: true,
        }],
    }
}

#[cfg(test)]
mod tests;
