//! AI › Providers (app/src/modules/ai/data/providers.ts `loadProviders`):
//! every machine that offers models, as `readFleetProviders(ctx, false)`
//! reads them (host/providers/fleet.ts and read.ts). The box's own subgen
//! when `tv` runs, with its stored policy; each approved node that is not a
//! phone, from the copy of the registry and the controller's list; each
//! node's reading from the controller's own `nodes.providers`, decoded in
//! Node's wire shape (host/controller/wire.ts `providerReport`), so every
//! object keeps Node's key order and drops what Node's decoder drops.
//! Whether a node's agent speaks install and power is `nodes.get`'s hello.
//!
//! What the controller fills over this base, for both owners: each model's
//! `routed`, the chain's gateway and the subgen's `/status`
//! (`ai.providers.routing`), and each Lemonade's update (`ai.providers.feeds`).
//! So subgen reads as an unanswered `/status`, the gateway as an unanswered
//! `/model/info`, and every update as `{latest: null, behind: 0}`, as Node
//! leaves them.
use super::super::machines::call;
use super::super::nodes;
use super::super::operations::OpError;
use super::super::reports::{self, decode, J, S};
use super::{arr, b, field, items, n, o, s, text, Facts, Load, NULL};
use crate::api::wire::{ApiRequest, NodeGet, NodeId};
use std::collections::HashMap;

/// `STALE_MS`.
const STALE_MS: f64 = 5.0 * 60_000.0;
/// `DEFAULT_PORT.lemonade`.
const LEMONADE_PORT: f64 = crate::node::providers::LEMONADE_DEFAULT_PORT as f64;

const NSTR: S = S::Nullable(&S::Str);
const NINT: S = S::Nullable(&S::Int);
const NNUM: S = S::Nullable(&S::Num);
/// `providerReport` (host/controller/wire.ts), field for field.
const REPORT: S = S::Obj(&[
    ("kind", S::OneOf(&["lemonade", "unknown"])),
    ("port", S::Int),
    ("version", NSTR),
    ("running", S::Bool),
    ("healthy", S::Bool),
    (
        "loaded",
        S::Arr(&S::Obj(&[
            ("id", S::Str),
            ("device", NSTR),
            ("max_context", NINT),
            ("pinned", S::Bool),
        ])),
    ),
    (
        "models",
        S::Nullable(&S::Arr(&S::Obj(&[
            ("id", S::Str),
            ("labels", S::Arr(&S::Str)),
            ("downloaded", S::Bool),
            ("size_gb", NNUM),
            ("recipe", NSTR),
        ]))),
    ),
    (
        "downloads",
        S::Arr(&S::Obj(&[
            ("model", S::Str),
            ("percent", NNUM),
            ("status", S::Str),
        ])),
    ),
    (
        "backends",
        S::Arr(&S::Obj(&[
            ("recipe", S::Str),
            ("backend", S::Str),
            ("version", NSTR),
            ("url", NSTR),
        ])),
    ),
    (
        "figures",
        S::Arr(&S::Obj(&[
            ("model", S::Str),
            ("requests", NNUM),
            ("input_tokens", NNUM),
            ("output_tokens", NNUM),
            ("tps", NNUM),
            ("ttft_ms", NNUM),
            ("device", NSTR),
            ("checkpoint", NSTR),
        ])),
    ),
    ("read_at", S::Str),
    ("error", NSTR),
    (
        "actions",
        S::Arr(&S::Obj(&[
            ("request", S::Str),
            ("verb", S::OneOf(&["model", "install", "power"])),
            ("model", S::Str),
            ("ok", S::Bool),
            ("message", S::Str),
            ("at", S::Str),
        ])),
    ),
    (
        "install",
        S::Nullable(&S::Obj(&[
            ("method", S::OneOf(&["msi", "pkg", "deb", "rpm"])),
            ("scope", S::OneOf(&["user", "machine"])),
            ("location", NSTR),
            ("installer_version", NSTR),
            ("user", NSTR),
        ])),
    ),
    ("pid", NINT),
    ("session", NINT),
    ("owner", NSTR),
    ("no_user_session", S::Bool),
    (
        "startup",
        S::Nullable(&S::OneOf(&["enabled", "disabled", "missing"])),
    ),
    ("wanted", S::Nullable(&S::OneOf(&["start", "stop"]))),
    ("manual_off", S::Bool),
    (
        "lifecycle",
        S::Nullable(&S::Obj(&[
            ("request", S::Str),
            ("version", S::Str),
            ("from_version", NSTR),
            (
                "phase",
                S::OneOf(&[
                    "downloading",
                    "stopping",
                    "installing",
                    "verifying",
                    "wiring",
                    "powering",
                    "rolling_back",
                    "done",
                    "failed",
                    "rolled_back",
                ]),
            ),
            ("message", S::Str),
            ("vanished", S::Arr(&S::Str)),
            ("log_tail", S::Arr(&S::Str)),
            ("started_at", S::Str),
            ("at", S::Str),
        ])),
    ),
]);
/// The `nodes.providers` method's decoder.
const PROVIDERS: S = S::Obj(&[
    ("id", S::Str),
    ("connected", S::Bool),
    ("providers", S::Nullable(&S::Arr(&REPORT))),
    ("received_at", NSTR),
]);

