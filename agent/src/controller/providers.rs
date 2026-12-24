//! Pure replay of the seven provider operations. No effect executor or
//! live dispatch here. Supply a freshly authorized registry view, never a
//! browser-supplied target address, policy revision or download URL.
//!
//! What it decides is what Node decides (server/providers.ts and
//! host/providers/lifecycle.ts), in the same order and in the same words:
//! the write turns (docs/daedalus-1.0/history/6-rust/check-write-turns.sh)
//! hold the two to that. What the registry checks at delivery (a
//! connection, a capability for residency) stays the registry's.
use super::decisions::{keep_lifecycle, Step};
use crate::{
    api::wire::{valid_node_id, ActionQuery},
    link::wire::{Capability, Hello, ProviderPin},
    node::providers::{
        ModelAction, PowerWanted, ProviderInstallParams, ProviderKind, ProviderModelParams,
        ProviderPowerParams, LEMONADE_DEFAULT_PORT, LEMONADE_RELEASES,
    },
};
use serde::Deserialize;
use serde_json::{json, Map, Value};

/// The kinds a request may name (lib/providers/kinds.ts `isProviderKind`):
/// anything else is refused with the input.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Lemonade,
    Subgen,
}

/// The writes of this file, by id.
pub const OPERATIONS: &[&str] = &[
    "provider.always_on",
    "provider.install",
    "provider.power",
    "providers.load_provider_model",
    "providers.unload_provider_model",
];

#[derive(Deserialize)]
#[serde(tag = "id", content = "input", deny_unknown_fields)]
pub enum Operation {
    #[serde(rename = "providers.load_provider_model")]
    Load {
        machine: String,
        kind: Kind,
        model: String,
        pinned: bool,
        replacing: Option<String>,
    },
    #[serde(rename = "providers.unload_provider_model")]
    Unload {
        machine: String,
        kind: Kind,
        model: String,
    },
    #[serde(rename = "providers.provider_action")]
    Action { machine: String, request: String },
    #[serde(rename = "providers.provider_notes")]
    Notes { installed: Option<String> },
    #[serde(rename = "provider.install")]
    Install {
        machine: String,
        version: Option<String>,
    },
    #[serde(rename = "provider.power")]
    Power {
        machine: String,
        wanted: PowerWanted,
    },
    #[serde(rename = "provider.always_on")]
    AlwaysOn { machine: String, on: bool },
}

/// JavaScript's `.trim()` set, near enough for a field: Unicode white space.
fn blank(s: &str) -> bool {
    s.trim().is_empty()
}

impl Operation {
    /// The input of operation `id` as Node's validator reads it; `Err` is
    /// its refusal (the empty 500). Unknown keys are refused here where
    /// Node's `obj` drops them: the browser names no transport parameter.
    pub fn decode(id: &str, input: &Value) -> Result<Self, String> {
        // `absent(versionField)`: a null release is not an absent one.
        if id == "provider.install" && input.get("version") == Some(&Value::Null) {
            return Err("expected a release tag".into());
        }
        let op: Self =
            serde_json::from_value(json!({"id": id, "input": input})).map_err(|e| e.to_string())?;
        match &op {
            Self::Load {
                machine,
                model,
                replacing,
                ..
            } => {
                if blank(machine) || blank(model) || replacing.as_deref().is_some_and(blank) {
                    return Err("expected a provider and a model".into());
                }
            }
            Self::Unload { machine, model, .. } => {
                if blank(machine) || blank(model) {
                    return Err("expected a provider and a model".into());
                }
            }
            Self::Install { machine, version } => {
                if !valid_node_id(machine)
                    || version
                        .as_ref()
                        .is_some_and(|v| v.encode_utf16().count() > 64)
                {
                    return Err("expected a machine and, optionally, a release".into());
                }
            }
            Self::Power { machine, .. } | Self::AlwaysOn { machine, .. } => {
                if !valid_node_id(machine) {
                    return Err("expected a node id".into());
                }
            }
            Self::Action { .. } | Self::Notes { .. } => {}
        }
        Ok(op)
    }
}

