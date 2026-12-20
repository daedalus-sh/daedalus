//! The nine /mcp writes that stayed on Node until wave 6.9.4: Apply, the
//! image update and its queue, the game versions, the engine and Claude
//! Code pins. Each is the app's tool body over the app's flow
//! (`host/apply-flow.ts`, `update-flow.ts`, `mcp/ops.ts`,
//! `core/update-queue.ts`, `mcp/versions.ts`, `version-update.ts`,
//! `engine-flow.ts`, `claude-code-flow.ts`, `flow.ts`, `root-verb.ts`), in
//! its order: check the input, refuse while the verb runs, prepare, start.
//! The start is the controller's own (`root.run`, `apply.run`,
//! `updates.queue.*`): the same root verbs and the same guards as the
//! buttons, and the helper is still the last word on one run at a time.
//!
//! Every answer keeps the app's words: a flow's refusal is `code: reason`,
//! a thrown error its message, a success `JSON.stringify(value, null, 2)`.
//! The actor is the grant's (`mcp:<label>`), never an argument.
use super::super::{
    feeds, machines,
    operations::{Context, OpError},
    reports::{self, J},
};
use super::{
    get, status, text,
    tools::{approved_write, obj, s, Run},
    updates, Outcome,
};
use crate::api::wire::{
    ApiRequest, ApplyRun, NodesTableRow, NodesWriteFile, RootRun, UpdatesQueueRun,
    UpdatesQueueWrite,
};
use serde::Serialize;
use serde_json::Value;
use std::sync::LazyLock;
use tokio::sync::Mutex;

// ── the shared steps ────────────────────────────────────────────────────────

/// Each flow's chain (`defineGate`'s `serialised`): check-then-start never
/// interleaves within this process. Node's chain is its own; the helper
/// refuses a second run of a verb whichever door asks.
static APPLY: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));
static IMAGE: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));
static ENGINE: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));
static CLAUDE: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));
static VERSION: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));

// The environment the flows read: the process's, or in tests a task's own,
// so parallel tests never share a variable.
#[cfg(test)]
tokio::task_local! {
    pub(super) static ENV: std::collections::HashMap<&'static str, String>;
}
fn env(name: &'static str) -> Option<String> {
    #[cfg(test)]
    if let Ok(v) = ENV.try_with(|e| e.get(name).cloned()) {
        return v;
    }
    std::env::var(name).ok()
}
fn verbs() -> Result<std::path::PathBuf, OpError> {
    env("DAEDALUS_MCP_VERBS")
        .map(std::path::PathBuf::from)
        .filter(|p| p.is_absolute())
        .ok_or(OpError::Failed)
}
fn site() -> Option<std::path::PathBuf> {
    env("DAEDALUS_CONTROLLER_SITE")
        .map(std::path::PathBuf::from)
        .filter(|p| p.is_absolute())
}

/// The write's actor, once `approved_write` has checked the grant.
fn writer(name: &'static str, write: bool) -> Result<String, OpError> {
    approved_write(name, write)?;
    super::super::machine_writes::GRANT
        .try_with(|g| g.actor.clone())
        .ok()
        .flatten()
        .ok_or(OpError::Failed)
}

/// A flow's refusal, as the tools word it: `${code}: ${reason}`.
fn refused(code: &str, reason: &str) -> Outcome {
    Outcome::refuse(format!("{code}: {reason}"))
}

/// How a flow ended, before a door words it. The tools answer a refusal as
/// `${code}: ${reason}` and a throw with its message; the phone's routes
/// (`api/v1/handle.ts`) answer each in their own envelope. The flows are
/// the same for both doors; only these words differ.
#[derive(Debug, PartialEq)]
pub(in crate::service::web) enum Flow {
    /// The flow's value.
    Value(J),
    /// The flow's own refusal (`{ ok: false, code, reason }`).
    Refused(String, String),
    /// A thrown `Error`'s message (a `QueueMoving` among them).
    Threw(String),
    /// A `ControllerError` the flow let through: its code and message.
    Controller(String, String),
}
impl Flow {
    fn refused(code: &str, reason: &str) -> Self {
        Self::Refused(code.to_owned(), reason.to_owned())
    }
    /// The tools' words: `ok(value)`, `refuse(\`${code}: ${reason}\`)`, or
    /// the thrown error's message, which the SDK answers with.
    pub(super) fn tool(self) -> Outcome {
        match self {
            Self::Value(v) => Outcome::value(&v),
            Self::Refused(code, reason) => refused(&code, &reason),
            Self::Threw(message) | Self::Controller(_, message) => Outcome::refuse(message),
        }
    }
    /// A controller refusal, with its code as the wire spells it.
    fn controller(e: crate::ipc::rpc::ApiError) -> Self {
        let code = serde_json::to_value(e.code)
            .ok()
            .and_then(|c| c.as_str().map(str::to_owned))
            .unwrap_or_default();
        Self::Controller(code, e.msg)
    }
}
/// `QueueMoving`'s sentence, thrown.
fn moving(why: &str) -> Flow {
    Flow::Threw(updates::moving_text(why))
}

