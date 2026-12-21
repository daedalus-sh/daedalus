//! Area 6.5's browser operations (wave 6.5.6): the Apply bar, the box's
//! identity, the site edit and the writes that land on the draft, the
//! commit switch and the theme. Node's `server/registry.ts` (the bar),
//! `server/site.ts`, `server/players.ts`, `server/t3code.ts` and the theme
//! pair of `server/settings.ts`, served by the controller that already owns
//! the draft (`site.draft`, 6.5.3), plans and runs every Apply (6.5.4) and
//! writes the module files (6.5.5).
//!
//! Reads answer Node's bytes, so they can run beside it (`both`). Writes are
//! `rust` only: each is a draft or store write that must not happen twice,
//! and a plan beside Node's would read the draft after Node had written it
//! (there is no copy taken before the write, as the deploy writes have), so a
//! comparison could not see the state the write started from.
//!
//! A refusal keeps the app's words: `{ ok: false, reason }` where the app
//! answered so, and the empty 500 where its handler threw (a save the decoder
//! or a rule refused answers that way in the app too, and the page shows the
//! thrown message it never receives: so the 500 is all there is to match).
pub(super) mod doors;
mod enroll;
mod network_edit;
mod profile;
mod shell;
pub(super) mod switches;
mod tokens;
use super::machines;
use super::operations::{input, output, read_bounded, Context, OpError, Reply};
use super::reports::{self, J};
use crate::api::wire::ApiRequest;
use crate::controller::api::apply::site_edit::{SaveChecks, SaveError, SiteEdit};
pub(super) use doors::{
    images_tab_entry, packages_tab_entry, probe_health_entry, restart_t3_code_entry,
    test_oidc_issuer_entry,
};
pub(super) use enroll::{add_phone_entry, confirm_enroll_entry, enroll_page_entry};
pub(super) use network_edit::{network_draft_entry, save_network_edit_entry};
pub(super) use profile::{
    account_entry, operator_entry, profile_entry, profile_picture, reset_profile_picture_entry,
    save_profile_entry, upload_profile_picture_entry, Who, OPERATIONS as PROFILE_OPERATIONS,
    WHO as PROFILE_WHO,
};
use serde::Deserialize;
use serde_json::{json, value::RawValue, Map, Value};
pub(super) use shell::{
    active_modules_entry, palette_entry, rail_badges_entry, shell_entry, tab_status_entry,
};
use std::{future::Future, pin::Pin};
pub(super) use switches::{
    module_switch_entry, module_switches_entry, set_module_enabled_entry, set_module_web_entry,
};
pub(super) use tokens::{replace_cloudflare_entry, replace_vercel_entry};

type Boxed<'a> = Pin<Box<dyn Future<Output = Reply> + Send + 'a>>;

fn raw_text(text: String) -> Reply {
    RawValue::from_string(text).map_err(|_| OpError::Failed)
}
fn raw_j(v: &J) -> Reply {
    raw_text(reports::stringify(Some(v)))
}
fn field(v: &J, key: &str) -> Option<J> {
    let J::Obj(fields) = v else { return None };
    let key: Vec<u16> = key.encode_utf16().collect();
    fields
        .iter()
        .find(|(k, _)| *k == key)
        .map(|(_, v)| v.clone())
}
fn jstr(s: &str) -> J {
    J::Str(s.encode_utf16().collect())
}
fn jobj(fields: Vec<(&str, J)>) -> J {
    J::Obj(
        fields
            .into_iter()
            .map(|(k, v)| (k.encode_utf16().collect(), v))
            .collect(),
    )
}
/// `{ ok: true, ...rest }` / `{ ok: false, reason }`, the app's `Result`.
fn ok_with(rest: Vec<(&str, J)>) -> J {
    let mut fields = vec![("ok", J::Bool(true))];
    fields.extend(rest);
    jobj(fields)
}
fn not_ok(reason: &str) -> J {
    jobj(vec![("ok", J::Bool(false)), ("reason", jstr(reason))])
}

/// A write's actor: the grant Node made for this very request.
fn actor() -> Result<String, OpError> {
    if super::deploy::comparing() {
        // Writes never run beside the app (catalog: not planned writes).
        return Err(OpError::Failed);
    }
    super::machine_writes::GRANT
        .try_with(|g| g.actor.clone())
        .ok()
        .flatten()
        .ok_or(OpError::Failed)
}

/// One blocking call on the controller's API.
async fn api<T: Send + 'static>(
    f: impl FnOnce(&crate::controller::api::Api) -> T + Send + 'static,
) -> Result<T, OpError> {
    let api = machines::api().ok_or(OpError::Failed)?;
    tokio::task::spawn_blocking(move || f(&api))
        .await
        .map_err(|_| OpError::Failed)
}

// ── the Apply bar (server/registry.ts) ──────────────────────────────────────

/// `apply.status` (`fetchApplyStatus` → `readApplyStatus`): the status file,
/// with a `reboot-required` Apply's `rebootPending`.
pub(super) fn status_entry(_: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        super::operations::ignored(input);
        let status = super::deploy::reads::apply_status().await;
        raw_text(status.compact())
    })
}

/// Whether the controller plans the Apply (`applyByController`: the apply
/// export's `owner`). Since 6.5.6 the only planner; a host that has not
/// published the export yet is refused, never answered from a guess.
async fn controller_plans(ctx: &Context) -> bool {
    match &ctx.export {
        Some(dir) => super::feeds::snapshot(&dir.join("apply.json"), Some(&[1.0]), |v| {
            Some(v?.get("owner")?.as_str()? == "rust")
        })
        .await
        .unwrap_or(false),
        None => false,
    }
}