pub struct Machine<'a> {
    pub id: &'a str,
    pub approved: bool,
    /// The box lists a provider of the kind on it (host/providers/fleet.ts
    /// `fleetProviders`, lib/repo/nodes.ts `providersOf`): every approved
    /// machine that is not a phone lists lemonade, offered to the gateway
    /// or not. Residency needs this, not the offer.
    pub listed: bool,
    pub revision: u64,
    /// Its hello since the controller started. Residency reads none: the
    /// registry refuses a verb its agent does not speak, at delivery.
    pub hello: Option<&'a Hello>,
}

#[derive(Clone, Copy)]
pub struct Asset<'a> {
    pub name: &'a str,
    pub url: &'a str,
    pub size: u64,
    pub digest: Option<&'a str>,
}
/// The release resolver supplies an exact stable release, or the latest
/// stable release only when its ordering and coverage are known.
pub struct Release<'a> {
    pub tag: &'a str,
    pub assets: &'a [Asset<'a>],
    pub fresh: bool,
    pub stable: bool,
    pub latest: bool,
}
/// One release as GitHub's release list names it.
pub struct Listed<'a> {
    pub tag: &'a str,
    pub draft: bool,
    pub prerelease: bool,
    pub assets: Vec<Asset<'a>>,
}
#[derive(Debug, PartialEq)]
pub enum Plan {
    Notes(Option<String>),
    Action(ActionQuery),
    Change {
        machine: String,
        revision: u64,
        effect: Effect,
    },
}
/// Policy changes precede dispatch. Lifecycle requests carry exactly the
/// pin or wanted state to persist. Residency never changes desired state.
#[derive(Debug, PartialEq)]
pub enum Effect {
    AlwaysOn(bool),
    Power(ProviderPowerParams),
    Install(ProviderInstallParams),
    Residency(ProviderModelParams),
}
impl Effect {
    pub fn desired_pin(&self) -> Option<ProviderPin> {
        let Self::Install(p) = self else { return None };
        Some(ProviderPin {
            version: p.version.clone(),
            url: p.url.clone(),
            size: p.size,
            sha256: p.sha256.clone(),
        })
    }

    /// What the executor does for it, in Node's order: lemonade's policy
    /// entry with the change over what is stored (`setLemonade`: then the
    /// decision's tail, then the desired set awaited, so the machine holds
    /// the policy before the verb reaches it), then the verb. `stored` is
    /// the row's `policy.providers`.
    pub fn steps(&self, machine: &str, stored: Option<&Value>) -> Vec<Step> {
        let change = match self {
            Self::AlwaysOn(on) => Some(("alwaysOn", json!(on))),
            Self::Power(p) => Some(("wanted", json!(p.wanted))),
            Self::Install(_) => Some(("pin", json!(self.desired_pin()))),
            Self::Residency(_) => None,
        };
        let mut steps = vec![];
        if let Some((key, value)) = change {
            let lemonade = stored
                .and_then(|p| p.get("lemonade"))
                .and_then(Value::as_object);
            let mut entry = Map::new();
            entry.insert(
                "port".into(),
                lemonade
                    .and_then(|l| l.get("port"))
                    .filter(|v| !v.is_null())
                    .cloned()
                    .unwrap_or(json!(LEMONADE_DEFAULT_PORT)),
            );
            entry.insert(
                "offer".into(),
                lemonade
                    .and_then(|l| l.get("offer"))
                    .filter(|v| !v.is_null())
                    .cloned()
                    .unwrap_or(json!(false)),
            );
            entry.extend(
                lemonade
                    .into_iter()
                    .flatten()
                    .map(|(k, v)| (k.clone(), v.clone())),
            );
            entry.insert(key.into(), value);
            let mut providers = stored
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            providers.insert("lemonade".into(), Value::Object(entry));
            let mut set = Map::new();
            set.insert(
                "providers".into(),
                keep_lifecycle(stored, &Value::Object(providers)),
            );
            steps.extend([
                Step::WritePolicy {
                    id: machine.into(),
                    set,
                    unset: vec![],
                },
                Step::AfterDecision,
                Step::SyncNow,
            ]);
        }
        let forward = match self {
            Self::AlwaysOn(_) => None,
            Self::Power(p) => Some((
                "nodes.provider_power",
                json!({"id": machine, "kind": p.kind, "wanted": p.wanted}),
            )),
            Self::Install(p) => Some((
                "nodes.provider_install",
                json!({"id": machine, "kind": p.kind, "version": p.version, "url": p.url,
                       "size": p.size, "sha256": p.sha256}),
            )),
            Self::Residency(p) => {
                let mut v = json!({"id": machine, "kind": p.kind, "model": p.model,
                                   "action": p.action});
                if p.action == ModelAction::Load {
                    v["pinned"] = json!(p.pinned);
                    if let Some(r) = &p.replacing {
                        v["replacing"] = json!(r);
                    }
                }
                Some(("nodes.provider_model", v))
            }
        };
        steps.extend(forward.map(|(method, params)| Step::Forward { method, params }));
        steps
    }

