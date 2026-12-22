//! The Rust Apply (wave 6.5.4): from resolved inputs to the preview the
//! three doors show and the request the root helper's `apply` verb takes.
//!
//! Pure: no reads, no clock, no git, no store. The controller gathers the
//! inputs (agent src/controller/api/apply.rs): the committed site.json and
//! nodes.json it reads itself, the draft from its store, and what the app
//! still owns (the registry rows and their apps.json, the machines' rows, the
//! commit switch, the stamp's facts) through one read on the legacy socket.
//! Each step mirrors the app's (host/apply-flow.ts, core/site/index.ts), so
//! the preview and the files are the app's, byte for byte.
use super::files::{Approval, ChangeSet, Rendered};
use crate::render::{self, nodes, preview, registry};
use serde::Serialize;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};

/// The site fields a draft carries (the app's `EDITABLE`, core/site): every
/// other field comes from the base, so an old draft can never pin a value
/// the configuration moved.
pub const EDITABLE: [&str; 28] = [
    "identity.baseDomain",
    "identity.controlPlane",
    "identity.controlPlanePrevious",
    "identity.timezone",
    "network.lanIp",
    "network.interface",
    "network.gateway",
    "network.wanHost",
    "network.dhcp.active",
    "network.dhcp.router",
    "network.dhcp.start",
    "network.dhcp.end",
    "network.dhcp.leaseTime",
    "network.dnsUpstreams",
    "network.dailyResetAt",
    "mail.sender",
    "mail.alertTo",
    "cloudflare.zoneId",
    "developer.engineOverride",
    "oidc.issuer",
    "oidc.clientId",
    "oidc.name",
    "commits.author",
    "modules.enabled",
    "modules.web",
    "modules.players",
    "modules.hiddenProjects",
    "github.trustedAccounts",
];

fn get<'a>(doc: &'a Value, path: &[&str]) -> Option<&'a Value> {
    path.iter().try_fold(doc, |o, k| o.as_object()?.get(*k))
}

/// The app's `setField`: a missing or null step becomes an object, and a
/// value the draft does not hold is dropped (undefined, which JSON omits).
/// A step that is some other value is refused: the app would throw there.
fn set(doc: &mut Value, path: &[&str], value: Option<&Value>) -> Option<()> {
    let (last, parents) = path.split_last()?;
    let mut cursor = doc;
    for k in parents {
        let entry = cursor.as_object_mut()?.entry(*k).or_insert(Value::Null);
        if entry.is_null() {
            *entry = Value::Object(Map::new());
        }
        cursor = entry;
    }
    let object = cursor.as_object_mut()?;
    match value {
        Some(v) => object.insert((*last).into(), v.clone()),
        None => object.remove(*last),
    };
    Some(())
}

/// The blocks the app's decoder fills in when a file leaves them out
/// (host/contract/domains/site-doc.ts, each `optional(…, default)`): the
/// app overlays a draft on the DECODED committed document, so a draft field
/// lands beside these defaults (a trusted account beside `github.app: null`).
fn filled(doc: &Value) -> Option<Value> {
    let mut out = doc.clone();
    let root = out.as_object_mut()?;
    let block = |root: &mut Map<String, Value>, key: &str, defaults: Value| -> Option<()> {
        let entry = root.entry(key).or_insert_with(|| json!({}));
        let entry = entry.as_object_mut()?;
        for (k, v) in defaults.as_object()? {
            entry.entry(k.clone()).or_insert_with(|| v.clone());
        }
        Some(())
    };
    block(
        root,
        "oidc",
        json!({"issuer": "", "clientId": "", "name": ""}),
    )?;
    block(root, "developer", json!({"engineOverride": false}))?;
    block(root, "commits", json!({"author": "box"}))?;
    block(
        root,
        "modules",
        json!({"enabled": {}, "web": {}, "players": {}, "hiddenProjects": {}}),
    )?;
    block(root, "github", json!({"app": null, "trustedAccounts": []}))?;
    if let Some(network) = root.get_mut("network").and_then(Value::as_object_mut) {
        network.entry("dailyResetAt").or_insert_with(|| json!(""));
    }
    Some(out)
}

