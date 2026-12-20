//! 6.3.4: the machine decisions the controller serves once Rust owns the
//! family (decisions.rs `OPERATIONS`; site/dispatch.json `rust`). Node still
//! authorizes each request, and its grant names the actor the write is
//! recorded under (core/dispatch.ts); the request id is the run's key, so a
//! repeat of the same request is refused rather than run twice.
//!
//! The view is read from the registry the controller now holds; the
//! machine's tunnel from Postgres (`node_tunnels`, the app's until 6.4.3)
//! and the session host from the controller's own API. The plan runs in
//! decisions/exec.rs. Its effects: the controller's own API for a forwarded
//! verb and a pending key; everything else is handed back to Node
//! (`/api/controller/machine-step`, host/machine-steps.ts), after the
//! registry's journal reached the `nodes` copy, since those steps read it;
//! with replication stopped (6.3.5) they read the registry through
//! `machines.rows` instead, and nothing is flushed.
//!
//! While the family is Node's, or paused in a handoff, every one of these
//! fails as the empty 500, as a request to an operation nobody serves.
use super::operations::{output, Context, OpError, Reply};
use crate::api::wire::ApiRequest;
use crate::controller::api::Api;
use crate::controller::decisions::{
    self,
    exec::{self, mirror, Effects, Turn, Work},
    Decoded, Row, Step, View,
};
use anyhow::{bail, ensure, Context as _, Result};
use daedalus_store::{
    ownership::{machines::Image, Executor, Request},
    Store,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::sync::Arc;
use std::time::Duration;

/// What Node's grant said of this request: who asked, and its id.
#[derive(Clone, Debug)]
pub(super) struct Grant {
    pub(super) actor: Option<String>,
    pub(super) request: String,
}
tokio::task_local! {
    pub(super) static GRANT: Grant;
}
impl Grant {
    /// Node's grant of `request`: the actor its `x-controller-actor` names,
    /// URI-encoded as core/dispatch.ts sends it.
    pub(super) fn of(headers: &hyper::HeaderMap, request: &str) -> Self {
        let actor = headers
            .get("x-controller-actor")
            .and_then(|v| v.to_str().ok())
            .and_then(uri_decoded);
        Self::own(actor, request)
    }
    /// The controller's own sign-in's grant (access.rs): its owner, if one.
    pub(super) fn own(actor: Option<String>, request: &str) -> Self {
        Self {
            actor: actor.filter(|a| !a.is_empty() && !a.chars().any(char::is_control)),
            request: request.to_owned(),
        }
    }
}

/// `decodeURIComponent`, exactly: `%XX` escapes and nothing else (a `+`
/// stays a `+`, as `encodeURIComponent` leaves it). None if malformed.
fn uri_decoded(text: &str) -> Option<String> {
    let b = text.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = std::str::from_utf8(b.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// How long Node may take over one handed-back step (the gateway sync and
/// the session host's restart are the long ones).
const STEP_WAIT: Duration = Duration::from_secs(120);
const STEP_MAX: usize = 1 << 20;
const STEP_PATH: &str = "/api/controller/machine-step";

type Entry<'a> = std::pin::Pin<Box<dyn std::future::Future<Output = Reply> + Send + 'a>>;

macro_rules! entries {
    ($($name:ident => $id:literal),* $(,)?) => {
        $(pub(super) fn $name(_: &Context, v: Value) -> Entry<'_> {
            Box::pin(decide($id, v))
        })*
    };
}
entries! {
    approve_entry => "nodes.approve_node",
    revoke_entry => "nodes.revoke_node",
    forget_entry => "nodes.forget_node",
    policy_entry => "machine.policy",
    accessory_name_entry => "nodes.save_accessory_name",
    grant_santree_entry => "nodes.grant_santree",
    restart_session_host_entry => "nodes.restart_session_host",
    run_gateway_sync_entry => "nodes.run_gateway_sync",
    save_box_providers_entry => "nodes.save_box_providers",
    aoe_name_entry => "aoe.name",
}

// ── Lemonade's lifecycle (host/providers/lifecycle.ts) ──────────────────────

pub(super) fn provider_install_entry(ctx: &Context, v: Value) -> Entry<'_> {
    Box::pin(provider_reply("provider.install", ctx, v))
}
pub(super) fn provider_power_entry(ctx: &Context, v: Value) -> Entry<'_> {
    Box::pin(provider_reply("provider.power", ctx, v))
}
pub(super) fn provider_always_on_entry(ctx: &Context, v: Value) -> Entry<'_> {
    Box::pin(provider_reply("provider.always_on", ctx, v))
}
async fn provider_reply(id: &'static str, ctx: &Context, input: Value) -> Reply {
    output(&provider(id, ctx, input).await?.0)
}