/// `apply.preview` (`fetchPendingApply` → `pendingApply`): the controller's
/// preview's `changed`, beside the status, as the bar on every page reads it.
pub(super) fn preview_entry(ctx: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        super::operations::ignored(input);
        if !controller_plans(ctx).await {
            return Err(OpError::Failed);
        }
        let (preview, status) = tokio::join!(
            machines::call(ApiRequest::ApplyPreview),
            super::deploy::reads::apply_status(),
        );
        // The client's throw is the app's 500.
        let preview = preview?.map_err(|_| OpError::Failed)?;
        let preview = reports::parse(preview.get()).ok_or(OpError::Failed)?;
        let status = reports::parse(&status.compact()).ok_or(OpError::Failed)?;
        let changed = field(&preview, "changed").ok_or(OpError::Failed)?;
        raw_j(&jobj(vec![("changed", changed), ("status", status)]))
    })
}

/// `apply` (`applyRegistry` → `runApply`): the one Apply flow every door
/// shares (mcp/writes.rs `apply_flow`), worded as the button's `Result`.
pub(super) fn apply_entry(ctx: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        super::operations::ignored(input);
        let actor = actor()?;
        let flow = super::mcp::apply_flow(ctx, actor).await;
        // An Apply may change what Settings › Integrations answers.
        super::deploy::site_state::invalidate_integrations();
        let flow = flow?;
        match flow {
            super::mcp::Flow::Value(v) => raw_j(&ok_with(vec![("value", v)])),
            super::mcp::Flow::Refused(_, reason) => raw_j(&not_ok(&reason)),
            // A throw in the app: its empty 500.
            super::mcp::Flow::Threw(_) | super::mcp::Flow::Controller(..) => Err(OpError::Failed),
        }
    })
}

// ── the box's identity (server/site.ts) ─────────────────────────────────────

/// `site.get` (`fetchSite` → `readSite`, lib/site.ts `siteFrom`): the
/// identity nix binds on the app and on the controller alike.
pub(super) fn site_entry(_: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        super::operations::ignored(input);
        output(&identity(|name| std::env::var(name).ok()))
    })
}

#[derive(serde::Serialize, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
struct Identity {
    base_domain: String,
    owner: String,
    registry_host: String,
    grafana_url: String,
}
fn identity(env: impl Fn(&str) -> Option<String>) -> Identity {
    let bound = |n: &str| env(n).filter(|v| !v.is_empty());
    let base_domain = bound("DAEDALUS_DEPLOY_BASE_DOMAIN").unwrap_or_else(|| "localhost".into());
    Identity {
        owner: bound("DAEDALUS_DEPLOY_GITHUB_OWNER").unwrap_or_else(|| "unknown-owner".into()),
        registry_host: bound("DAEDALUS_DEPLOY_REGISTRY_HOST")
            .unwrap_or_else(|| format!("registry.{base_domain}")),
        grafana_url: bound("DAEDALUS_DEPLOY_GRAFANA_URL")
            .unwrap_or_else(|| format!("https://grafana.{base_domain}")),
        base_domain,
    }
}

fn site_dir() -> Option<std::path::PathBuf> {
    std::env::var_os("DAEDALUS_CONTROLLER_SITE")
        .map(std::path::PathBuf::from)
        .filter(|p| p.is_absolute())
}

/// `site.engine_override` (`fetchEngineOverride`): the override in the
/// COMMITTED site.json, false for a file that is missing or does not decode.
pub(super) fn engine_override_entry(_: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        super::operations::ignored(input);
        let on = match site_dir() {
            Some(dir) => read_bounded(&dir.join("site.json"), 1 << 20)
                .await
                .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
                .is_some_and(|doc| {
                    daedalus_controller_core::render::decodes(&doc)
                        && doc["developer"]["engineOverride"] == true
                }),
            None => false,
        };
        output(&on)
    })
}

