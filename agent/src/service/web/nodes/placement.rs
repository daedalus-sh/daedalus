//! Settings › Features (wave 6.6.6): what each machine may offer and what
//! it offers now, and which machine serves each model alias.
//!
//! - `placement.get`: the per-machine features (model hosting, Claude Code,
//!   GitHub runners, Santree, the game readers) with the fleet's default,
//!   each approved machine's override and what it refuses locally; the box's
//!   own two (the deploy platform, project workspaces) as their modules
//!   stand; and every model alias: the machine the plan chooses for it, the
//!   one the gateway routes to now, each offer with its last report and its
//!   local refusal, and the gateway's module, for the page to show a
//!   pending Apply.
//! - `placement.assign` and `placement.withdraw`: the only way an alias
//!   moves (decision D20, model.md "Manual placement"). Discovery never
//!   reassigns: a second offer of the same name is shown, not served; a
//!   machine that comes back after a move stays unassigned, because the
//!   move switched its offer off in its policy, which a late report cannot
//!   change. An assignment names the revision it was chosen from, and is
//!   refused if the alias changed since. It checks the chosen machine first:
//!   its model reported, its model hosting on, its local policy not refusing
//!   providers. Enabling a feature never moves an alias, and assigning one
//!   never enables a feature.
//!
//! The writes are the machine decisions that exist (`machine.policy`, and
//! `nodes.save_box_providers` for this box's subgen), one run per machine,
//! each keyed by the request's id and its part. A part that fails puts the
//! earlier ones back and says whether that worked. The gateway sync is
//! asked to run straight after; it reports what it did on its own.
use super::super::feeds::snapshot;
use super::super::machine_writes::{write_box_subgen, write_model_policy, Grant, GRANT};
use super::super::machines::{api, call};
use super::super::operations::{ignored, input, output, Context, OpError, Reply};
use super::box_providers::value_of;
use super::gateway::{inputs, Http, Inputs};
use super::{light, rows};
use crate::api::wire::ApiRequest;
use crate::controller::api::Api;
use crate::controller::decisions::exec::gateway as slot;
use daedalus_controller_core::litellm::{offers, Gateway, Policies, Row, Summary};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::{future::Future, pin::Pin};

/// The gateway's module: an alias is served only once it runs.
const GATEWAY_MODULE: &str = "litellm";
/// The modules export (`ctx.modules`), id → running.
const MODULES: &str = "modules.json";

/// One feature on the Features tab (model.md, "Features").
struct Feature {
    id: &'static str,
    label: &'static str,
    /// Per machine: the policy key, and the fleet's default
    /// (lib/agent/policy.ts `POLICY_DEFAULTS`; Lemonade's offer is off
    /// unless asked). Model hosting's key is its provider's `offer`.
    key: Option<&'static str>,
    default: bool,
    /// The machine's allow entries the feature needs (core/allow.rs).
    entries: &'static [&'static str],
    /// The box's own: the module it is.
    module: Option<&'static str>,
}