/// One of the three lifecycle writes, as server/providers.ts answers it
/// (`{ok, value: request}` or `{ok: false, reason}`; always-on's `value` is
/// null), and the release an install pinned, which the MCP tool tells.
/// While the machines are Node's, or paused in a handoff, it fails as the
/// empty 500, as the decisions do.
pub(super) async fn provider(
    id: &'static str,
    ctx: &Context,
    input: Value,
) -> Result<(Value, Option<String>), OpError> {
    use crate::controller::providers::Operation;
    let grant = GRANT.try_with(Clone::clone).map_err(|_| OpError::Failed)?;
    let api = super::machines::api().ok_or(OpError::Failed)?;
    // Node's validator throws: the empty 500.
    let op = Operation::decode(id, &input).map_err(|_| OpError::Failed)?;
    let (machine, install) = match &op {
        Operation::Install { machine, .. } => (machine.clone(), true),
        Operation::Power { machine, .. }
        | Operation::AlwaysOn { machine, .. }
        | Operation::Load { machine, .. }
        | Operation::Unload { machine, .. } => (machine.clone(), false),
        _ => return Err(OpError::Failed),
    };
    // The row and the machine's hello, from what the controller holds.
    let seen = {
        let api = api.clone();
        tokio::task::spawn_blocking(move || lifecycle_view(&machine, &api))
            .await
            .map_err(|_| OpError::Failed)?
    };
    let seen = seen.map_err(|error| {
        tracing::warn!(operation = id, error = %format!("{error:#}"), "provider write not run");
        OpError::Failed
    })?;
    // `resolveLemonadeRelease`, asked only where Node asks it: an install on
    // an approved machine whose agent said hello. The feed reader resolves
    // the pin from Lemonade's release list (edge/src/feed/installers.rs);
    // none is Node's "GitHub did not answer".
    let pin = match &seen.hello {
        Some(hello) if install && seen.approved => {
            installer(ctx, hello, input["version"].as_str()).await
        }
        _ => None,
    };
    let answer = tokio::task::spawn_blocking(move || {
        run_provider(id, op, &input, seen, pin.as_ref(), install, &grant, api)
    })
    .await
    .map_err(|_| OpError::Failed)?;
    answer.map_err(|error| {
        tracing::warn!(operation = id, error = %format!("{error:#}"), "provider write not run");
        OpError::Failed
    })
}

/// What the lifecycle plan reads of a machine.
struct LifecycleView {
    approved: bool,
    light: bool,
    hello: Option<crate::link::wire::Hello>,
    providers: Option<Value>,
}

fn lifecycle_view(machine: &str, api: &Api) -> Result<LifecycleView> {
    let file = std::env::var_os("DAEDALUS_CONTROLLER_STORE").context("no store")?;
    let store = Store::open(std::path::Path::new(&file))?;
    let all = store.machines()?;
    let image = all.iter().find(|i| text(i, "id") == Some(machine));
    // `lifecycleHello`: none when the machine has not said hello since the
    // controller started.
    let hello = match image {
        Some(_) => match api.call(ApiRequest::NodesGet(crate::api::wire::NodeGet {
            id: machine.to_owned(),
            full: false,
        })) {
            Ok(d) => {
                let d: Value = serde_json::from_str(d.get())?;
                serde_json::from_value(d["hello"].clone()).ok()
            }
            Err(_) => None,
        },
        None => None,
    };
    Ok(LifecycleView {
        approved: image.is_some_and(|i| text(i, "state") == Some("approved")),
        light: image.is_some_and(|i| light(text(i, "os").unwrap_or(""))),
        hello,
        providers: image
            .and_then(|i| i.get("policy"))
            .and_then(|p| p.get("providers"))
            .filter(|p| !p.is_null())
            .cloned(),
    })
}

/// The pin the feed reader resolves for this machine: `{version, url, size,
/// sha256}`.
async fn installer(
    ctx: &Context,
    hello: &crate::link::wire::Hello,
    version: Option<&str>,
) -> Option<Value> {
    use daedalus_queries::release::wire::{InstallerKind, InstallerQuery, Request};
    let socket = ctx.feeds.as_deref()?;
    let request = Request::Installer(InstallerQuery {
        provider: InstallerKind::Lemonade,
        os: hello.os.clone(),
        arch: hello.arch.clone(),
        os_name: hello.facts.os_name.clone(),
        os_version: hello.facts.os_version.clone(),
        version: version.map(str::to_owned),
    });
    super::feeds::ask(socket, &request).await
}

/// The resolved pin as the one release `choose` picks from: its tag, and
/// its one asset as its URL names it. The plan checks both again.
struct Pinned {
    tag: String,
    name: String,
    url: String,
    size: u64,
    digest: String,
}
fn pinned(pin: &Value) -> Option<Pinned> {
    let url = pin["url"].as_str()?;
    let (tag, name) = url
        .strip_prefix(crate::node::providers::LEMONADE_RELEASES)?
        .split_once('/')?;
    Some(Pinned {
        tag: tag.to_owned(),
        name: name.to_owned(),
        url: url.to_owned(),
        size: pin["size"].as_u64()?,
        digest: format!("sha256:{}", pin["sha256"].as_str()?),
    })
}

