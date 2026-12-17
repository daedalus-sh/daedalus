//! `nodes.provider_models` (`fetchProviderModelsFn`, server/nodes.ts): what a
//! node's provider serves, as its agent last reported it, with each model as
//! the operator's policy leaves it. The machine is the copy of `nodes`; the
//! report is the controller's own `nodes.providers`; the shaping is
//! `nodeReading` (host/providers/read.ts), `modelOf` and `defaultAlias`
//! (lib/providers/kinds.ts) and `resolveModel` (lib/providers/policy.ts).
//!
//! Node also reads this box's own provider policy while it lists the fleet;
//! no node id names the box, so that read never shapes this answer.
use super::*;

/// `STALE_MS`: a connected machine silent this long has a reader that stopped.
const STALE_MS: f64 = 5.0 * 60_000.0;

/// `nodeProvider`: `{id, kind}`, a node id and a provider kind; nothing else
/// read.
fn models_input(value: &Value) -> Result<(String, String), OpError> {
    let Value::Object(o) = value else {
        return Err(OpError::Invalid);
    };
    let id = match o.get("id") {
        Some(Value::String(s)) if node_id(s) => s.clone(),
        _ => return Err(OpError::Invalid),
    };
    match o.get("kind") {
        Some(Value::String(k)) if k == "lemonade" || k == "subgen" => Ok((id, k.clone())),
        _ => Err(OpError::Invalid),
    }
}

/// `modeOf(labels)`: a label set as a LiteLLM mode.
fn mode_of(labels: &[String]) -> &'static str {
    let has = |l: &str| labels.iter().any(|x| x == l);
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