    /// Node's answer once the steps ran: the request the outcome is
    /// reported under, none for a policy alone.
    pub fn reply(&self) -> Value {
        let request = match self {
            Self::AlwaysOn(_) => return json!({"ok": true, "value": null}),
            Self::Power(p) => &p.request,
            Self::Install(p) => &p.request,
            Self::Residency(p) => &p.request,
        };
        json!({"ok": true, "value": request})
    }
}

/// A refusal Node answers rather than throws.
pub fn refused(reason: &str) -> Value {
    json!({"ok": false, "reason": reason})
}

fn calendar(tag: &str) -> Result<&str, String> {
    let version = tag.strip_prefix('v').ok_or("expected calendar release")?;
    let mut fields = version.split('.');
    for range in [4..=4, 1..=2, 1..=56] {
        let field = fields.next().unwrap_or_default();
        if !range.contains(&field.len()) || !field.bytes().all(|b| b.is_ascii_digit()) {
            return Err("expected calendar release".into());
        }
    }
    if fields.next().is_some() || tag.len() > 64 {
        return Err("expected calendar release".into());
    }
    Ok(version)
}

fn numeric_desc(a: &str, b: &str) -> std::cmp::Ordering {
    let n = |s: &str| -> Vec<u64> { s.split('.').map(|f| f.parse().unwrap_or(0)).collect() };
    n(b).cmp(&n(a))
}

/// `resolveLemonadeRelease`'s choice from the list (host/providers/
/// lemonade-release.ts): the stable calendar releases, newest first; the one
/// `wanted` names (`v2026.40.0` or `2026.40.0`), else the newest. `fresh`:
/// the list was read now, not served stale.
pub fn choose<'a>(
    list: Option<&'a [Listed<'a>]>,
    wanted: Option<&str>,
    fresh: bool,
) -> Result<Release<'a>, String> {
    let list = list.ok_or("GitHub did not answer for Lemonade’s releases")?;
    let mut stable: Vec<(&Listed<'_>, &str)> = list
        .iter()
        .filter(|r| !r.draft && !r.prerelease)
        .filter_map(|r| calendar(r.tag).ok().map(|v| (r, v)))
        .collect();
    stable.sort_by(|a, b| numeric_desc(a.1, b.1));
    let wanted = wanted.map(|w| {
        let w = w.trim();
        w.strip_prefix(['v', 'V']).unwrap_or(w).to_owned()
    });
    let hit = match &wanted {
        None => stable.first(),
        Some(w) => stable.iter().find(|(_, v)| v == w),
    };
    let Some(&(r, _)) = hit else {
        return Err(match wanted {
            None => "Lemonade has published no release".into(),
            Some(w) => format!("Lemonade has published no release {w}"),
        });
    };
    Ok(Release {
        tag: r.tag,
        assets: &r.assets,
        fresh,
        stable: true,
        latest: std::ptr::eq(r, stable[0].0),
    })
}