#[allow(clippy::too_many_arguments)]
fn run_provider(
    id: &'static str,
    op: crate::controller::providers::Operation,
    input: &Value,
    seen: LifecycleView,
    pin: Option<&Value>,
    install: bool,
    grant: &Grant,
    api: Arc<Api>,
) -> Result<(Value, Option<String>)> {
    use crate::controller::providers::{self, Asset, Listed, Plan};
    let actor = grant.actor.as_deref().context("the grant names no actor")?;
    let file = std::env::var_os("DAEDALUS_CONTROLLER_STORE").context("no store")?;
    let mut store = Store::open(std::path::Path::new(&file))?;
    let owner = store
        .machines_owner()?
        .context("the machines were never handed over")?;
    ensure!(
        owner.executor == Executor::Rust && !owner.paused,
        "Rust does not own the machines now"
    );
    let machine = input["machine"].as_str().unwrap_or_default().to_owned();
    let view = providers::Machine {
        id: &machine,
        approved: seen.approved,
        listed: seen.approved && !seen.light,
        revision: 0,
        hello: seen.hello.as_ref(),
    };
    let p = pin.and_then(pinned);
    let listed: Option<Vec<Listed<'_>>> = p.as_ref().map(|p| {
        vec![Listed {
            tag: &p.tag,
            draft: false,
            prerelease: false,
            assets: vec![Asset {
                name: &p.name,
                url: &p.url,
                size: p.size,
                digest: Some(&p.digest),
            }],
        }]
    });
    let wanted = input["version"].as_str();
    // Only the release the reader resolved is listed, so it is the newest
    // the plan can know of: `latest` holds for an install that names none.
    let release = install.then(|| providers::choose(listed.as_deref(), wanted, true));
    let plan = match providers::plan(op, Some(&view), crate::util::mint_id(), release) {
        Ok(plan) => plan,
        Err(reason) => return Ok((providers::refused(&reason), None)),
    };
    let Plan::Change {
        machine, effect, ..
    } = plan
    else {
        bail!("{id} planned no change");
    };
    let version = effect.desired_pin().map(|p| p.version);
    let intent: [u8; 32] =
        Sha256::digest(serde_json::to_vec(&json!({"id": id, "input": input}))?).into();
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Micros, false);
    let turn = Turn {
        fence: owner.fence(),
        request: Request {
            principal: actor,
            operation: id,
            target: &machine,
            key: &grant.request,
            intent: &intent,
        },
        by: actor,
        now: &now,
    };
    let mut live = Live {
        api,
        sql: mirror::Psql::from_env().context("no psql for the machines")?,
        store: file.into(),
        actor: actor.to_owned(),
    };
    let residency = matches!(effect, providers::Effect::Residency(_));
    let reply = exec::run(
        &mut store,
        &turn,
        Work::Provider {
            machine: machine.clone(),
            effect,
            stored: seen.providers,
        },
        &mut live,
    );
    // A model's load or unload answers the controller's refusal in words
    // (server/providers.ts `send`'s catch, `errorText`); the lifecycle
    // writes throw it.
    let reply = match reply {
        Err(e) if residency => match e.downcast_ref::<Refused>() {
            Some(r) => providers::refused(&r.sentence()),
            None => return Err(e),
        },
        other => other?,
    };
    Ok((reply, version))
}

/// The controller's own API refused a forwarded verb: its words.
#[derive(Debug)]
struct Refused {
    method: String,
    msg: String,
}
impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.method, self.msg)
    }
}
impl std::error::Error for Refused {}
impl Refused {
    /// `errorText`: the message's first line, at most 300 UTF-16 units.
    fn sentence(&self) -> String {
        let line = self.msg.split('\n').next().unwrap_or_default();
        let mut units = 0;
        line.chars()
            .take_while(|c| {
                units += c.len_utf16();
                units <= 300
            })
            .collect()
    }
}

// ── The machine verbs (server/nodes.ts, server/claude.ts) ───────────────────

pub(super) fn command_entry(_: &Context, v: Value) -> Entry<'_> {
    Box::pin(verb("machine.command", v))
}
pub(super) fn claude_session_entry(_: &Context, v: Value) -> Entry<'_> {
    Box::pin(verb("claude.session", v))
}
pub(super) fn claude_restart_entry(_: &Context, v: Value) -> Entry<'_> {
    Box::pin(verb("claude.restart", v))
}
pub(super) fn rotate_entry(_: &Context, v: Value) -> Entry<'_> {
    Box::pin(verb("nodes.rotate_controller_key", v))
}
pub(super) fn load_model_entry(ctx: &Context, v: Value) -> Entry<'_> {
    Box::pin(provider_reply("providers.load_provider_model", ctx, v))
}
pub(super) fn unload_model_entry(ctx: &Context, v: Value) -> Entry<'_> {
    Box::pin(provider_reply("providers.unload_provider_model", ctx, v))
}

/// `nodes.gateway_sync` (`readLastGatewaySync`): the last sync's summary,
/// null before the first. The sync is Rust's while it owns the machines.
pub(super) fn gateway_sync_entry(_: &Context, _: Value) -> Entry<'_> {
    Box::pin(async { output(&exec::gateway::last()) })
}

/// One verb forwarded to the controller's own API, as Node forwards it:
/// its answer, every refusal thrown (the empty 500).
async fn verb(id: &'static str, input: Value) -> Reply {
    let grant = GRANT.try_with(Clone::clone).map_err(|_| OpError::Failed)?;
    let api = super::machines::api().ok_or(OpError::Failed)?;
    let answer = tokio::task::spawn_blocking(move || run_verb(id, &input, &grant, api))
        .await
        .map_err(|_| OpError::Failed)?;
    match answer {
        Ok(Some(value)) => output(&value),
        Ok(None) => Err(OpError::Failed),
        Err(error) => {
            tracing::warn!(operation = id, error = %format!("{error:#}"), "machine verb not run");
            Err(OpError::Failed)
        }
    }
}