/// A document as the app's decoder answers it (host/contract/domains/
/// site-doc.ts `decodeSiteDocument`): only the keys its shape names, in its
/// order, every absent `optional` filled with its default. Not the renderer's
/// bytes: those drop a block while it is blank (`oidc`, `developer`,
/// `modules` and its maps), and the decoder keeps it. None for a document
/// the decoder refuses.
fn ordered(doc: &Value) -> Option<J> {
    if !daedalus_controller_core::render::decodes(doc) {
        return None;
    }
    // A value as `JSON.parse` would hand it on, past the decoder's check.
    fn plain(v: &Value) -> J {
        match v {
            Value::Null => J::Null,
            Value::Bool(b) => J::Bool(*b),
            Value::Number(n) => J::Num(n.as_f64().unwrap_or(0.0)),
            Value::String(s) => jstr(s),
            Value::Array(a) => J::Arr(a.iter().map(plain).collect()),
            Value::Object(o) => J::Obj(
                o.iter()
                    .map(|(k, v)| (k.encode_utf16().collect(), plain(v)))
                    .collect(),
            ),
        }
    }
    // `obj(shape)`: each named key, in the shape's order. A key the shape
    // says is `optional` takes its default when absent.
    fn shape(v: &Value, keys: &[(&str, Option<J>)]) -> J {
        J::Obj(
            keys.iter()
                .map(|(k, default)| {
                    let value = match (v.get(*k), default) {
                        (Some(x), _) => plain(x),
                        (None, Some(d)) => d.clone(),
                        (None, None) => J::Null,
                    };
                    (k.encode_utf16().collect(), value)
                })
                .collect(),
        )
    }
    // `recordOf(d)`: every entry, in the order JavaScript enumerates an
    // object's keys (canonical array indices first, the rest as held).
    fn record(v: Option<&Value>, each: impl Fn(&Value) -> J) -> J {
        let Some(Value::Object(o)) = v else {
            return J::Obj(vec![]);
        };
        let index = |k: &str| {
            k.parse::<u32>()
                .ok()
                .filter(|n| *n != u32::MAX && n.to_string() == k)
        };
        let mut entries: Vec<(&String, &Value)> = o.iter().collect();
        entries.sort_by_key(|(k, _)| index(k).map_or((1, 0), |n| (0, n)));
        J::Obj(
            entries
                .into_iter()
                .map(|(k, v)| (k.encode_utf16().collect(), each(v)))
                .collect(),
        )
    }
    let blank = Value::Object(Map::new());
    let at = |k: &str| doc.get(k).unwrap_or(&blank);
    let empty = || Some(jstr(""));
    let identity = at("identity");
    let network = at("network");
    let modules = at("modules");
    let github = at("github");
    let mut fields = vec![
        ("schemaVersion", J::Num(1.0)),
        (
            "identity",
            jobj(vec![
                ("hostname", plain(&identity["hostname"])),
                ("baseDomain", plain(&identity["baseDomain"])),
                (
                    "controlPlane",
                    identity.get("controlPlane").map_or(jstr(""), plain),
                ),
                (
                    "controlPlanePrevious",
                    identity.get("controlPlanePrevious").map_or(J::Null, plain),
                ),
                ("timezone", plain(&identity["timezone"])),
                ("owner", plain(&identity["owner"])),
                (
                    "operator",
                    shape(&identity["operator"], &[("user", None), ("group", None)]),
                ),
            ]),
        ),
        (
            "network",
            jobj(vec![
                ("lanIp", plain(&network["lanIp"])),
                ("interface", plain(&network["interface"])),
                ("gateway", plain(&network["gateway"])),
                ("wanHost", plain(&network["wanHost"])),
                (
                    "ddns",
                    shape(&network["ddns"], &[("host", None), ("interval", None)]),
                ),
                (
                    "dhcp",
                    shape(
                        &network["dhcp"],
                        &[
                            ("active", None),
                            ("router", None),
                            ("start", None),
                            ("end", None),
                            ("leaseTime", None),
                        ],
                    ),
                ),
                ("dnsUpstreams", plain(&network["dnsUpstreams"])),
                (
                    "dailyResetAt",
                    network.get("dailyResetAt").map_or(jstr(""), plain),
                ),
            ]),
        ),
        (
            "mail",
            shape(at("mail"), &[("sender", None), ("alertTo", None)]),
        ),
        (
            "cloudflare",
            shape(
                at("cloudflare"),
                &[("accountId", None), ("zoneId", None), ("tunnelId", None)],
            ),
        ),
    ];
    // Absent stays absent: `undefined`, which JSON.stringify leaves out.
    if let Some(auth) = doc.get("auth").filter(|a| a.is_object()) {
        fields.push(("auth", shape(auth, &[("localLogin", Some(J::Bool(false)))])));
    }
    fields.extend([
        (
            "oidc",
            shape(
                at("oidc"),
                &[
                    ("issuer", empty()),
                    ("clientId", empty()),
                    ("name", empty()),
                ],
            ),
        ),
        (
            "developer",
            shape(at("developer"), &[("engineOverride", Some(J::Bool(false)))]),
        ),
        (
            "commits",
            shape(at("commits"), &[("author", Some(jstr("box")))]),
        ),
        (
            "modules",
            jobj(vec![
                ("enabled", record(modules.get("enabled"), plain)),
                (
                    "web",
                    record(modules.get("web"), |w| {
                        shape(w, &[("label", Some(J::Null)), ("public", Some(J::Null))])
                    }),
                ),
                (
                    "players",
                    record(modules.get("players"), |roster| {
                        J::Arr(
                            roster
                                .as_array()
                                .map(Vec::as_slice)
                                .unwrap_or_default()
                                .iter()
                                .map(|p| {
                                    shape(
                                        p,
                                        &[
                                            ("name", None),
                                            ("uuid", None),
                                            ("op", Some(J::Bool(false))),
                                        ],
                                    )
                                })
                                .collect(),
                        )
                    }),
                ),
                (
                    "hiddenProjects",
                    record(modules.get("hiddenProjects"), plain),
                ),
            ]),
        ),
        (
            "github",
            jobj(vec![
                (
                    "app",
                    match github.get("app") {
                        Some(app @ Value::Object(_)) => shape(
                            app,
                            &[
                                ("id", None),
                                ("slug", None),
                                ("clientId", None),
                                ("htmlUrl", None),
                                ("owner", None),
                                ("ownerId", None),
                            ],
                        ),
                        _ => J::Null,
                    },
                ),
                (
                    "trustedAccounts",
                    J::Arr(
                        github["trustedAccounts"]
                            .as_array()
                            .map(Vec::as_slice)
                            .unwrap_or_default()
                            .iter()
                            .map(|a| shape(a, &[("login", None), ("id", None)]))
                            .collect(),
                    ),
                ),
            ]),
        ),
    ]);
    Some(jobj(fields))
}

/// `SiteEdit` as the app answers it (core/site/index.ts).
fn edit_j(e: &SiteEdit) -> Option<J> {
    let strings = |v: &[String]| J::Arr(v.iter().map(|s| jstr(s)).collect());
    Some(jobj(vec![
        (
            "committed",
            match &e.committed {
                Some(c) => ordered(c)?,
                None => J::Null,
            },
        ),
        ("desired", ordered(&e.desired)?),
        (
            "changes",
            J::Arr(e.changes.iter().map(|s| jstr(s)).collect()),
        ),
        ("moduleChanges", strings(&e.module_changes)),
        (
            "render",
            jobj(vec![
                ("before", e.before.as_deref().map_or(J::Null, jstr)),
                ("after", jstr(&e.after)),
            ]),
        ),
    ]))
}

/// `settings.integration_status` (`fetchIntegrationStatus`): each credential
/// asked of its issuer through the reader that holds it.
pub(super) fn integration_status_entry(_: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        super::operations::ignored(input);
        raw_text(super::deploy::site_state::integration_status().await)
    })
}