fn at<'a>(v: &'a J, k: &str) -> &'a J {
    field(v, k).unwrap_or(&NULL)
}
fn is_true(v: Option<&J>) -> bool {
    matches!(v, Some(J::Bool(true)))
}
/// `a ?? b`: absent or null is `b`.
fn or(v: Option<&J>, b: J) -> J {
    match v {
        None | Some(J::Null) => b,
        Some(v) => v.clone(),
    }
}
/// JavaScript truthiness of a decoded value.
fn truthy(v: &J) -> bool {
    match v {
        J::Null => false,
        J::Bool(x) => *x,
        J::Num(x) => *x != 0.0 && !x.is_nan(),
        J::Str(u) => !u.is_empty(),
        _ => true,
    }
}

/// `FleetProvider`.
struct Provider {
    machine: String,
    name: J,
    os: J,
    kind: &'static str,
    base: String,
    offered: bool,
    ui: J,
}

/// `ProviderReading`, as the page reads it.
struct Reading {
    reachable: bool,
    reported: bool,
    presence: J,
    managed: J,
    /// `health.version`.
    version: J,
    /// `health.loaded`: `(id, {device, maxContext, pinned})`.
    loaded: Vec<(String, J)>,
    models: Vec<J>,
    detail: J,
    error: J,
}

fn no_detail() -> J {
    o(vec![
        ("downloads", arr()),
        ("backends", arr()),
        ("figures", o(vec![])),
    ])
}

/// `modelOf`: a report's model as the page's.
fn model_of(m: &J) -> J {
    let labels: Vec<String> = items(field(m, "labels"))
        .iter()
        .filter_map(|l| text(Some(l)))
        .collect();
    let has = |l: &str| labels.iter().any(|x| x == l);
    let mode = if has("systemone") {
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
    };
    o(vec![
        ("id", at(m, "id").clone()),
        ("labels", at(m, "labels").clone()),
        ("mode", s(mode)),
        ("supportsTools", b(has("tool-calling"))),
        ("supportsVision", b(has("vision"))),
        ("downloaded", at(m, "downloaded").clone()),
        ("sizeGb", at(m, "size_gb").clone()),
        ("recipe", at(m, "recipe").clone()),
    ])
}
/// `SUBGEN_MODEL`.
fn subgen_model() -> J {
    o(vec![
        ("id", s("whisper")),
        ("labels", J::Arr(vec![s("transcription")])),
        ("mode", s("audio_transcription")),
        ("supportsTools", b(false)),
        ("supportsVision", b(false)),
        ("downloaded", b(true)),
        ("sizeGb", NULL),
        ("recipe", s("faster-whisper")),
    ])
}
fn models_of(r: &J) -> Vec<J> {
    items(field(r, "models")).iter().map(model_of).collect()
}
/// `managedOf`.
fn managed_of(r: &J) -> J {
    o(vec![
        ("install", at(r, "install").clone()),
        ("pid", at(r, "pid").clone()),
        ("session", at(r, "session").clone()),
        ("owner", at(r, "owner").clone()),
        ("startup", at(r, "startup").clone()),
        ("wanted", at(r, "wanted").clone()),
        ("lifecycle", at(r, "lifecycle").clone()),
        ("noUserSession", at(r, "no_user_session").clone()),
        ("manualOff", at(r, "manual_off").clone()),
    ])
}