/// Whether an asset's name is the installer for a machine.
type NameTest = Box<dyn Fn(&str) -> bool>;

/// The asset's name test for this machine, or why it has none
/// (lib/providers/lemonade-release.ts `assetFor`).
fn asset_test(hello: &Hello, v: &str) -> Result<NameTest, String> {
    let v = v.to_owned();
    match hello.os.as_str() {
        "windows" => return Ok(Box::new(|n| n == "lemonade.msi")),
        "macos" => return Ok(Box::new(move |n| n == format!("Lemonade-{v}-Darwin.pkg"))),
        "linux" => {}
        os => return Err(format!("no Lemonade installer for {os}")),
    }
    let (deb, rpm) = match hello.arch.as_str() {
        "amd64" | "x86_64" => ("amd64", "x86_64"),
        "arm64" | "aarch64" => ("arm64", "aarch64"),
        arch => return Err(format!("no Lemonade package for {arch}")),
    };
    let distro = hello.facts.os_name.to_ascii_lowercase();
    if distro.contains("fedora") {
        let major = hello.facts.os_version.split('.').next().unwrap_or_default();
        if major.is_empty() || !major.bytes().all(|c| c.is_ascii_digit()) {
            return Err("the machine names no Fedora release".into());
        }
        let name = format!("lemonade-server-{v}-fc{major}.{rpm}.rpm");
        return Ok(Box::new(move |n| n == name));
    }
    if !distro.contains("debian") && !distro.contains("ubuntu") {
        let named = &hello.facts.os_name;
        return Err(format!(
            "no Lemonade package for {}",
            if named.is_empty() {
                "an unnamed distribution"
            } else {
                named
            }
        ));
    }
    let (head, tail) = (format!("lemonade-server_{v}-"), format!("_{deb}.deb"));
    Ok(Box::new(move |n| {
        n.strip_prefix(&head)
            .and_then(|s| s.strip_suffix(&tail))
            .and_then(|l| {
                l.strip_prefix("debian")
                    .or_else(|| l.strip_prefix("ubuntu"))
            })
            .is_some_and(|s| s.bytes().all(|b| b.is_ascii_digit()))
    }))
}

fn install(
    hello: &Hello,
    wanted: Option<&str>,
    release: &Release<'_>,
    request: String,
) -> Result<Effect, String> {
    let tag = release.tag;
    let v = calendar(tag).map_err(|_| format!("{tag} is not a release tag"))?;
    let right_version = match wanted {
        Some(value) => {
            let w = value.trim();
            w.strip_prefix(['v', 'V']).unwrap_or(w) == v
        }
        None => release.latest,
    };
    if !release.fresh || !release.stable || !right_version {
        return Err("no verified release for this request".into());
    }
    let test = asset_test(hello, v)?;
    let mut matches = release.assets.iter().filter(|a| test(a.name));
    let a = matches
        .next()
        .ok_or_else(|| format!("{tag} has no installer for this machine"))?;
    if matches.next().is_some() {
        return Err("multiple installers match this machine".into());
    }
    if a.url != format!("{LEMONADE_RELEASES}{tag}/{}", a.name) {
        return Err(format!(
            "the URL is not one of {tag}'s assets matching the installer name"
        ));
    }
    let sha256 = a
        .digest
        .and_then(|d| d.split_once(':'))
        .filter(|(alg, hex)| {
            alg.eq_ignore_ascii_case("sha256")
                && hex.len() == 64
                && hex.bytes().all(|b| b.is_ascii_hexdigit())
        })
        .ok_or_else(|| {
            format!(
                "{} carries no SHA-256 digest; an installer that cannot be checked is not installed",
                a.name
            )
        })?
        .1
        .to_ascii_lowercase();
    let p = ProviderInstallParams {
        kind: ProviderKind::Lemonade,
        request,
        version: tag.into(),
        url: a.url.into(),
        size: a.size,
        sha256,
    };
    p.check()?;
    Ok(Effect::Install(p))
}