/// The desired document: `base` with each editable field taken from the
/// draft (the app's `siteEdit`). No draft is the base itself.
pub fn desired(base: &Value, draft: Option<&Value>) -> Option<Value> {
    let mut out = filled(base)?;
    let Some(draft) = draft else {
        return Some(out);
    };
    draft.as_object()?;
    for field in EDITABLE {
        let path: Vec<&str> = field.split('.').collect();
        set(&mut out, &path, get(draft, &path))?;
    }
    Some(out)
}

/// Everything an Apply is decided from, already read.
pub struct Inputs<'a> {
    /// The committed site.json, when it reads and decodes. The app reads an
    /// absent or undecodable file the same way: no committed document.
    pub committed: Option<&'a Value>,
    /// The base without a committed document: the app's `runningSite`.
    pub running_site: &'a Value,
    /// The draft's document, None for no draft.
    pub draft: Option<&'a Value>,
    /// The registry rows, projected (the app's apply-comparison `project`).
    pub records: &'a Value,
    /// apps.json as the app renders it from those rows; must be the same
    /// bytes this crate renders (`registry::render`), or nothing is planned.
    pub registry: &'a str,
    pub manifest: &'a Value,
    pub secrets_moved: &'a BTreeSet<String>,
    /// The machines' rows (the app's `nodesForFile`).
    pub machines: &'a Value,
    pub nodes_file: preview::NodesFile<'a>,
    pub writer: preview::Writer<'a>,
    /// The phase of an Apply under way, already reconciled; None when idle.
    pub running: Option<&'a str>,
    /// `modules.json` as committed (`preview::Snapshot::modules`).
    pub modules: Option<&'a Value>,
    /// `network.json` as read, for a draft that edits it.
    pub network: super::network::Committed<'a>,
    /// Who writes the module keys (wave 6.5.5): `site.json`, or their own
    /// files.
    pub module_keys: super::modules::Writer<'a>,
}

/// The preview and the document it was measured against.
pub struct Previewed {
    pub desired: Value,
    pub preview: preview::Preview,
    /// network.json as the Apply would write it, when the draft changes it.
    pub network: Option<super::network::Planned>,
    /// Where the module keys go, with the controller as their writer; None
    /// with the legacy writer, or when they cannot be planned (the bar says
    /// why).
    pub modules: Option<super::modules::Split>,
}

/// What the three doors show: the bar, `apply.preview` and the phone.
/// None: the inputs could not be compared (never an empty preview).
pub fn preview(input: &Inputs<'_>) -> Option<Previewed> {
    let base = input.committed.unwrap_or(input.running_site);
    let desired = desired(base, input.draft)?;
    let network = super::network::plan(input.network, input.draft);
    // The module keys leave the document for their files, over the draft's
    // own network edit when there is one: the legacy value wins there, as it
    // does in the build (platform/lib/http-policy.nix).
    let split = match input.module_keys {
        super::modules::Writer::Legacy => None,
        super::modules::Writer::Core { modules, facts } => {
            let site = render::site(&desired)?;
            let over = match &network {
                Ok(Some(p)) => super::network::Committed::Read(p.render.as_bytes()),
                _ => input.network,
            };
            Some(super::modules::split(
                &desired,
                &site,
                input.committed,
                modules,
                over,
                facts.as_ref(),
            ))
        }
    };
    // The committed network.json, whose reach is in force where the document
    // is silent; an unreadable or undecodable one holds nothing to compare.
    let network_in_force = match input.network {
        super::network::Committed::Read(bytes) => serde_json::from_slice::<Value>(bytes).ok(),
        _ => None,
    };
    let preview = preview::apply(preview::Snapshot {
        committed: input.committed,
        desired: &desired,
        records: input.records,
        manifest: input.manifest,
        secrets_moved: input.secrets_moved,
        machines: input.machines,
        nodes_file: input.nodes_file,
        writer: input.writer,
        running: input.running,
        modules: input.modules,
        network: match &network {
            Ok(None) => preview::Network::Unchanged,
            Ok(Some(p)) => preview::Network::Planned(p),
            Err(reason) => preview::Network::Blocked(reason),
        },
        module_keys: match &split {
            None => preview::ModuleKeys::Unchanged,
            Some(Ok(s)) => preview::ModuleKeys::Moved(&s.moved),
            Some(Err(reason)) => preview::ModuleKeys::Blocked(reason),
        },
        keys_in: match input.module_keys {
            super::modules::Writer::Legacy => preview::KeysIn::Site,
            super::modules::Writer::Core { .. } => preview::KeysIn::Files {
                network: network_in_force.as_ref(),
            },
        },
    })?;
    Some(Previewed {
        desired,
        preview,
        network: network.ok().flatten(),
        modules: split.and_then(Result::ok),
    })
}