/// The actor the phone's door named for this write (`node:<name>`, from
/// `assertMachineActor`), once the app granted it: never an argument, and
/// never an MCP token's.
pub(in crate::service::web) fn phone_actor() -> Result<String, OpError> {
    super::super::machine_writes::GRANT
        .try_with(|g| g.actor.clone())
        .ok()
        .flatten()
        .filter(|a| {
            a.strip_prefix("node:")
                .is_some_and(|name| !name.trim().is_empty())
        })
        .ok_or(OpError::Failed)
}

/// `String.prototype.trim`.
pub(super) fn js_trim(text: &str) -> &str {
    text.trim_matches(super::super::machines::js_space)
}

/// `errorText` (lib/redact.ts): the first line, at most 300 UTF-16 units.
pub(in crate::service::web) fn error_text(message: &str) -> String {
    let line = message.split('\n').next().unwrap_or_default();
    let mut units = 0;
    line.chars()
        .take_while(|c| {
            units += c.len_utf16();
            units <= 300
        })
        .collect()
}

/// A verb's status, as `readStatus` gives it (a dead run reads as failed);
/// None for no verbs directory, which the app never lacks.
async fn status_of(verb: &str) -> Result<J, OpError> {
    Ok(status::read(&verbs()?, verb).await)
}
/// `state === 'running'`.
fn running(status: &J) -> bool {
    get(status, "state") == Some(&s("running"))
}
fn phase(status: &J) -> String {
    text(get(status, "phase")).unwrap_or_default()
}

/// How a start went (`RootStart`): the run's id, or the code and reason.
type Start = Result<String, (&'static str, String)>;

/// `defineRootVerb`'s `start`: `root.run` detached, answered once the
/// verb's unit has started.
async fn root_start(verb: &str, payload: String) -> Result<Start, OpError> {
    let answer = machines::call(ApiRequest::RootRun(RootRun {
        verb: verb.into(),
        selectors: Default::default(),
        payload: Some(payload),
        detach: Some(true),
    }))
    .await?;
    Ok(match answer {
        Err(e) => Err(("unavailable", error_text(&e.msg))),
        Ok(raw) => started(verb, &raw),
    })
}
fn started(verb: &str, raw: &serde_json::value::RawValue) -> Start {
    #[derive(serde::Deserialize)]
    struct Answer {
        run: String,
        outcome: Option<String>,
        #[serde(default)]
        detail: String,
    }
    let Ok(a) = serde_json::from_str::<Answer>(raw.get()) else {
        return Err((
            "unavailable",
            "the controller's answer is unreadable".into(),
        ));
    };
    match a.outcome {
        None => Ok(a.run),
        Some(outcome) => Err((
            if outcome == "refused" {
                "busy"
            } else {
                "unavailable"
            },
            if a.detail.is_empty() {
                format!("the {verb} was {outcome}")
            } else {
                a.detail
            },
        )),
    }
}

/// `readCommittedSite()` decoded with `developer.engineOverride` on.
fn engine_override() -> bool {
    let Some(dir) = site() else {
        return false;
    };
    let Ok(bytes) = std::fs::read(dir.join("site.json")) else {
        return false;
    };
    let Ok(doc) = serde_json::from_slice::<Value>(&bytes) else {
        return false;
    };
    daedalus_controller_core::render::decodes(&doc) && doc["developer"]["engineOverride"] == true
}
const OVERRIDE: &str = "clear the engine override first — the running system is built from the engine clone, not from the pinned engine";

/// One snapshot member of `/export/<domain>.json`, as its reader takes it.
async fn export<T>(
    ctx: &Context,
    domain: &str,
    accept: &[f64],
    decode: impl Fn(Option<&Value>) -> Option<T>,
) -> Option<T> {
    let dir = ctx.export.as_ref()?;
    feeds::snapshot(&dir.join(format!("{domain}.json")), Some(accept), decode).await
}

// ── apply (host/apply-flow.ts runApply → controllerApply) ───────────────────

pub(super) fn apply<'a>(ctx: &'a Context, _: J, write: bool) -> Run<'a> {
    Box::pin(async move {
        let actor = writer("apply", write)?;
        apply_flow(ctx, actor).await.map(Flow::tool)
    })
}
/// `runApply`, under the actor its door named.
pub(in crate::service::web) async fn apply_flow(
    ctx: &Context,
    actor: String,
) -> Result<Flow, OpError> {
    // The legacy Apply renders in the app; only the controller's is here.
    if env("DAEDALUS_DEPLOY_GENERATION").as_deref() != Some("rust") {
        return Err(OpError::Failed);
    }
    let owner = export(ctx, "apply", &[1.0], |d| {
        Some(d?.get("owner").and_then(Value::as_str) == Some("rust"))
    })
    .await;
    if owner != Some(true) {
        return Ok(Flow::refused(
            "unavailable",
            "The deployment registry requires controller Apply.",
        ));
    }
    let _chain = APPLY.lock().await;
    let status = status_of("apply").await?;
    if running(&status) {
        return Ok(Flow::refused(
            "busy",
            &format!("an apply is already running ({})", phase(&status)),
        ));
    }
    let writer = export(ctx, "nodes", &[1.0], |d| {
        Some(d?.get("writer").and_then(Value::as_str) == Some("core"))
    })
    .await;
    if writer == Some(true) {
        sync_nodes_file(&actor).await;
    }
    let ran = machines::call(ApiRequest::ApplyRun(ApplyRun { actor })).await?;
    let raw = match ran {
        Ok(raw) => raw,
        // The client's throw.
        Err(e) => return Ok(Flow::controller(e)),
    };
    Ok(applied(&reports::parse(raw.get()).ok_or(OpError::Failed)?))
}
fn applied(ran: &J) -> Flow {
    let outcome = text(get(ran, "outcome")).unwrap_or_default();
    match (outcome.as_str(), get(ran, "id")) {
        ("started", Some(id @ J::Str(_))) => Flow::Value(obj(vec![
            ("id", id.clone()),
            (
                "changed",
                get(ran, "changed").cloned().unwrap_or(J::Arr(vec![])),
            ),
        ])),
        ("started", _) => Flow::refused("unavailable", "no run id"),
        _ => Flow::refused(&outcome, &text(get(ran, "reason")).unwrap_or_default()),
    }
}