/// None is a refusal Node throws: its validator's, or `sendNodeCommand`'s
/// (no such machine, a phone).
fn run_verb(
    id: &'static str,
    input: &Value,
    grant: &Grant,
    api: Arc<Api>,
) -> Result<Option<Value>> {
    use crate::controller::machines::{Operation, Target};
    let actor = grant.actor.as_deref().context("the grant names no actor")?;
    let file = std::env::var_os("DAEDALUS_CONTROLLER_STORE").context("no store")?;
    let mut store = Store::open(std::path::Path::new(&file))?;
    let owner = store
        .machines_owner()?
        .context("the machines were never handed over")?;
    ensure!(
        owner.executor == Executor::Rust && !owner.paused,
        "Rust does not own the machines now"
    );
    let Ok(op) = Operation::decode(id, input) else {
        return Ok(None);
    };
    // `nodeById`, any state: the machine a command names.
    let machine = match &op {
        Operation::Command(c) => Some(c.id.clone()),
        Operation::Session { node, .. } => node.clone(),
        _ => None,
    };
    let all = store.machines()?;
    let row = machine
        .as_deref()
        .and_then(|m| all.iter().find(|i| text(i, "id") == Some(m)));
    let target = row.map(|i| Target {
        id: text(i, "id").unwrap_or_default(),
        light: light(text(i, "os").unwrap_or("")),
    });
    let Ok(request) = op.plan(target.as_ref()) else {
        return Ok(None);
    };
    let target = machine.unwrap_or_else(|| "box".to_owned());
    let intent: [u8; 32] =
        Sha256::digest(serde_json::to_vec(&json!({"id": id, "input": input}))?).into();
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Micros, false);
    let turn = Turn {
        fence: owner.fence(),
        request: Request {
            principal: actor,
            operation: id,
            target: &target,
            key: &grant.request,
            intent: &intent,
        },
        by: actor,
        now: &now,
    };
    let mut live = Live {
        api,
        sql: mirror::Psql::from_env().context("no psql for the machines")?,
        store: file.into(),
        actor: actor.to_owned(),
    };
    Ok(Some(exec::run(
        &mut store,
        &turn,
        Work::Machine(request),
        &mut live,
    )?))
}

async fn decide(id: &'static str, input: Value) -> Reply {
    let grant = GRANT.try_with(Clone::clone).map_err(|_| OpError::Failed)?;
    let api = super::machines::api().ok_or(OpError::Failed)?;
    let answer =
        tokio::task::spawn_blocking(move || run_decision(id, input, &grant, &grant.request, api))
            .await
            .map_err(|_| OpError::Failed)?;
    match answer {
        Ok(Ok(value)) => output(&value),
        // Node's refusal, thrown: its empty 500, logged by its name alone.
        Ok(Err(())) => Err(OpError::Failed),
        Err(error) => {
            tracing::warn!(operation = id, error = %format!("{error:#}"), "machine decision not run");
            Err(OpError::Failed)
        }
    }
}

/// Ok(Err(())) is a refusal the plan throws, as Node's validator or handler
/// does; Err is a decision that could not be run. `key` is the run's key:
/// the request's id, or that id and a part for one write of several.
fn run_decision(
    id: &'static str,
    input: Value,
    grant: &Grant,
    key: &str,
    api: Arc<Api>,
) -> Result<std::result::Result<Value, ()>> {
    let actor = grant.actor.as_deref().context("the grant names no actor")?;
    let file = std::env::var_os("DAEDALUS_CONTROLLER_STORE").context("no store")?;
    let mut store = Store::open(std::path::Path::new(&file))?;
    let owner = store
        .machines_owner()?
        .context("the machines were never handed over")?;
    ensure!(
        owner.executor == Executor::Rust && !owner.paused,
        "Rust does not own the machines now"
    );
    let Ok(op) = decisions::decode(id, &input) else {
        return Ok(Err(()));
    };
    let mut sql = mirror::Psql::from_env().context("no psql for the machines")?;
    let target = target_of(&op).unwrap_or("box").to_owned();
    let view = view_of(&store, &op, &mut sql, &api)?;
    let Ok(plan) = decisions::plan(op, &view) else {
        return Ok(Err(()));
    };
    let intent: [u8; 32] =
        Sha256::digest(serde_json::to_vec(&json!({"id": id, "input": input}))?).into();
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Micros, false);
    let turn = Turn {
        fence: owner.fence(),
        request: Request {
            principal: actor,
            operation: id,
            target: &target,
            key,
            intent: &intent,
        },
        by: actor,
        now: &now,
    };
    let mut live = Live {
        api,
        sql,
        store: file.into(),
        actor: actor.to_owned(),
    };
    Ok(Ok(exec::run(
        &mut store,
        &turn,
        Work::Decision(plan),
        &mut live,
    )?))
}

// ── a model's placement (nodes/placement.rs, wave 6.6.6) ────────────────────