/// `settings.box_settings` (`fetchBoxSettings` → `readBoxSettings`).
pub(super) fn box_settings_entry(_: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        super::operations::ignored(input);
        raw_text(super::deploy::site_state::box_settings().await)
    })
}

/// `site.site_state` (`fetchSiteState` → `siteState`): the directory's state
/// against what this box would write (deploy/site_state.rs).
pub(super) fn site_state_entry(_: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        super::operations::ignored(input);
        let text = api(super::deploy::site_state::site_state)
            .await?
            .ok_or(OpError::Failed)?;
        raw_text(text)
    })
}

/// `site.site_edit` (`fetchSiteEdit` → `siteEdit`).
pub(super) fn site_edit_entry(_: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        super::operations::ignored(input);
        let edit = api(|a| a.site_edit()).await?.map_err(|_| OpError::Failed)?;
        raw_j(&edit_j(&edit).ok_or(OpError::Failed)?)
    })
}

/// The time zones and the Cloudflare zones a save may be checked against.
struct Checks {
    zones: Option<Result<Vec<(String, String)>, String>>,
    timezones: Vec<String>,
}
impl SaveChecks for Checks {
    fn timezones(&self) -> Vec<String> {
        self.timezones.clone()
    }
    fn zones(&self) -> Result<Vec<(String, String)>, String> {
        self.zones
            .clone()
            .unwrap_or_else(|| Err("Cloudflare did not answer, or refused the API token".into()))
    }
}
async fn checks(ctx: &Context, patch: &Map<String, Value>) -> Checks {
    let timezones = if patch.contains_key("identity.timezone") {
        timezones(ctx).await
    } else {
        Vec::new()
    };
    let zones = if patch.contains_key("cloudflare.zoneId") {
        Some(zones().await)
    } else {
        None
    };
    Checks { zones, timezones }
}
pub(super) async fn timezones(ctx: &Context) -> Vec<String> {
    let sources = ctx.export.iter().map(|dir| dir.join("zone.tab"));
    for path in sources.chain([ctx.zoneinfo.join("zone.tab")]) {
        if let Some(bytes) = read_bounded(&path, 1024 * 1024).await {
            return super::operations::parse_zone_tab(&String::from_utf8_lossy(&bytes));
        }
    }
    Vec::new()
}

/// `listZones` (core/settings/zones.ts), through the sealed Cloudflare reader
/// (`daedalus_queries::cloudflare::Read::Zones`): by name, `(id, name, status)`.
async fn zone_list() -> Result<Vec<(String, String, String)>, &'static str> {
    use daedalus_queries::cloudflare::{Read, REPLY};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    const NO_TOKEN: &str = "no Cloudflare API token is configured";
    const NO_ANSWER: &str = "Cloudflare did not answer, or refused the API token";
    let socket = std::env::var_os("DAEDALUS_CLOUDFLARE_SOCKET")
        .map(std::path::PathBuf::from)
        .filter(|p| p.is_absolute())
        .ok_or(NO_TOKEN)?;
    let ask = async {
        let mut s = tokio::net::UnixStream::connect(&socket).await.ok()?;
        let peer = crate::service::edge::adapter_uid("CLOUDFLARE");
        if peer.is_none() || Some(s.peer_cred().ok()?.uid()) != peer {
            return None;
        }
        s.write_all(&Read::Zones.frame()).await.ok()?;
        let mut body = Vec::new();
        (&mut s)
            .take(REPLY as u64 + 1)
            .read_to_end(&mut body)
            .await
            .ok()?;
        (body.len() <= REPLY).then_some(body)
    };
    let body = tokio::time::timeout(std::time::Duration::from_secs(5), ask)
        .await
        .ok()
        .flatten()
        .ok_or(NO_ANSWER)?;
    zones_of(&body)
}
fn zones_of(body: &[u8]) -> Result<Vec<(String, String, String)>, &'static str> {
    let reply: Value = serde_json::from_slice(body)
        .map_err(|_| "Cloudflare did not answer, or refused the API token")?;
    if reply["error"] == "token" {
        return Err("no Cloudflare API token is configured");
    }
    let value = &reply["value"];
    if value["success"] != true {
        return Err("Cloudflare did not answer, or refused the API token");
    }
    let mut zones: Vec<(String, String, String)> = value["result"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|z| {
                    Some((
                        z["id"].as_str()?.to_owned(),
                        z["name"].as_str()?.to_owned(),
                        z["status"].as_str().unwrap_or("").to_owned(),
                    ))
                })
                .collect()
        })
        .unwrap_or_default();
    // JavaScript's `<` on strings: UTF-16 code units.
    zones.sort_by(|a, b| a.1.encode_utf16().cmp(b.1.encode_utf16()));
    Ok(zones)
}
async fn zones() -> Result<Vec<(String, String)>, String> {
    zone_list()
        .await
        .map(|z| z.into_iter().map(|(id, name, _)| (id, name)).collect())
        .map_err(String::from)
}

/// `settings.zones` (`fetchZones` → `listZones`): `{ ok, value | reason }`.
pub(super) fn zones_entry(_: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        super::operations::ignored(input);
        let j = match zone_list().await {
            Ok(zones) => ok_with(vec![(
                "value",
                J::Arr(
                    zones
                        .iter()
                        .map(|(id, name, status)| {
                            jobj(vec![
                                ("id", jstr(id)),
                                ("name", jstr(name)),
                                ("status", jstr(status)),
                            ])
                        })
                        .collect(),
                ),
            )]),
            Err(reason) => not_ok(reason),
        };
        raw_j(&j)
    })
}