impl Machine<'_> {
    /// `lifecycleHello`: its agent said hello since the controller started,
    /// and speaks install and power.
    fn lifecycle(&self) -> Result<&Hello, String> {
        let hello = self
            .hello
            .filter(|h| h.node_id == self.id)
            .ok_or("the machine has not connected since the controller started")?;
        if !hello.capabilities.contains(&Capability::ProvidersLifecycle) {
            return Err("its agent predates install and power; update the agent first".into());
        }
        Ok(hello)
    }
}

/// The plan, or the reason Node answers (`refused`). The request id is
/// generated by the controller and retained across replay. `release` is
/// `choose`'s answer, asked only for an install.
pub fn plan(
    op: Operation,
    view: Option<&Machine<'_>>,
    request: String,
    release: Option<Result<Release<'_>, String>>,
) -> Result<Plan, String> {
    use Operation::*;
    let machine = match &op {
        Notes { installed } => {
            if installed.as_ref().is_some_and(|s| s.len() > 64) {
                return Err("invalid installed version".into());
            }
            return Ok(Plan::Notes(installed.clone()));
        }
        Install { machine, .. }
        | Power { machine, .. }
        | AlwaysOn { machine, .. }
        | Load { machine, .. }
        | Unload { machine, .. }
        | Action { machine, .. } => machine.clone(),
    };
    let found = view.filter(|m| valid_node_id(&machine) && m.id == machine);
    // `checked`: the kind first, then whether the box lists it there.
    let residency = |kind: Kind, action, model, pinned, replacing| {
        if kind != Kind::Lemonade {
            return Err("a subgen provider does not load models on request".to_owned());
        }
        let node = found
            .filter(|m| m.approved && m.listed)
            .ok_or("that machine offers no such provider")?;
        let p = ProviderModelParams {
            kind: ProviderKind::Lemonade,
            action,
            model,
            pinned,
            replacing,
            request: request.clone(),
        };
        p.check()?;
        Ok((node, Effect::Residency(p)))
    };
    let (node, effect) = match op {
        Notes { .. } => unreachable!(),
        Load {
            kind,
            model,
            pinned,
            replacing,
            ..
        } => residency(kind, ModelAction::Load, model, pinned, replacing)?,
        Unload { kind, model, .. } => residency(kind, ModelAction::Unload, model, false, None)?,
        op => {
            let node = found
                .filter(|m| m.approved)
                .ok_or("no approved machine by that id")?;
            let effect = match op {
                Action { request, .. } => {
                    if !valid_node_id(&request) {
                        return Err("invalid action id".into());
                    }
                    return Ok(Plan::Action(ActionQuery {
                        node: Some(machine),
                        request,
                    }));
                }
                AlwaysOn { on, .. } => Effect::AlwaysOn(on),
                Power { wanted, .. } => {
                    node.lifecycle()?;
                    let p = ProviderPowerParams {
                        kind: ProviderKind::Lemonade,
                        request,
                        wanted,
                    };
                    p.check()?;
                    Effect::Power(p)
                }
                Install { version, .. } => {
                    let hello = node.lifecycle()?;
                    let release = release.ok_or("missing release")??;
                    install(hello, version.as_deref(), &release, request)?
                }
                Notes { .. } | Load { .. } | Unload { .. } => unreachable!(),
            };
            (node, effect)
        }
    };
    Ok(Plan::Change {
        machine,
        revision: node.revision,
        effect,
    })
}
#[cfg(test)]
mod tests;