const FEATURES: &[Feature] = &[
    Feature {
        id: "model-hosting",
        label: "Model hosting (Lemonade)",
        key: Some("providers.lemonade.offer"),
        default: false,
        entries: &["providers"],
        module: None,
    },
    Feature {
        id: "claude-code",
        label: "Claude Code",
        key: Some("claudeRemoteControl"),
        default: true,
        entries: &["claude_sessions", "remote_control"],
        module: None,
    },
    Feature {
        id: "runners",
        label: "GitHub runners",
        key: Some("runners"),
        default: false,
        entries: &["runners"],
        module: None,
    },
    Feature {
        id: "santree",
        label: "Santree sessions",
        key: Some("santree"),
        default: false,
        entries: &["santree"],
        module: None,
    },
    Feature {
        id: "game-readers",
        label: "Game readers",
        key: Some("gameReaders"),
        default: true,
        entries: &["league", "aoe"],
        module: None,
    },
    Feature {
        id: "deploy-platform",
        label: "Deploy platform",
        key: None,
        default: false,
        entries: &[],
        module: Some("apps"),
    },
    Feature {
        id: "workspaces",
        label: "Project workspaces",
        key: None,
        default: false,
        entries: &[],
        module: Some("daedalus"),
    },
];

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct FeatureOut {
    id: &'static str,
    label: &'static str,
    scope: &'static str,
    key: Option<&'static str>,
    default: Option<bool>,
    module: Option<&'static str>,
    /// A box feature: whether its module runs.
    enabled: Option<bool>,
    entries: &'static [&'static str],
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct MachineFeature {
    /// What this machine's policy says; null is the fleet's default.
    #[serde(rename = "override")]
    overridden: Option<bool>,
    effective: bool,
    /// The machine's own config refuses what the feature needs.
    refused: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct MachineOut {
    id: String,
    name: String,
    os: String,
    connected: bool,
    last_seen: Option<String>,
    /// Its `allow` view as it last pushed it; null before a status.
    allow: Option<Value>,
    features: BTreeMap<&'static str, MachineFeature>,
    /// Its policy's `providers`, for a page that patches one of them.
    providers: Value,
}

#[derive(Serialize, Clone, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
struct Target {
    machine: String,
    kind: String,
    model: String,
}

#[derive(Serialize, Clone, PartialEq, Debug)]
#[serde(rename_all = "camelCase")]
struct Active {
    /// The offer the route was written for; null for a route of the
    /// gateway's own configuration.
    target: Option<Target>,
    upstream: String,
}

#[derive(Serialize, Clone, PartialEq, Debug)]
#[serde(rename_all = "camelCase")]
struct OfferOut {
    machine: String,
    kind: String,
    model: String,
    /// The provider is offered at all (model hosting on that machine).
    offered: bool,
    /// The plan would offer this model under the alias.
    offer: bool,
    downloaded: bool,
    reachable: bool,
    /// When the machine last reported its providers; null for this box.
    reported_at: Option<String>,
    /// The machine's local policy refuses providers.
    refused: bool,
}

#[derive(Serialize, Clone, PartialEq, Debug)]
#[serde(rename_all = "camelCase")]
struct AliasOut {
    alias: String,
    /// What an assignment must name: the alias as this read saw it.
    revision: String,
    /// The offer the plan serves it from, if one.
    chosen: Option<Target>,
    /// What the gateway routes it to now, if anything.
    active: Option<Active>,
    /// Why the plan serves it from nothing (two offers, a reserved name).
    conflict: Option<String>,
    offers: Vec<OfferOut>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct GatewayOut {
    module: &'static str,
    enabled: bool,
    configured: bool,
    /// Why the gateway's routes could not be read.
    error: Option<String>,
    last_sync: Option<Summary>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Out {
    features: Vec<FeatureOut>,
    machines: Vec<MachineOut>,
    gateway: GatewayOut,
    aliases: Vec<AliasOut>,
}

/// Everything one read sees, for the view and for a write's checks.
struct Seen {
    read: Inputs,
    held: Vec<Row>,
    gateway_error: Option<String>,
    configured: bool,
    /// Machine id → its node summary (`nodes.list`).
    nodes: HashMap<String, Value>,
    modules: Map<String, Value>,
}

async fn modules(export: Option<&Path>) -> Map<String, Value> {
    let Some(dir) = export else {
        return Map::new();
    };
    snapshot(&dir.join(MODULES), None, |data| {
        let o = data?.as_object()?;
        o.values().all(Value::is_boolean).then(|| o.clone())
    })
    .await
    .unwrap_or_default()
}

async fn nodes_list() -> HashMap<String, Value> {
    let Ok(Ok(raw)) = call(ApiRequest::NodesList).await else {
        return HashMap::new();
    };
    let Ok(v) = serde_json::from_str::<Value>(raw.get()) else {
        return HashMap::new();
    };
    v.get("nodes")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|n| Some((n.get("id")?.as_str()?.to_owned(), n.clone())))
        .collect()
}

async fn seen(ctx: &Context) -> Result<Seen, OpError> {
    let export: Option<PathBuf> = ctx.export.clone();
    let now = chrono::Utc::now().timestamp_millis() as f64;
    let read = inputs(export.as_deref(), now).await.map_err(|error| {
        tracing::warn!(error, "placement: the providers could not be read");
        OpError::Failed
    })?;
    let (configured, held, gateway_error) = match Http::from_env() {
        None => (false, vec![], None),
        Some(mut gw) => match tokio::task::spawn_blocking(move || gw.info()).await {
            Ok(Ok(rows)) => (true, rows, None),
            Ok(Err(e)) => (true, vec![], Some(e)),
            Err(_) => (true, vec![], Some("the gateway could not be asked".into())),
        },
    };
    Ok(Seen {
        read,
        held,
        gateway_error,
        configured,
        nodes: nodes_list().await,
        modules: modules(export.as_deref()).await,
    })
}

/// The machine's status `allow` view refuses one of `entries`: config.toml
/// names a list without it, or the machine said it refused it.
fn refuses(allow: Option<&Value>, entries: &[&str]) -> bool {
    let Some(allow) = allow else { return false };
    let names = |k: &str| -> Option<BTreeSet<String>> {
        Some(
            allow
                .get(k)?
                .as_array()?
                .iter()
                .filter_map(|e| e.as_str().map(str::to_owned))
                .collect(),
        )
    };
    let listed = names("entries");
    let refused = names("policy_refused").unwrap_or_default();
    entries
        .iter()
        .any(|e| listed.as_ref().is_some_and(|l| !l.contains(*e)) || refused.contains(*e))
}

fn allow_of(summary: Option<&Value>) -> Option<&Value> {
    summary?.get("status")?.get("allow")
}

fn policy_bool(policy: &Value, key: &str) -> Option<bool> {
    if key == "providers.lemonade.offer" {
        return policy.pointer("/providers/lemonade/offer")?.as_bool();
    }
    policy.get(key)?.as_bool()
}

fn machines(seen: &Seen, nodes: &[super::NodeRec]) -> Vec<MachineOut> {
    nodes
        .iter()
        .filter(|n| n.state == "approved" && !light(&n.os))
        .map(|n| {
            let policy = value_of(&n.policy);
            let summary = seen.nodes.get(&n.id);
            let allow = allow_of(summary);
            let features = FEATURES
                .iter()
                .filter_map(|f| {
                    let key = f.key?;
                    let overridden = policy_bool(&policy, key);
                    Some((
                        f.id,
                        MachineFeature {
                            overridden,
                            effective: overridden.unwrap_or(f.default),
                            refused: refuses(allow, f.entries),
                        },
                    ))
                })
                .collect();
            let name = policy
                .get("displayName")
                .and_then(Value::as_str)
                .unwrap_or(&n.hostname)
                .to_owned();
            MachineOut {
                id: n.id.clone(),
                name,
                os: n.os.clone(),
                connected: summary.and_then(|s| s.get("connected")) == Some(&Value::Bool(true)),
                last_seen: summary
                    .and_then(|s| s.get("last_seen"))
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                allow: allow.cloned(),
                features,
                providers: policy
                    .get("providers")
                    .cloned()
                    .unwrap_or_else(|| json!({})),
            }
        })
        .collect()
}

fn features(seen: &Seen) -> Vec<FeatureOut> {
    FEATURES
        .iter()
        .map(|f| FeatureOut {
            id: f.id,
            label: f.label,
            scope: if f.module.is_some() { "box" } else { "machine" },
            key: f.key,
            default: f.key.map(|_| f.default),
            module: f.module,
            enabled: f
                .module
                .map(|m| seen.modules.get(m) == Some(&Value::Bool(true))),
            entries: f.entries,
        })
        .collect()
}

fn policies_of<'a>(seen: &'a Seen, machine: &str, kind: &str) -> Option<&'a Policies> {
    seen.read.policies.get(&format!("{machine}/{kind}"))
}