/// The edit as `saveSiteEdit` lays it, under the request's actor. A
/// refusal is the app's throw: the empty 500.
async fn save(
    ctx: &Context,
    patch: Map<String, Value>,
    host: Option<String>,
) -> Result<SiteEdit, OpError> {
    let actor = actor()?;
    let checks = checks(ctx, &patch).await;
    api(move |a| a.site_save(&patch, &actor, host.as_deref(), &checks))
        .await?
        .map_err(|e| {
            match &e {
                // The app's thrown sentence; the page gets the bare 500 either way.
                SaveError::Refused(why) => tracing::info!(reason = %why, "site edit refused"),
                SaveError::Api(e) => tracing::warn!(error = %e.msg, "site edit not saved"),
            }
            OpError::Failed
        })
}

/// `site.save_site_edit` (`saveSiteEditFn`): any plain object, laid over the
/// desired document whole. The request's host: the controller's own web
/// host (`DAEDALUS_WEB_HOST`), the one `Host` its listener admits, so a
/// browser confirming a rename is on the address the controller serves.
pub(super) fn save_site_edit_entry(ctx: &Context, value: Value) -> Boxed<'_> {
    Box::pin(async move {
        let Value::Object(patch) = value else {
            return Err(OpError::Failed);
        };
        let host = std::env::var("DAEDALUS_WEB_HOST").ok();
        let edit = save(ctx, patch, host).await?;
        raw_j(&edit_j(&edit).ok_or(OpError::Failed)?)
    })
}

/// `site.set_site_commit` (`setSiteCommit`): a boolean, answered as given.
pub(super) fn set_site_commit_entry(_: &Context, value: Value) -> Boxed<'_> {
    Box::pin(async move {
        let on = value.as_bool().ok_or(OpError::Failed)?;
        let actor = actor()?;
        api(move |a| a.set_site_commit(on, &actor))
            .await?
            .map_err(|_| OpError::Failed)?;
        output(&on)
    })
}

// ── the theme (server/settings.ts) ──────────────────────────────────────────

/// lib/theme.ts `PRESETS`' ids, its default and `SCHEMES`.
const PRESETS: [&str; 4] = ["terracotta", "graphite", "cobalt", "moss"];
const SCHEMES: [&str; 3] = ["light", "dark", "system"];

fn store() -> Result<daedalus_store::Store, OpError> {
    let file = std::env::var_os("DAEDALUS_CONTROLLER_STORE").ok_or(OpError::Failed)?;
    daedalus_store::Store::open(std::path::Path::new(&file)).map_err(|_| OpError::Failed)
}
/// `isThemeChoice`: an object with a string `presetId` and a known scheme.
fn theme_choice(v: &Value) -> bool {
    v["presetId"].is_string() && v["scheme"].as_str().is_some_and(|s| SCHEMES.contains(&s))
}
fn default_theme() -> Value {
    json!({"presetId": "terracotta", "scheme": "dark"})
}

/// `settings.theme` (`fetchTheme`): the stored choice, or the default for
/// none, one that is no choice, or a store that cannot be read.
pub(super) fn theme_entry(_: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        super::operations::ignored(input);
        let read = tokio::task::spawn_blocking(|| {
            let theme = || {
                store()
                    .ok()?
                    .preference(daedalus_store::preferences::Key::Theme)
                    .ok()
                    .flatten()
            };
            // Never drawn in the default while the app's choice has not
            // come over (apply/carry.rs): ask for it first.
            theme().or_else(|| {
                crate::controller::api::apply::carry_preferences().ok()?;
                theme()
            })
        })
        .await
        .ok()
        .flatten()
        .filter(theme_choice);
        let stored = read.is_some();
        raw_text(theme_text(&read.unwrap_or_else(default_theme), stored)?)
    })
}

/// The choice as `fetchTheme` answers it. A stored one is the app's
/// `settings` row, a Postgres jsonb value, which hands its keys back
/// shortest first: `{ scheme, presetId }`. The default is `DEFAULT_THEME`'s
/// literal, `{ presetId, scheme }`.
fn theme_text(theme: &Value, stored: bool) -> Result<String, OpError> {
    let preset = serde_json::to_string(&theme["presetId"]).map_err(|_| OpError::Failed)?;
    let scheme = serde_json::to_string(&theme["scheme"]).map_err(|_| OpError::Failed)?;
    Ok(if stored {
        format!("{{\"scheme\":{scheme},\"presetId\":{preset}}}")
    } else {
        format!("{{\"presetId\":{preset},\"scheme\":{scheme}}}")
    })
}

/// `settings.save_theme` (`saveTheme`): a choice of a known preset, kept as
/// `{ presetId, scheme }` and answered so.
pub(super) fn save_theme_entry(_: &Context, value: Value) -> Boxed<'_> {
    Box::pin(async move {
        if !theme_choice(&value) || !PRESETS.contains(&value["presetId"].as_str().unwrap_or("")) {
            return Err(OpError::Failed);
        }
        let choice = json!({"presetId": value["presetId"], "scheme": value["scheme"]});
        let actor = actor()?;
        let kept = choice.clone();
        tokio::task::spawn_blocking(move || {
            store()?
                .set_preference(daedalus_store::preferences::Key::Theme, &kept, &actor)
                .map_err(|_| OpError::Failed)
        })
        .await
        .map_err(|_| OpError::Failed)??;
        raw_text(format!(
            "{{\"presetId\":{},\"scheme\":{}}}",
            choice["presetId"], choice["scheme"]
        ))
    })
}

// ── the edits on a module's page (core/site/players.ts, hidden-projects.ts) ─