/// One model's entry on one machine's provider, as `machine.policy` writes
/// it: the store's current `providers`, this model's entry replaced (None
/// drops it), the rest as they are. Each write of a placement is its own
/// run, keyed by the request's id and `part`, so a repeated request is
/// refused and no part runs twice. Answers the entry it replaced, for the
/// placement to put back if a later part fails; Ok(Err(())) is a refusal.
pub(super) fn write_model_policy(
    grant: &Grant,
    api: Arc<Api>,
    part: &str,
    machine: &str,
    kind: &str,
    model: &str,
    entry: Option<Value>,
) -> Result<std::result::Result<Option<Value>, ()>> {
    let file = std::env::var_os("DAEDALUS_CONTROLLER_STORE").context("no store")?;
    let store = Store::open(std::path::Path::new(&file))?;
    let all = store.machines()?;
    let image = all
        .iter()
        .find(|i| text(i, "id") == Some(machine))
        .context("no such machine")?;
    let mut providers = image
        .get("policy")
        .and_then(|p| p.get("providers"))
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    drop(store);
    let provider = providers
        .entry(kind.to_owned())
        .or_insert_with(|| json!({}));
    let provider = provider
        .as_object_mut()
        .context("a provider that is not an object")?;
    let models = provider
        .entry("models".to_owned())
        .or_insert_with(|| json!({}));
    let models = models
        .as_object_mut()
        .context("models that are not an object")?;
    let before = match entry {
        Some(e) => models.insert(model.to_owned(), e),
        None => models.remove(model),
    };
    let input = json!({"id": machine, "set": {"providers": providers}});
    let key = format!("{}#{part}", grant.request);
    Ok(
        match run_decision("machine.policy", input, grant, &key, api)? {
            Ok(v) if v.get("ok") == Some(&Value::Bool(true)) => Ok(before),
            _ => Err(()),
        },
    )
}

/// This box's subgen, offered or not under `alias`, as the box's provider
/// page saves it (`nodes.save_box_providers`), keyed as above.
pub(super) fn write_box_subgen(
    grant: &Grant,
    api: Arc<Api>,
    part: &str,
    offer: bool,
    alias: &str,
) -> Result<std::result::Result<(), ()>> {
    let key = format!("{}#{part}", grant.request);
    let input = json!({"subgen": {"offer": offer, "alias": alias}});
    Ok(
        match run_decision("nodes.save_box_providers", input, grant, &key, api)? {
            Ok(v) if v.get("ok") == Some(&Value::Bool(true)) => Ok(()),
            _ => Err(()),
        },
    )
}

/// The machine an operation names.
fn target_of(op: &Decoded) -> Option<&str> {
    match op {
        Decoded::Approve { id }
        | Decoded::Revoke { id }
        | Decoded::Forget { id }
        | Decoded::Policy { id, .. }
        | Decoded::GrantSantree { id, .. } => Some(id),
        Decoded::WatchName { phone, .. } => Some(phone),
        _ => None,
    }
}

fn text<'a>(i: &'a Image, k: &str) -> Option<&'a str> {
    i.get(k).and_then(Value::as_str)
}

/// `netNameOf`: the policy's label, else the hostname's slug.
fn net_name(i: &Image) -> String {
    match i.get("policy").and_then(|p| p.get("name")) {
        Some(Value::String(s)) => s.clone(),
        _ => crate::controller::roster::slug(text(i, "hostname").unwrap_or("")),
    }
}

fn light(os: &str) -> bool {
    matches!(os, "ios" | "ipados")
}

/// What Node reads beside the row, from what the controller holds.
fn view_of(store: &Store, op: &Decoded, sql: &mut dyn mirror::Sql, api: &Api) -> Result<View> {
    let all = store.machines()?;
    let id = target_of(op);
    let image = id.and_then(|id| all.iter().find(|i| text(i, "id") == Some(id)));
    let row = image.map(|i| {
        let os = text(i, "os").unwrap_or("");
        let policy = i.get("policy");
        Row {
            approved: text(i, "state") == Some("approved"),
            light: light(os),
            fingerprint: super::nodes::fingerprint(text(i, "public_key").unwrap_or("")),
            public_key: text(i, "public_key").unwrap_or("").to_owned(),
            santree: policy.and_then(|p| p.get("santree")) == Some(&Value::Bool(true)),
            providers: policy.and_then(|p| p.get("providers")).cloned(),
            // `watchOf(keptDeviceFacts(n.device))`.
            watch: i
                .get("device")
                .and_then(|d| d.get("accessories"))
                .and_then(Value::as_array)
                .is_some_and(|a| a.iter().any(|a| a.get("kind") == Some(&json!("watch")))),
            // Its hello's release, without build metadata (`0.40.0+g1a2b`).
            agent_version: text(i, "agent_version")
                .map(|v| v.split('+').next().unwrap_or(v).to_owned()),
        }
    });
    let tunnel = match (op, id) {
        (Decoded::Revoke { .. } | Decoded::Forget { .. }, Some(id)) => mirror::has_tunnel(sql, id)?,
        _ => false,
    };
    // `netNameTakenBy(name, id)`: another approved machine, not a phone,
    // already called the name a patch sets.
    let name_taken_by = match (op, id) {
        (Decoded::Policy { set, .. }, Some(id)) => match set.get("name") {
            Some(Value::String(name)) => all
                .iter()
                .filter(|i| text(i, "id") != Some(id))
                .filter(|i| text(i, "state") == Some("approved"))
                .filter(|i| !light(text(i, "os").unwrap_or("")))
                .find(|i| &net_name(i) == name)
                .and_then(|i| text(i, "hostname"))
                .map(str::to_owned),
            _ => None,
        },
        _ => None,
    };
    // `readSessionHost` is null where the box serves no session host.
    let session_host = match op {
        Decoded::GrantSantree { .. } | Decoded::RestartSessionHost => {
            match api.call(ApiRequest::SantreeStatus) {
                Ok(_) => true,
                Err(e) if e.code == crate::ipc::rpc::ErrorCode::Unsupported => false,
                Err(e) => bail!("the session host could not be read: {}", e.msg),
            }
        }
        _ => false,
    };
    Ok(View {
        row,
        tunnel,
        name_taken_by,
        session_host,
    })
}

