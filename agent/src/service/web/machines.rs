//! Area 6.3's reads (wave 6.3.2), answered from what the
//! controller itself holds: its API's own state, asked in-process through
//! the same verbs Node asks over the socket, and
//! the controller's own store.
//!
//! | operation                    | Node                                        | here                         |
//! |------------------------------|---------------------------------------------|------------------------------|
//! | `claude.action`              | `fetchClaudeActionFn` → `actions.get`       | `actions.get`, in-process    |
//! | `providers.provider_action`  | `fetchProviderActionFn` → `actions.get`     | `actions.get`, in-process    |
//! | `nodes.session_host`         | `readSessionHost` → `santree.status`        | `santree.status`, its line   |
//!
//! Nothing here changes a machine, a table or a file.
use super::operations::{ignored, input, output, Context, OpError, Reply};
use super::reports::J;
use crate::api::wire::{ActionQuery, ApiRequest};
use crate::controller::api::Api;
use crate::ipc::rpc::{ApiError, ErrorCode};
use daedalus_store::history::read::Reader;
use serde::{Deserialize, Serialize};
use serde_json::{value::RawValue, Value};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

/// What the handlers read, given once when the controller opens its doors.
struct Sources {
    /// The controller's API, called in-process: the very methods Node calls.
    api: Option<Arc<Api>>,
    /// The store file (`DAEDALUS_CONTROLLER_STORE`).
    store: Option<PathBuf>,
    /// One read-only connection to it, opened on first use and dropped on
    /// an error, so the next read opens it afresh.
    reader: Mutex<Option<Reader>>,
}
static SOURCES: OnceLock<Sources> = OnceLock::new();

/// Called once by the controller (`service/controller.rs`), before the web
/// front serves: without it every handler here fails, as a 500.
pub(in crate::service) fn provide(api: Arc<Api>) {
    let _ = SOURCES.set(Sources {
        api: Some(api),
        store: std::env::var_os("DAEDALUS_CONTROLLER_STORE").map(PathBuf::from),
        reader: Mutex::new(None),
    });
}

/// In tests, what the handlers read instead of the controller's API and the
/// controller's store: canned answers by method, and a store file of their own.
#[cfg(test)]
pub(super) type Answer = Box<dyn Fn(&ApiRequest) -> Result<Box<RawValue>, ApiError> + Send + Sync>;
#[cfg(test)]
pub(super) type Vendor =
    Box<dyn Fn(&daedalus_queries::release::wire::Request) -> Option<String> + Send + Sync>;
#[cfg(test)]
pub(crate) struct Fake {
    pub(crate) answer: Answer,
    /// The feed reader: its reply to one request, none for no reply.
    pub(crate) vendor: Vendor,
    pub(crate) store: PathBuf,
}
#[cfg(test)]
tokio::task_local! {
    pub(crate) static FAKE: Fake;
}

/// The controller's API itself, for a caller already on a blocking thread
/// (`machine_writes`): none before `provide`, or on a build without it.
pub(in crate::service) fn api() -> Option<Arc<Api>> {
    SOURCES.get().and_then(|s| s.api.clone())
}

/// One API method, on a blocking thread (the registry takes locks).
pub(super) async fn call(request: ApiRequest) -> Result<Result<Box<RawValue>, ApiError>, OpError> {
    #[cfg(test)]
    if let Ok(answer) = FAKE.try_with(|f| (f.answer)(&request)) {
        return Ok(answer);
    }
    let api = SOURCES
        .get()
        .and_then(|s| s.api.clone())
        .ok_or(OpError::Failed)?;
    tokio::task::spawn_blocking(move || api.call(request))
        .await
        .map_err(|_| OpError::Failed)
}

// ── actions.get ─────────────────────────────────────────────────────────────

/// `NODE_ID` in `ui/src/lib/contract/fields.ts`, as the API checks it too.
pub(crate) fn node_id(id: &str) -> bool {
    crate::api::wire::valid_node_id(id)
}

/// `claude.action` (`ui/src/server/claude.ts`): `{ node?: id | null,
/// request }`, null node being the box's own session.
pub(super) async fn claude_action(value: Value) -> Reply {
    #[derive(Deserialize)]
    struct In {
        #[serde(default)]
        node: Option<String>,
        request: String,
    }
    let In { node, request } = input(value)?;
    if node.as_deref().is_some_and(|n| !node_id(n)) {
        return Err(OpError::Invalid);
    }
    action(call(ApiRequest::ActionsGet(ActionQuery { node, request })).await?)
}

/// `providers.provider_action` (`ui/src/server/providers.ts`): `{ machine,
/// request }`, the request not blank.
pub(super) async fn provider_action(value: Value) -> Reply {
    #[derive(Deserialize)]
    struct In {
        machine: String,
        request: String,
    }
    let In { machine, request } = input(value)?;
    // `nonBlankField`: JavaScript's `trim`, which also strips U+FEFF.
    let blank = request.chars().all(js_space);
    if !node_id(&machine) || blank {
        return Err(OpError::Invalid);
    }
    action(
        call(ApiRequest::ActionsGet(ActionQuery {
            node: Some(machine),
            request,
        }))
        .await?,
    )
}

