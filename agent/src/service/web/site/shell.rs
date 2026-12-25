//! The document shell's reads (Daedalus 1.0, wave 6.5.6): `modules.
//! active_modules`, `shell.shell`, `shell.palette` and `shell.rail_badges`
//! (ui/src/server/{modules,shell}.ts, host/rail-badges.ts).
//!
//! The rail is drawn from the UI's module manifests (src/modules/*/
//! manifest.ts). They are data, so the controller holds them as JSON,
//! `modules-manifest.json` beside this file, in rail order; the app's test
//! `lib/modules/manifest-export.test.ts` fails when a manifest and the copy
//! differ. Which nix modules the box runs is the `modules.json` export, read
//! as `makeCtx` reads it: an id it does not name is absent, and an export
//! that does not decode names none.
//!
//! The rail's dots are the controller's already (`daily/status.rs`, which
//! filled Node's facts): this hands that renderer the facts Node's handler
//! gathered, the active manifests, the VPN tunnels and the AI row's Lemonade
//! verdict (`lemonadeStatus`, host/providers/status.ts).
use super::super::deploy::{reads::registered_app_names, site_state::relay_host};
use super::super::machines::call;
use super::super::nodes::{machine_nodes_entry, rows};
use super::super::operations::{ignored, output, Context, OpError, Reply};
use super::super::reports::stringify;
use super::{engine_override_entry, site_entry, theme_entry, Boxed};
use crate::api::wire::{ApiRequest, NodeGet, NodeId};
use daedalus_deploy::ojson::OJson as J;
use serde_json::{value::RawValue, Value};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::OnceLock;

const MANIFESTS: &str = include_str!("modules-manifest.json");
/// `STALE_MS` (host/providers/read.ts): a providers document older is not current.
const STALE_MS: i64 = 5 * 60_000;

fn manifests() -> &'static [J] {
    static PARSED: OnceLock<Vec<J>> = OnceLock::new();
    PARSED.get_or_init(|| serde_json::from_str(MANIFESTS).unwrap_or_default())
}

fn raw(text: String) -> Reply {
    RawValue::from_string(text).map_err(|_| OpError::Failed)
}

fn set(obj: &mut J, key: &str, value: J) {
    if let J::Object(pairs) = obj {
        match pairs.iter_mut().find(|(k, _)| k == key) {
            Some(slot) => slot.1 = value,
            None => pairs.push((key.to_owned(), value)),
        }
    }
}

/// `nixModulesOf`.
fn nix_of(tab: &J) -> Vec<&str> {
    match tab.get("nix") {
        Some(J::String(s)) => vec![s.as_str()],
        Some(J::Array(a)) => a
            .iter()
            .filter_map(|v| match v {
                J::String(s) => Some(s.as_str()),
                _ => None,
            })
            .collect(),
        _ => vec![],
    }
}

/// `relayProvider` (lib/mail-providers.ts): the relay tab's face by host.
fn relay_face(host: Option<&str>) -> Option<(&'static str, &'static str)> {
    match super::switches::js_trim(host?).to_lowercase().as_str() {
        "smtp.gmail.com" | "smtp.googlemail.com" => Some(("Gmail", "/icon-gmail.svg")),
        "smtp.protonmail.ch" => Some(("Proton Mail", "/icon-proton-mail.svg")),
        _ => None,
    }
}