/// The effects, live.
struct Live {
    api: Arc<Api>,
    sql: mirror::Psql,
    store: std::path::PathBuf,
    actor: String,
}

impl Live {
    /// The journal into `nodes` before Node reads it; nothing once
    /// replication stopped (6.3.5), when Node reads the registry itself.
    fn flush(&mut self) -> Result<()> {
        if !mirror::passive() {
            return Ok(());
        }
        let mut store = Store::open(&self.store)?;
        while mirror::push(&mut store, &mut self.sql, 256)? > 0 {}
        Ok(())
    }
    /// One step handed back to Node, after the flush; its answer.
    fn hand(&mut self, step: Value) -> Result<Value> {
        self.flush()?;
        post(&step)
    }
    /// A step whose failure Node logs and goes past.
    fn hand_quietly(&mut self, step: Value) {
        let name = step["step"].clone();
        if let Err(error) = self.hand(step) {
            tracing::warn!(step = %name, error = %format!("{error:#}"), "machine step not done");
        }
    }
}

/// Refresh the complete desired set from the acknowledged passive copy.
#[cfg(target_os = "linux")]
pub(in crate::service) fn refresh_desired() -> Result<()> {
    post(&json!({"step":"sync-now"})).map(drop)
}

/// One body to Node's step door; its `value`.
pub(in crate::service::web) fn post(step: &Value) -> Result<Value> {
    let body = serde_json::to_vec(step)?;
    let socket = std::env::var_os("DAEDALUS_WEB_LEGACY").context("no app socket")?;
    let mut s = std::os::unix::net::UnixStream::connect(&socket)?;
    ensure!(
        crate::os::peer_uid(&s).is_some() && crate::os::peer_uid(&s) == crate::os::own_uid(),
        "the app's socket is not served by this agent's user"
    );
    s.set_read_timeout(Some(STEP_WAIT))?;
    s.set_write_timeout(Some(STEP_WAIT))?;
    s.write_all(
        format!(
            "POST {STEP_PATH} HTTP/1.0\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
            body.len()
        )
        .as_bytes(),
    )?;
    s.write_all(&body)?;
    let mut raw = Vec::new();
    s.take(STEP_MAX as u64 + 1).read_to_end(&mut raw)?;
    ensure!(raw.len() <= STEP_MAX, "the app's answer is too large");
    let body = ok_body(&raw).context("the app refused the step")?;
    let answer: Value = serde_json::from_slice(body)?;
    Ok(answer.get("value").cloned().unwrap_or(Value::Null))
}

/// The evidence for a lost answer, live: the session host from the
/// controller's own API, the rest from Node's tables through its step
/// door's `inspect`, which reads and never runs the step.
struct Evidence {
    api: Option<Arc<Api>>,
}

impl exec::Inspect for Evidence {
    fn inspect(&mut self, body: &Value, since: &str) -> Result<Option<bool>> {
        if body["step"] == "restart-session-host" {
            let api = self.api.as_ref().context("no controller API yet")?;
            let status = api
                .call(ApiRequest::SantreeStatus)
                .map_err(|e| anyhow::anyhow!("santree.status: {}", e.msg))?;
            let status: Value = serde_json::from_str(status.get())?;
            return Ok(restart_evidence(&status));
        }
        let ms = chrono::DateTime::parse_from_rfc3339(since)?.timestamp_millis();
        if body["step"] == "gateway-sync" {
            // Rust runs the sync now. It converges: a run begun since is
            // what the lost one was for (machine-steps.ts `inspect`).
            return Ok(exec::gateway::last()
                .filter(|s| s.at >= ms)
                .map(|s| s.error.is_none()));
        }
        Ok(post(&json!({"inspect": body, "since": ms}))?.as_bool())
    }
}

/// A restart was for the installed build to run: done once the host runs
/// it, not done while it runs and still waits for one. Stale or missing,
/// nothing can be told yet.
fn restart_evidence(status: &Value) -> Option<bool> {
    match (
        status["state"].as_str(),
        status["restart_pending"].as_bool(),
    ) {
        (Some("running"), Some(pending)) => Some(!pending),
        _ => None,
    }
}

/// One reconcile pass over the machines' runs in doubt, while Rust owns
/// them (running or paused in a handoff). The machines-owner thread calls
/// it each tick; it settles only on evidence and never re-sends a step.
pub(in crate::service) fn reconcile_now(store: &std::path::Path) -> Result<usize> {
    let mut store = Store::open(store)?;
    let Some(owner) = store.machines_owner()? else {
        return Ok(0);
    };
    if owner.executor != Executor::Rust {
        return Ok(0);
    }
    let mut evidence = Evidence {
        api: super::machines::api(),
    };
    exec::reconcile(&mut store, owner.fence(), &mut evidence)
}