/// `syncNodesFile` (host/nodes-file-sync.ts) before an Apply when the
/// controller writes site/nodes.json: the table's rows, read after the
/// committed file's base, three tries while `stale`. Never fails the
/// Apply, as the app's never throws. The rows are the controller's own,
/// the registry the app's copy is fed from.
async fn sync_nodes_file(actor: &str) {
    use daedalus_controller_core::nodes_file::base_of;
    let site = site();
    for _ in 0..3 {
        let Some(site) = &site else { break };
        let committed = match std::fs::read(site.join("nodes.json")) {
            Ok(bytes) => Some(bytes),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(_) => {
                tracing::warn!("nodes-file: not written: site/nodes.json cannot be read");
                return;
            }
        };
        let base = base_of(committed.as_deref());
        let Ok(rows) = super::super::nodes::rows().await else {
            tracing::warn!("nodes-file: not written: the machines cannot be read");
            return;
        };
        let rows = rows
            .into_iter()
            .map(|r| NodesTableRow {
                id: r.id,
                state: r.state,
                os: r.os,
                hostname: r.hostname,
                policy: serde_json::from_str(&reports::stringify(Some(&r.policy)))
                    .unwrap_or(Value::Null),
            })
            .collect();
        let answer = machines::call(ApiRequest::NodesWriteFile(NodesWriteFile {
            rows,
            base,
            actor: actor.to_owned(),
            bind: None,
        }))
        .await;
        match answer {
            Ok(Ok(raw)) => {
                let outcome = serde_json::from_str::<Value>(raw.get())
                    .ok()
                    .and_then(|v| v["outcome"].as_str().map(str::to_owned))
                    .unwrap_or_default();
                tracing::info!(%outcome, "nodes-file");
                if outcome != "stale" {
                    return;
                }
            }
            _ => {
                tracing::warn!("nodes-file: not written: the controller refused the call");
                return;
            }
        }
    }
}

// ── image.update (host/update-flow.ts runImageUpdate) ───────────────────────

/// One pin to move: its name and, absent, a re-resolve of its own tag.
#[derive(Clone, Serialize)]
struct Target {
    container: String,
    #[serde(rename = "toTag", skip_serializing_if = "Option::is_none")]
    to_tag: Option<String>,
}

/// A pin's ceremony facts (`imagePins`, `manualPins` of /export/images.json).
struct Pin {
    tag: String,
    ceremony: Option<String>,
    major: Option<String>,
}

/// `majorOf` (lib/image-ceremony.ts): the leading version number.
fn major_of(tag: &str) -> Option<&str> {
    let t = tag.strip_prefix('v').unwrap_or(tag);
    let n = t.bytes().take_while(u8::is_ascii_digit).count();
    (n > 0).then(|| &t[..n])
}
/// `ceremonyFor`.
fn ceremony_for(pin: &Pin, to_tag: Option<&str>) -> Option<String> {
    if pin.ceremony.is_some() {
        return pin.ceremony.clone();
    }
    let mc = pin.major.as_ref()?;
    let to = to_tag.filter(|t| *t != pin.tag)?;
    match (major_of(&pin.tag), major_of(to)) {
        (Some(a), Some(b)) if a != b => Some(mc.clone()),
        _ => None,
    }
}
/// `ceremonyArmed`, for a ceremony owed.
fn armed(container: &str, typed: &str) -> bool {
    js_trim(typed) == container
}
fn ceremony_refusal(container: &str, ceremony: &str) -> String {
    format!("Updating {container} {ceremony}. Pass confirm: \"{container}\" to proceed.")
}