fn silent(error: String, last: Option<&J>, reported: bool) -> Reading {
    Reading {
        reachable: false,
        reported,
        presence: last.map_or(NULL, |r| {
            o(vec![
                ("running", at(r, "running").clone()),
                ("version", at(r, "version").clone()),
            ])
        }),
        managed: last.map_or(NULL, managed_of),
        version: NULL,
        loaded: vec![],
        models: last.map_or_else(Vec::new, models_of),
        detail: no_detail(),
        error: s(&error),
    }
}

/// `nodeReading(kind, base, answer, now)`: `Err` is the message asking the
/// controller failed with.
fn node_reading(kind: &str, answer: &Result<J, String>, now: f64) -> Reading {
    let a = match answer {
        Err(message) => {
            return silent(
                format!("the controller did not answer: {message}"),
                None,
                false,
            )
        }
        Ok(a) => a,
    };
    let list = match field(a, "providers") {
        Some(J::Arr(list)) => list,
        _ => return silent("no report from this machine yet".into(), None, false),
    };
    let received = text(field(a, "received_at"))
        .and_then(|t| reports::date_parse(&t))
        .unwrap_or(f64::NAN);
    let Some(r) = list
        .iter()
        .find(|p| text(field(p, "kind")).as_deref() == Some(kind))
    else {
        return silent("the agent finds none on this machine".into(), None, true);
    };
    if !is_true(field(a, "connected")) {
        return silent(
            "the machine is not connected; this is its last report".into(),
            Some(r),
            true,
        );
    }
    if received.is_finite() && now - received > STALE_MS {
        // Math.round: halves up.
        let min = ((now - received) / 60_000.0 + 0.5).floor();
        return silent(
            format!(
                "its agent has not reported for {} minutes",
                reports::number(min)
            ),
            Some(r),
            true,
        );
    }
    let error_or = |fallback: &str| text(field(r, "error")).unwrap_or_else(|| fallback.into());
    if !is_true(field(r, "running")) {
        return silent(error_or("installed, not running"), Some(r), true);
    }
    if matches!(field(r, "models"), None | Some(J::Null)) {
        return silent(error_or("its catalog could not be read"), Some(r), true);
    }
    // `Object.fromEntries`: the first time a model is named fixes its place,
    // the last one its value.
    let mut figures: Vec<(Vec<u16>, J)> = vec![];
    for f in items(field(r, "figures")) {
        let Some(J::Str(model)) = field(f, "model") else {
            continue;
        };
        let value = o(vec![
            ("requests", at(f, "requests").clone()),
            ("inputTokens", at(f, "input_tokens").clone()),
            ("outputTokens", at(f, "output_tokens").clone()),
            ("tps", at(f, "tps").clone()),
            ("ttftMs", at(f, "ttft_ms").clone()),
            ("device", at(f, "device").clone()),
            ("checkpoint", at(f, "checkpoint").clone()),
        ]);
        match figures.iter_mut().find(|(k, _)| k == model) {
            Some(slot) => slot.1 = value,
            None => figures.push((model.clone(), value)),
        }
    }
    Reading {
        reachable: true,
        reported: true,
        presence: o(vec![
            ("running", b(true)),
            ("version", at(r, "version").clone()),
        ]),
        managed: managed_of(r),
        version: at(r, "version").clone(),
        loaded: items(field(r, "loaded"))
            .iter()
            .filter_map(|l| {
                Some((
                    text(field(l, "id"))?,
                    o(vec![
                        ("device", at(l, "device").clone()),
                        ("maxContext", at(l, "max_context").clone()),
                        ("pinned", at(l, "pinned").clone()),
                    ]),
                ))
            })
            .collect(),
        models: models_of(r),
        detail: o(vec![
            ("downloads", at(r, "downloads").clone()),
            ("backends", at(r, "backends").clone()),
            ("figures", J::Obj(figures)),
        ]),
        error: at(r, "error").clone(),
    }
}

/// `readSubgen(ctx, base, now, false)`: an unanswered `/status`.
fn subgen_reading() -> Reading {
    Reading {
        reachable: false,
        reported: true,
        presence: NULL,
        managed: NULL,
        version: NULL,
        loaded: vec![],
        models: vec![subgen_model()],
        detail: no_detail(),
        error: s("did not answer /status"),
    }
}