/// Node returns the answer as its wire decoder rebuilt it (`{state,
/// detail}`, or null), the order the controller writes it in; an error is
/// its 500.
fn action(answer: Result<Box<RawValue>, ApiError>) -> Reply {
    answer.map_err(|_| OpError::Failed)
}

/// What JavaScript's `trim` strips: White_Space but U+0085, and U+FEFF.
pub(crate) fn js_space(c: char) -> bool {
    (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}'
}

// ── santree.status ──────────────────────────────────────────────────────────

/// `nodes.session_host` (`ui/src/server/nodes.ts`, `readSessionHost`).
/// Node declares no input.
pub(super) async fn session_host(value: Value) -> Reply {
    ignored(value);
    session_host_line(call(ApiRequest::SantreeStatus).await?)
}

/// `sessionHostLine` and `readSessionHost` (`ui/src/host/session-host.ts`):
/// null where the box has no session host, a line saying why when the
/// controller could not read it.
pub(super) fn session_host_line(answer: Result<Box<RawValue>, ApiError>) -> Reply {
    #[derive(Deserialize)]
    struct Status {
        state: State,
        version: Option<String>,
        restart_pending: bool,
        live_ptys: u32,
        connections: Vec<Connections>,
        error: Option<String>,
    }
    #[derive(Deserialize, Clone, Copy, PartialEq)]
    #[serde(rename_all = "lowercase")]
    enum State {
        Running,
        Stale,
        Stopped,
        Missing,
    }
    #[derive(Deserialize)]
    struct Connections {
        node: String,
        name: Option<String>,
        count: u32,
    }
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Line {
        chip: &'static str,
        tone: &'static str,
        version: Option<String>,
        facts: Vec<String>,
        restart_pending: bool,
        confirm: String,
        error: Option<String>,
    }
    fn plural(n: u32, one: &str) -> String {
        format!("{n} {one}{}", if n == 1 { "" } else { "s" })
    }
    let s: Status = match answer {
        Ok(raw) => serde_json::from_str(raw.get()).map_err(|_| OpError::Failed)?,
        Err(e) if e.code == ErrorCode::Unsupported => return output(&()),
        Err(e) => {
            return output(&Line {
                chip: "unknown",
                tone: "muted",
                version: None,
                facts: vec![],
                restart_pending: false,
                confirm: "Restarting the session host ends every live terminal.".into(),
                error: Some(e.msg),
            });
        }
    };
    let (chip, tone) = match s.state {
        State::Running => ("running", "ok"),
        State::Stale => ("not answering", "warn"),
        State::Stopped => ("stopped", "bad"),
        State::Missing => ("not running", "bad"),
    };
    let up = matches!(s.state, State::Running | State::Stale);
    let mut facts = vec![];
    if up {
        facts.push(plural(s.live_ptys, "live terminal"));
        facts.push(if s.connections.is_empty() {
            "no computer connected".into()
        } else {
            s.connections
                .iter()
                .map(|c| format!("{} ({})", c.name.as_ref().unwrap_or(&c.node), c.count))
                .collect::<Vec<_>>()
                .join(", ")
        });
    }
    let live = if up { s.live_ptys } else { 0 };
    output(&Line {
        chip,
        tone,
        version: s.version,
        facts,
        restart_pending: s.restart_pending,
        confirm: if live == 0 {
            "No terminal is live, so restarting the session host ends nothing.".into()
        } else {
            format!(
                "Restarting the session host ends {}.",
                plural(live, "live terminal")
            )
        },
        error: s.error,
    })
}

/// `f` over the store's copy on a blocking thread, with the shared
/// read-only connection.
pub(crate) async fn with_reader<T: Send + 'static>(
    f: impl FnOnce(&mut Reader) -> Result<T, OpError> + Send + 'static,
) -> Result<T, OpError> {
    #[cfg(test)]
    if let Ok(file) = FAKE.try_with(|f| f.store.clone()) {
        return tokio::task::spawn_blocking(move || {
            f(&mut Reader::open(&file).map_err(|_| OpError::Failed)?)
        })
        .await
        .map_err(|_| OpError::Failed)?;
    }
    let sources = SOURCES.get().ok_or(OpError::Failed)?;
    let file = sources.store.clone().ok_or(OpError::Failed)?;
    tokio::task::spawn_blocking(move || {
        let mut slot = sources.reader.lock().map_err(|_| OpError::Failed)?;
        if slot.is_none() {
            *slot = Some(Reader::open(&file).map_err(|_| OpError::Failed)?);
        }
        let reply = f(slot.as_mut().unwrap());
        if reply.is_err() {
            *slot = None;
        }
        reply
    })
    .await
    .map_err(|_| OpError::Failed)?
}