/// The pins and the manual pins of /export/images.json (schema 2), with
/// each manual pin's `updatable` as `manualRows` derives it.
struct Images {
    pins: Vec<(String, Pin, Vec<String>)>,
    manual: Vec<Manual>,
}
/// One manual pin: a tag only if it has one, and its two ceremonies.
struct Manual {
    name: String,
    tag: Option<String>,
    updatable: bool,
    ceremony: Option<String>,
    major: Option<String>,
}
fn opt_str(v: &Value, key: &str) -> Option<Option<String>> {
    match v.get(key) {
        None | Some(Value::Null) => Some(None),
        Some(Value::String(s)) => Some(Some(s.clone())),
        _ => None,
    }
}
fn decode_images(d: Option<&Value>) -> Option<Images> {
    let d = d?.as_object()?;
    let mut out = Images {
        pins: vec![],
        manual: vec![],
    };
    if let Some(pins) = d.get("pins") {
        for (name, p) in pins.as_object()? {
            let tag = p.get("tag")?.as_str()?.to_owned();
            let lockstep = match p.get("lockstep") {
                None => vec![],
                Some(v) => v
                    .as_array()?
                    .iter()
                    .map(|m| m.as_str().map(str::to_owned))
                    .collect::<Option<_>>()?,
            };
            let pin = Pin {
                tag,
                ceremony: opt_str(p, "ceremony")?,
                major: opt_str(p, "majorCeremony")?,
            };
            out.pins.push((name.clone(), pin, lockstep));
        }
    }
    if let Some(manual) = d.get("manual") {
        for (name, p) in manual.as_object()? {
            let tag = opt_str(p, "tag")?;
            let updatable = match p.get("updatable") {
                None => false,
                Some(v) => v.as_bool()?,
            };
            out.manual.push(Manual {
                name: name.clone(),
                tag,
                updatable,
                ceremony: opt_str(p, "ceremony")?,
                major: opt_str(p, "majorCeremony")?,
            });
        }
    }
    Some(out)
}
async fn images(ctx: &Context) -> Images {
    export(ctx, "images", &[2.0], decode_images)
        .await
        .unwrap_or(Images {
            pins: vec![],
            manual: vec![],
        })
}
impl Images {
    /// `untypedCeremony`'s lookup: the pin, else a manual pin with a tag.
    fn ceremony_pin(&self, name: &str) -> Option<Pin> {
        if let Some((_, p, _)) = self.pins.iter().find(|(n, ..)| n == name) {
            return Some(Pin {
                tag: p.tag.clone(),
                ceremony: p.ceremony.clone(),
                major: p.major.clone(),
            });
        }
        let m = self.manual.iter().find(|m| m.name == name)?;
        Some(Pin {
            tag: m.tag.clone()?,
            ceremony: m.ceremony.clone(),
            major: m.major.clone(),
        })
    }
}

/// The run's start: a plain `image-update`, or the stored queue's run.
enum How {
    Plain,
    Queue(String),
}

/// `runImageUpdate`: its whole outcome.
async fn image_update(
    ctx: &Context,
    targets: Vec<Target>,
    confirm: Vec<String>,
    actor: String,
    how: How,
) -> Result<Flow, OpError> {
    let _chain = IMAGE.lock().await;
    if targets.is_empty() || targets.iter().any(|t| t.container.is_empty()) {
        return Ok(Flow::refused("refused", "no container named"));
    }
    let names: Vec<&str> = targets.iter().map(|t| t.container.as_str()).collect();
    if let Some(dupe) = names
        .iter()
        .enumerate()
        .find(|(i, n)| names.iter().position(|m| m == *n) != Some(*i))
        .map(|(_, n)| *n)
    {
        return Ok(Flow::refused(
            "refused",
            &format!("{dupe} is in this request twice"),
        ));
    }
    let status = status_of(status::IMAGE).await?;
    if running(&status) {
        let what = match get(&status, "targets") {
            Some(J::Arr(t)) if t.len() > 1 => format!("an update of {} containers", t.len()),
            Some(J::Arr(t)) => format!(
                "an update of {}",
                t.first()
                    .and_then(|v| text(Some(v)))
                    .unwrap_or_else(|| "one container".into())
            ),
            _ => "an update of one container".into(),
        };
        return Ok(Flow::refused(
            "busy",
            &format!("{what} is already running ({})", phase(&status)),
        ));
    }
    let pins = images(ctx).await;
    for t in &targets {
        let Some(pin) = pins.ceremony_pin(&t.container) else {
            continue;
        };
        if let Some(ceremony) = ceremony_for(&pin, t.to_tag.as_deref()) {
            if !confirm.iter().any(|typed| armed(&t.container, typed)) {
                return Ok(Flow::refused(
                    "refused",
                    &ceremony_refusal(&t.container, &ceremony),
                ));
            }
        }
    }
    let start = match how {
        How::Plain => {
            #[derive(Serialize)]
            struct Payload<'a> {
                targets: &'a [Target],
                actor: &'a str,
            }
            let payload = serde_json::to_string(&Payload {
                targets: &targets,
                actor: &actor,
            })
            .map_err(|_| OpError::Failed)?;
            root_start(status::IMAGE, payload).await?
        }
        How::Queue(sha256) => {
            match machines::call(ApiRequest::UpdatesQueueRun(UpdatesQueueRun {
                actor: actor.clone(),
                sha256,
            }))
            .await?
            {
                Err(e) => Err(("unavailable", e.msg)),
                Ok(raw) => started(status::IMAGE, &raw),
            }
        }
    };
    Ok(match start {
        Err((code, reason)) => Flow::refused(code, &reason),
        Ok(id) => Flow::Value(obj(vec![
            ("id", s(&id)),
            (
                "targets",
                J::Arr(
                    targets
                        .iter()
                        .map(|t| {
                            obj(vec![
                                ("container", s(&t.container)),
                                ("toTag", t.to_tag.as_deref().map_or(J::Null, s)),
                            ])
                        })
                        .collect(),
                ),
            ),
        ])),
    })
}