fn all_offers(seen: &Seen) -> Vec<(String, OfferOut)> {
    let mut out = vec![];
    for r in &seen.read.reads {
        let p = &r.provider;
        let refused =
            p.machine != "box" && refuses(allow_of(seen.nodes.get(&p.machine)), &["providers"]);
        for o in offers(&r.reading, policies_of(seen, &p.machine, &p.kind)) {
            out.push((
                o.alias,
                OfferOut {
                    machine: p.machine.clone(),
                    kind: p.kind.clone(),
                    model: o.model,
                    offered: p.offered,
                    offer: o.offer,
                    downloaded: o.downloaded,
                    reachable: r.reading.reachable,
                    reported_at: seen.read.received.get(&p.machine).cloned(),
                    refused,
                },
            ));
        }
    }
    out
}

/// The hash an assignment must name: what was chosen, what is active and
/// every offer, as this read saw them.
fn revision(
    alias: &str,
    chosen: &Option<Target>,
    active: &Option<Active>,
    offers: &[OfferOut],
) -> String {
    let bytes = serde_json::to_vec(&json!({
        "alias": alias, "chosen": chosen, "active": active, "offers": offers,
    }))
    .unwrap_or_default();
    let digest = Sha256::digest(bytes);
    digest[..8].iter().map(|b| format!("{b:02x}")).collect()
}