/// `activeModules(MODULES, state, faces)` (lib/modules/active.ts).
fn active(state: &Option<BTreeMap<String, bool>>, relay: Option<(&str, &str)>) -> Vec<J> {
    let of = |id: &str| match state.as_ref().and_then(|s| s.get(id)) {
        None => "absent",
        Some(true) => "on",
        Some(false) => "off",
    };
    manifests()
        .iter()
        .filter_map(|m| {
            let tabs: Vec<J> = match m.get("tabs") {
                Some(J::Array(t)) => t,
                _ => return None,
            }
            .iter()
            .filter_map(|t| {
                let mut named = t.clone();
                if let (Some(J::String(b)), Some((label, logo))) = (t.get("brand"), relay) {
                    if b == "mail-relay" {
                        set(&mut named, "label", J::str(label));
                        set(&mut named, "logo", J::str(logo));
                    }
                }
                let nix = nix_of(t);
                if nix.is_empty() {
                    return Some(named);
                }
                let states: Vec<&str> = nix.iter().map(|n| of(n)).collect();
                if states.iter().all(|s| *s == "absent") {
                    return None;
                }
                if !states.contains(&"on") {
                    set(&mut named, "off", J::Bool(true));
                }
                Some(named)
            })
            .collect();
            if tabs.is_empty() {
                return None;
            }
            let mut out = m.clone();
            set(&mut out, "tabs", J::Array(tabs));
            Some(out)
        })
        .collect()
}

async fn running(export: Option<&Path>) -> Option<BTreeMap<String, bool>> {
    let path = export?.join("modules.json");
    super::super::feeds::snapshot(&path, None, super::switches::decode_running).await
}

async fn active_modules(ctx: &Context) -> Vec<J> {
    let state = running(ctx.export.as_deref()).await;
    let host = relay_host(ctx.export.as_deref());
    active(&state, relay_face(host.as_deref()))
}

/// `modules.active_modules` (`fetchActiveModules`).
pub(in crate::service::web) fn active_modules_entry(ctx: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        ignored(input);
        raw(J::Array(active_modules(ctx).await).compact())
    })
}

/// `shell.shell` (`fetchShell`): `{ theme, modules, site, engineOverride,
/// computer }`, the last this computer's own name.
pub(in crate::service::web) fn shell_entry(ctx: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        ignored(input);
        let (theme, modules, site, engine) = tokio::join!(
            theme_entry(ctx, Value::Null),
            active_modules(ctx),
            site_entry(ctx, Value::Null),
            engine_override_entry(ctx, Value::Null),
        );
        raw(format!(
            "{{\"theme\":{},\"modules\":{},\"site\":{},\"engineOverride\":{},\"computer\":{}}}",
            theme?.get(),
            J::Array(modules).compact(),
            site?.get(),
            engine?.get(),
            Value::String(crate::core::facts::hostname())
        ))
    })
}

/// `shell.palette` (`fetchPaletteFn`): the apps by name, the approved
/// machines, `{ id, name }`, and the streams the log viewer reads. The apps are Node's `registeredAppNames`: the
/// APPLIED registry (`/export/applied.json`) in `localeCompare` order, not
/// the ledger's copy, which also holds an app saved and not yet applied.
pub(in crate::service::web) fn palette_entry(ctx: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        ignored(input);
        let names = tokio::task::spawn_blocking(registered_app_names)
            .await
            .map_err(|_| OpError::Failed)??;
        let apps = J::Array(names.into_iter().map(J::String).collect()).compact();
        // What the log viewer may read is every service, helper and unit there is a line of.
        let logs = std::env::var("DAEDALUS_VIEWER_SOURCES").unwrap_or_else(|_| "[]".into());
        let logs: Value = serde_json::from_str(&logs).map_err(|_| OpError::Failed)?;
        let nodes: Value = serde_json::from_str(machine_nodes_entry(ctx, Value::Null).await?.get())
            .map_err(|_| OpError::Failed)?;
        let machines: Vec<J> = nodes
            .as_array()
            .ok_or(OpError::Failed)?
            .iter()
            .map(|n| {
                J::obj(vec![
                    ("id", J::from(&n["id"])),
                    ("name", J::from(&n["name"])),
                ])
            })
            .collect();
        raw(format!(
            "{{\"apps\":{},\"machines\":{},\"logs\":{}}}",
            apps,
            J::Array(machines).compact(),
            logs
        ))
    })
}