pub(super) fn image<'a>(ctx: &'a Context, args: J, write: bool) -> Run<'a> {
    Box::pin(async move {
        let Some(J::Arr(list)) = get(&args, "targets") else {
            return Err(OpError::Invalid);
        };
        let targets = list
            .iter()
            .map(|t| {
                Some(Target {
                    container: text(get(t, "container"))?,
                    to_tag: match get(t, "toTag") {
                        None => None,
                        v => Some(text(v)?),
                    },
                })
            })
            .collect::<Option<Vec<_>>>()
            .ok_or(OpError::Invalid)?;
        let confirm = match get(&args, "confirm") {
            None => vec![],
            v => vec![text(v).ok_or(OpError::Invalid)?],
        };
        let actor = writer("image.update", write)?;
        image_update(ctx, targets, confirm, actor, How::Plain)
            .await
            .map(Flow::tool)
    })
}
/// `runImageUpdate` for the pins a door named (`container`, `toTag`), under
/// the actor it named.
pub(in crate::service::web) async fn image_flow(
    ctx: &Context,
    targets: Vec<(String, Option<String>)>,
    confirm: Vec<String>,
    actor: String,
) -> Result<Flow, OpError> {
    let targets = targets
        .into_iter()
        .map(|(container, to_tag)| Target { container, to_tag })
        .collect();
    image_update(ctx, targets, confirm, actor, How::Plain).await
}

// ── the queue (core/update-queue.ts, mcp/ops.ts enqueue/runQueue) ───────────

/// One queued pin, in `QueueItem`'s key order.
#[derive(Clone, Debug, PartialEq, Serialize, serde::Deserialize)]
pub(super) struct Item {
    container: String,
    #[serde(rename = "toTag")]
    to_tag: Option<String>,
    tag: String,
    lockstep: Vec<String>,
    ceremony: Option<String>,
    typed: String,
}
impl Item {
    /// The Updates page's `queueForm` (server/updates.ts): every key present,
    /// `container` a non-empty string, `toTag` and `ceremony` a string or
    /// null, `lockstep` strings; other keys are dropped, as `obj` drops them.
    /// None where Node's validator throws.
    pub(super) fn of_form(v: &Value) -> Option<Self> {
        let o = v.as_object()?;
        let string = |k: &str| o.get(k)?.as_str().map(str::to_owned);
        let nullable = |k: &str| match o.get(k)? {
            Value::Null => Some(None),
            Value::String(s) => Some(Some(s.clone())),
            _ => None,
        };
        Some(Self {
            container: string("container").filter(|c| !c.is_empty())?,
            to_tag: nullable("toTag")?,
            tag: string("tag")?,
            lockstep: o
                .get("lockstep")?
                .as_array()?
                .iter()
                .map(|m| m.as_str().map(str::to_owned))
                .collect::<Option<_>>()?,
            ceremony: nullable("ceremony")?,
            typed: string("typed")?,
        })
    }
}
fn item_j(i: &Item) -> J {
    obj(vec![
        ("container", s(&i.container)),
        ("toTag", i.to_tag.as_deref().map_or(J::Null, s)),
        ("tag", s(&i.tag)),
        (
            "lockstep",
            J::Arr(i.lockstep.iter().map(|m| s(m)).collect()),
        ),
        ("ceremony", i.ceremony.as_deref().map_or(J::Null, s)),
        ("typed", s(&i.typed)),
    ])
}
fn queue_j(q: &[Item]) -> J {
    J::Arr(q.iter().map(item_j).collect())
}

/// The store's queue now, with its revision and digest; Err(why) for the
/// app's `QueueMoving`. The store must be the host's choice: the setting's
/// queue is the app's alone.
async fn held(ctx: &Context) -> Result<Result<(i64, Option<String>, Vec<Item>), String>, OpError> {
    if !updates::store_selected(ctx).await {
        return Err(OpError::Failed);
    }
    let raw = machines::call(ApiRequest::UpdatesQueueRead)
        .await?
        .map_err(|_| OpError::Failed)?;
    let snap: Value = serde_json::from_str(raw.get()).map_err(|_| OpError::Failed)?;
    Ok(match updates::items(&snap) {
        Err(why) => Err(why.to_owned()),
        Ok(_) => {
            let text = snap["queue"].as_str().unwrap_or_default();
            match serde_json::from_str::<Vec<Item>>(text) {
                Ok(q) => Ok((
                    snap["revision"].as_i64().unwrap_or(0),
                    snap["sha256"].as_str().map(str::to_owned),
                    q,
                )),
                Err(_) => Err("the store holds a queue this app cannot read".into()),
            }
        }
    })
}