/// The body of an HTTP/1.x 200 that is not chunked and is as long as it says.
fn ok_body(raw: &[u8]) -> Option<&[u8]> {
    let end = raw.windows(4).position(|w| w == b"\r\n\r\n")?;
    let head = std::str::from_utf8(&raw[..end]).ok()?;
    let body = &raw[end + 4..];
    let mut lines = head.split("\r\n");
    let mut words = lines.next()?.split(' ');
    if !words.next()?.starts_with("HTTP/1.") || words.next()? != "200" {
        return None;
    }
    for line in lines {
        let (name, value) = line.split_once(':')?;
        if name.eq_ignore_ascii_case("transfer-encoding") {
            return None;
        }
        if name.eq_ignore_ascii_case("content-length")
            && value.trim().parse::<usize>().ok()? != body.len()
        {
            return None;
        }
    }
    Some(body)
}

impl Effects for Live {
    fn pending(&mut self, id: &str) -> Result<Option<Image>> {
        let d = self
            .api
            .call(ApiRequest::NodesGet(crate::api::wire::NodeGet {
                id: id.to_owned(),
                full: false,
            }))
            .map_err(|e| anyhow::anyhow!("nodes.get: {}", e.msg))?;
        let d: Value = serde_json::from_str(d.get())?;
        pending_image(&d).map(Some)
    }
    fn sync_desired(&mut self) -> Result<()> {
        self.hand(json!({"step": "sync-now"})).map(drop)
    }
    fn after_decision(&mut self) {
        self.hand_quietly(json!({"step": "after-decision"}));
    }
    fn request_gateway_sync(&mut self) {
        // Rust runs the sync while it owns the machines (6.3.4).
        exec::gateway::request();
    }
    fn refresh_runner_pins(&mut self) {
        self.hand_quietly(json!({"step": "refresh-runner-pins"}));
    }
    fn forward(&mut self, method: &str, params: &Value) -> Result<Value> {
        let mut o = serde_json::Map::new();
        o.insert("m".into(), json!(method));
        if !params.is_null() {
            o.insert("p".into(), params.clone());
        }
        let request: ApiRequest = serde_json::from_value(Value::Object(o))?;
        let answer = self.api.call(request).map_err(|e| {
            anyhow::Error::new(Refused {
                method: method.to_owned(),
                msg: e.msg,
            })
        })?;
        Ok(serde_json::from_str(answer.get())?)
    }
    fn answer(&mut self, step: &Step) -> Result<Value> {
        match step {
            // "Sync now": the run Rust makes, shared with one in flight.
            Step::GatewaySync => {
                let summary = exec::gateway::sync_now().context("the gateway sync did not run")?;
                Ok(serde_json::to_value(summary)?)
            }
            Step::RestartSessionHost => {
                let body = exec::in_flight(step, &self.actor).context("a step Node answers")?;
                self.hand(body)
            }
            other => bail!("{other:?} has no answer"),
        }
    }
    fn delegate(&mut self, step: &Step) -> Result<()> {
        // The game tables are Rust's while it owns the machines: a taught
        // name goes into the copy, and on to Postgres with the journal.
        if let Step::TeachAoeName { kind, id, name } = step {
            let mut store = Store::open(&self.store)?;
            let owner = store.machines_owner()?.context("no machines owner")?;
            ensure!(
                owner.executor == daedalus_store::ownership::Executor::Rust && !owner.paused,
                "Rust does not own the machines now"
            );
            let fence = owner.fence();
            return super::games::teach(&mut store, fence, kind, *id, name);
        }
        let body = match step {
            Step::DropToken { .. }
            | Step::ReleaseTunnel { .. }
            | Step::WriteSetting { .. }
            | Step::TeachAoeName { .. } => {
                exec::in_flight(step, &self.actor).context("a step Node does")?
            }
            other => bail!("{other:?} is not Node's"),
        };
        // `dropNodeToken` and `releaseTunnel` log and go on; the others throw.
        match step {
            Step::DropToken { .. } | Step::ReleaseTunnel { .. } => {
                self.hand_quietly(body);
                Ok(())
            }
            _ => self.hand(body).map(drop),
        }
    }
}

