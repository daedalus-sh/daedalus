//! 6.3.4: the gateway sync's choice of routes, out of `host/gateway-sync.ts`
//! (`planRoutes`) and `lib/providers/{kinds,policy}.ts` (`resolveModel`,
//! `defaultAlias`, `upstreamFor`, `apiBase`, `routeFor`). Pure: given the
//! providers' readings, the operator's model policies and what the gateway
//! holds now, the routes it should hold and the aliases that could not be
//! used. The cases in `litellm/cases.json` are checked against both this and
//! the TypeScript, so the two choose alike while both exist.
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashMap};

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

fn key(node: &str, kind: &str, id: &str) -> String {
    format!("{node}/{kind}/{id}")
}

/// `planRoutes`. `policies` is the operator's for one provider.
pub fn plan(
    readings: &[Read],
    policies: &dyn Fn(&Provider) -> Option<Policies>,
    existing: &[Held],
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
            if !r.offer {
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

#[cfg(test)]
mod tests;