/// `controllerStore().update`: re-read and re-apply on a conflict, five
/// times, as `app`.
async fn update(ctx: &Context, change: impl Fn(Vec<Item>) -> Vec<Item>) -> Result<Flow, OpError> {
    for _ in 0..5 {
        let (revision, _, now) = match held(ctx).await? {
            Ok(h) => h,
            Err(why) => return Ok(moving(&why)),
        };
        let next = change(now);
        let queue = serde_json::to_string(&next).map_err(|_| OpError::Failed)?;
        let written = machines::call(ApiRequest::UpdatesQueueWrite(UpdatesQueueWrite {
            expected: revision,
            queue,
            actor: "app".into(),
        }))
        .await?;
        let outcome = match written {
            Ok(raw) => serde_json::from_str::<Value>(raw.get())
                .ok()
                .and_then(|v| v["outcome"].as_str().map(str::to_owned))
                .ok_or(OpError::Failed)?,
            Err(e) => return Ok(Flow::controller(e)),
        };
        match outcome.as_str() {
            "written" => return Ok(Flow::Value(queue_j(&next))),
            "not_owner" => return Ok(moving("the store gave the queue up")),
            _ => {}
        }
    }
    Ok(moving("the queue kept changing under this write"))
}

pub(super) fn queue_add<'a>(ctx: &'a Context, args: J, write: bool) -> Run<'a> {
    Box::pin(async move {
        let container = text(get(&args, "container")).ok_or(OpError::Invalid)?;
        let to_tag = match get(&args, "toTag") {
            None => None,
            v => Some(text(v).ok_or(OpError::Invalid)?),
        };
        let typed = match get(&args, "confirm") {
            None => String::new(),
            v => text(v).ok_or(OpError::Invalid)?,
        };
        writer("updates.queue_add", write)?;
        enqueue(ctx, container, to_tag, typed).await.map(Flow::tool)
    })
}
/// `enqueue`: the pin queued after the queue as it stands, or why not.
pub(in crate::service::web) async fn enqueue(
    ctx: &Context,
    container: String,
    to_tag: Option<String>,
    typed: String,
) -> Result<Flow, OpError> {
    // loadUpdates reads the queue first, and a moving queue throws there.
    let queue = match held(ctx).await? {
        Ok((_, _, q)) => q,
        Err(why) => return Ok(moving(&why)),
    };
    let pins = images(ctx).await;
    let row = if let Some((_, p, lockstep)) = pins.pins.iter().find(|(n, ..)| *n == container) {
        (
            Some(p.tag.clone()),
            lockstep.clone(),
            p.ceremony.clone(),
            p.major.clone(),
            true,
        )
    } else if let Some(m) = pins.manual.iter().find(|m| m.name == container) {
        (
            m.tag.clone(),
            vec![],
            m.ceremony.clone(),
            m.major.clone(),
            m.updatable && m.tag.is_some(),
        )
    } else {
        return Ok(Flow::Threw(format!(
            "{container} has no pin on System › Updates."
        )));
    };
    let (tag, lockstep, ceremony, major, updatable) = row;
    if !updatable {
        return Ok(Flow::Threw(format!(
            "{container} is moved by hand, not from the queue."
        )));
    }
    if let Some(owner) = queue.iter().find(|q| q.lockstep.contains(&container)) {
        return Ok(Flow::Threw(format!(
            "{container} already moves with {}.",
            owner.container
        )));
    }
    let tag = tag.unwrap_or_default();
    let pin = Pin {
        tag: tag.clone(),
        ceremony,
        major,
    };
    let item = Item {
        ceremony: ceremony_for(&pin, to_tag.as_deref()),
        container,
        to_tag,
        tag,
        lockstep,
        typed,
    };
    update(ctx, move |q| {
        let mut next: Vec<Item> = q
            .into_iter()
            .filter(|i| i.container != item.container)
            .collect();
        next.push(item.clone());
        next
    })
    .await
}

pub(super) fn queue_remove<'a>(ctx: &'a Context, args: J, write: bool) -> Run<'a> {
    Box::pin(async move {
        let container = text(get(&args, "container")).ok_or(OpError::Invalid)?;
        writer("updates.queue_remove", write)?;
        unqueue(ctx, container).await.map(Flow::tool)
    })
}
/// `unqueueItem`: the queue without this pin.
pub(in crate::service::web) async fn unqueue(
    ctx: &Context,
    container: String,
) -> Result<Flow, OpError> {
    update(ctx, move |q| {
        q.into_iter().filter(|i| i.container != container).collect()
    })
    .await
}

pub(super) fn queue_clear<'a>(ctx: &'a Context, _: J, write: bool) -> Run<'a> {
    Box::pin(async move {
        writer("updates.queue_clear", write)?;
        clear(ctx).await.map(Flow::tool)
    })
}
/// `clearQueue`: an empty queue.
pub(in crate::service::web) async fn clear(ctx: &Context) -> Result<Flow, OpError> {
    update(ctx, |_| vec![]).await
}

/// `queueItem` (core/update-queue.ts `withItem`): the page's own row, as it
/// decided it, after any earlier entry for the same pin is dropped. Unlike
/// the tools' `enqueue`, the page resolved the row itself.
pub(super) async fn put(ctx: &Context, item: Item) -> Result<Flow, OpError> {
    update(ctx, move |q| {
        let mut next: Vec<Item> = q
            .into_iter()
            .filter(|i| i.container != item.container)
            .collect();
        next.push(item.clone());
        next
    })
    .await
}

/// `settleBatch` with the queue in the store: Rust reconciles the run
/// itself, so the page's report changes nothing and the queue is read.
pub(super) async fn settled(ctx: &Context) -> Result<Flow, OpError> {
    Ok(match held(ctx).await? {
        Ok((_, _, q)) => Flow::Value(queue_j(&q)),
        Err(why) => moving(&why),
    })
}

