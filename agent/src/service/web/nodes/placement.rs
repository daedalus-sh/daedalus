//! Devices › What each does (wave 6.6.6): what each machine may offer and what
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
//!   reassigns: a second offer of the same name is shown, not served, and a
//!   machine that comes back after a move stays unassigned, because the
//!   gateway's writer serves a bound alias from its binding alone. The
//!   assignment itself is stored: `site/nodes.json` holds each
//!   alias's binding (its computers in order, its two switches, its revision;
//!   specs/1-site-files.md),
//!   committed by the controller's nodes-file writer in the same way as
//!   every other change to that file, so it rides the next Apply. An
//!   assignment names the stored revision it was chosen from, and is refused
//!   if the binding moved since. It checks each newly chosen machine:
//!   its model reported, its model hosting on, its local policy not refusing
//!   providers. Enabling a feature never moves an alias, and assigning one
//!   never enables a feature.
//!
//! The writes: the binding (`nodes.write_file` with `bind`, which checks
//! the revision against the committed file and commits under the rebuild
//! lock), then, for an assignment, the target's own policy so it offers the
//! model under the alias (`machine.policy`, or `nodes.save_box_providers`
//! for this box's subgen). If that fails the binding is put back, as a new
//! revision: one is never reused. The gateway's writer (decisions/exec/
//! routes.rs) is told the new revision and asked to run: the previous
//! machine serves until the new one answers from the gateway.
use super::super::feeds::snapshot;
use super::super::machine_writes::{write_box_subgen, write_model_policy, Grant, GRANT};
use super::super::machines::{api, call, with_reader};
use super::super::operations::{ignored, input, output, Context, OpError, Reply};
use super::answers;
use super::box_providers::value_of;
use super::gateway::{inputs, site_dir, stored_bindings, with_store, Http, Inputs};
use super::{light, rows};
use crate::api::wire::{ApiRequest, NodesBind, NodesTableRow, NodesWriteFile};
use crate::controller::api::Api;
use crate::controller::decisions::exec::gateway as slot;
use crate::controller::models::Last;
use crate::integrations::{find, ALL};
use daedalus_controller_core::litellm::{
    offers, permits, Gateway, Model, Policies, Read, Row, Summary,
};
use daedalus_controller_core::models::{Candidate, Not};
use daedalus_controller_core::nodes_file::base_of;
use daedalus_controller_core::render::nodes::{Binding, Bindings, Computer, COMPUTERS};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::{future::Future, pin::Pin};

/// The gateway's module: an alias is served only once it runs.
const GATEWAY_MODULE: &str = "litellm";
/// The modules export (`ctx.modules`), id → running.
const MODULES: &str = "modules.json";
/// The nodes export and site file: the bindings built and stored.
const NODES: &str = "nodes.json";

/// One feature on the Features tab (model.md, "Features").
#[derive(Clone)]
struct Feature {
    id: &'static str,
    label: &'static str,
    /// Per machine: the policy key, and the fleet's default
    /// (lib/agent/policy.ts `POLICY_DEFAULTS`; Lemonade's offer is off
    /// unless asked). Model hosting's key is its provider's `offer`.
    key: Option<Cow<'static, str>>,
    default: bool,
    /// The machine's allow entries the feature needs (core/allow.rs).
    entries: &'static [&'static str],
    /// The box's own: the module it is.
    module: Option<&'static str>,
}

/// What this box offers: these, and a row per integration that is on.
fn offered(seen: &Seen) -> impl Iterator<Item = Feature> + '_ {
    let on = ALL
        .iter()
        .filter(|i| seen.modules.get(i.id) == Some(&Value::Bool(true)));
    FEATURES.iter().cloned().chain(on.map(|i| {
        let d = i.declared();
        Feature {
            id: i.id,
            label: &d.name,
            key: Some(Cow::Owned(format!("integrations.{}", i.id))),
            default: d.settings.machines.default,
            entries: std::slice::from_ref(&i.id),
            module: None,
        }
    }))
}