/// A module's list as its settings in modules.json hold it, where site.json
/// is silent (core/site/module-settings.ts `moduleLists`).
fn settings_list(modules: Option<&Value>, id: &str, key: &str) -> Option<Value> {
    let v = modules?
        .get("modules")?
        .get(id)?
        .get("settings")?
        .get(key)?;
    v.is_array().then(|| v.clone())
}
fn modules_file() -> Option<Value> {
    let bytes = std::fs::read(site_dir()?.join("modules.json")).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// The list as committed and as the next Apply would write it, each where
/// site.json is silent being what the settings hold.
struct Lists {
    committed_silent: bool,
    desired: Vec<Value>,
    settings: Vec<Value>,
    all: Map<String, Value>,
}
fn lists(edit: &SiteEdit, field: &str, id: &str) -> Lists {
    let key = field.rsplit('.').next().unwrap_or(field);
    let file = modules_file();
    let settings = settings_list(file.as_ref(), id, key)
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default();
    let all = crate::controller::api::apply::site_edit::get_field(&edit.desired, field)
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let committed_silent = edit
        .committed
        .as_ref()
        .and_then(|c| crate::controller::api::apply::site_edit::get_field(c, field))
        .and_then(|m| m.get(id))
        .is_none();
    let desired = all
        .get(id)
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_else(|| settings.clone());
    Lists {
        committed_silent,
        desired,
        settings,
        all,
    }
}

/// `roster(ctx, id)` (core/site/players.ts): the players as committed and as
/// the next Apply would write them, each where site.json is silent being
/// what the module's settings hold (web/boards/gaming.rs).
pub(in crate::service::web) async fn roster(
    field: &str,
    id: &str,
) -> Result<(Vec<Value>, Vec<Value>), OpError> {
    let edit = api(|a| a.site_edit()).await?.map_err(|_| OpError::Failed)?;
    let l = lists(&edit, field, id);
    let committed = edit
        .committed
        .as_ref()
        .and_then(|c| crate::controller::api::apply::site_edit::get_field(c, field))
        .and_then(|m| m.get(id))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_else(|| l.settings.clone());
    Ok((committed, l.desired))
}

const UUID_LEN: usize = 36;
fn uuid(s: &str) -> bool {
    s.len() == UUID_LEN
        && s.bytes().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            _ => b.is_ascii_digit() || (b'a'..=b'f').contains(&b),
        })
}

#[derive(Deserialize)]
struct PlayerIn {
    uuid: Value,
    id: Value,
    op: Option<Value>,
}

/// `removePlayer` and `setPlayerOp`, checked as `server/players.ts` checks
/// them: the uuid, the op flag, the module id, then whether it keeps a roster.
async fn roster_edit(ctx: &Context, value: Value, set_op: bool) -> Reply {
    let p: PlayerIn = input(value).map_err(|_| OpError::Failed)?;
    let uuid_ok = p.uuid.as_str().is_some_and(uuid);
    let op = match (&p.op, set_op) {
        (Some(Value::Bool(b)), true) => Some(*b),
        (_, true) => return Err(OpError::Failed),
        (_, false) => None,
    };
    let id =
        p.id.as_str()
            .filter(|s| !s.is_empty())
            .ok_or(OpError::Failed)?;
    if !uuid_ok || id != "minecraft" {
        return Err(OpError::Failed);
    }
    let who = p.uuid.as_str().unwrap_or("").to_owned();
    let edit = api(|a| a.site_edit()).await?.map_err(|_| OpError::Failed)?;
    let l = lists(&edit, "modules.players", id);
    if !l.desired.iter().any(|x| x["uuid"] == who.as_str()) {
        return raw_j(&not_ok("not on the list"));
    }
    let next: Vec<Value> = match op {
        Some(op) => l
            .desired
            .iter()
            .map(|x| {
                let mut x = x.clone();
                if x["uuid"] == who.as_str() {
                    x["op"] = json!(op);
                }
                x
            })
            .collect(),
        None => l
            .desired
            .iter()
            .filter(|x| x["uuid"] != who.as_str())
            .cloned()
            .collect(),
    };
    let mut all = l.all;
    if l.committed_silent && same_roster(&next, &l.settings) {
        all.remove(id);
    } else {
        all.insert(id.into(), Value::Array(next));
    }
    let mut patch = Map::new();
    patch.insert("modules.players".into(), Value::Object(all));
    save(ctx, patch, None).await?;
    raw_j(&jobj(vec![("ok", J::Bool(true))]))
}
/// `sameRoster`: the same accounts, each with the same name and op, any order.
fn same_roster(a: &[Value], b: &[Value]) -> bool {
    let key = |ps: &[Value]| {
        let mut k: Vec<(String, String, bool)> = ps
            .iter()
            .map(|p| {
                (
                    p["uuid"].as_str().unwrap_or("").to_owned(),
                    p["name"].as_str().unwrap_or("").to_owned(),
                    p["op"].as_bool().unwrap_or(false),
                )
            })
            .collect();
        k.sort_by(|x, y| x.0.cmp(&y.0));
        k
    };
    key(a) == key(b)
}