fn aliases(seen: &Seen) -> Vec<AliasOut> {
    let policies = |p: &daedalus_controller_core::litellm::Provider| {
        policies_of(seen, &p.machine, &p.kind).cloned()
    };
    let held: Vec<_> = seen.held.iter().map(Row::held).collect();
    let plan = daedalus_controller_core::litellm::plan(&seen.read.reads, &policies, &held);
    let offers = all_offers(seen);
    let mut names: BTreeSet<String> = offers.iter().map(|(a, _)| a.clone()).collect();
    names.extend(
        seen.held
            .iter()
            .filter(|r| r.tag.is_some())
            .map(|r| r.model_name.clone()),
    );
    names
        .into_iter()
        .map(|alias| {
            let chosen = plan
                .desired
                .iter()
                .find(|d| d.route["model_name"] == alias.as_str())
                .map(|d| Target {
                    machine: d.machine.clone(),
                    kind: d.kind.clone(),
                    model: d.route["model_info"]["daedalus"]["id"]
                        .as_str()
                        .unwrap_or_default()
                        .to_owned(),
                });
            let active = seen
                .held
                .iter()
                .find(|r| r.model_name == alias)
                .map(|r| Active {
                    target: r.tag.as_ref().map(|t| Target {
                        machine: t.node.clone(),
                        kind: t.kind.clone(),
                        model: t.id.clone(),
                    }),
                    upstream: r.upstream.clone(),
                });
            let conflict = plan
                .skipped
                .iter()
                .find(|s| s.alias == alias)
                .map(|s| s.why.clone());
            let mine: Vec<OfferOut> = offers
                .iter()
                .filter(|(a, _)| *a == alias)
                .map(|(_, o)| o.clone())
                .collect();
            AliasOut {
                revision: revision(&alias, &chosen, &active, &mine),
                alias,
                chosen,
                active,
                conflict,
                offers: mine,
            }
        })
        .collect()
}

/// One alias as this read sees it, also one no offer names yet.
fn alias_view(seen: &Seen, alias: &str) -> AliasOut {
    aliases(seen)
        .into_iter()
        .find(|a| a.alias == alias)
        .unwrap_or_else(|| AliasOut {
            alias: alias.to_owned(),
            revision: revision(alias, &None, &None, &[]),
            chosen: None,
            active: None,
            conflict: None,
            offers: vec![],
        })
}

pub(in super::super) fn get_entry(
    ctx: &Context,
    value: Value,
) -> Pin<Box<dyn Future<Output = Reply> + Send + '_>> {
    Box::pin(async move {
        ignored(value);
        let seen = seen(ctx).await?;
        let nodes = rows().await?;
        output(&Out {
            features: features(&seen),
            machines: machines(&seen, &nodes),
            gateway: GatewayOut {
                module: GATEWAY_MODULE,
                enabled: seen.modules.get(GATEWAY_MODULE) == Some(&Value::Bool(true)),
                configured: seen.configured,
                error: seen.gateway_error.clone(),
                last_sync: slot::last(),
            },
            aliases: aliases(&seen),
        })
    })
}