pub(super) fn queue_run<'a>(ctx: &'a Context, _: J, write: bool) -> Run<'a> {
    Box::pin(async move {
        let actor = writer("updates.queue_run", write)?;
        run_queue(ctx, actor).await.map(Flow::tool)
    })
}
/// `runQueue` with the queue in the controller's store: the batch read
/// here, claimed by its digest, as one update under the door's actor.
pub(in crate::service::web) async fn run_queue(
    ctx: &Context,
    actor: String,
) -> Result<Flow, OpError> {
    run_reviewed(ctx, actor, None).await
}
/// `runQueue(ctx, actor, reviewed)`: with `reviewed`, the batch the page
/// showed, which must still be the stored one item for item (`sameBatch`).
pub(super) async fn run_reviewed(
    ctx: &Context,
    actor: String,
    reviewed: Option<&[Item]>,
) -> Result<Flow, OpError> {
    let changed = || {
        Flow::refused(
            "refused",
            "The queue changed. Refresh and review the pins again.",
        )
    };
    if !updates::store_selected(ctx).await {
        return Err(OpError::Failed);
    }
    let raw = machines::call(ApiRequest::UpdatesQueueRead)
        .await?
        .map_err(|_| OpError::Failed)?;
    let snap: Value = serde_json::from_str(raw.get()).map_err(|_| OpError::Failed)?;
    if snap["owner"] != "rust" || snap["paused"] != false || !snap["queue"].is_string() {
        return Ok(changed());
    }
    if updates::items(&snap).is_err() {
        return Ok(changed());
    }
    let queue: Vec<Item> = serde_json::from_str(snap["queue"].as_str().unwrap_or_default())
        .map_err(|_| OpError::Failed)?;
    if reviewed.is_some_and(|r| r != queue.as_slice()) {
        return Ok(changed());
    }
    let Some(sha256) = snap["sha256"].as_str().filter(|_| !queue.is_empty()) else {
        return Ok(Flow::Threw("The queue is empty.".into()));
    };
    let targets = queue
        .iter()
        .map(|q| Target {
            container: q.container.clone(),
            to_tag: q.to_tag.clone(),
        })
        .collect();
    let confirm = queue
        .iter()
        .map(|q| q.typed.clone())
        .filter(|t| !t.is_empty())
        .collect();
    image_update(ctx, targets, confirm, actor, How::Queue(sha256.to_owned())).await
}

// ── version.update (mcp/versions.ts requestGameUpdate) ──────────────────────

/// `pickMove`: the offered move a request names, or the sentence why not.
fn pick_move(
    moves: &[(String, Option<String>)],
    version: &str,
    build: Option<&str>,
) -> Result<(String, Option<String>), String> {
    if let Some(m) = moves
        .iter()
        .find(|(v, b)| v == version && build.is_none_or(|w| b.as_deref() == Some(w)))
    {
        return Ok(m.clone());
    }
    if moves.is_empty() {
        return Err("there is nothing newer to move to".into());
    }
    let offered = moves
        .iter()
        .map(|(v, b)| match b {
            None => v.clone(),
            Some(b) => format!("{v} build {b}"),
        })
        .collect::<Vec<_>>()
        .join(", ");
    Err(format!(
        "{version}{} is not one of the offered moves: {offered}",
        build.map_or(String::new(), |b| format!(" build {b}"))
    ))
}

/// `runVersionUpdate`'s structural check.
fn pin_value(v: &str) -> bool {
    (1..=64).contains(&v.len())
        && v.bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'+' | b'-'))
}

/// `runVersionUpdate` for the target and values a door named (the Update
/// buttons of the game and T3 Code pages), under its actor: the structural
/// check first, then the busy gate, then the start. Whether the target and
/// fields exist is the host's registry to say.
pub(super) async fn version_flow(
    target: &str,
    values: &[(String, String)],
    actor: &str,
) -> Result<Flow, OpError> {
    let _chain = VERSION.lock().await;
    if target.is_empty()
        || !target
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
    {
        return Ok(Flow::refused("refused", "no target named"));
    }
    if values.is_empty() {
        return Ok(Flow::refused("refused", "no values to move"));
    }
    if let Some((k, v)) = values
        .iter()
        .find(|(k, v)| k.is_empty() || !k.bytes().all(|c| c.is_ascii_lowercase()) || !pin_value(v))
    {
        return Ok(Flow::refused(
            "refused",
            &format!("{k} = {v} is not a valid pin"),
        ));
    }
    let status = status_of(status::VERSION).await?;
    if running(&status) {
        let running_target = text(get(&status, "target")).unwrap_or_default();
        return Ok(Flow::refused(
            "busy",
            &format!(
                "an update of {running_target} is already running ({})",
                phase(&status)
            ),
        ));
    }
    let mut map = serde_json::Map::new();
    for (k, v) in values {
        map.insert(k.clone(), Value::String(v.clone()));
    }
    let payload = serde_json::json!({ "target": target, "values": map, "actor": actor });
    Ok(
        match root_start(status::VERSION, payload.to_string()).await? {
            Err((code, reason)) => Flow::refused(code, &reason),
            Ok(id) => Flow::Value(obj(vec![("id", s(&id)), ("target", s(target))])),
        },
    )
}