/// `ctx.controller.call('nodes.providers', {id})`, decoded as Node decodes it.
async fn providers_of(id: &str) -> Result<J, String> {
    let asked = call(ApiRequest::NodesProviders(NodeId { id: id.to_owned() }))
        .await
        .map_err(|_| "the controller is not reachable".to_owned())?;
    let raw = asked.map_err(|e| e.msg)?;
    let parsed = reports::parse(raw.get()).ok_or_else(|| "not JSON".to_owned())?;
    decode(&PROVIDERS, Some(&parsed), "").map_err(|e| e.to_string())
}

/// `speaksLifecycle(ctx, id)`: null without a hello, or when the controller
/// did not answer.
async fn speaks_lifecycle(id: &str) -> J {
    let asked = call(ApiRequest::NodesGet(NodeGet {
        id: id.to_owned(),
        full: false,
    }))
    .await;
    let Ok(Ok(raw)) = asked else { return NULL };
    let Some(detail) = reports::parse(raw.get()) else {
        return NULL;
    };
    match field(&detail, "hello") {
        Some(hello @ J::Obj(_)) => b(items(field(hello, "capabilities"))
            .iter()
            .any(|c| text(Some(c)).as_deref() == Some("providers.lifecycle"))),
        _ => NULL,
    }
}

/// `boxProviders`: subgen, when `tv` runs, offered by the stored policy.
async fn box_providers(f: &Facts) -> Result<Vec<Provider>, OpError> {
    if !f.on("tv") {
        return Ok(vec![]);
    }
    let (_, policy) = nodes::box_policy(f.export.as_deref()).await?;
    let offered = policy
        .as_ref()
        .and_then(|p| p.get("subgen"))
        .and_then(|p| p.get("offer"))
        == Some(&serde_json::Value::Bool(true));
    let base = nodes::gateway::subgen_base(f.export.as_deref())
        .await
        .map_err(|_| OpError::Failed)?;
    Ok(vec![Provider {
        machine: "box".into(),
        name: s("this box"),
        os: s("linux"),
        kind: "subgen",
        base,
        offered,
        ui: NULL,
    }])
}

/// `nodeProviders(n, domain, baseDomain)`: Lemonade, the one kind a node offers.
fn node_providers(row: &J, domain: &str, base_domain: &str) -> Vec<Provider> {
    let net = text(field(row, "netName")).unwrap_or_default();
    let p = field(row, "policy")
        .and_then(|p| field(p, "providers"))
        .and_then(|p| field(p, "lemonade"));
    let port = match p.and_then(|p| field(p, "port")) {
        None | Some(J::Null) => reports::number(LEMONADE_PORT),
        Some(v) => nodes::js_string(v).unwrap_or_default(),
    };
    let offer = or(p.and_then(|p| field(p, "offer")), b(false));
    let offered = truthy(&offer);
    vec![Provider {
        machine: text(field(row, "id")).unwrap_or_default(),
        name: at(row, "name").clone(),
        os: at(row, "os").clone(),
        kind: "lemonade",
        base: format!("http://{net}.{domain}:{port}"),
        offered,
        ui: if offered {
            s(&format!("https://lemonade-{net}.{base_domain}/"))
        } else {
            NULL
        },
    }]
}

/// `resolveModel(policies, model)` (lib/providers/policy.ts): the alias the
/// gateway publishes, whether it is offered, its mode.
fn resolve_model(policies: Option<&J>, m: &J) -> (J, J, J) {
    let id = text(field(m, "id")).unwrap_or_default();
    let p = policies.and_then(|x| field(x, &id));
    let alias = or(
        p.and_then(|x| field(x, "alias")),
        s(&nodes::default_alias(&id)),
    );
    // `model.downloaded && (p?.offer ?? true)`.
    let downloaded = at(m, "downloaded").clone();
    let offer = if truthy(&downloaded) {
        or(p.and_then(|x| field(x, "offer")), b(true))
    } else {
        downloaded
    };
    let mode = or(p.and_then(|x| field(x, "mode")), at(m, "mode").clone());
    (alias, offer, mode)
}