// ── shell.rail_badges ───────────────────────────────────────────────────────

/// The status renderer's module facts (`withStatusInputs`).
fn status_modules(active: &[J]) -> (Value, bool) {
    let text = |v: Option<&J>| match v {
        Some(J::String(s)) => Value::String(s.clone()),
        _ => Value::Null,
    };
    let mut vpn = false;
    let modules = active
        .iter()
        .map(|m| {
            let tabs: Vec<Value> = match m.get("tabs") {
                Some(J::Array(t)) => t.as_slice(),
                _ => &[],
            }
            .iter()
            .map(|t| {
                let health = text(t.get("health"));
                vpn |= health == "vpn-egress";
                let probes = match (t.get("probes"), t.get("probe")) {
                    (Some(p), _) => p.value(),
                    (None, Some(p)) => Value::Array(vec![p.value()]),
                    (None, None) => Value::Array(vec![]),
                };
                serde_json::json!({
                    "id": text(t.get("id")),
                    "label": text(t.get("label")),
                    "off": t.get("off") == Some(&J::Bool(true)),
                    "health": health,
                    "probes": probes,
                })
            })
            .collect();
            serde_json::json!({ "id": text(m.get("id")), "tabs": tabs })
        })
        .collect();
    (Value::Array(modules), vpn)
}

/// `publishingFacts().vpnEgress`, the three names the dot checks: none when
/// the export does not decode, as the app's fallback.
async fn tunnels(export: Option<&Path>) -> Value {
    let Some(dir) = export else {
        return Value::Array(vec![]);
    };
    let decoded = super::super::feeds::snapshot(&dir.join("publishing.json"), Some(&[1.0]), |v| {
        vpn_rows(v?.get("vpnEgress"))
    })
    .await;
    Value::Array(decoded.unwrap_or_default())
}

/// `vpnEgress` (lib/contract/vpn-egress.ts): each row's shape and its
/// control endpoint, which the app refuses the whole export over.
pub(super) fn vpn_rows(v: Option<&Value>) -> Option<Vec<Value>> {
    let Some(v) = v else {
        return Some(vec![]);
    };
    v.as_array()?
        .iter()
        .map(|r| {
            let r = r.as_object()?;
            let s = |k: &str| r.get(k)?.as_str().map(str::to_owned);
            let (container, exporter, job) = (s("container")?, s("exporter")?, s("job")?);
            for k in ["subject", "provider", "keyExpiry", "runbook"] {
                if r.get(k).is_some_and(|x| !x.is_string()) {
                    return None;
                }
            }
            if r.get("portForwarding").is_some_and(|x| !x.is_boolean()) {
                return None;
            }
            if let Some(t) = r.get("tenants") {
                if !t.as_array()?.iter().all(Value::is_string) {
                    return None;
                }
            }
            let port = match r.get("controlPort") {
                None => None,
                Some(p) => Some(p.as_i64()?),
            };
            if port.is_some_and(|p| !(1..=65535).contains(&p)) {
                return None;
            }
            match r.get("controlEndpoint") {
                Some(e) => {
                    let e = e.as_object()?;
                    let int = |k: &str| e.get(k)?.as_i64();
                    let host = e.get("host")?.as_str()?;
                    let named = host.len() <= 63
                        && host.starts_with(|c: char| c.is_ascii_lowercase())
                        && host
                            .chars()
                            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
                    if e.get("transport")?.as_str()? != "bridge"
                        || int("version")? != 2
                        || host != container
                        || !named
                        || int("port")? != 8000
                    {
                        return None;
                    }
                }
                None => {
                    port?;
                }
            }
            Some(serde_json::json!({ "job": job, "exporter": exporter, "container": container }))
        })
        .collect()
}

/// JavaScript truthiness, for the agent's report fields.
fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|f| f != 0.0 && !f.is_nan()),
        Some(Value::String(s)) => !s.is_empty(),
        Some(_) => true,
    }
}