pub(super) fn version<'a>(ctx: &'a Context, args: J, write: bool) -> Run<'a> {
    Box::pin(async move {
        let game = match text(get(&args, "game")).as_deref() {
            Some("minecraft") => "minecraft",
            Some("factorio") => "factorio",
            _ => return Err(OpError::Invalid),
        };
        let version = text(get(&args, "version")).ok_or(OpError::Invalid)?;
        let build = match get(&args, "build") {
            None => None,
            v => Some(text(v).ok_or(OpError::Invalid)?),
        };
        let confirm = text(get(&args, "confirm")).ok_or(OpError::Invalid)?;
        let actor = writer("version.update", write)?;
        if js_trim(&confirm) != game {
            return Ok(Outcome::refuse(format!("type the game's name in confirm (\"{game}\"): the update restarts the server, kicking whoever is on it, and a newer version converts the saved world for good")));
        }
        let games = status::games(ctx).await?;
        let Some(state) = get(&games, game) else {
            return Ok(Outcome::refuse(format!(
                "{game} is not switched on on this box"
            )));
        };
        let moves = match get(state, "moves") {
            Some(J::Arr(m)) => m
                .iter()
                .map(|m| {
                    Some((
                        text(get(m, "version"))?,
                        match get(m, "build") {
                            Some(J::Null) | None => None,
                            b => Some(text(b)?),
                        },
                    ))
                })
                .collect::<Option<Vec<_>>>()
                .ok_or(OpError::Failed)?,
            _ => return Err(OpError::Failed),
        };
        let (version, build) = match pick_move(&moves, &version, build.as_deref()) {
            Ok(m) => m,
            Err(reason) => return Ok(Outcome::refuse(reason)),
        };
        let mut values = vec![("version", version)];
        if let Some(b) = build {
            values.push(("build", b));
        }
        let _chain = VERSION.lock().await;
        if let Some((k, v)) = values.iter().find(|(_, v)| !pin_value(v)) {
            return Ok(refused("refused", &format!("{k} = {v} is not a valid pin")));
        }
        let status = status_of(status::VERSION).await?;
        if running(&status) {
            let target = text(get(&status, "target")).unwrap_or_default();
            return Ok(refused(
                "busy",
                &format!(
                    "an update of {target} is already running ({})",
                    phase(&status)
                ),
            ));
        }
        let mut map = serde_json::Map::new();
        for (k, v) in &values {
            map.insert((*k).into(), Value::String(v.clone()));
        }
        let payload = serde_json::json!({ "target": game, "values": map, "actor": actor });
        let started = root_start(status::VERSION, payload.to_string()).await?;
        Ok(match started {
            Err((code, reason)) => refused(code, &reason),
            Ok(id) => Outcome::value(&obj(vec![
                ("id", s(&id)),
                ("game", s(game)),
                (
                    "values",
                    obj(values.iter().map(|(k, v)| (*k, s(v))).collect()),
                ),
            ])),
        })
    })
}

// ── engine.update, claude_code.update (engine-flow.ts, claude-code-flow.ts) ─

/// Which of the two pins a run moves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::service::web) enum PinRun {
    /// `runEngineUpdate`.
    Engine,
    /// `runClaudeCodeUpdate`.
    ClaudeCode,
}

/// The pin's run under the door's actor: its id, or why not.
pub(in crate::service::web) async fn pin_flow(
    which: PinRun,
    actor: String,
) -> Result<Flow, OpError> {
    let (chain, verb, busy, claude) = match which {
        PinRun::Engine => (
            &ENGINE,
            status::ENGINE,
            "an engine update is already running",
            false,
        ),
        PinRun::ClaudeCode => (
            &CLAUDE,
            status::CLAUDE,
            "a Claude Code pin is already running",
            true,
        ),
    };
    let _chain = chain.lock().await;
    let status = status_of(verb).await?;
    if running(&status) {
        return Ok(Flow::refused(
            "busy",
            &format!("{busy} ({})", phase(&status)),
        ));
    }
    if engine_override() {
        return Ok(Flow::refused("refused", OVERRIDE));
    }
    if claude {
        let engine = status_of(status::ENGINE).await?;
        if running(&engine) {
            return Ok(Flow::refused("refused", &format!("an engine update is already running ({}) — this pin ends by asking for one, so wait for it to finish", phase(&engine))));
        }
    }
    let payload = serde_json::json!({ "actor": actor }).to_string();
    Ok(match root_start(verb, payload).await? {
        Err((code, reason)) => Flow::refused(code, &reason),
        Ok(id) => Flow::Value(obj(vec![("id", s(&id))])),
    })
}

pub(super) fn engine<'a>(_: &'a Context, _: J, write: bool) -> Run<'a> {
    Box::pin(async move {
        let actor = writer("engine.update", write)?;
        pin_flow(PinRun::Engine, actor).await.map(Flow::tool)
    })
}

pub(super) fn claude_code<'a>(_: &'a Context, _: J, write: bool) -> Run<'a> {
    Box::pin(async move {
        let actor = writer("claude_code.update", write)?;
        pin_flow(PinRun::ClaudeCode, actor).await.map(Flow::tool)
    })
}

#[cfg(test)]
mod tests;