const FEATURES: &[Feature] = &[
    Feature {
        id: "model-hosting",
        label: "Model hosting (Lemonade)",
        key: Some(Cow::Borrowed("providers.lemonade.offer")),
        default: false,
        entries: &["providers"],
        module: None,
    },
    Feature {
        id: "claude-code",
        label: "Claude Code",
        key: Some(Cow::Borrowed("claudeRemoteControl")),
        default: true,
        entries: &["claude_sessions", "remote_control"],
        module: None,
    },
    Feature {
        id: "runners",
        label: "GitHub runners",
        key: Some(Cow::Borrowed("runners")),
        default: false,
        entries: &["runners"],
        module: None,
    },
    Feature {
        id: "santree",
        label: "Santree sessions",
        key: Some(Cow::Borrowed("santree")),
        default: false,
        entries: &["santree"],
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
    key: Option<Cow<'static, str>>,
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
    /// And its `integrations`, for the same.
    integrations: Value,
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
    /// The gateway may serve the alias from it: the plan would offer it,
    /// and no binding names another.
    offer: bool,
    downloaded: bool,
    reachable: bool,
    /// When the machine last reported its providers; null for this box.
    reported_at: Option<String>,
    /// The machine's local policy refuses providers.
    refused: bool,
}

impl OfferOut {
    fn target(&self) -> Target {
        Target {
            machine: self.machine.clone(),
            kind: self.kind.clone(),
            model: self.model.clone(),
        }
    }
}

#[derive(Serialize, Clone, PartialEq, Debug)]
#[serde(rename_all = "camelCase")]
struct AliasOut {
    alias: String,
    /// What an assignment must name: the stored binding's revision, 0 when
    /// site/nodes.json holds none for the alias.
    revision: u64,
    /// The stored binding (site/nodes.json), if one.
    binding: Option<Binding>,
    /// The stored binding is not the one the running generation was built
    /// with: it waits for an Apply.
    pending: bool,
    /// The offer it is bound to, or the plan serves it from, if one. None
    /// while the one that serves it does not answer.
    chosen: Option<Target>,
    /// What the gateway routes it to now, if anything.
    active: Option<Active>,
    /// Why it is not served as chosen (two offers, a reserved name, what
    /// the writer waits for).
    conflict: Option<String>,
    offers: Vec<OfferOut>,
    /// The computers it was given to, in the person's order, as they are now.
    computers: Vec<ComputerOut>,
    /// Who answered the last request, and why it.
    last: Option<Last>,
}

/// A computer that may answer for a name.
#[derive(Serialize, Clone, PartialEq, Debug)]
#[serde(rename_all = "camelCase")]
struct ComputerOut {
    #[serde(flatten)]
    target: Target,
    /// Why it cannot answer now; null: it can, or that is not known here.
    not: Option<&'static str>,
    /// How its wake-up call goes.
    waking: Option<String>,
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
    /// It asks this server which computer answers, for every request.
    chooses: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Out {
    features: Vec<FeatureOut>,
    machines: Vec<MachineOut>,
    gateway: GatewayOut,
    aliases: Vec<AliasOut>,
    /// The outside models a name may turn to.
    outside: Vec<String>,
    kept: Vec<Kept>,
}

/// What the box holds of one integration, on or off: the owner deletes it.
#[derive(Serialize)]
struct Kept {
    id: &'static str,
    name: &'static str,
    rows: u64,
}

async fn kept() -> Result<Vec<Kept>, OpError> {
    with_reader(|r| {
        let read = r.read(|v| {
            ALL.iter()
                .map(|i| {
                    let mut rows = 0;
                    for t in i.controller.tables {
                        rows += v.size(*t)?.0;
                    }
                    Ok(Kept {
                        id: i.id,
                        name: &i.declared().name,
                        rows,
                    })
                })
                .collect()
        });
        read.ok().flatten().ok_or(OpError::Failed)
    })
    .await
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
    /// The bindings site/nodes.json holds; None when it cannot be read
    /// (then nothing is assigned).
    bindings: Option<Bindings>,
    /// The bindings the running generation was built with (the export).
    built: Bindings,
    /// What the last sync left undone, by alias.
    waits: HashMap<String, String>,
    /// The computers of each name, as the choice sees them now; none on a
    /// server that does not choose.
    live: HashMap<String, Vec<Candidate>>,
}

async fn built_bindings(export: Option<&Path>) -> Bindings {
    let Some(dir) = export else {
        return Bindings::new();
    };
    snapshot(&dir.join(NODES), None, |data| {
        Some(
            data?
                .get("bindings")
                .and_then(|b| serde_json::from_value(b.clone()).ok())
                .unwrap_or_default(),
        )
    })
    .await
    .unwrap_or_default()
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
    let live = tokio::task::spawn_blocking(answers::live).await;
    Ok(Seen {
        live: live.unwrap_or_default(),
        read,
        held,
        gateway_error,
        configured,
        nodes: nodes_list().await,
        modules: modules(export.as_deref()).await,
        bindings: stored_bindings(),
        built: built_bindings(export.as_deref()).await,
        waits: slot::last()
            .into_iter()
            .flat_map(|s| s.skipped)
            .map(|s| (s.alias, s.why))
            .collect(),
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
    if let Some(id) = key.strip_prefix("integrations.") {
        return policy.get("integrations")?.get(id)?.as_bool();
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
            let features = offered(seen)
                .filter(|f| find(f.id).is_none_or(|i| i.declared().agent.systems.contains(&n.os)))
                .filter_map(|f| {
                    let key = f.key?;
                    let overridden = policy_bool(&policy, &key);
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
                integrations: policy
                    .get("integrations")
                    .cloned()
                    .unwrap_or_else(|| json!({})),
            }
        })
        .collect()
}

fn features(seen: &Seen) -> Vec<FeatureOut> {
    offered(seen)
        .map(|f| FeatureOut {
            id: f.id,
            label: f.label,
            scope: if f.module.is_some() { "box" } else { "machine" },
            default: f.key.as_ref().map(|_| f.default),
            key: f.key,
            module: f.module,
            enabled: f
                .module
                .map(|m| seen.modules.get(m) == Some(&Value::Bool(true))),
            entries: f.entries,
        })
        .collect()
}

impl Seen {
    fn read_of(&self, c: &Computer) -> Option<&Read> {
        let mine = |r: &&Read| r.provider.machine == c.machine && r.provider.kind == c.kind;
        self.read.reads.iter().find(mine)
    }
}

impl From<Computer> for Target {
    fn from(c: Computer) -> Self {
        Self {
            machine: c.machine,
            kind: c.kind,
            model: c.model,
        }
    }
}
impl From<Target> for Computer {
    fn from(t: Target) -> Self {
        Self {
            machine: t.machine,
            kind: t.kind,
            model: t.model,
        }
    }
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

/// The alias's stored binding and its revision (0: none), and whether it
/// waits for an Apply.
fn stored(seen: &Seen, alias: &str) -> (u64, Option<Binding>, bool) {
    let binding = seen.bindings.as_ref().and_then(|b| b.get(alias)).cloned();
    let pending = binding.as_ref() != seen.built.get(alias);
    (binding.as_ref().map_or(0, |b| b.revision), binding, pending)
}

fn aliases(seen: &Seen) -> Vec<AliasOut> {
    let policies = |p: &daedalus_controller_core::litellm::Provider| {
        policies_of(seen, &p.machine, &p.kind).cloned()
    };
    let held: Vec<_> = seen.held.iter().map(Row::held).collect();
    let bound = seen.bindings.iter().flat_map(|b| b.keys().cloned());
    let bound: BTreeSet<String> = bound.collect();
    let plan = daedalus_controller_core::litellm::plan(&seen.read.reads, &policies, &held, &bound);
    let offers = all_offers(seen);
    let mut names: BTreeSet<String> = offers.iter().map(|(a, _)| a.clone()).collect();
    names.extend(
        seen.held
            .iter()
            .filter(|r| r.tag.is_some())
            .map(|r| r.model_name.clone()),
    );
    names.extend(seen.bindings.iter().flat_map(|b| b.keys().cloned()));
    names
        .into_iter()
        .map(|alias| {
            let mut chosen = plan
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
            let mut conflict = plan
                .skipped
                .iter()
                .find(|s| s.alias == alias)
                .map(|s| s.why.clone());
            let mut mine: Vec<OfferOut> = offers
                .iter()
                .filter(|(a, _)| *a == alias)
                .map(|(_, o)| o.clone())
                .collect();
            let (revision, binding, pending) = stored(seen, &alias);
            let live = seen.live.get(&alias);
            let mut computers = vec![];
            if let Some(b) = &binding {
                computers = b
                    .computers()
                    .into_iter()
                    .map(|c| now(c.into(), live))
                    .collect();
                let target = computers.first().map(|c| c.target.clone());
                for o in &mut mine {
                    o.offer &= computers.iter().any(|c| c.target == o.target());
                }
                let serving = active.as_ref().and_then(|a| a.target.clone()) == target;
                let direct = |t: &Target| {
                    seen.read.reads.iter().any(|r| {
                        let p = &r.provider;
                        let policies = policies_of(seen, &p.machine, &p.kind);
                        p.machine == t.machine
                            && p.kind == t.kind
                            && permits(p, policies, &t.model, &alias)
                            && (r.reading.reachable || !serving)
                    })
                };
                chosen = target.filter(|t| match live {
                    Some(all) => all.iter().any(|c| c.able.is_ok()),
                    None => direct(t),
                });
                conflict = seen.waits.get(&alias).cloned();
            }
            AliasOut {
                revision,
                binding,
                pending,
                last: answers::router().and_then(|r| r.last(&alias)),
                alias,
                chosen,
                active,
                conflict,
                offers: mine,
                computers,
            }
        })
        .collect()
}

/// A computer of a name, as it is now.
fn now(target: Target, live: Option<&Vec<Candidate>>) -> ComputerOut {
    let mine = |c: &&Candidate| c.machine == target.machine && c.kind == target.kind;
    let not = live.and_then(|all| all.iter().find(mine)?.able.err());
    ComputerOut {
        not: not.map(Not::words),
        waking: answers::router().and_then(|r| r.waking(&target.machine)),
        target,
    }
}

/// One alias as this read sees it, also one no offer names yet.
fn alias_view(seen: &Seen, alias: &str) -> AliasOut {
    aliases(seen)
        .into_iter()
        .find(|a| a.alias == alias)
        .unwrap_or_else(|| AliasOut {
            alias: alias.to_owned(),
            revision: 0,
            binding: None,
            pending: false,
            chosen: None,
            active: None,
            conflict: None,
            offers: vec![],
            computers: vec![],
            last: None,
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
                chooses: answers::router().is_some(),
            },
            aliases: aliases(&seen),
            outside: answers::outside_names(),
            kept: kept().await?,
        })
    })
}

// ── the writes ──────────────────────────────────────────────────────────────

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AssignIn {
    alias: String,
    revision: u64,
    /// All that may answer, the preferred one first.
    computers: Vec<Computer>,
    /// Wake one of them when none is awake.
    wake: bool,
    /// The outside model that answers when none of them can.
    outside: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WithdrawIn {
    alias: String,
    revision: u64,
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

/// What an alias goes back to when a move fails: its binding, else the
/// machine whose route the sync gave it.
fn before(view: &AliasOut) -> Option<Binding> {
    view.binding.clone().or_else(|| {
        let served = view.active.as_ref()?.target.clone()?;
        Some(Binding::default().with(vec![served.into()]))
    })
}

/// Make `t` offer its model with `entry`: the one machine write of a move.
/// False: refused, or not run; nothing changed.
fn offer_target(t: &Target, entry: Value, grant: &Grant, api: &Arc<Api>) -> bool {
    let written = if t.machine == "box" {
        let alias = entry["alias"].as_str().unwrap_or_default();
        write_box_subgen(grant, api.clone(), "w1", true, alias)
    } else {
        let (api, entry) = (api.clone(), Some(entry));
        write_model_policy(grant, api, "w1", &t.machine, &t.kind, &t.model, entry)
            .map(|r| r.map(drop))
    };
    match written {
        Ok(done) => done.is_ok(),
        Err(error) => {
            tracing::warn!(error = %format!("{error:#}"), "placement write not run");
            false
        }
    }
}

/// Who asked (Node's grant, task-local: read before leaving the task) and
/// the controller's API the writes go through.
fn authority() -> Result<(Grant, Arc<Api>), OpError> {
    let grant = GRANT.try_with(Clone::clone).map_err(|_| OpError::Failed)?;
    Ok((grant, api().ok_or(OpError::Failed)?))
}

const STALE: &str = "This alias changed since the page read it. Reload and choose again.";

/// The binding can be read and is at the revision the page chose from.
fn current(seen: &Seen, view: &AliasOut, revision: u64) -> Result<(), &'static str> {
    if seen.bindings.is_none() {
        return Err(
            "site/nodes.json cannot be read, so no assignment can be recorded. Check the file.",
        );
    }
    if view.revision != revision {
        return Err(STALE);
    }
    Ok(())
}

/// One computer that is new to a name: whether it can take it, and the
/// policy entry it needs.
fn offer_plan(seen: &Seen, c: &Computer, alias: &str) -> Result<Value, &'static str> {
    let read = seen.read_of(c);
    let read = read.ok_or("That computer offers no such models.")?;
    let has = |m: &&Model| m.id == c.model && m.downloaded;
    if !read.reading.models.iter().any(|m| has(&m)) {
        return Err("That computer has not reported this model as downloaded.");
    }
    if !read.provider.offered {
        return Err(if c.machine == "box" {
            "The home computer's own speech model is not offered. Turn it on under Computers › What each does first."
        } else {
            "Models are off on that computer. Turn them on under Computers › What each does first."
        });
    }
    if c.machine != "box" && refuses(allow_of(seen.nodes.get(&c.machine)), &["providers"]) {
        return Err("That computer's own settings refuse to answer with its models.");
    }
    if c.machine == "box" && c.model != "whisper" {
        return Err("Your home itself has one model.");
    }
    let patch = [("alias", json!(alias)), ("offer", json!(true))];
    Ok(entry_with(seen, &c.clone().into(), &patch))
}

/// Policy entries to write, each with the computer it is for.
type Offered = Vec<(Target, Value)>;

/// The checks of an assignment: what it binds, and the policy entry of each
/// computer that does not offer its model yet. One that had the name keeps
/// it, whatever state it is in.
fn assign_plan(
    seen: &Seen,
    a: &AssignIn,
    alias: &str,
    chooses: bool,
) -> Result<(Binding, Offered), &'static str> {
    let view = alias_view(seen, alias);
    current(seen, &view, a.revision)?;
    if a.computers.is_empty() {
        return Err("Choose a computer first.");
    }
    if !chooses && (a.computers.len() > 1 || a.wake || a.outside.is_some()) {
        return Err("LiteLLM is not connected to this yet: a name can have one computer.");
    }
    let mut places = BTreeSet::new();
    if !a
        .computers
        .iter()
        .all(|c| places.insert((&c.machine, &c.kind)))
        || places.len() > COMPUTERS
    {
        return Err("Each computer can be there once, and there can be 16 of them.");
    }
    let had = view.binding.map(|b| b.computers()).unwrap_or_default();
    let mut writes = vec![];
    for c in &a.computers {
        let allowed = || {
            let read = seen.read_of(c)?;
            let policies = policies_of(seen, &c.machine, &c.kind);
            Some(permits(&read.provider, policies, &c.model, alias))
        };
        if had.contains(c) && allowed() != Some(false) {
            continue;
        }
        writes.push((c.clone().into(), offer_plan(seen, c, alias)?));
    }
    // What a request for the name gets must not depend on who answers it.
    let mode = |c: &Computer| {
        let models = &seen.read_of(c)?.reading.models;
        let known = policies_of(seen, &c.machine, &c.kind).and_then(|p| p.get(&c.model));
        let typed = known.and_then(|p| p.mode.clone());
        typed.or_else(|| Some(models.iter().find(|m| m.id == c.model)?.mode.clone()))
    };
    let modes: BTreeSet<_> = a.computers.iter().filter_map(mode).collect();
    if modes.len() > 1 {
        return Err("These models do different things, so one name cannot stand for both.");
    }
    if modes.contains("embedding") {
        let same = |c: &Computer| c.model == a.computers[0].model;
        if !a.computers.iter().all(same) {
            return Err("What two different models of this kind answer cannot be compared: choose the same model on each computer.");
        }
        if a.outside.is_some() {
            return Err("An outside model cannot stand in for this kind of model.");
        }
    }
    let binding = Binding {
        wake: a.wake,
        outside: a.outside.clone(),
        ..Binding::default()
    };
    Ok((binding.with(a.computers.clone()), writes))
}

/// The binding change for `alias`, chosen from `expected`; `to` without a
/// machine withdraws it.
fn bind_of(alias: &str, expected: u64, to: Binding) -> NodesBind {
    NodesBind {
        alias: alias.to_owned(),
        expected,
        floor: 0,
        machine: to.machine,
        kind: to.kind,
        model: to.model,
        also: to.also,
        wake: to.wake,
        outside: to.outside,
    }
}

/// How recording a binding ended.
#[derive(Debug, PartialEq, Eq)]
enum Recorded {
    /// Committed (or already the file): the revision it now holds.
    Done(u64),
    /// The binding moved since the page read it.
    Moved,
    /// Not written; why, in the operator's words.
    Failed(String),
}

/// The table's rows as `nodes.write_file` takes them.
fn table_rows(rows: Vec<super::NodeRec>) -> Vec<NodesTableRow> {
    rows.into_iter()
        .map(|r| NodesTableRow {
            id: r.id,
            state: r.state,
            os: r.os,
            hostname: r.hostname,
            policy: serde_json::from_str(&super::super::reports::stringify(Some(&r.policy)))
                .unwrap_or(Value::Null),
        })
        .collect()
}

/// Record `bind` in site/nodes.json through the controller's nodes-file
/// writer, which checks the revision and commits under the rebuild lock:
/// the same writer and commit as any other change to that file, so the
/// binding rides the next Apply. Three tries while another write lands.
/// The gateway's writer then follows the new revision: a change it was
/// making for the previous one is refused from here on.
async fn record(actor: &str, mut bind: NodesBind) -> Result<Recorded, OpError> {
    let live = with_store(|s| s.route(&bind.alias)).map_err(|error| {
        tracing::warn!(error = %format!("{error:#}"), "placement: the store could not be read");
        OpError::Failed
    })?;
    bind.floor = live.map_or(0, |b| b.revision as u64);
    let Some(site) = site_dir() else {
        return Ok(Recorded::Failed(
            "Your home is not told where site/ is.".into(),
        ));
    };
    let next = bind.expected.max(bind.floor) + 1;
    for _ in 0..3 {
        let committed = match tokio::fs::read(site.join(NODES)).await {
            Ok(bytes) => Some(bytes),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(_) => return Ok(Recorded::Failed("site/nodes.json cannot be read.".into())),
        };
        let base = base_of(committed.as_deref());
        let rows = table_rows(rows().await?);
        let answer = call(ApiRequest::NodesWriteFile(NodesWriteFile {
            rows,
            base,
            actor: actor.to_owned(),
            bind: Some(bind.clone()),
        }))
        .await?;
        let Ok(raw) = answer else {
            return Ok(Recorded::Failed("Your home refused the write.".into()));
        };
        let v: Value = serde_json::from_str(raw.get()).map_err(|_| OpError::Failed)?;
        match v["outcome"].as_str() {
            Some("committed" | "unchanged") => {
                // Missed here, the next sync adopts it.
                if let Some(file) = stored_bindings() {
                    let adopted = with_store(|s| s.adopt_routes(&file).map(drop));
                    if let Err(error) = adopted {
                        tracing::warn!(error = %format!("{error:#}"), "placement: not adopted yet");
                    }
                }
                return Ok(Recorded::Done(next));
            }
            Some("binding_stale") => return Ok(Recorded::Moved),
            Some("stale") => continue,
            _ => {
                let detail = v["detail"].as_str().unwrap_or("not written");
                return Ok(Recorded::Failed(format!(
                    "The assignment could not be recorded in site/nodes.json: {detail}."
                )));
            }
        }
    }
    Ok(Recorded::Failed(
        "site/nodes.json kept changing; nothing was recorded. Try again.".into(),
    ))
}

/// Record the binding, then make its target offer the model; if that fails,
/// bind it back to `was`, what it was bound to or served by (as its next
/// revision).
async fn bind_and_write(
    bind: NodesBind,
    was: Option<Binding>,
    writes: Vec<(Target, Value)>,
) -> Reply {
    let (grant, api) = authority()?;
    let actor = grant.actor.clone().unwrap_or_else(|| "daedalus".into());
    let nobody = Binding {
        kind: bind.kind.clone(),
        model: bind.model.clone(),
        ..Binding::default()
    };
    let back = bind_of(&bind.alias, 0, was.unwrap_or(nobody));
    let revision = match record(&actor, bind).await? {
        Recorded::Done(r) => r,
        Recorded::Moved => return refuse(STALE),
        Recorded::Failed(why) => return refuse(&why),
    };
    let offered = tokio::task::spawn_blocking(move || {
        let mut writes = writes.into_iter();
        writes.all(|(t, entry)| offer_target(&t, entry, &grant, &api))
    })
    .await
    .map_err(|_| OpError::Failed)?;
    if offered {
        slot::request();
        return output(&json!({"ok": true}));
    }
    let back = NodesBind {
        expected: revision,
        ..back
    };
    let restored = matches!(record(&actor, back).await?, Recorded::Done(_));
    slot::request();
    if restored {
        return refuse("The change could not be made; nothing was changed.");
    }
    output(&json!({
        "ok": false,
        "incomplete": true,
        "reason": "The change stopped part-way and could not be put back. Check each offer of this alias.",
    }))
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
        // Asked only when it changes: a service that is off now keeps its place.
        let new = a.outside.as_ref().filter(|o| {
            let had = view.binding.as_ref().and_then(|b| b.outside.as_ref());
            had != Some(o)
        });
        if let Some(name) = new.cloned() {
            let is = tokio::task::spawn_blocking(move || answers::is_outside(&name)).await;
            if !is.unwrap_or(false) {
                return refuse("No outside service of your home answers for that model.");
            }
        }
        let chooses = answers::router().is_some();
        let (to, writes) = match assign_plan(&seen, &a, &alias, chooses) {
            Ok(w) => w,
            Err(reason) => return refuse(reason),
        };
        // Already so and offered, by the binding the writer follows.
        let followed = with_store(|s| s.route(&alias)).ok().flatten();
        let same = Binding {
            revision: view.revision,
            ..to.clone()
        };
        if view.binding.as_ref() == Some(&same)
            && followed.is_some_and(|b| b.revision as u64 == view.revision)
            && writes.is_empty()
        {
            return output(&json!({"ok": true, "already": true}));
        }
        bind_and_write(bind_of(&alias, a.revision, to), before(&view), writes).await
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
        if let Err(reason) = current(&seen, &view, w.revision) {
            return refuse(reason);
        }
        // What it serves from now, for the record: its binding, else the
        // route the sync gave it, else an offer the sync would take.
        let was = match &view.binding {
            Some(b) if b.machine.is_none() => None,
            Some(b) => Some((b.kind.clone(), b.model.clone())),
            None => view
                .active
                .and_then(|a| a.target)
                .or_else(|| {
                    let offer = view.offers.iter().find(|o| o.offer && o.offered);
                    offer.map(OfferOut::target)
                })
                .map(|t| (t.kind, t.model)),
        };
        let Some((kind, model)) = was else {
            return output(&json!({"ok": true, "already": true}));
        };
        let nobody = Binding {
            kind,
            model,
            ..Binding::default()
        };
        bind_and_write(bind_of(&alias, w.revision, nobody), None, vec![]).await
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use daedalus_controller_core::litellm::{Policy, Provider, Reading, RowTag};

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
            bindings: Some(Bindings::new()),
            built: Bindings::new(),
            waits: HashMap::new(),
            live: HashMap::new(),
        }
    }

    fn on(machine: &str, model: &str) -> Computer {
        Computer {
            machine: machine.into(),
            kind: "lemonade".into(),
            model: model.into(),
        }
    }

    fn give(computers: Vec<Computer>, revision: u64) -> AssignIn {
        AssignIn {
            alias: "qwen3-8b".into(),
            revision,
            computers,
            wake: false,
            outside: None,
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
    fn an_assignment_writes_its_target_alone_and_checks_it() {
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
        assert_eq!(rev, 0);
        let ask = |machine: &str, revision| give(vec![on(machine, M)], revision);
        let plan = |a: &AssignIn| {
            let (to, mut writes) = assign_plan(&seen, a, "qwen3-8b", false)?;
            Ok::<_, &str>((to, writes.remove(0).1))
        };
        // Were c's write to fail, a, which serves it unbound, keeps it.
        let back = before(&alias_view(&seen, "qwen3-8b")).unwrap();
        assert_eq!(back.machine.as_deref(), Some("a"));
        // The holder keeps its offer and its settings: the binding decides.
        let (to, entry) = plan(&ask("c", rev)).unwrap();
        assert_eq!(to.machine.as_deref(), Some("c"));
        assert_eq!(entry, json!({"alias": "qwen3-8b", "offer": true}));
        let (_, kept) = plan(&ask("a", rev)).unwrap();
        assert_eq!(
            kept,
            json!({"alias": "qwen3-8b", "offer": true, "mode": "chat"})
        );
        // A stale revision, a refusing machine, a model not reported.
        assert!(plan(&ask("c", 7)).is_err());
        assert!(plan(&ask("b", rev)).is_err());
        assert!(plan(&give(vec![on("c", "gone")], rev)).is_err());
        assert!(plan(&give(vec![], rev)).is_err());
    }

    #[test]
    fn several_computers_and_the_two_switches() {
        const N: &str = "nomic-embed";
        let mut reads = vec![
            read("a", true, &[M, N, "other"]),
            read("c", true, &[M, N, "other"]),
        ];
        for r in &mut reads {
            r.reading.models[1].mode = "embedding".into();
            r.reading.models[2].mode = "embedding".into();
        }
        let mut seen = seen_of(reads, &[], vec![]);
        let plan = |seen: &Seen, a: &AssignIn, chooses| assign_plan(seen, a, "qwen3-8b", chooses);
        let mut both = give(vec![on("c", M), on("a", M)], 0);
        // A gateway that does not come here serves one computer alone.
        assert!(plan(&seen, &both, false).is_err());
        (both.wake, both.outside) = (true, Some("openai/big".into()));
        let (to, writes) = plan(&seen, &both, true).unwrap();
        assert_eq!(to.computers(), both.computers);
        assert!(to.wake && to.outside.as_deref() == Some("openai/big"));
        assert_eq!(writes.len(), 2);

        // Given: a switch moves while one sleeps and the other left its list,
        // and nothing is written on them.
        seen.bindings = Some(Bindings::from([(
            "qwen3-8b".to_owned(),
            Binding { revision: 1, ..to },
        )]));
        seen.read.reads[0].reading.reachable = false;
        seen.read.reads[1].reading.models.clear();
        (both.wake, both.revision) = (false, 1);
        assert!(plan(&seen, &both, true).unwrap().1.is_empty());

        // The same computer twice, two kinds of work, two models whose
        // numbers do not compare.
        let twice = give(vec![on("a", M), on("a", N)], 1);
        assert!(plan(&seen, &twice, true).is_err());
        seen.read.reads[1] = read("c", true, &[M, N, "other"]);
        seen.read.reads[1].reading.models[1].mode = "embedding".into();
        seen.read.reads[1].reading.models[2].mode = "embedding".into();
        let mixed = give(vec![on("a", N), on("c", M)], 1);
        assert!(plan(&seen, &mixed, true)
            .unwrap_err()
            .contains("different things"));
        let apart = give(vec![on("a", N), on("c", "other")], 1);
        assert!(plan(&seen, &apart, true).unwrap_err().contains("compared"));
        let mut same = give(vec![on("a", N), on("c", N)], 1);
        assert!(plan(&seen, &same, true).is_ok());
        same.outside = Some("openai/big".into());
        assert!(plan(&seen, &same, true).is_err());
    }

    #[test]
    fn a_name_answers_while_one_of_its_computers_can() {
        let mut seen = seen_of(
            vec![read("a", true, &[M]), read("c", true, &[M])],
            &[],
            vec![held("qwen3-8b", "a", M)],
        );
        let to = Binding::default().with(vec![on("a", M), on("c", M)]);
        seen.bindings = Some(Bindings::from([("qwen3-8b".to_owned(), to)]));
        let live = |machine: &str, able| Candidate {
            machine: machine.into(),
            kind: "lemonade".into(),
            model: M.into(),
            name: machine.into(),
            able,
            waiting: 0,
        };
        let free = Ok(daedalus_controller_core::models::Memory::Free);
        let all = vec![live("a", Err(Not::Asleep)), live("c", free)];
        seen.live.insert("qwen3-8b".into(), all);
        let v = alias_view(&seen, "qwen3-8b");
        assert_eq!(v.chosen.as_ref().map(|t| t.machine.as_str()), Some("a"));
        assert_eq!(v.computers[0].not, Some("is asleep or away"));
        assert_eq!(v.computers[1].not, None);
        assert!(v.offers.iter().all(|o| o.offer));
        let none = vec![live("a", Err(Not::Asleep)), live("c", Err(Not::Left))];
        seen.live.insert("qwen3-8b".into(), none);
        assert!(alias_view(&seen, "qwen3-8b").chosen.is_none());
    }

    #[test]
    fn hosting_off_refuses_and_a_moved_offer_stays_off() {
        let seen = seen_of(
            vec![read("a", true, &[M]), read("c", false, &[M])],
            &[],
            vec![],
        );
        let rev = alias_view(&seen, "qwen3-8b").revision;
        let ask = give(vec![on("c", M)], rev);
        assert!(assign_plan(&seen, &ask, "qwen3-8b", true).is_err());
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
        let said = json!({"entries": null, "policy_refused": ["sample"]});
        assert!(refuses(Some(&said), &["sample"]));
        assert_eq!(checked_alias(" Qwen "), Some("qwen".into()));
        assert_eq!(checked_alias("no spaces"), None);
    }

    #[test]
    fn the_view_reads_the_stored_binding_and_its_pending_apply() {
        let mut seen = seen_of(
            vec![read("a", true, &[M]), read("c", true, &[M])],
            &[],
            vec![],
        );
        let stored = Binding {
            machine: Some("c".into()),
            kind: "lemonade".into(),
            model: M.into(),
            revision: 4,
            ..Binding::default()
        };
        seen.bindings = Some(Bindings::from([("qwen3-8b".to_owned(), stored.clone())]));
        let v = alias_view(&seen, "qwen3-8b");
        assert_eq!(
            (v.revision, v.binding.as_ref(), v.pending),
            (4, Some(&stored), true)
        );
        // Built with it: no longer pending.
        seen.built = seen.bindings.clone().unwrap();
        assert!(!alias_view(&seen, "qwen3-8b").pending);
        // A withdrawn alias no offer names is still listed, with its record.
        let gone = Binding {
            machine: None,
            ..stored.clone()
        };
        seen.bindings = Some(Bindings::from([("old".to_owned(), gone)]));
        let names: Vec<_> = aliases(&seen).into_iter().map(|a| a.alias).collect();
        assert!(names.contains(&"old".to_owned()));
        // A bound alias is its machine's alone: a second offer is not on,
        // and while the machine sleeps with nothing served, nothing answers.
        seen.bindings = seen.built.clone().into();
        seen.waits
            .insert("qwen3-8b".into(), "the assigned machine sleeps".into());
        let v = alias_view(&seen, "qwen3-8b");
        assert_eq!(v.chosen.as_ref().map(|t| t.machine.as_str()), Some("c"));
        let offered: Vec<_> = v.offers.iter().filter(|o| o.offer).collect();
        assert_eq!(offered.len(), 1);
        assert_eq!(offered[0].machine, "c");
        assert!(v.conflict.is_some());
        // It serves and stops answering: unavailable. Another still serves
        // while it wakes: the move stands.
        seen.read.reads[1].reading.reachable = false;
        seen.held = vec![held("qwen3-8b", "c", M)];
        assert!(alias_view(&seen, "qwen3-8b").chosen.is_none());
        seen.held = vec![held("qwen3-8b", "a", M)];
        assert!(alias_view(&seen, "qwen3-8b").chosen.is_some());
        seen.read.reads[1].reading.reachable = true;
        // The page must name the stored revision; an unreadable file
        // assigns nothing.
        let ask = |revision| give(vec![on("a", M)], revision);
        seen.bindings = Some(Bindings::from([("qwen3-8b".to_owned(), stored)]));
        assert_eq!(
            assign_plan(&seen, &ask(3), "qwen3-8b", true).unwrap_err(),
            STALE
        );
        assert!(assign_plan(&seen, &ask(4), "qwen3-8b", true).is_ok());
        seen.bindings = None;
        assert!(assign_plan(&seen, &ask(4), "qwen3-8b", true).is_err());
    }

    #[test]
    fn a_bind_names_all_of_them_or_keeps_what_it_served() {
        let to = Binding::default().with(vec![on("c", M), on("a", M)]);
        let b = bind_of("chat", 2, to);
        assert_eq!(
            (b.machine.as_deref(), b.expected, b.also),
            (Some("c"), 2, vec![on("a", M)])
        );
        let nobody = Binding {
            kind: "subgen".into(),
            model: "whisper".into(),
            ..Binding::default()
        };
        let w = bind_of("stt", 2, nobody);
        assert_eq!((w.machine, w.kind.as_str()), (None, "subgen"));
    }
}