/// `x ?? null` for a `'start' | 'stop'` word.
fn word(v: Option<&Value>) -> Option<String> {
    v.and_then(Value::as_str).map(str::to_owned)
}

struct Facts {
    name: String,
    offered: bool,
    current: bool,
    report: Option<Report>,
    wanted: Option<String>,
    pinned: bool,
    update: bool,
}
struct Report {
    running: bool,
    install: &'static str,
    no_user_session: bool,
    manual_off: bool,
    wanted: Option<String>,
}

/// One machine's `verdict` (lib/providers/lemonade-status.ts).
fn verdict(f: &Facts) -> Option<(u8, Option<&'static str>)> {
    let (ok, warn, bad) = (0, 1, 2);
    let wanted = f
        .report
        .as_ref()
        .and_then(|r| r.wanted.clone())
        .or_else(|| f.wanted.clone());
    if !f.offered && wanted.is_none() && !f.pinned {
        return None;
    }
    if f.report.is_none() && wanted.is_none() && !f.pinned {
        return None;
    }
    if !f.current {
        return Some((warn, Some("no current report")));
    }
    let Some(r) = &f.report else {
        return Some(if wanted.as_deref() == Some("start") {
            (bad, Some("wanted, not installed"))
        } else {
            (warn, Some("pinned, not installed"))
        });
    };
    if r.no_user_session {
        return Some((warn, Some("nobody is logged on")));
    }
    if r.manual_off {
        return Some((warn, Some("quit by its user")));
    }
    if wanted.as_deref() == Some("start") && !r.running {
        return Some((bad, Some("wanted, not running")));
    }
    if r.install == "unreported" {
        return Some((
            warn,
            Some("its agent is too old to report the install; update the agent"),
        ));
    }
    if r.install == "none" {
        return Some((warn, Some("an install the agent cannot manage")));
    }
    if f.update {
        return Some((warn, Some("an update is available")));
    }
    Some((ok, None))
}

/// `lemonadeDot` worded as the AI row's producer words it, or None.
fn lemonade_badge(machines: &[Facts]) -> Option<Value> {
    let mut tone: Option<u8> = None;
    let mut reasons = Vec::new();
    for f in machines {
        let Some((t, reason)) = verdict(f) else {
            continue;
        };
        if tone.is_none_or(|have| t > have) {
            tone = Some(t);
        }
        if let Some(r) = reason {
            reasons.push(format!("{}: {r}", f.name));
        }
    }
    let tone = ["ok", "warn", "bad"][usize::from(tone?)];
    let label = if reasons.is_empty() {
        "Lemonade runs wherever it is wanted".to_owned()
    } else {
        format!("Lemonade: {}", reasons.join("; "))
    };
    Some(serde_json::json!({ "tone": tone, "label": label }))
}

async fn answer_of(request: ApiRequest) -> Result<Option<Value>, OpError> {
    Ok(match call(request).await? {
        Ok(raw) => serde_json::from_str(raw.get()).ok(),
        Err(_) => None,
    })
}

/// `lemonadeUpdate(version).behind > 0`: the feed reader's gap; a reader
/// that does not answer is no update, as GitHub not answering is to the app.
async fn behind(ctx: &Context, version: &str) -> bool {
    use daedalus_queries::release::wire::{Request, VendorQuery, VersionGap};
    let Some(socket) = ctx.feeds.as_deref() else {
        return false;
    };
    let request = Request::Vendor(VendorQuery::Lemonade {
        installed: Some(version.to_owned()),
    });
    super::super::feeds::ask::<VersionGap>(socket, &request)
        .await
        .is_some_and(|gap| !gap.behind.is_empty())
}