// ── the writes ──────────────────────────────────────────────────────────────

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AssignIn {
    alias: String,
    machine: String,
    kind: String,
    model: String,
    revision: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WithdrawIn {
    alias: String,
    revision: String,
}

fn refuse(reason: &str) -> Reply {
    output(&json!({"ok": false, "reason": reason}))
}

/// The alias as the gateway's checks read it (`modelPolicies`): trimmed,
/// lowercased, one label of letters, digits, `.`, `_` and `-`.
fn checked_alias(alias: &str) -> Option<String> {
    let checked =
        crate::controller::decisions::model_policies(&json!({"m": {"alias": alias}})).ok()?;
    checked.get("m")?.get("alias")?.as_str().map(str::to_owned)
}

/// A model's policy entry as stored, with `patch` laid over it.
fn entry_with(seen: &Seen, t: &Target, patch: &[(&str, Value)]) -> Value {
    let mut e = Map::new();
    if let Some(p) = policies_of(seen, &t.machine, &t.kind).and_then(|p| p.get(&t.model)) {
        if let Some(a) = &p.alias {
            e.insert("alias".into(), json!(a));
        }
        if let Some(o) = p.offer {
            e.insert("offer".into(), json!(o));
        }
        if let Some(m) = &p.mode {
            e.insert("mode".into(), json!(m));
        }
    }
    for (k, v) in patch {
        e.insert((*k).to_owned(), v.clone());
    }
    Value::Object(e)
}

/// One write done, and how to put it back.
enum Undo {
    Model { t: Target, before: Option<Value> },
    Box { offer: bool, alias: String },
}

/// This box's subgen as stored: offered, and its alias.
fn box_state(seen: &Seen) -> (bool, String) {
    let offered = seen
        .read
        .reads
        .iter()
        .any(|r| r.provider.machine == "box" && r.provider.offered);
    let alias = policies_of(seen, "box", "subgen")
        .and_then(|p| p.get("whisper"))
        .and_then(|p| p.alias.clone())
        .unwrap_or_default();
    (offered, alias)
}

/// Run the writes in order; on a failure put back what was done, newest
/// first. Ok(()) when all ran; Err(restored) otherwise.
fn run_all(
    seen: &Seen,
    writes: Vec<(Target, Value)>,
    grant: &Grant,
    api: &Arc<Api>,
) -> Result<(), bool> {
    let mut done: Vec<Undo> = vec![];
    let mut failed = false;
    let mut part = 0;
    for (t, entry) in writes {
        part += 1;
        if t.machine == "box" {
            let offer = entry.get("offer") == Some(&Value::Bool(true));
            let alias = entry
                .get("alias")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let (was_offered, was_alias) = box_state(seen);
            match write_box_subgen(grant, api.clone(), &format!("w{part}"), offer, &alias) {
                Ok(Ok(())) => done.push(Undo::Box {
                    offer: was_offered,
                    alias: was_alias,
                }),
                other => {
                    note(other.err());
                    failed = true;
                    break;
                }
            }
        } else {
            match write_model_policy(
                grant,
                api.clone(),
                &format!("w{part}"),
                &t.machine,
                &t.kind,
                &t.model,
                Some(entry),
            ) {
                Ok(Ok(before)) => done.push(Undo::Model { t, before }),
                other => {
                    note(other.err());
                    failed = true;
                    break;
                }
            }
        }
    }
    if !failed {
        return Ok(());
    }
    let mut restored = true;
    for (i, undo) in done.into_iter().rev().enumerate() {
        let part = format!("r{}", i + 1);
        let ok = match undo {
            Undo::Model { t, before } => matches!(
                write_model_policy(
                    grant,
                    api.clone(),
                    &part,
                    &t.machine,
                    &t.kind,
                    &t.model,
                    before
                ),
                Ok(Ok(_))
            ),
            Undo::Box { offer, alias } => matches!(
                write_box_subgen(grant, api.clone(), &part, offer, &alias),
                Ok(Ok(()))
            ),
        };
        restored &= ok;
    }
    Err(restored)
}

/// A write that could not run (a refusal is the plan's, and says nothing).
fn note(error: Option<anyhow::Error>) {
    if let Some(error) = error {
        tracing::warn!(error = %format!("{error:#}"), "placement write not run");
    }
}

/// Who asked (Node's grant, task-local: read before leaving the task) and
/// the controller's API the writes go through.
fn authority() -> Result<(Grant, Arc<Api>), OpError> {
    let grant = GRANT.try_with(Clone::clone).map_err(|_| OpError::Failed)?;
    Ok((grant, api().ok_or(OpError::Failed)?))
}

fn outcome(result: Result<(), bool>) -> Reply {
    match result {
        Ok(()) => {
            slot::request();
            output(&json!({"ok": true}))
        }
        Err(true) => refuse("The change could not be made; nothing was changed."),
        Err(false) => output(&json!({
            "ok": false,
            "incomplete": true,
            "reason": "The change stopped part-way and could not be put back. Check each offer of this alias.",
        })),
    }
}

/// The offers serving `alias` now or that would, other than `keep`: what
/// an assignment or a withdrawal switches off.
fn holders(view: &AliasOut, keep: Option<&Target>) -> Vec<Target> {
    view.offers
        .iter()
        .filter(|o| o.offer && o.offered)
        .map(|o| Target {
            machine: o.machine.clone(),
            kind: o.kind.clone(),
            model: o.model.clone(),
        })
        .filter(|t| Some(t) != keep)
        .collect()
}

fn withdrawal(seen: &Seen, t: &Target) -> (Target, Value) {
    (t.clone(), entry_with(seen, t, &[("offer", json!(false))]))
}

fn assign_plan(
    seen: &Seen,
    a: &AssignIn,
    alias: &str,
) -> Result<Vec<(Target, Value)>, &'static str> {
    let view = alias_view(seen, alias);
    if view.revision != a.revision {
        return Err("This alias changed since the page read it. Reload and choose again.");
    }
    let target = Target {
        machine: a.machine.clone(),
        kind: a.kind.clone(),
        model: a.model.clone(),
    };
    let read = seen
        .read
        .reads
        .iter()
        .find(|r| r.provider.machine == a.machine && r.provider.kind == a.kind)
        .ok_or("That machine offers no such provider.")?;
    if !read
        .reading
        .models
        .iter()
        .any(|m| m.id == a.model && m.downloaded)
    {
        return Err("That machine has not reported this model as downloaded.");
    }
    if !read.provider.offered {
        return Err(if a.machine == "box" {
            "This box's subgen is not offered. Offer it on the Machines tab first; assigning never turns an offer on."
        } else {
            "Model hosting is off on that machine. Turn it on first; assigning never turns a feature on."
        });
    }
    if a.machine != "box" && refuses(allow_of(seen.nodes.get(&a.machine)), &["providers"]) {
        return Err("That machine's own settings refuse to host models.");
    }
    if a.machine == "box" && a.model != "whisper" {
        return Err("This box's subgen serves one model.");
    }
    let mut writes: Vec<(Target, Value)> = holders(&view, Some(&target))
        .iter()
        .map(|t| withdrawal(seen, t))
        .collect();
    writes.push((
        target.clone(),
        entry_with(
            seen,
            &target,
            &[("alias", json!(alias)), ("offer", json!(true))],
        ),
    ));
    Ok(writes)
}