/// `enrollValues(nodes.get)`: the columns of a new row from the key the
/// controller holds pending and its hello.
fn pending_image(d: &Value) -> Result<Image> {
    ensure!(
        d["state"] == "pending",
        "the controller does not hold this key pending"
    );
    let key = d["public_key"]
        .as_str()
        .context("no key")?
        .to_ascii_lowercase();
    ensure!(
        key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit()),
        "the controller's key is not 64 hex characters"
    );
    let h = &d["hello"];
    let hostname = h["hostname"].as_str().unwrap_or("");
    ensure!(!hostname.is_empty(), "no hello yet; wait for it to connect");
    let mut i = Image::new();
    i.insert("public_key".into(), json!(key));
    i.insert("hostname".into(), json!(hostname));
    for (col, k) in [
        ("os", "os"),
        ("arch", "arch"),
        ("agent_version", "agent_version"),
    ] {
        i.insert(
            col.into(),
            json!(h[k].as_str().context("a hello without its facts")?),
        );
    }
    i.insert("mac".into(), h["mac"].clone());
    i.insert("lan_ip".into(), h["lan_ip"].clone());
    Ok(i)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The feed reader's pin becomes the one release the plan chooses from:
    /// the newest when none is named, the named one when it is that one, and
    /// a URL outside Lemonade's releases is no release.
    #[test]
    fn a_resolved_pin_is_the_release_the_plan_checks() {
        use crate::controller::providers::{choose, Asset, Listed};
        let sha = "ab".repeat(32);
        let url = format!(
            "{}v2026.51.5/Lemonade-2026.51.5-Darwin.pkg",
            crate::node::providers::LEMONADE_RELEASES
        );
        let p = pinned(&json!({"version": "v2026.51.5", "url": url, "size": 42, "sha256": sha}))
            .unwrap();
        assert_eq!(
            (p.tag.as_str(), p.name.as_str(), p.size),
            ("v2026.51.5", "Lemonade-2026.51.5-Darwin.pkg", 42)
        );
        assert_eq!(p.digest, format!("sha256:{sha}"));
        let list = [Listed {
            tag: &p.tag,
            draft: false,
            prerelease: false,
            assets: vec![Asset {
                name: &p.name,
                url: &p.url,
                size: p.size,
                digest: Some(&p.digest),
            }],
        }];
        let newest = choose(Some(&list), None, true).unwrap();
        assert!(newest.latest && newest.fresh && newest.stable);
        assert_eq!(
            choose(Some(&list), Some("2026.51.5"), true).unwrap().tag,
            "v2026.51.5"
        );
        assert_eq!(
            choose(None, None, true).err().unwrap(),
            "GitHub did not answer for Lemonade’s releases"
        );
        assert!(
            pinned(&json!({"url": "https://example.com/v1/x", "size": 1, "sha256": sha})).is_none()
        );
    }

    #[test]
    fn the_actor_is_decoded_as_node_encoded_it() {
        let grant = |v: &str| {
            let mut h = hyper::HeaderMap::new();
            h.insert("x-controller-actor", v.parse().unwrap());
            Grant::of(&h, "r").actor
        };
        // encodeURIComponent('a+b c@x.org'): a `+` is kept, a space escaped.
        assert_eq!(grant("a+b%20c%40x.org").as_deref(), Some("a+b c@x.org"));
        assert_eq!(grant("%C3%A9").as_deref(), Some("é"));
        assert_eq!(grant("bad%2"), None);
        assert_eq!(grant("%0Aowner"), None);
        assert_eq!(grant(""), None);
        assert_eq!(
            Grant::own(Some("ada".into()), "r").actor.as_deref(),
            Some("ada")
        );
        assert_eq!(Grant::own(None, "r").actor, None);
    }

    #[test]
    fn a_pending_key_becomes_the_columns_node_writes() {
        let d = json!({"id": "0123456789abcdef", "state": "pending",
            "public_key": "AB".repeat(32),
            "hello": {"hostname": "mac", "os": "macos", "arch": "aarch64",
                      "agent_version": "0.40.0", "mac": null, "lan_ip": "192.0.2.4"}});
        let i = pending_image(&d).unwrap();
        assert_eq!(i["public_key"], json!("ab".repeat(32)));
        assert_eq!(i["agent_version"], json!("0.40.0"));
        assert_eq!(i["lan_ip"], json!("192.0.2.4"));
        assert_eq!(i["mac"], Value::Null);
        let mut approved = d.clone();
        approved["state"] = json!("approved");
        assert!(pending_image(&approved).is_err());
        let mut silent = d;
        silent["hello"]["hostname"] = json!("");
        assert!(pending_image(&silent).is_err());
    }

    #[test]
    fn only_a_200_of_its_stated_length_is_an_answer() {
        let ok = b"HTTP/1.1 200 OK\r\nContent-Length: 14\r\n\r\n{\"value\":null}";
        assert_eq!(ok_body(ok), Some(&b"{\"value\":null}"[..]));
        assert!(ok_body(b"HTTP/1.1 400 Bad\r\n\r\n").is_none());
        assert!(ok_body(b"HTTP/1.1 200 OK\r\nContent-Length: 99\r\n\r\n{}").is_none());
        assert!(ok_body(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n").is_none());
    }

    #[test]
    fn a_machine_goes_by_its_label_else_its_hostname() {
        let mut i = Image::new();
        i.insert("hostname".into(), json!("Ada's Laptop"));
        i.insert("policy".into(), json!({}));
        assert_eq!(
            net_name(&i),
            crate::controller::roster::slug("Ada's Laptop")
        );
        i.insert("policy".into(), json!({"name": "mbp"}));
        assert_eq!(net_name(&i), "mbp");
    }

    /// A model's load or unload answers the controller's refusal as
    /// `errorText` reads it: the first line, at most 300 UTF-16 units, and
    /// the refusal is told apart from any other failure of the run.
    #[test]
    fn a_refused_residency_verb_is_answered_in_its_words() {
        let r = Refused {
            method: "nodes.provider_model".into(),
            msg: "that machine is offline\nsecond line".into(),
        };
        assert_eq!(r.sentence(), "that machine is offline");
        assert_eq!(
            r.to_string(),
            "nodes.provider_model: that machine is offline\nsecond line"
        );
        let long = Refused {
            method: "m".into(),
            msg: "😀".repeat(200),
        };
        assert_eq!(long.sentence().chars().count(), 150);
        let e = anyhow::Error::new(r).context("the run");
        assert!(e.downcast_ref::<Refused>().is_some());
        assert!(anyhow::anyhow!("store").downcast_ref::<Refused>().is_none());
    }
}