/// `lemonadeFacts(ctx)`: every approved machine.
async fn lemonade_facts(ctx: &Context) -> Result<Vec<Facts>, OpError> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    let mut out = Vec::new();
    for n in rows().await?.into_iter().filter(|n| n.state == "approved") {
        let policy: Value =
            serde_json::from_str(&stringify(Some(&n.policy))).unwrap_or(Value::Null);
        let (answer, detail) = tokio::join!(
            answer_of(ApiRequest::NodesProviders(NodeId { id: n.id.clone() })),
            answer_of(ApiRequest::NodesGet(NodeGet {
                id: n.id.clone(),
                full: false,
            })),
        );
        let (answer, detail) = (answer?, detail?);
        // `speaksLifecycle`: null without a hello.
        let speaks = match detail.as_ref().map(|d| &d["hello"]) {
            None | Some(Value::Null) => None,
            Some(hello) => Some(
                hello["capabilities"]
                    .as_array()
                    .is_some_and(|c| c.iter().any(|x| x == "providers.lifecycle")),
            ),
        };
        let a = answer.as_ref();
        let r = a
            .and_then(|a| a["providers"].as_array())
            .and_then(|p| p.iter().find(|p| p["kind"] == "lemonade"));
        let at = a
            .and_then(|a| a["received_at"].as_str())
            .and_then(daedalus_deploy::deployments::parse_time);
        let lemonade = &policy["providers"]["lemonade"];
        let name = policy["displayName"]
            .as_str()
            .map(|s| super::switches::js_trim(s).to_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| n.hostname.clone());
        let update = match r.and_then(|r| r["version"].as_str()) {
            Some(v) => behind(ctx, v).await,
            None => false,
        };
        out.push(Facts {
            name,
            offered: lemonade["offer"] == true,
            current: a.is_some_and(|a| {
                a["connected"] == true && a.get("providers") != Some(&Value::Null)
            }) && at.is_some_and(|at| now - at <= STALE_MS),
            report: r.map(|r| Report {
                running: truthy(r.get("running")),
                install: match (speaks, r.get("install")) {
                    (Some(true), None | Some(Value::Null)) => "none",
                    (Some(true), Some(_)) => "found",
                    _ => "unreported",
                },
                no_user_session: truthy(r.get("no_user_session")),
                manual_off: truthy(r.get("manual_off")),
                wanted: word(r.get("wanted")),
            }),
            wanted: word(lemonade.get("wanted")),
            pinned: lemonade.get("pin").is_some(),
            update,
        });
    }
    Ok(out)
}

/// `shell.rail_badges` (`fetchRailBadgesFn`): the module roll-ups and the
/// Lemonade verdict, filed under the page that shows it.
pub(in crate::service::web) fn rail_badges_entry(ctx: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        ignored(input);
        // `activeModules(MODULES, ctx.modules.state)`: no faces, as the app.
        let state = running(ctx.export.as_deref()).await;
        let (modules, vpn) = status_modules(&active(&state, None));
        let tunnels = if vpn {
            tunnels(ctx.export.as_deref()).await
        } else {
            Value::Array(vec![])
        };
        let mut produced = serde_json::Map::new();
        if let Some(badge) = lemonade_facts(ctx)
            .await
            .ok()
            .and_then(|f| lemonade_badge(&f))
        {
            produced.insert("ai/providers".into(), badge);
        }
        let facts = serde_json::json!({
            "kind": "rail-",
            "modules": modules,
            "vpn": tunnels,
            "produced": produced,
        });
        let badges = super::super::daily::rail_badges(facts)
            .await
            .map_err(|error| {
                tracing::warn!(error = format!("{error:#}"), "rail badges");
                OpError::Failed
            })?;
        output(&badges)
    })
}