pub(crate) fn s16(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}
pub(crate) fn member<'a>(fields: &'a [(Vec<u16>, J)], key: &str) -> Option<&'a J> {
    let key = s16(key);
    fields.iter().find(|(k, _)| *k == key).map(|(_, v)| v)
}
/// `obj[key] = value` on a parsed object: in place when present, else last.
pub(crate) fn assign(fields: &mut Vec<(Vec<u16>, J)>, key: &str, value: J) {
    let key = s16(key);
    match fields.iter_mut().find(|(k, _)| *k == key) {
        Some(slot) => slot.1 = value,
        None => fields.push((key, value)),
    }
}
/// `Date.prototype.toISOString` of a `timestamptz` as `to_jsonb` writes it,
/// which postgres-js hands over as a `Date`: to the millisecond, truncated.
pub(crate) fn iso(text: &str) -> Option<String> {
    let t = chrono::DateTime::parse_from_rfc3339(text).ok()?;
    Some(
        t.with_timezone(&chrono::Utc)
            .format("%Y-%m-%dT%H:%M:%S%.3fZ")
            .to_string(),
    )
}
pub(crate) fn micros(text: &str) -> Option<i64> {
    Some(
        chrono::DateTime::parse_from_rfc3339(text)
            .ok()?
            .timestamp_micros(),
    )
}
// ── the registry's entries (operations.rs `HANDLERS`) ──────────────────────

type Entry<'a> = std::pin::Pin<Box<dyn std::future::Future<Output = Reply> + Send + 'a>>;
pub(super) fn claude_action_entry(_: &Context, v: Value) -> Entry<'_> {
    Box::pin(claude_action(v))
}
pub(super) fn provider_action_entry(_: &Context, v: Value) -> Entry<'_> {
    Box::pin(provider_action(v))
}
pub(super) fn session_host_entry(_: &Context, v: Value) -> Entry<'_> {
    Box::pin(session_host(v))
}

#[cfg(test)]
pub(crate) mod recorded;
#[cfg(test)]
mod tests {
    use super::super::operations::envelope;
    use super::*;

    fn fixture() -> Value {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("src/service/web/fixtures/machines.json");
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
    }
    /// The controller's answer as the fixture names it: its `ok`, or its error.
    fn answer(case: &Value) -> Result<Box<RawValue>, ApiError> {
        let a = &case["answer"];
        match a["ok"].as_str() {
            Some(ok) => Ok(RawValue::from_string(ok.into()).unwrap()),
            None => Err(serde_json::from_value(serde_json::json!({
                "code": a["err"][0], "msg": a["err"][1]
            }))
            .unwrap()),
        }
    }
    fn body(id: &str, reply: Reply) -> String {
        String::from_utf8(envelope(id, &reply.unwrap()).unwrap()).unwrap()
    }

    #[test]
    fn actions_and_the_session_host_answer_as_node() {
        let f = fixture();
        let id = f["requestId"].as_str().unwrap();
        let cases = f["cases"].as_object().unwrap();
        assert_eq!(cases.len(), 13);
        for (name, case) in cases {
            let reply = if name.starts_with("actions/") {
                action(answer(case))
            } else {
                session_host_line(answer(case))
            };
            assert_eq!(body(id, reply), case["reply"].as_str().unwrap(), "{name}");
        }
        // The controller's own serialization of an outcome, not only the
        // fixture's text of it, reaches the browser as Node sends it.
        let outcome = crate::api::wire::ActionOutcome {
            state: crate::claude::ActionState::Refused,
            detail: "no session \"x\" here — \u{1f} ✓ 😀".into(),
        };
        let raw = serde_json::value::to_raw_value(&Some(outcome)).unwrap();
        assert_eq!(
            body(id, action(Ok(raw))),
            cases["actions/refused"]["reply"].as_str().unwrap()
        );
    }

    #[tokio::test]
    async fn inputs_are_node_s() {
        // No sources here: a valid input reaches the controller and fails
        // there; an invalid one is refused before.
        let ok = serde_json::json!({"node": null, "request": "x", "extra": 1});
        assert_eq!(claude_action(ok).await.unwrap_err(), OpError::Failed);
        let absent = serde_json::json!({"request": "x"});
        assert_eq!(claude_action(absent).await.unwrap_err(), OpError::Failed);
        for bad in [
            serde_json::json!({"node": "ABC", "request": "x"}),
            serde_json::json!({"node": null}),
            serde_json::json!(null),
        ] {
            assert_eq!(claude_action(bad).await.unwrap_err(), OpError::Invalid);
        }
        let machine = "0123456789abcdef";
        for bad in [
            serde_json::json!({"machine": machine, "request": " \u{feff}\t"}),
            serde_json::json!({"machine": "x", "request": "r"}),
        ] {
            assert_eq!(provider_action(bad).await.unwrap_err(), OpError::Invalid);
        }
        let ok = serde_json::json!({"machine": machine, "request": "\u{85}"});
        assert_eq!(provider_action(ok).await.unwrap_err(), OpError::Failed);
        // No input declared: what they are given is ignored, as Node does.
        let given = || serde_json::json!({"x": 1});
        assert_ne!(session_host(given()).await.err(), Some(OpError::Invalid));
    }
}
