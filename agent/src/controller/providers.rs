//! Pure replay of the seven provider operations. No effect executor or
//! live dispatch here. Supply a freshly authorized registry view, never a
//! browser-supplied target address, policy revision or download URL.
use crate::{
    api::wire::{valid_node_id, ActionQuery},
    link::wire::{Capability, Hello, ProviderPin},
    node::providers::{
        ModelAction, PowerWanted, ProviderInstallParams, ProviderKind, ProviderModelParams,
        ProviderPowerParams, LEMONADE_RELEASES,
    },
};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(tag = "id", content = "input", deny_unknown_fields)]
pub enum Operation {
    #[serde(rename = "providers.load_provider_model")]
    Load {
        machine: String,
        kind: ProviderKind,
        model: String,
        pinned: bool,
        replacing: Option<String>,
    },
    #[serde(rename = "providers.unload_provider_model")]
    Unload {
        machine: String,
        kind: ProviderKind,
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

pub struct Machine<'a> {
    pub id: &'a str,
    pub approved: bool,
    pub offered: bool,
    pub revision: u64,
    pub hello: Option<&'a Hello>,
}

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
fn matches_asset(hello: &Hello, v: &str, name: &str) -> bool {
    match hello.os.as_str() {
        "windows" => name == "lemonade.msi",
        "macos" => name == format!("Lemonade-{v}-Darwin.pkg"),
        "linux" => {
            let (deb, rpm) = match hello.arch.as_str() {
                "amd64" | "x86_64" => ("amd64", "x86_64"),
                "arm64" | "aarch64" => ("arm64", "aarch64"),
                _ => return false,
            };
            let distro = hello.facts.os_name.to_ascii_lowercase();
            if distro.contains("fedora") {
                let major = hello.facts.os_version.split('.').next().unwrap_or_default();
                return !major.is_empty()
                    && major.bytes().all(|c| c.is_ascii_digit())
                    && name == format!("lemonade-server-{v}-fc{major}.{rpm}.rpm");
            }
            if !distro.contains("debian") && !distro.contains("ubuntu") {
                return false;
            }
            let Some(label) = name
                .strip_prefix(&format!("lemonade-server_{v}-"))
                .and_then(|s| s.strip_suffix(&format!("_{deb}.deb")))
            else {
                return false;
            };
            label
                .strip_prefix("debian")
                .or_else(|| label.strip_prefix("ubuntu"))
                .is_some_and(|s| s.bytes().all(|b| b.is_ascii_digit()))
        }
        _ => false,
    }
}

fn install(
    hello: &Hello,
    wanted: Option<&str>,
    release: &Release<'_>,
    request: String,
) -> Result<Effect, String> {
    let v = calendar(release.tag)?;
    let right_version = match wanted {
        Some(value) => {
            if value.len() > 64 {
                return Err("invalid requested version".into());
            }
            let tag = value.trim();
            tag.strip_prefix(['v', 'V']).unwrap_or(tag) == v
        }
        None => release.latest,
    };
    if !release.fresh || !release.stable || !right_version {
        return Err("no verified release for this request".into());
    }
    let mut matches = release
        .assets
        .iter()
        .filter(|a| matches_asset(hello, v, a.name));
    let a = matches.next().ok_or("no compatible installer")?;
    if matches.next().is_some() {
        return Err("multiple installers match this machine".into());
    }
    if a.url != format!("{LEMONADE_RELEASES}{}/{}", release.tag, a.name) {
        return Err("installer URL mismatch".into());
    }
    let sha256 = a
        .digest
        .and_then(|d| d.split_once(':'))
        .filter(|(alg, _)| alg.eq_ignore_ascii_case("sha256"))
        .ok_or("missing installer digest")?
        .1
        .to_ascii_lowercase();
    let p = ProviderInstallParams {
        kind: ProviderKind::Lemonade,
        request,
        version: release.tag.into(),
        url: a.url.into(),
        size: a.size,
        sha256,
    };
    p.check()?;
    Ok(Effect::Install(p))
}

impl Machine<'_> {
    fn connected(&self, capability: Capability) -> Result<&Hello, String> {
        self.hello
            .filter(|h| h.node_id == self.id && h.capabilities.contains(&capability))
            .ok_or_else(|| "missing current machine capability".into())
    }
}

/// The request id is generated by the controller and retained across replay.
pub fn plan(
    op: Operation,
    view: Option<&Machine<'_>>,
    request: String,
    release: Option<&Release<'_>>,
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
    let node = view
        .filter(|m| valid_node_id(&machine) && m.id == machine && m.approved)
        .ok_or("no approved machine by that id")?;
    let residency = |kind, action, model, pinned, replacing| {
        node.connected(Capability::ProvidersResidency)?;
        if !node.offered {
            return Err("that machine offers no such provider".to_owned());
        }
        let p = ProviderModelParams {
            kind,
            action,
            model,
            pinned,
            replacing,
            request: request.clone(),
        };
        p.check()?;
        Ok(Effect::Residency(p))
    };
    let effect = match op {
        Notes { .. } => unreachable!(),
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
            node.connected(Capability::ProvidersLifecycle)?;
            let p = ProviderPowerParams {
                kind: ProviderKind::Lemonade,
                request,
                wanted,
            };
            p.check()?;
            Effect::Power(p)
        }
        Install { version, .. } => install(
            node.connected(Capability::ProvidersLifecycle)?,
            version.as_deref(),
            release.ok_or("missing release")?,
            request,
        )?,
        Load {
            kind,
            model,
            pinned,
            replacing,
            ..
        } => residency(kind, ModelAction::Load, model, pinned, replacing)?,
        Unload { kind, model, .. } => residency(kind, ModelAction::Unload, model, false, None)?,
    };
    Ok(Plan::Change {
        machine,
        revision: node.revision,
        effect,
    })
}
#[cfg(test)]
mod tests;