/// Why no Apply was planned: the app's refusal codes.
#[derive(Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The inputs do not render: a bad row, document or registry.
    Invalid(&'static str),
    /// An Apply is under way.
    Busy(String),
    /// The machines cannot be written or compared (the app's `unavailable`).
    Unavailable(String),
    Noop,
}

/// The approval's identity beside the files: who, on what, from where, under
/// which policy (files.rs `Approval`).
pub struct Binding<'a> {
    pub actor: &'a str,
    pub backend_version: &'a str,
    pub epoch: &'a str,
    /// The base: the checkout's HEAD and the input files' digests.
    pub base: &'a Base,
    /// The running generation the plan was made beside.
    pub generation: &'a str,
    /// The operator's commit switch.
    pub commit: bool,
    /// When the stamp says the files were written (the app's toISOString).
    pub written_at: &'a str,
    /// The stamp's facts from the app: `{engine, config, nixos}`.
    pub facts: &'a Value,
}

/// What the plan was read against, rechecked by the host under the rebuild
/// lock before it writes a byte (host/apply.sh).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Base {
    /// The checkout's HEAD, when it could be read.
    pub head: Option<String>,
    /// sha256 of site.json and nodes.json as read, or `absent`.
    pub files: BTreeMap<&'static str, String>,
}

impl Base {
    fn revision(&self) -> String {
        let files: Vec<String> = self.files.iter().map(|(k, v)| format!("{k}={v}")).collect();
        format!(
            "{} {}",
            self.head.as_deref().unwrap_or("unknown"),
            files.join(" ")
        )
    }
}

/// One approved Apply: what it carries, the files, and the digest that binds
/// them to the binding.
pub struct Planned {
    pub changed: Vec<preview::Change>,
    pub summary: String,
    pub files: BTreeMap<&'static str, String>,
    pub digest: [u8; 32],
    /// What a door reviews: the same binding without who pressed Apply and
    /// when, so a preview and the Apply it led to have the same one
    /// (`apply.preview`'s digest, which `apply.run` requires back).
    pub review: [u8; 32],
}