/// The machine the picker opens on: an offered, reachable provider first,
/// then whatever answers, then the first row.
fn default_of(machines: &[J]) -> J {
    machines
        .iter()
        .find(|m| is_true(field(m, "offered")) && is_true(field(m, "reachable")))
        .or_else(|| machines.iter().find(|m| is_true(field(m, "reachable"))))
        .or_else(|| machines.first())
        .map_or(NULL, |m| at(m, "id").clone())
}

/// `logsFor(machines)`: the first offered Lemonade off the box in id order,
/// the one the log bridge reads.
fn logs_for(machines: &[J]) -> J {
    let mut targets: Vec<String> = machines
        .iter()
        .filter(|m| {
            text(field(m, "machine")).as_deref() != Some("box")
                && text(field(m, "kind")).as_deref() == Some("lemonade")
                && is_true(field(m, "offered"))
        })
        .filter_map(|m| text(field(m, "machine")))
        .collect();
    targets.sort();
    targets.first().map_or(NULL, |t| {
        o(vec![("machine", s(t)), ("stack", s("lemonade"))])
    })
}

pub(super) async fn load(f: &Facts) -> Load {
    let rows = nodes::listed(&f.ctx).await?;
    let domain = nodes::lan_domain(f.export.as_deref()).await;
    let mut providers = box_providers(f).await?;
    let base_domain = f.base_domain();
    for row in rows.iter().filter(|r| {
        text(field(r, "state")).as_deref() == Some("approved") && !is_true(field(r, "light"))
    }) {
        providers.extend(node_providers(row, &domain, &base_domain));
    }
    let now = super::pages::now_ms() as f64;
    let mut answers: HashMap<String, Result<J, String>> = HashMap::new();
    let mut readings = vec![];
    for p in &providers {
        if p.machine == "box" {
            readings.push(subgen_reading());
            continue;
        }
        if !answers.contains_key(&p.machine) {
            answers.insert(p.machine.clone(), providers_of(&p.machine).await);
        }
        readings.push(node_reading(p.kind, &answers[&p.machine], now));
    }
    let mut machines = vec![];
    let mut offerable_total = 0.0;
    let mut reachable = 0.0;
    for (p, r) in providers.iter().zip(readings) {
        let policy = (p.machine != "box")
            .then(|| {
                rows.iter()
                    .find(|n| text(field(n, "id")).as_deref() == Some(p.machine.as_str()))
                    .and_then(|n| field(n, "policy"))
                    .and_then(|x| field(x, "providers"))
                    .and_then(|x| field(x, p.kind))
                    .cloned()
            })
            .flatten();
        let policies = policy.as_ref().and_then(|x| field(x, "models"));
        let figures = field(&r.detail, "figures").cloned().unwrap_or(o(vec![]));
        let mut count = 0.0;
        let models: Vec<J> = r
            .models
            .iter()
            .map(|m| {
                let id = text(field(m, "id")).unwrap_or_default();
                let (alias, offer, mode) = resolve_model(policies, m);
                let offerable = if p.offered { offer } else { b(false) };
                if truthy(&offerable) {
                    count += 1.0;
                }
                let loaded = r
                    .loaded
                    .iter()
                    .find(|(l, _)| *l == id)
                    .map_or(NULL, |(_, v)| v.clone());
                let mut entry = super::with(m.clone(), "mode", mode);
                for (k, v) in [
                    ("alias", alias),
                    ("offerable", offerable),
                    ("routed", NULL),
                    ("loaded", loaded),
                    ("figures", field(&figures, &id).cloned().unwrap_or(NULL)),
                ] {
                    entry = super::with(entry, k, v);
                }
                entry
            })
            .collect();
        offerable_total += count;
        if r.reachable {
            reachable += 1.0;
        }
        let speaks = if p.machine == "box" {
            NULL
        } else {
            speaks_lifecycle(&p.machine).await
        };
        let version = match (&r.version, field(&r.presence, "version")) {
            (J::Null, Some(v)) => v.clone(),
            (v, _) => v.clone(),
        };
        let id = format!("{}:{}", p.machine, p.kind);
        let kind_name = if p.kind == "lemonade" {
            "Lemonade Server"
        } else {
            "subgen (faster-whisper)"
        };
        machines.push(o(vec![
            ("machine", s(&p.machine)),
            ("id", s(&id)),
            ("name", p.name.clone()),
            ("os", p.os.clone()),
            ("kind", s(p.kind)),
            ("kindName", s(kind_name)),
            ("base", s(&p.base)),
            ("ui", p.ui.clone()),
            ("offered", b(p.offered)),
            ("reachable", b(r.reachable)),
            ("reported", b(r.reported)),
            ("version", version),
            ("error", r.error),
            ("manageable", b(p.kind == "lemonade")),
            ("presence", r.presence),
            ("models", J::Arr(models)),
            ("offerableCount", n(count)),
            ("detail", r.detail),
            ("managed", r.managed),
            ("speaksLifecycle", speaks),
            (
                "asked",
                if p.machine == "box" {
                    NULL
                } else {
                    let pol = policy.as_ref();
                    o(vec![
                        (
                            "pin",
                            or(
                                pol.and_then(|x| field(x, "pin"))
                                    .and_then(|x| field(x, "version")),
                                NULL,
                            ),
                        ),
                        ("wanted", or(pol.and_then(|x| field(x, "wanted")), NULL)),
                        ("alwaysOn", or(pol.and_then(|x| field(x, "alwaysOn")), NULL)),
                    ])
                },
            ),
            (
                "update",
                if p.kind == "lemonade" && p.machine != "box" {
                    o(vec![("latest", NULL), ("behind", n(0.0))])
                } else {
                    NULL
                },
            ),
        ]));
    }
    let gateway = super::ai::configured();
    let apps = tokio::task::spawn_blocking(super::super::deploy::reads::registered_apps)
        .await
        .map_err(|_| OpError::Failed)?
        .unwrap_or_default();
    let mut consumers = vec![];
    if f.on("open-webui") {
        consumers.push(o(vec![
            ("name", s("Open WebUI")),
            ("kind", s("ui")),
            (
                "note",
                s("the chat window; lists what the gateway publishes"),
            ),
        ]));
    }
    if f.on("n8n") {
        consumers.push(o(vec![
            ("name", s("n8n")),
            ("kind", s("automation")),
            ("note", s("workflows that call a model")),
        ]));
    }
    for (name, litellm, _) in apps {
        if litellm {
            consumers.push(o(vec![
                ("name", s(&name)),
                ("kind", s("app")),
                ("note", s("holds a gateway key")),
            ]));
        }
    }
    let pick = default_of(&machines);
    let logs = logs_for(&machines);
    let count = machines.len() as f64;
    Ok(o(vec![
        ("machines", J::Arr(machines)),
        (
            "chain",
            o(vec![
                (
                    "providers",
                    o(vec![
                        ("machines", n(count)),
                        ("reachable", n(reachable)),
                        ("offerable", n(offerable_total)),
                    ]),
                ),
                (
                    "gateway",
                    o(vec![
                        ("configured", b(gateway)),
                        ("routes", n(0.0)),
                        ("synced", n(0.0)),
                        ("fromConfig", n(0.0)),
                        (
                            "error",
                            if gateway {
                                s(super::ai::UNANSWERED)
                            } else {
                                NULL
                            },
                        ),
                    ]),
                ),
                ("consumers", J::Arr(consumers)),
            ]),
        ),
        ("defaultMachine", pick),
        ("logs", logs),
    ]))
}

#[cfg(test)]
pub(super) fn tests_node_reading(kind: &str, answer: Result<J, String>, now: f64) -> J {
    let r = node_reading(kind, &answer, now);
    o(vec![
        ("reachable", b(r.reachable)),
        ("reported", b(r.reported)),
        ("presence", r.presence),
        ("managed", r.managed),
        ("version", r.version),
        ("models", J::Arr(r.models)),
        ("detail", r.detail),
        ("error", r.error),
    ])
}
#[cfg(test)]
pub(super) fn tests_decode(v: &J) -> Option<J> {
    decode(&PROVIDERS, Some(v), "").ok()
}
#[cfg(test)]
pub(super) fn tests_model(m: &J) -> J {
    model_of(m)
}
#[cfg(test)]
pub(super) fn tests_resolve(policies: Option<&J>, m: &J) -> J {
    let (alias, offer, mode) = resolve_model(policies, m);
    o(vec![("alias", alias), ("offer", offer), ("mode", mode)])
}
#[cfg(test)]
pub(super) fn tests_pick(machines: &[J]) -> (J, J) {
    (default_of(machines), logs_for(machines))
}
