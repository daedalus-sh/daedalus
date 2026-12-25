//! Site preview uses decoded values before rendering sorts or deduplicates
//! arrays. Keys in a map have no order. The result follows the existing UI.
use super::{decode_site, nodes, registry, Player, Site, Value, Web};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

mod labels;

/// Report only editable field names. No access, validation of business
/// rules or authority to replace a file is implied by this comparison.
pub fn changes(committed: &Value, desired: &Value) -> Option<Vec<&'static str>> {
    Some(fields(&decode_site(committed)?, &decode_site(desired)?))
}

fn fields(a: &Site, b: &Site) -> Vec<&'static str> {
    moves(a, b).into_iter().map(|(name, _)| name).collect()
}

/// A changed field, and its values where they are plain.
pub(super) type Moved = (&'static str, Option<(String, String)>);

fn moves(a: &Site, b: &Site) -> Vec<Moved> {
    let mut changed = Vec::new();
    macro_rules! compare {
        ($label:literal, $($part:ident).+) => {
            if a.$($part).+ != b.$($part).+ {
                changed.push(($label, said(&a.$($part).+, &b.$($part).+)));
            }
        };
    }
    compare!("identity.baseDomain", identity.base_domain);
    compare!("identity.controlPlane", identity.labels.control_plane);
    compare!(
        "identity.controlPlanePrevious",
        identity.labels.control_plane_previous
    );
    compare!("identity.timezone", identity.timezone);
    compare!("network.lanIp", network.lan_ip);
    compare!("network.interface", network.interface);
    compare!("network.gateway", network.gateway);
    compare!("network.wanHost", network.wan_host);
    compare!("network.dhcp.active", network.dhcp.active);
    compare!("network.dhcp.router", network.dhcp.router);
    compare!("network.dhcp.start", network.dhcp.start);
    compare!("network.dhcp.end", network.dhcp.end);
    compare!("network.dhcp.leaseTime", network.dhcp.lease_time);
    compare!("network.dnsUpstreams", network.dns_upstreams);
    compare!("network.dailyResetAt", network.daily_reset_at);
    compare!("mail.sender", mail.sender);
    compare!("mail.alertTo", mail.alert_to);
    compare!("cloudflare.zoneId", cloudflare.zone_id);
    compare!("developer.engineOverride", developer.engine_override);
    compare!("oidc.issuer", oidc.issuer);
    compare!("oidc.clientId", oidc.client_id);
    compare!("oidc.name", oidc.name);
    compare!("commits.author", commits.author);
    // These five have words of their own: without any, nothing changed. An order or a name
    // GitHub or the game's maker owns is not a change.
    for field in labels::WORDED {
        if !labels::words(field, a, b).is_empty() {
            changed.push((field, None));
        }
    }
    changed
}

/// Both values of a changed field in the bar's words, or None when they are not plain ones.
pub(super) fn said(from: &impl Serialize, to: &impl Serialize) -> Option<(String, String)> {
    fn word(v: &Value) -> Option<String> {
        Some(match v {
            Value::Null => "none".into(),
            Value::Bool(on) => if *on { "on" } else { "off" }.into(),
            Value::Number(n) => match n.as_f64() {
                Some(f) if f.fract() == 0.0 => format!("{f:.0}"),
                _ => n.to_string(),
            },
            Value::String(s) if s.is_empty() => "none".into(),
            Value::String(s) => s.clone(),
            Value::Array(all) if all.is_empty() => "none".into(),
            Value::Array(all) => all.iter().map(word).collect::<Option<Vec<_>>>()?.join(", "),
            Value::Object(_) => return None,
        })
    }
    let word = |v: serde_json::Result<Value>| word(&v.ok()?);
    Some((
        word(serde_json::to_value(from))?,
        word(serde_json::to_value(to))?,
    ))
}

fn plain(moved: Vec<Moved>) -> Vec<Move> {
    moved
        .into_iter()
        .filter_map(|(field, values)| {
            let (from, to) = values?;
            Some(Move {
                field: field.into(),
                from,
                to,
            })
        })
        .collect()
}

/// The one field of an app the next Apply takes off the server.
pub const REMOVED: &str = "removed";

/// The commit subject's words for what an Apply carries (the app's `summarise`).
pub fn summary(changes: &[Change]) -> String {
    match changes {
        [] => "no-op re-export".into(),
        [one] if matches!(one.name.as_str(), "site" | "nodes" | "network") => one.fields.join(", "),
        [one] => format!("{}: {}", one.name, one.fields.join(", ")),
        many => format!(
            "{} apps updated ({})",
            many.len(),
            many.iter()
                .map(|c| c.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

/// A read error is distinct from confirmed absence, including on empty sites.
#[derive(Clone, Copy)]
pub enum NodesFile<'a> {
    Missing,
    Read(&'a [u8]),
    Unreadable,
}

/// Resolved inputs to the comparison. App rows use the registry renderer's
/// projection. The adapter supplies only names for the separate secrets diff.
/// A missing site means no committed baseline, as in siteEdit. Invalid
/// documents and failed reads must never be passed as an absent baseline.
pub struct Snapshot<'a> {
    pub committed: Option<&'a Value>,
    pub desired: &'a Value,
    pub records: &'a Value,
    pub manifest: &'a Value,
    pub secrets_moved: &'a BTreeSet<String>,
    pub machines: &'a Value,
    pub nodes_file: NodesFile<'a>,
    pub built: Built<'a>,
    /// Phase from an already reconciled running status, None otherwise.
    pub running: Option<&'a str>,
    /// `modules.json` as committed, or None when there is none: the rosters
    /// and hidden lists its module settings hold are what a change on the
    /// bar is worded against where site.json is silent.
    pub modules: Option<&'a Value>,
    /// The draft's network.json edit, already laid over the committed file
    /// (`apply::network::plan`): nothing, the planned file, or why it cannot
    /// be planned.
    pub network: Network<'a>,
    /// The module keys (`apply::modules`): the moves of the keys site.json still holds, or why
    /// they cannot be planned.
    pub module_keys: ModuleKeys<'a>,
    /// `network.json` as committed, None when there is none. Where the
    /// document is silent, `modules.json`'s switches and labels and this
    /// file's reach are in force, as the build reads them, and the comparison
    /// is of what is in force: a draft that still holds a key with the value
    /// its own file has is no change.
    pub network_file: Option<&'a Value>,
}

/// The modules.json entry on the bar.
#[derive(Clone, Copy)]
pub enum ModuleKeys<'a> {
    /// The words of each key site.json holds, moving to its own file.
    Moved(&'a [String]),
    Blocked(&'static str),
}

/// The network.json entry on the bar.
#[derive(Clone, Copy)]
pub enum Network<'a> {
    Unchanged,
    Planned(&'a crate::apply::network::Planned),
    Blocked(&'static str),
}

/// The nodes.json the running generation was built from, which the committed
/// file is measured against (the controller commits it, never an Apply): its
/// digest (None when there was none), its machines and its model bindings
/// (None when not known: a binding change is then only "model bindings"), as
/// the export holds them.
#[derive(Clone, Copy)]
pub struct Built<'a> {
    pub sha: Option<&'a str>,
    pub nodes: &'a Value,
    pub bindings: Option<&'a Value>,
}

/// One value an Apply moves, as the bar shows it.
#[derive(Clone, Serialize)]
pub struct Move {
    pub field: String,
    pub from: String,
    pub to: String,
}

#[derive(Serialize)]
pub struct Change {
    pub name: String,
    pub fields: Vec<String>,
    /// Of `fields`, those with a plain value.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub moves: Vec<Move>,
}

/// The public Apply preview. The browser bar uses just changed, plus the
/// separately read status. Do not log previews or use them as write authority.
#[derive(Serialize)]
pub struct Preview {
    pub changed: Vec<Change>,
    pub site: Vec<&'static str>,
    pub blocked: Option<String>,
}

const UNREADABLE: &str = "Cannot read nodes.json. Check file access before applying.";
const PENDING: &str = "nodes.json does not hold the machines yet: your home commits it after each change. Try again in a moment.";
const INVALID: &str =
    "Invalid or unsupported nodes.json. Check the file and engine version before applying.";

/// What is in force where the document is silent (platform/site.nix): a
/// module's roster and hidden list from its settings in `modules.json`,
/// read as the app reads them (core/site/module-settings.ts): a value that
/// does not decode is skipped.
fn in_force(site: &mut Site, modules: Option<&Value>) {
    let Some(all) = modules
        .and_then(|m| m.get("modules"))
        .and_then(Value::as_object)
    else {
        return;
    };
    for (id, entry) in all {
        let settings = &entry["settings"];
        if let Some(Ok(players)) = settings.get("players").map(Vec::<Player>::deserialize) {
            site.modules.players.entry(id.clone()).or_insert(players);
        }
        if let Some(Ok(roots)) = settings
            .get("hiddenProjects")
            .map(Vec::<String>::deserialize)
        {
            site.modules
                .hidden_projects
                .entry(id.clone())
                .or_insert(roots);
        }
    }
}

/// The switches and the web entries in force where the document is silent,
/// with the module keys in their own files: a module's `enabled` and its
/// `settings.label` in `modules.json`, and an app's `reach` in
/// `network.json` (`public` or `home`). A web entry the document holds is
/// whole: its nulls are the operator's "back to the host's word"
/// (`apply::modules`), so nothing is filled into it.
fn held(site: &mut Site, modules: Option<&Value>, network: Option<&Value>) {
    let all = modules
        .and_then(|m| m.get("modules"))
        .and_then(Value::as_object);
    let reach = network
        .and_then(|n| n.pointer("/overrides/http"))
        .and_then(Value::as_object);
    let mut web: BTreeMap<String, Web> = BTreeMap::new();
    for (id, entry) in all.into_iter().flatten() {
        if let Some(on) = entry.get("enabled").and_then(Value::as_bool) {
            site.modules.enabled.entry(id.clone()).or_insert(on);
        }
        if let Some(label) = entry.pointer("/settings/label").and_then(Value::as_str) {
            web.entry(id.clone()).or_default().label = Some(label.into());
        }
    }
    for (app, row) in reach.into_iter().flatten() {
        let public = match row.get("reach").and_then(Value::as_str) {
            Some("public") => true,
            Some("home") => false,
            _ => continue,
        };
        web.entry(app.clone()).or_default().public = Some(public);
    }
    for (app, w) in web {
        site.modules.web.entry(app).or_insert(w);
    }
}

/// None means the comparison failed. Do not substitute an empty preview.
pub fn apply(input: Snapshot<'_>) -> Option<Preview> {
    let mut manifest = BTreeMap::new();
    for entry in input.manifest.as_array()? {
        let name = entry["name"].as_str()?;
        if manifest.insert(name, entry).is_some() {
            return None;
        }
    }
    let mut changed = Vec::new();
    let mut seen = BTreeSet::new();
    for row in input.records.as_array()? {
        if row["managedInNix"].as_bool()? {
            continue;
        }
        let name = row["name"].as_str()?;
        if name.is_empty() || !seen.insert(name) {
            return None;
        }
        let fields = registry::moves(
            row,
            manifest.get(name).copied(),
            input.secrets_moved.contains(name),
        )?;
        if !fields.is_empty() {
            changed.push(Change {
                name: name.into(),
                fields: fields.iter().map(|(name, _)| (*name).into()).collect(),
                moves: plain(fields),
            });
        }
    }

    // An app taken out of the register runs until an Apply. One still waiting for its first image
    // was never built.
    for (name, entry) in &manifest {
        if entry["managedInNix"] == true || entry["awaitingImage"] == true || seen.contains(name) {
            continue;
        }
        changed.push(Change {
            name: (*name).into(),
            fields: vec![REMOVED.into()],
            moves: vec![],
        });
    }

    let mut after = decode_site(input.desired)?;
    let mut site = Vec::new();
    if let Some(committed) = input.committed {
        let mut before = decode_site(committed)?;
        for s in [&mut before, &mut after] {
            held(s, input.modules, input.network_file);
            in_force(s, input.modules);
        }
        site = fields(&before, &after);
        if !site.is_empty() {
            changed.push(Change {
                name: "site".into(),
                fields: labels::bar(&before, &after, &site),
                moves: plain(moves(&before, &after)),
            });
        }
    }

    let net_warning = match input.network {
        Network::Unchanged => None,
        Network::Planned(p) => {
            changed.push(Change {
                name: crate::apply::network::NAME.into(),
                fields: p.fields.clone(),
                moves: vec![],
            });
            None
        }
        Network::Blocked(reason) => {
            changed.push(Change {
                name: crate::apply::network::NAME.into(),
                fields: vec![reason.into()],
                moves: vec![],
            });
            Some(reason)
        }
    };

    let mod_warning = match input.module_keys {
        ModuleKeys::Moved([]) => None,
        ModuleKeys::Moved(words) => {
            changed.push(Change {
                name: crate::apply::modules::NAME.into(),
                fields: words.to_vec(),
                moves: vec![],
            });
            None
        }
        ModuleKeys::Blocked(reason) => {
            changed.push(Change {
                name: crate::apply::modules::NAME.into(),
                fields: vec![reason.into()],
                moves: vec![],
            });
            Some(reason)
        }
    };

    let file = match input.nodes_file {
        NodesFile::Read(bytes) => Some(bytes),
        NodesFile::Missing | NodesFile::Unreadable => None,
    };
    // Err(None): the rows themselves are bad, and nothing is compared.
    let comparison = nodes::compare_built(
        input.machines,
        file,
        input.built.sha,
        input.built.nodes,
        input.built.bindings,
    )
    .map_err(|e| match e {
        nodes::Core::Desired => None,
        nodes::Core::Pending => Some(PENDING),
        nodes::Core::Built => Some(INVALID),
    });
    let warning = match comparison {
        Err(None) => return None,
        _ if matches!(input.nodes_file, NodesFile::Unreadable) => Some(UNREADABLE),
        Err(Some(reason)) => Some(reason),
        Ok(diff) => {
            if diff.changed {
                changed.push(Change {
                    name: "nodes".into(),
                    fields: diff.fields,
                    moves: vec![],
                });
            }
            None
        }
    };
    if let Some(reason) = warning {
        changed.push(Change {
            name: "nodes".into(),
            fields: vec![reason.into()],
            moves: vec![],
        });
    }
    // Only echo known host phases. Never expose arbitrary status text.
    let blocked = match input.running {
        Some(
            phase @ ("" | "waiting" | "validating" | "writing" | "committing" | "building"
            | "switching" | "testing" | "pushing" | "rebuilding"),
        ) => Some(format!("an apply is already running ({phase})")),
        Some(_) => Some("an apply is already running".into()),
        None => warning.or(net_warning).or(mod_warning).map(String::from),
    };
    Some(Preview {
        changed,
        site,
        blocked,
    })
}

/// A Settings edit drops an empty draft using the same effective fields
/// the Apply bar compares, even when module keys moved out of site.json.
pub fn unchanged_site(
    before: &Value,
    after: &Value,
    modules: Option<&Value>,
    network: Option<&Value>,
) -> Option<bool> {
    let mut before = decode_site(before)?;
    let mut after = decode_site(after)?;
    for site in [&mut before, &mut after] {
        held(site, modules, network);
        in_force(site, modules);
    }
    Some(fields(&before, &after).is_empty())
}