pub(in super::super) fn assign_entry(
    ctx: &Context,
    value: Value,
) -> Pin<Box<dyn Future<Output = Reply> + Send + '_>> {
    Box::pin(async move {
        let a: AssignIn = input(value)?;
        let Some(alias) = checked_alias(&a.alias) else {
            return refuse("That is not an alias the gateway accepts.");
        };
        let seen = seen(ctx).await?;
        let view = alias_view(&seen, &alias);
        let target = Target {
            machine: a.machine.clone(),
            kind: a.kind.clone(),
            model: a.model.clone(),
        };
        if view.revision == a.revision
            && view.chosen.as_ref() == Some(&target)
            && holders(&view, Some(&target)).is_empty()
        {
            return output(&json!({"ok": true, "already": true}));
        }
        let writes = match assign_plan(&seen, &a, &alias) {
            Ok(w) => w,
            Err(reason) => return refuse(reason),
        };
        let (grant, api) = authority()?;
        let result = tokio::task::spawn_blocking(move || run_all(&seen, writes, &grant, &api))
            .await
            .map_err(|_| OpError::Failed)?;
        outcome(result)
    })
}

pub(in super::super) fn withdraw_entry(
    ctx: &Context,
    value: Value,
) -> Pin<Box<dyn Future<Output = Reply> + Send + '_>> {
    Box::pin(async move {
        let w: WithdrawIn = input(value)?;
        let Some(alias) = checked_alias(&w.alias) else {
            return refuse("That is not an alias the gateway accepts.");
        };
        let seen = seen(ctx).await?;
        let view = alias_view(&seen, &alias);
        if view.revision != w.revision {
            return refuse("This alias changed since the page read it. Reload and choose again.");
        }
        let writes: Vec<_> = holders(&view, None)
            .iter()
            .map(|t| withdrawal(&seen, t))
            .collect();
        if writes.is_empty() {
            return output(&json!({"ok": true, "already": true}));
        }
        let (grant, api) = authority()?;
        let result = tokio::task::spawn_blocking(move || run_all(&seen, writes, &grant, &api))
            .await
            .map_err(|_| OpError::Failed)?;
        outcome(result)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use daedalus_controller_core::litellm::{Model, Policy, Provider, Read, Reading, RowTag};

    fn read(machine: &str, offered: bool, models: &[&str]) -> Read {
        Read {
            provider: Provider {
                machine: machine.into(),
                kind: "lemonade".into(),
                base: format!("http://{machine}.lan:8000"),
                offered,
            },
            reading: Reading {
                reachable: true,
                health: Default::default(),
                models: models
                    .iter()
                    .map(|id| Model {
                        id: (*id).into(),
                        mode: "chat".into(),
                        supports_tools: true,
                        supports_vision: false,
                        downloaded: true,
                    })
                    .collect(),
            },
        }
    }

    fn seen_of(reads: Vec<Read>, policies: &[(&str, &str, Policy)], held: Vec<Row>) -> Seen {
        let mut p: HashMap<String, Policies> = HashMap::new();
        for (machine, model, policy) in policies {
            p.entry(format!("{machine}/lemonade"))
                .or_default()
                .insert((*model).into(), policy.clone());
        }
        Seen {
            read: Inputs {
                reads,
                policies: p,
                received: HashMap::from([("a".into(), "2026-12-20T10:00:00Z".into())]),
            },
            held,
            gateway_error: None,
            configured: true,
            nodes: HashMap::from([(
                "b".to_owned(),
                json!({"id": "b", "status": {"allow": {"entries": ["runners"], "unknown": [],
                    "policy_refused": [], "commands_refused": []}}}),
            )]),
            modules: Map::new(),
        }
    }

    fn held(alias: &str, node: &str, id: &str) -> Row {
        Row {
            id: format!("row-{node}"),
            db_model: true,
            model_name: alias.into(),
            upstream: format!("openai/{id}"),
            api_base: Some(format!("http://{node}.lan:8000/api/v1")),
            timeout: None,
            model_info: Map::new(),
            tag: Some(RowTag {
                node: node.into(),
                kind: "lemonade".into(),
                id: id.into(),
                rev: None,
            }),
        }
    }

    const M: &str = "Qwen3-8B-GGUF";

    #[test]
    fn both_offers_are_shown_and_only_the_held_one_serves() {
        let seen = seen_of(
            vec![read("a", true, &[M]), read("b", true, &[M])],
            &[],
            vec![held("qwen3-8b", "a", M)],
        );
        let v = alias_view(&seen, "qwen3-8b");
        assert_eq!(v.offers.len(), 2);
        assert_eq!(v.chosen.as_ref().map(|t| t.machine.as_str()), Some("a"));
        assert_eq!(
            v.active
                .as_ref()
                .and_then(|a| a.target.as_ref())
                .map(|t| t.machine.as_str()),
            Some("a")
        );
        // b refuses providers locally; a's last report is carried.
        let b = v.offers.iter().find(|o| o.machine == "b").unwrap();
        assert!(b.refused);
        let a = v.offers.iter().find(|o| o.machine == "a").unwrap();
        assert_eq!(a.reported_at.as_deref(), Some("2026-12-20T10:00:00Z"));
    }

    #[test]
    fn an_assignment_withdraws_the_holder_and_checks_the_target() {
        let seen = seen_of(
            vec![
                read("a", true, &[M]),
                read("c", true, &[M]),
                read("b", true, &[M]),
            ],
            &[(
                "a",
                M,
                Policy {
                    alias: None,
                    offer: None,
                    mode: Some("chat".into()),
                },
            )],
            vec![held("qwen3-8b", "a", M)],
        );
        let rev = alias_view(&seen, "qwen3-8b").revision;
        let ask = |machine: &str, revision: &str| AssignIn {
            alias: "qwen3-8b".into(),
            machine: machine.into(),
            kind: "lemonade".into(),
            model: M.into(),
            revision: revision.into(),
        };
        let writes = assign_plan(&seen, &ask("c", &rev), "qwen3-8b").unwrap();
        // a and b switched off (b's offer would serve it too), c on, last.
        let machines: Vec<_> = writes.iter().map(|(t, _)| t.machine.as_str()).collect();
        assert_eq!(machines, ["a", "b", "c"]);
        assert_eq!(writes[0].1, json!({"offer": false, "mode": "chat"}));
        assert_eq!(writes[2].1, json!({"alias": "qwen3-8b", "offer": true}));
        // A stale revision, a refusing machine, a model not reported.
        assert!(assign_plan(&seen, &ask("c", "0000"), "qwen3-8b").is_err());
        assert!(assign_plan(&seen, &ask("b", &rev), "qwen3-8b").is_err());
        let mut other = ask("c", &rev);
        other.model = "gone".into();
        assert!(assign_plan(&seen, &other, "qwen3-8b").is_err());
    }

    #[test]
    fn hosting_off_refuses_and_a_moved_offer_stays_off() {
        let seen = seen_of(
            vec![read("a", true, &[M]), read("c", false, &[M])],
            &[],
            vec![],
        );
        let rev = alias_view(&seen, "qwen3-8b").revision;
        let ask = AssignIn {
            alias: "qwen3-8b".into(),
            machine: "c".into(),
            kind: "lemonade".into(),
            model: M.into(),
            revision: rev,
        };
        assert!(assign_plan(&seen, &ask, "qwen3-8b").is_err());
        // After a move a's policy says offer: false: its report cannot serve it.
        let moved = seen_of(
            vec![read("a", true, &[M]), read("c", true, &[M])],
            &[
                (
                    "a",
                    M,
                    Policy {
                        alias: None,
                        offer: Some(false),
                        mode: None,
                    },
                ),
                (
                    "c",
                    M,
                    Policy {
                        alias: Some("qwen3-8b".into()),
                        offer: Some(true),
                        mode: None,
                    },
                ),
            ],
            vec![],
        );
        let v = alias_view(&moved, "qwen3-8b");
        assert_eq!(v.chosen.as_ref().map(|t| t.machine.as_str()), Some("c"));
        assert!(v.conflict.is_none());
    }

    #[test]
    fn refusal_reads_the_allow_view() {
        assert!(!refuses(None, &["providers"]));
        let all = json!({"entries": null, "policy_refused": []});
        assert!(!refuses(Some(&all), &["providers"]));
        let some = json!({"entries": ["runners"], "policy_refused": []});
        assert!(refuses(Some(&some), &["providers"]));
        assert!(!refuses(Some(&some), &["runners"]));
        let said = json!({"entries": null, "policy_refused": ["league"]});
        assert!(refuses(Some(&said), &["league", "aoe"]));
        assert_eq!(checked_alias(" Qwen "), Some("qwen".into()));
        assert_eq!(checked_alias("no spaces"), None);
    }
}