/// `players.add_player` (`addPlayerFn` → `addPlayer`): the name resolved
/// with Mojang through the feed reader's profile lookup (`Request::Player`),
/// then put on the draft roster as Mojang spells it, under its account id.
pub(super) fn add_player_entry(ctx: &Context, value: Value) -> Boxed<'_> {
    use daedalus_queries::release::wire::{PlayerLookup, PlayerQuery, Request};
    Box::pin(async move {
        // `obj({ name: str, id: moduleField, op: flagField })`, in that order.
        let Value::Object(o) = &value else {
            return Err(OpError::Failed);
        };
        let raw = o
            .get("name")
            .and_then(Value::as_str)
            .ok_or(OpError::Failed)?;
        let id = o
            .get("id")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or(OpError::Failed)?;
        let op = o.get("op") == Some(&Value::Bool(true));
        if id != "minecraft" {
            return Err(OpError::Failed);
        }
        let _ = actor()?;
        let name = raw.trim();
        let query = PlayerQuery { name: name.into() };
        if !query.valid() {
            return raw_j(&not_ok(
                "a Java name is 1–16 letters, digits or underscores",
            ));
        }
        let asked = match ctx.feeds.as_deref() {
            Some(socket) => {
                super::feeds::ask::<PlayerLookup>(socket, &Request::Player(query)).await
            }
            None => None,
        };
        let (name, uuid) = match asked {
            Some(PlayerLookup::Found { name, uuid }) => (name, uuid),
            Some(PlayerLookup::NoAccount) => {
                return raw_j(&not_ok(&format!("no Java account is called {name}")))
            }
            Some(PlayerLookup::NotAnAccount) => {
                return raw_j(&not_ok(
                    "Mojang answered with something that is not an account",
                ))
            }
            None => return raw_j(&not_ok("Mojang did not answer — try again in a moment")),
        };
        let edit = api(|a| a.site_edit()).await?.map_err(|_| OpError::Failed)?;
        let l = lists(&edit, "modules.players", id);
        if l.desired.iter().any(|x| x["uuid"] == uuid.as_str()) {
            return raw_j(&not_ok(&format!("{name} is already on the list")));
        }
        let player = json!({"name": name, "uuid": uuid, "op": op});
        let mut next = l.desired.clone();
        next.push(player.clone());
        let mut all = l.all;
        if l.committed_silent && same_roster(&next, &l.settings) {
            all.remove(id);
        } else {
            all.insert(id.into(), Value::Array(next));
        }
        let mut patch = Map::new();
        patch.insert("modules.players".into(), Value::Object(all));
        save(ctx, patch, None).await?;
        raw_j(&ok_with(vec![(
            "player",
            jobj(vec![
                ("name", jstr(&name)),
                ("uuid", jstr(&uuid)),
                ("op", J::Bool(op)),
            ]),
        )]))
    })
}

/// `players.remove_player` (`removePlayerFn`).
pub(super) fn remove_player_entry(ctx: &Context, value: Value) -> Boxed<'_> {
    Box::pin(roster_edit(ctx, value, false))
}
/// `players.set_player_op` (`setPlayerOpFn`).
pub(super) fn set_player_op_entry(ctx: &Context, value: Value) -> Boxed<'_> {
    Box::pin(roster_edit(ctx, value, true))
}

/// `t3code.set_t3_project_shown` (`setT3ProjectShownFn` → `setProjectShown`).
pub(super) fn set_project_shown_entry(ctx: &Context, value: Value) -> Boxed<'_> {
    Box::pin(async move {
        #[derive(Deserialize)]
        struct In {
            root: Value,
            shown: Value,
        }
        let In { root, shown } = input(value).map_err(|_| OpError::Failed)?;
        let root = root
            .as_str()
            .filter(|r| r.starts_with('/'))
            .ok_or(OpError::Failed)?
            .to_owned();
        let shown = shown.as_bool().ok_or(OpError::Failed)?;
        // hidden-projects.ts `ROOT`: an absolute path on one line, 512 units at most.
        let one_line = root.encode_utf16().count() <= 512 && !root.contains(['\n', '\r', '\0']);
        if !one_line {
            return raw_j(&not_ok("a project is named by its absolute path"));
        }
        let edit = api(|a| a.site_edit()).await?.map_err(|_| OpError::Failed)?;
        let l = lists(&edit, "modules.hiddenProjects", "t3code");
        let mut next: Vec<String> = l
            .desired
            .iter()
            .filter_map(Value::as_str)
            .filter(|r| *r != root)
            .map(str::to_owned)
            .collect();
        if !shown {
            next.push(root);
            next.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
        }
        let settings: Vec<String> = l
            .settings
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect();
        let set = |v: &[String]| {
            let mut v = v.to_vec();
            v.sort();
            v.dedup();
            v
        };
        let mut all = l.all;
        if l.committed_silent && set(&next) == set(&settings) {
            all.remove("t3code");
        } else {
            all.insert("t3code".into(), json!(next));
        }
        let mut patch = Map::new();
        patch.insert("modules.hiddenProjects".into(), Value::Object(all));
        save(ctx, patch, None).await?;
        raw_j(&jobj(vec![("ok", J::Bool(true))]))
    })
}

// ── the controller link (server/shell.ts) ───────────────────────────────────

/// `shell.controller_link` (`fetchControllerLinkFn`): how the app's link to
/// the controller stands. Served by the controller, the controller is the
/// answer: connected since it started, under its own version. Node's answer
/// is its own socket's state, which no Rust handler can read: `rust` only.
pub(super) fn controller_link_entry(_: &Context, input: Value) -> Boxed<'_> {
    Box::pin(async move {
        super::operations::ignored(input);
        let since = started().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        raw_text(format!(
            "{{\"state\":\"connected\",\"since\":{},\"version\":{}}}",
            serde_json::to_string(&since).map_err(|_| OpError::Failed)?,
            serde_json::to_string(env!("CARGO_PKG_VERSION")).map_err(|_| OpError::Failed)?
        ))
    })
}
fn started() -> chrono::DateTime<chrono::Utc> {
    static AT: std::sync::OnceLock<chrono::DateTime<chrono::Utc>> = std::sync::OnceLock::new();
    *AT.get_or_init(chrono::Utc::now)
}

