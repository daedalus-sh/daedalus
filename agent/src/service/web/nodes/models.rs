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
pub(in crate::service::web) fn default_alias(id: &str) -> String {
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

// ── providers.provider_notes ─────────────────────────────────────────────────

/// `obj({ installed: nullable(strMax(64)) })`: the key must be there (absent
/// is `undefined`, which `strMax` refuses), a string counted in UTF-16 units.
fn notes_input(value: &Value) -> Result<Option<String>, OpError> {
    match value.as_object().map(|o| o.get("installed")) {
        Some(Some(Value::Null)) => Ok(None),
        Some(Some(Value::String(s))) if s.encode_utf16().count() <= 64 => Ok(Some(s.clone())),
        _ => Err(OpError::Invalid),
    }
}

/// `providers.provider_notes` (`fetchProviderNotesFn`, server/providers.ts):
/// `lemonadeNotes(installed)`, Lemonade's releases past the one that runs.
/// The feed reader reads the list from Lemonade's own repository, a fixed
/// one; the reply is its `VersionGap`, whose field order is Node's.
pub(super) async fn provider_notes(env: &Env, v: Value) -> Reply {
    use daedalus_queries::release::wire::{Request, VendorQuery, VersionGap};
    let installed = notes_input(&v)?;
    let request = Request::Vendor(VendorQuery::Lemonade { installed });
    #[cfg(test)]
    if let Ok(answer) = super::super::machines::FAKE.try_with(|f| (f.vendor)(&request)) {
        let gap: VersionGap = answer
            .and_then(|text| serde_json::from_str(&text).ok())
            .ok_or(OpError::Failed)?;
        return super::super::operations::output(&gap);
    }
    let socket = env.feeds.as_deref().ok_or(OpError::Failed)?;
    let gap: VersionGap = super::super::feeds::ask(socket, &request)
        .await
        .ok_or(OpError::Failed)?;
    super::super::operations::output(&gap)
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

    /// What Node's `lemonadeNotes('2026.51.5')` answered over the releases
    /// recorded 2026-12-17 (the feed reader's `lemonade notes, newest` case,
    /// edge/src/feed/fixtures/vendors.json), as `JSON.stringify` wrote it.
    const NEWEST: &str = r#"{"installed":"2026.51.5","latest":"2026.51.5","behind":[],"releases":[{"version":"2026.51.5","date":"2026-12-16","url":"https://github.com/lemonade-sdk/lemonade/releases/tag/v2026.51.5","sections":[],"truncated":false}],"note":null}"#;

    #[tokio::test]
    async fn the_notes_are_the_readers_gap_in_nodes_order() {
        use super::super::super::machines::{Fake, FAKE};
        use daedalus_queries::release::wire::{Request, VendorQuery};
        use serde_json::json;
        let env = Env {
            site: None,
            export: None,
            dhcp: None,
            can_pair: false,
            feeds: None,
            boards: None,
        };
        let run = |input: Value, answer: Option<String>| {
            let fake = Fake {
                answer: Box::new(|r| panic!("an unexpected call: {r:?}")),
                vendor: Box::new(move |r| match r {
                    Request::Vendor(VendorQuery::Lemonade { installed }) => {
                        assert_eq!(installed.as_deref(), Some("2026.51.5"));
                        answer.clone()
                    }
                    other => panic!("an unexpected question: {other:?}"),
                }),
                store: std::env::temp_dir().join("unused.sqlite"),
            };
            let env = &env;
            async move {
                FAKE.scope(fake, provider_notes(env, input))
                    .await
                    .map(|raw| raw.get().to_owned())
            }
        };
        // The reader's own serialization is not Node's order: the reply is.
        let shuffled =
            serde_json::to_string(&serde_json::from_str::<Value>(NEWEST).unwrap()).unwrap();
        assert_ne!(shuffled, NEWEST);
        let asked = json!({"installed": "2026.51.5", "extra": 1});
        assert_eq!(run(asked.clone(), Some(shuffled)).await.unwrap(), NEWEST);
        // No answer from the reader, or one that is not a gap: Node's 500.
        assert_eq!(run(asked.clone(), None).await, Err(OpError::Failed));
        assert_eq!(
            run(asked, Some(r#"{"installed":null}"#.into())).await,
            Err(OpError::Failed)
        );
        // `obj({installed: nullable(strMax(64))})`; nothing is asked.
        let long = "é".repeat(64);
        for input in [
            json!({}),
            json!(null),
            json!([]),
            json!({"installed": 5}),
            json!({"installed": "x".repeat(65)}),
        ] {
            assert_eq!(run(input, None).await, Err(OpError::Invalid));
        }
        assert_eq!(
            notes_input(&json!({ "installed": long }))
                .unwrap()
                .unwrap()
                .len(),
            128
        );
        assert_eq!(notes_input(&json!({"installed": null})), Ok(None));
    }
}