/// The app's `runApply` prepare step, after its busy gate.
pub fn plan(input: &Inputs<'_>, binding: &Binding<'_>) -> Result<Planned, Refusal> {
    let Previewed {
        desired,
        preview,
        network,
        modules: split,
    } = preview(input).ok_or(Refusal::Invalid("the inputs do not compare"))?;
    if let Some(phase) = input.running {
        return Err(Refusal::Busy(format!(
            "an apply is already running ({phase})"
        )));
    }
    if let Some(reason) = preview.blocked {
        // The machines or network.json block an idle preview; the reason is
        // their entry's one field.
        return Err(Refusal::Unavailable(reason));
    }
    if preview.changed.is_empty() {
        return Err(Refusal::Noop);
    }
    // No rows carry a build object when the last managed app was removed.
    let apps = if input.records.as_array().is_some_and(Vec::is_empty)
        && input.registry.starts_with(registry::MANAGED)
    {
        registry::managed_document(Default::default())
    } else {
        registry::render(input.records)
    }
    .ok_or(Refusal::Invalid("the registry rows"))?;
    if apps != input.registry.as_bytes() {
        return Err(Refusal::Invalid("the app's apps.json is not its rows"));
    }
    let nodes_text = match input.writer {
        preview::Writer::Legacy => {
            Some(nodes::render(input.machines).ok_or(Refusal::Invalid("the machines' rows"))?)
        }
        preview::Writer::Core { .. } => None,
    };
    let site = match &split {
        None if preview.site.is_empty() => None,
        None => Some(render::site(&desired).ok_or(Refusal::Invalid("the desired site"))?),
        // The module keys' own files: site.json is written when a field of
        // its own moved, or to let the keys it still holds leave it.
        Some(s) => {
            let own = preview.site.iter().any(|f| !f.starts_with("modules."));
            let held = input.committed.is_some_and(|c| c.get("modules").is_some());
            (own || held).then(|| s.site.clone())
        }
    };
    let (modules_text, moved_network) = match split {
        Some(s) => (s.modules, s.network),
        None => (None, None),
    };
    // The move's network.json is laid over the draft's edit already.
    let network_text = moved_network.or(network.map(|n| n.render));
    let readme = render::readme(&desired).ok_or(Refusal::Invalid("the desired site"))?;
    let mut stamp_input = binding.facts.clone();
    let facts = stamp_input
        .as_object_mut()
        .ok_or(Refusal::Invalid("the stamp's facts"))?;
    facts.insert("writtenAt".into(), json!(binding.written_at));
    facts.insert(
        "writtenBy".into(),
        json!({"actor": binding.actor, "door": "apply"}),
    );
    let stamp = render::stamp(&stamp_input).ok_or(Refusal::Invalid("the stamp's facts"))?;

    let summary = preview::summary(&preview.changed);
    let rendered = Rendered {
        change: ChangeSet::Registry {
            apps: &apps,
            nodes: nodes_text.as_deref(),
        },
        site: site.as_deref(),
        network: network_text.as_deref().map(str::as_bytes),
        modules: modules_text.as_deref().map(str::as_bytes),
        readme: &readme,
        stamp: &stamp,
    };
    let mut policy = json!({
        "commit": binding.commit,
        "nodes": matches!(input.writer, preview::Writer::Core { .. }),
    });
    // Named only with the controller as their writer, so the legacy plan's
    // bytes, and its digest, are the ones 6.5.4 made.
    if matches!(input.module_keys, super::modules::Writer::Core { .. }) {
        policy["modules"] = json!(true);
    }
    let policy = serde_json::to_vec(&policy).map_err(|_| Refusal::Invalid("the policy"))?;
    let consequences = serde_json::to_vec(&json!({
        "summary": summary,
        "changed": preview.changed,
    }))
    .map_err(|_| Refusal::Invalid("the consequences"))?;
    let revision = binding.base.revision();
    let approval = |actor| Approval {
        actor,
        target: TARGET,
        backend_version: binding.backend_version,
        epoch: binding.epoch,
        revision: &revision,
        generation: binding.generation,
        policy: &policy,
        consequences: &consequences,
    };
    let digest = approval(binding.actor)
        .digest(&rendered)
        .ok_or(Refusal::Invalid("the approval"))?;
    // The stamp names the actor and the moment, and nothing a reviewer saw.
    let review = approval("review")
        .digest(&Rendered {
            stamp: b"{}",
            ..rendered
        })
        .ok_or(Refusal::Invalid("the approval"))?;

    let text = |b: &[u8]| String::from_utf8(b.to_vec()).map_err(|_| Refusal::Invalid("UTF-8"));
    let mut files = BTreeMap::from([
        ("apps.json", text(&apps)?),
        ("README.md", text(&readme)?),
        ("daedalus.json", text(&stamp)?),
    ]);
    if let Some(n) = nodes_text {
        files.insert("nodes.json", text(&n)?);
    }
    if let Some(s) = site {
        files.insert("site.json", text(&s)?);
    }
    if let Some(n) = network_text {
        files.insert("network.json", n);
    }
    if let Some(m) = modules_text {
        files.insert("modules.json", m);
    }
    Ok(Planned {
        changed: preview.changed,
        summary,
        files,
        digest,
        review,
    })
}

/// What an Apply targets: the configuration checkout, one at a time.
pub const TARGET: &str = "site.checkout";

/// The verb's payload: the app's (`{actor, summary, commit, files}`) and the
/// two fields the host rechecks under the rebuild lock: the base and the
/// operation, whose id the commit carries as a `Daedalus-Operation:` trailer.
pub fn payload(planned: &Planned, binding: &Binding<'_>, operation: &str) -> Option<String> {
    serde_json::to_string(&json!({
        "actor": binding.actor,
        "summary": planned.summary,
        "commit": binding.commit,
        "files": planned.files,
        "operation": operation,
        "base": binding.base,
    }))
    .ok()
}

#[cfg(test)]
mod tests;