/// The app's preferences carried into the store on the controller's first
/// start (apply/carry.rs): asked until the app answers, an hour at most; an
/// Apply and the theme ask again themselves if it has not been done.
pub(super) async fn carry_on_start() {
    for _ in 0..240 {
        let done = tokio::task::spawn_blocking(crate::controller::api::apply::carry_preferences)
            .await
            .is_ok_and(|r| r.is_ok());
        if done || std::env::var_os("DAEDALUS_CONTROLLER_STORE").is_none() {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_secs(15)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_follows_site_from() {
        let none = identity(|_| None);
        assert_eq!(
            none,
            Identity {
                base_domain: "localhost".into(),
                owner: "unknown-owner".into(),
                registry_host: "registry.localhost".into(),
                grafana_url: "https://grafana.localhost".into(),
            }
        );
        let bound = identity(|n| match n {
            "DAEDALUS_DEPLOY_BASE_DOMAIN" => Some("example.org".into()),
            "DAEDALUS_DEPLOY_REGISTRY_HOST" => Some(String::new()),
            _ => None,
        });
        assert_eq!(bound.registry_host, "registry.example.org");
        assert_eq!(bound.grafana_url, "https://grafana.example.org");
        // Node's key order: baseDomain, owner, registryHost, grafanaUrl.
        assert_eq!(
            serde_json::to_string(&none).unwrap(),
            r#"{"baseDomain":"localhost","owner":"unknown-owner","registryHost":"registry.localhost","grafanaUrl":"https://grafana.localhost"}"#
        );
    }

    #[test]
    fn zones_are_listed_by_name_and_refusals_worded() {
        let body = br#"{"status":null,"error":null,"value":{"success":true,"result":[
            {"id":"b","name":"zeta.org","status":"active"},{"id":"a","name":"alpha.org"}]}}"#;
        let z = zones_of(body).unwrap();
        assert_eq!(z[0], ("a".into(), "alpha.org".into(), String::new()));
        assert_eq!(z[1].1, "zeta.org");
        assert_eq!(
            zones_of(br#"{"status":null,"error":"token","value":null}"#).unwrap_err(),
            "no Cloudflare API token is configured"
        );
        assert_eq!(
            zones_of(br#"{"status":403,"error":null,"value":null}"#).unwrap_err(),
            "Cloudflare did not answer, or refused the API token"
        );
    }

    #[test]
    fn theme_choices_are_checked_as_the_app() {
        assert!(theme_choice(&json!({"presetId": "x", "scheme": "dark"})));
        assert!(!theme_choice(&json!({"presetId": "x", "scheme": "dim"})));
        assert!(!theme_choice(&json!({"scheme": "dark"})));
    }

    #[test]
    fn a_theme_answers_in_the_order_the_app_reads_it() {
        let choice = json!({"presetId": "slate", "scheme": "light"});
        // The app's row is jsonb, which hands keys back shortest first.
        assert_eq!(
            theme_text(&choice, true).unwrap(),
            r#"{"scheme":"light","presetId":"slate"}"#
        );
        // No row: DEFAULT_THEME's literal.
        assert_eq!(
            theme_text(&default_theme(), false).unwrap(),
            r#"{"presetId":"terracotta","scheme":"dark"}"#
        );
    }

    #[test]
    fn a_site_document_answers_as_the_apps_decoder() {
        let doc = json!({
            "schemaVersion": 1,
            "identity": {"owner": "o", "hostname": "h", "baseDomain": "example.org",
                "timezone": "UTC", "operator": {"group": "g", "user": "u"}},
            "network": {"lanIp": "192.0.2.2", "interface": null, "gateway": null,
                "wanHost": "w.example.org", "ddns": {"host": "w", "interval": "5m"},
                "dhcp": {"active": false, "router": "r", "start": "s", "end": "e", "leaseTime": "1h"},
                "dnsUpstreams": ["8.8.8.8"]},
            "mail": {"sender": "a@example.org", "alertTo": "b@example.org"},
            "cloudflare": {"accountId": "a", "zoneId": "z", "tunnelId": "t"},
            "commits": {"author": "operator"},
            "modules": {"enabled": {"b": true, "a": false}, "players": {"minecraft": [{"uuid": "1", "name": "n"}]}},
            "unknown": true
        });
        // Every block the decoder fills is there, blank or not, in its
        // shape's order; `auth` stays absent; an unknown key is dropped.
        assert_eq!(
            reports::stringify(Some(&ordered(&doc).unwrap())),
            concat!(
                r#"{"schemaVersion":1,"identity":{"hostname":"h","baseDomain":"example.org","controlPlane":"","controlPlanePrevious":null,"timezone":"UTC","owner":"o","operator":{"user":"u","group":"g"}},"#,
                r#""network":{"lanIp":"192.0.2.2","interface":null,"gateway":null,"wanHost":"w.example.org","ddns":{"host":"w","interval":"5m"},"dhcp":{"active":false,"router":"r","start":"s","end":"e","leaseTime":"1h"},"dnsUpstreams":["8.8.8.8"],"dailyResetAt":""},"#,
                r#""mail":{"sender":"a@example.org","alertTo":"b@example.org"},"cloudflare":{"accountId":"a","zoneId":"z","tunnelId":"t"},"#,
                r#""oidc":{"issuer":"","clientId":"","name":""},"developer":{"engineOverride":false},"commits":{"author":"operator"},"#,
                r#""modules":{"enabled":{"a":false,"b":true},"web":{},"players":{"minecraft":[{"name":"n","uuid":"1","op":false}]},"hiddenProjects":{}},"#,
                r#""github":{"app":null,"trustedAccounts":[]}}"#
            )
        );
        let mut with_auth = doc.clone();
        with_auth["auth"] = json!({});
        let text = reports::stringify(Some(&ordered(&with_auth).unwrap()));
        assert!(
            text.contains(r#""tunnelId":"t"},"auth":{"localLogin":false},"oidc":"#),
            "{text}"
        );
        // One the decoder refuses is no document.
        assert!(ordered(&json!({"schemaVersion": 1})).is_none());
    }

    #[test]
    fn rosters_compare_without_order() {
        let a = vec![
            json!({"uuid":"1","name":"a","op":false}),
            json!({"uuid":"2","name":"b","op":true}),
        ];
        let b = vec![a[1].clone(), a[0].clone()];
        assert!(same_roster(&a, &b));
        let c = vec![json!({"uuid":"1","name":"a","op":true}), a[1].clone()];
        assert!(!same_roster(&a, &c));
        assert!(uuid("0123abcd-0000-1111-2222-0123456789ab"));
        assert!(!uuid("0123ABCD-0000-1111-2222-0123456789ab"));
    }
}