/// `tab_status.tab_status` (server/tab-status.ts `fetchTabStatus`): one
/// module's dots. The app's handler gathers the facts for its manifest as
/// declared (`tabStatuses([spec])`: every tab, `off` only where the manifest
/// says so, not the active filter the rail uses) and the status reader renders
/// them (daily/status.rs), so this hands the same facts to the same renderer.
/// `{ module }` naming a module of the manifests, alone, or the app's 500:
/// an unknown id fails its validator, another member its status selection.
pub(in crate::service::web) fn tab_status_entry(ctx: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        let Some(spec) = tab_status_spec(&input) else {
            return Err(OpError::Invalid);
        };
        let (modules, vpn) = status_modules(std::slice::from_ref(spec));
        let tunnels = if vpn {
            tunnels(ctx.export.as_deref()).await
        } else {
            Value::Array(vec![])
        };
        let facts = serde_json::json!({
            "kind": "dots-",
            "modules": modules,
            "vpn": tunnels,
            "produced": {},
        });
        let dots = super::super::daily::tab_status(input, facts)
            .await
            .map_err(|error| {
                tracing::warn!(error = format!("{error:#}"), "tab status");
                OpError::Failed
            })?;
        output(&dots)
    })
}
/// The manifest `{ module }` names (`moduleIdField`, `moduleById`), when it
/// is the only member (`selectStatus`'s `dots-`).
fn tab_status_spec(input: &Value) -> Option<&'static J> {
    let o = input.as_object()?;
    let id = o.get("module")?.as_str()?;
    let spec = manifests()
        .iter()
        .find(|m| matches!(m.get("id"), Some(J::String(s)) if s == id))?;
    (o.len() == 1).then_some(spec)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_tab_status_names_one_module_alone() {
        let spec = tab_status_spec(&json!({"module": "system"})).expect("system");
        assert!(matches!(spec.get("id"), Some(J::String(s)) if s == "system"));
        // The app's validator: an unknown id, a non-string, a missing or an
        // extra member is its 500.
        for bad in [
            json!({"module": "no-such-module"}),
            json!({"module": 1}),
            json!({}),
            json!({"module": "system", "tab": "x"}),
            json!(["system"]),
        ] {
            assert!(tab_status_spec(&bad).is_none(), "{bad}");
        }
        // Every manifest is admitted, as moduleById admits it.
        for m in manifests() {
            let Some(J::String(id)) = m.get("id") else {
                continue;
            };
            assert!(tab_status_spec(&json!({"module": id})).is_some(), "{id}");
        }
    }

    #[test]
    fn the_manifests_parse_in_rail_order() {
        let ids: Vec<&str> = manifests()
            .iter()
            .filter_map(|m| match m.get("id") {
                Some(J::String(s)) => Some(s.as_str()),
                _ => None,
            })
            .collect();
        assert!(ids.len() > 5, "{ids:?}");
        assert!(ids.contains(&"system"));
    }

    #[test]
    fn a_tab_is_kept_off_or_dropped_by_its_nix_modules() {
        let tab = |m: &J, id: &str| -> Option<J> {
            match m.get("tabs") {
                Some(J::Array(t)) => t.iter().find(|t| t.get("id") == Some(&J::str(id))).cloned(),
                _ => None,
            }
        };
        // Find a tab that fronts one nix module, and one that fronts none.
        let (module, fronted, nix) = manifests()
            .iter()
            .find_map(|m| match m.get("tabs") {
                Some(J::Array(t)) => t.iter().find_map(|t| {
                    let nix = nix_of(t);
                    (nix.len() == 1).then(|| {
                        (
                            m.get("id").cloned().unwrap(),
                            t.get("id").cloned().unwrap(),
                            nix[0].to_owned(),
                        )
                    })
                }),
                _ => None,
            })
            .unwrap();
        let find = |list: &[J]| list.iter().find(|m| m.get("id") == Some(&module)).cloned();
        let J::String(fronted) = fronted else {
            panic!()
        };
        let on = active(&Some(BTreeMap::from([(nix.clone(), true)])), None);
        let t = tab(&find(&on).unwrap(), &fronted).unwrap();
        assert_eq!(t.get("off"), None);
        let off = active(&Some(BTreeMap::from([(nix.clone(), false)])), None);
        let t = tab(&find(&off).unwrap(), &fronted).unwrap();
        assert_eq!(t.get("off"), Some(&J::Bool(true)));
        // The key lands last, as the spread puts it.
        let J::Object(pairs) = t else { panic!() };
        assert_eq!(pairs.last().unwrap().0, "off");
        let absent = active(&None, None);
        assert!(find(&absent).and_then(|m| tab(&m, &fronted)).is_none());
    }

    #[test]
    fn the_relay_tab_takes_the_providers_face() {
        assert_eq!(
            relay_face(Some(" SMTP.gmail.com ")),
            Some(("Gmail", "/icon-gmail.svg"))
        );
        assert_eq!(relay_face(Some("mail.example.com")), None);
        assert_eq!(relay_face(None), None);
        let branded = active(&None, Some(("Gmail", "/icon-gmail.svg")));
        let faced = branded.iter().any(|m| match m.get("tabs") {
            Some(J::Array(t)) => t
                .iter()
                .any(|t| t.get("brand").is_some() && t.get("label") == Some(&J::str("Gmail"))),
            _ => false,
        });
        // Only when the box imports the tab's module; with none, nothing to face.
        let any_branded = manifests().iter().any(|m| match m.get("tabs") {
            Some(J::Array(t)) => t
                .iter()
                .any(|t| t.get("brand").is_some() && nix_of(t).is_empty()),
            _ => false,
        });
        assert_eq!(faced, any_branded);
    }

    fn facts(offered: bool, current: bool, report: Option<Report>) -> Facts {
        Facts {
            name: "pc".into(),
            offered,
            current,
            report,
            wanted: None,
            pinned: false,
            update: false,
        }
    }
    fn report(running: bool, install: &'static str) -> Report {
        Report {
            running,
            install,
            no_user_session: false,
            manual_off: false,
            wanted: Some("start".into()),
        }
    }

    #[test]
    fn the_lemonade_dot_is_the_worst_machine() {
        assert_eq!(lemonade_badge(&[facts(false, true, None)]), None);
        assert_eq!(
            lemonade_badge(&[facts(true, true, Some(report(true, "found")))]),
            Some(serde_json::json!({"tone":"ok","label":"Lemonade runs wherever it is wanted"}))
        );
        assert_eq!(
            lemonade_badge(&[
                facts(true, false, Some(report(true, "found"))),
                facts(true, true, Some(report(false, "found"))),
            ]),
            Some(
                serde_json::json!({"tone":"bad","label":"Lemonade: pc: no current report; pc: wanted, not running"})
            )
        );
        assert_eq!(
            lemonade_badge(&[facts(true, true, Some(report(true, "unreported")))]),
            Some(
                serde_json::json!({"tone":"warn","label":"Lemonade: pc: its agent is too old to report the install; update the agent"})
            )
        );
    }

    #[test]
    fn a_tunnel_needs_a_control_endpoint() {
        let rows = |v: Value| vpn_rows(Some(&v));
        assert_eq!(
            rows(
                serde_json::json!([{"container":"g","exporter":"e","job":"j","controlPort":8001}])
            ),
            Some(vec![
                serde_json::json!({"job":"j","exporter":"e","container":"g"})
            ])
        );
        assert_eq!(
            rows(serde_json::json!([{"container":"g","exporter":"e","job":"j"}])),
            None
        );
        assert_eq!(
            rows(serde_json::json!([{"container":"g","exporter":"e","job":"j","controlEndpoint":{"version":2,"transport":"bridge","host":"g","port":8000}}])).map(|v| v.len()),
            Some(1)
        );
        assert_eq!(
            rows(
                serde_json::json!([{"container":"g","exporter":"e","job":"j","controlEndpoint":{"version":2,"transport":"bridge","host":"other","port":8000}}])
            ),
            None
        );
    }
}