/// `defaultAlias(id)`: the id lowercased, without its packaging words.
pub(super) fn default_alias(id: &str) -> String {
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

/// One catalog entry as `modelOf` makes it, before the policy.
struct Model {
    id: String,
    labels: J,
    mode: &'static str,
    tools: bool,
    vision: bool,
    downloaded: bool,
    size_gb: J,
    recipe: J,
}

/// `modelsOf(r)`: a report's catalog; none while it is unknown.
fn models_of(r: &J) -> Result<Vec<Model>, OpError> {
    let Some(J::Arr(list)) = prop(Some(r), "models") else {
        return Ok(vec![]);
    };
    list.iter()
        .map(|m| {
            let labels = prop(Some(m), "labels").cloned().ok_or(OpError::Failed)?;
            let words: Vec<String> = match &labels {
                J::Arr(l) => l.iter().filter_map(|x| text(Some(x))).collect(),
                _ => return Err(OpError::Failed),
            };
            Ok(Model {
                id: text(prop(Some(m), "id")).ok_or(OpError::Failed)?,
                mode: mode_of(&words),
                tools: words.iter().any(|w| w == "tool-calling"),
                vision: words.iter().any(|w| w == "vision"),
                labels,
                downloaded: prop(Some(m), "downloaded") == Some(&J::Bool(true)),
                size_gb: prop(Some(m), "size_gb").cloned().unwrap_or(J::Null),
                recipe: prop(Some(m), "recipe").cloned().unwrap_or(J::Null),
            })
        })
        .collect()
}

/// What `nodeReading` leaves of a provider for this answer: whether it
/// answered, why not, its version, its catalog and what is loaded.
struct Reading {
    reachable: bool,
    error: J,
    version: J,
    models: Vec<Model>,
    loaded: Vec<String>,
}

/// `nodeReading(kind, base, answer, now)`, from the controller's
/// `nodes.providers` answer (`Err`: the message asking it failed with).
fn reading(kind: &str, answer: Result<&J, &str>, now: f64) -> Result<Reading, OpError> {
    let silent = |error: String, last: Option<&J>| -> Result<Reading, OpError> {
        Ok(Reading {
            reachable: false,
            error: jstr(&error),
            version: J::Null,
            models: match last {
                Some(r) => models_of(r)?,
                None => vec![],
            },
            loaded: vec![],
        })
    };
    let a = match answer {
        Err(message) => return silent(format!("the controller did not answer: {message}"), None),
        Ok(a) => a,
    };
    let list = match prop(Some(a), "providers") {
        Some(J::Null) => return silent("no report from this machine yet".into(), None),
        Some(J::Arr(list)) => list,
        _ => return Err(OpError::Failed),
    };
    let at = match prop(Some(a), "received_at") {
        Some(J::Str(s)) => String::from_utf16(s)
            .ok()
            .and_then(|s| date_parse(&s))
            .unwrap_or(f64::NAN),
        _ => f64::NAN,
    };
    let Some(r) = list
        .iter()
        .find(|p| text(prop(Some(p), "kind")).as_deref() == Some(kind))
    else {
        return silent("the agent finds none on this machine".into(), None);
    };
    if prop(Some(a), "connected") != Some(&J::Bool(true)) {
        return silent(
            "the machine is not connected; this is its last report".into(),
            Some(r),
        );
    }
    if at.is_finite() && now - at > STALE_MS {
        // Math.round: halves up.
        let min = ((now - at) / 60_000.0 + 0.5).floor();
        return silent(
            format!("its agent has not reported for {} minutes", number(min)),
            Some(r),
        );
    }
    let error = prop(Some(r), "error").cloned().unwrap_or(J::Null);
    let error_or = |fallback: &str| match &error {
        J::Null => fallback.to_owned(),
        e => js_string(e).unwrap_or_default(),
    };
    if prop(Some(r), "running") != Some(&J::Bool(true)) {
        return silent(error_or("installed, not running"), Some(r));
    }
    if matches!(prop(Some(r), "models"), None | Some(J::Null)) {
        return silent(error_or("its catalog could not be read"), Some(r));
    }
    let loaded = match prop(Some(r), "loaded") {
        Some(J::Arr(l)) => l.iter().filter_map(|x| text(prop(Some(x), "id"))).collect(),
        _ => return Err(OpError::Failed),
    };
    Ok(Reading {
        reachable: true,
        error,
        version: prop(Some(r), "version").cloned().unwrap_or(J::Null),
        models: models_of(r)?,
        loaded,
    })
}

/// The answer: `{reachable, error, version, models}`, each model with
/// `resolveModel(policies, m)` laid over it (`mode` keeps its place) and
/// the alias nobody chose.
fn answer(read: Reading, policies: Option<&J>) -> J {
    let models = read
        .models
        .into_iter()
        .map(|m| {
            let p = prop(policies, &m.id);
            let alias = or(prop(p, "alias"), &jstr(&default_alias(&m.id))).clone();
            let offer = if m.downloaded {
                or(prop(p, "offer"), &J::Bool(true)).clone()
            } else {
                J::Bool(false)
            };
            let mode = or(prop(p, "mode"), &jstr(m.mode)).clone();
            obj(vec![
                ("id", jstr(&m.id)),
                ("labels", m.labels),
                ("mode", mode),
                ("supportsTools", J::Bool(m.tools)),
                ("supportsVision", J::Bool(m.vision)),
                ("downloaded", J::Bool(m.downloaded)),
                ("sizeGb", m.size_gb),
                ("recipe", m.recipe),
                ("loaded", J::Bool(read.loaded.contains(&m.id))),
                ("alias", alias),
                ("offer", offer),
                ("defaultAlias", jstr(&default_alias(&m.id))),
            ])
        })
        .collect();
    obj(vec![
        ("reachable", J::Bool(read.reachable)),
        ("error", read.error),
        ("version", read.version),
        ("models", J::Arr(models)),
    ])
}

pub(in crate::service::web) async fn provider_models(_env: &Env, value: Value) -> Reply {
    let (id, kind) = models_input(&value)?;
    let rows = rows().await?;
    // `fleetProviders`: a node's providers are those of an approved machine
    // that is not a phone, one per kind a node offers (lemonade alone).
    let row = rows.iter().find(|n| n.id == id);
    let provider =
        kind == "lemonade" && row.is_some_and(|n| n.state == "approved" && !light(&n.os));
    let Some(row) = row.filter(|_| provider) else {
        return reply(&obj(vec![
            ("reachable", J::Bool(false)),
            ("error", jstr("no provider on this machine")),
            ("version", J::Null),
            ("models", J::Arr(vec![])),
        ]));
    };
    let asked = call(ApiRequest::NodesProviders(NodeId { id: id.clone() })).await?;
    let parsed = match &asked {
        Ok(raw) => Some(json(raw)?),
        Err(_) => None,
    };
    let answer_of = match (&asked, &parsed) {
        (Err(e), _) => Err(e.msg.as_str()),
        (Ok(_), Some(a)) => Ok(a),
        (Ok(_), None) => return Err(OpError::Failed),
    };
    let read = reading(&kind, answer_of, now_ms())?;
    let policies = prop(prop(prop(Some(&row.policy), "providers"), &kind), "models");
    reply(&answer(read, policies))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aliases_drop_the_packaging_words() {
        for (id, want) in [
            ("Qwen3-8B-GGUF", "qwen3-8b"),
            ("Gemma-4-12b-it-GGUF", "gemma-4-12b"),
            ("Llama-3.1-8B-Instruct-MTP", "llama-3.1-8b"),
            ("-it-", ""),
            ("model-itx", "model-itx"),
            ("model-IT", "model"),
            ("Whisper Large_v3", "whisper-large-v3"),
            ("ünï-GGUF", "n"),
        ] {
            assert_eq!(default_alias(id), want, "{id}");
        }
    }

    #[test]
    fn a_silent_reader_is_named_by_its_minutes() {
        let a = parse(
            r#"{"connected":true,"received_at":"2026-12-17T10:00:00Z","providers":[{"kind":"lemonade","running":true,"models":[],"loaded":[]}]}"#,
        )
        .unwrap();
        let at = date_parse("2026-12-17T10:00:00Z").unwrap();
        let error = |now: f64| match reading("lemonade", Ok(&a), now).unwrap().error {
            J::Str(s) => String::from_utf16(&s).unwrap(),
            other => panic!("{}", stringify(Some(&other))),
        };
        assert_eq!(
            error(at + 7.5 * 60_000.0),
            "its agent has not reported for 8 minutes"
        );
        assert_eq!(
            error(at + 7.49 * 60_000.0),
            "its agent has not reported for 7 minutes"
        );
        assert!(
            reading("lemonade", Ok(&a), at + STALE_MS)
                .unwrap()
                .reachable
        );
    }
}
