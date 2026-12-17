//! The Rust handlers the web front may serve in place of Node, by operation
//! id. A handler only runs for an id the host moved to Rust
//! (`rust` in `site/dispatch.json`), and only after Node granted that very
//! request (authorize-only, `mod.rs`); or beside Node (`both`), after Node
//! served the request itself, to compare. It never authorizes anything.
//!
//! The browser must not be able to tell who answered: the reply is the bytes
//! `dispatch.ts` `invoke` writes (`Response.json({ version, requestId, value })`,
//! keys in that order), and every failure is its empty 500 — Node's validator
//! and handler throw into the same catch. A handler therefore returns its
//! value already serialized, so a typed output keeps Node's key order, and an
//! error carries no text: nothing from the input is echoed or logged.
use hyper::StatusCode;
use serde::{de::DeserializeOwned, Serialize};
use serde_json::{value::RawValue, Value};
use std::{collections::HashSet, future::Future, path::PathBuf, pin::Pin};
use tokio::io::AsyncReadExt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum OpError {
    /// The input is not the handler's type.
    Invalid,
    /// The handler could not produce its value.
    Failed,
}
impl OpError {
    pub(super) fn status(self) -> StatusCode {
        match self {
            Self::Invalid | Self::Failed => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }
}
pub(super) type Reply = Result<Box<RawValue>, OpError>;
pub(super) type Handler =
    for<'a> fn(&'a Context, Value) -> Pin<Box<dyn Future<Output = Reply> + Send + 'a>>;

/// What handlers may read, fixed when the server starts.
#[derive(Clone)]
pub(super) struct Context {
    /// `/run/daedalus-export`: the host's published files, the directory the
    /// app sees as `/export`.
    pub(super) export: Option<PathBuf>,
    /// The host's tzdata.
    pub(super) zoneinfo: PathBuf,
    /// The image labels snapshot (`/run/daedalus-images/labels.json`), the
    /// file the app reads as `IMAGE_LABELS_PATH`.
    pub(super) labels: Option<PathBuf>,
    /// The feed reader's socket, when the host runs one.
    pub(super) feeds: Option<PathBuf>,
    /// The status file Proton Mail Bridge's supervisor writes, as the host
    /// path of the file the app reads as `PROTON_BRIDGE_STATUS_FILE`.
    pub(super) bridge_status: Option<PathBuf>,
    /// The Matrix stack helper's, as the app's `MATRIX_STATUS_FILE`.
    pub(super) matrix_status: Option<PathBuf>,
}
impl Context {
    pub(super) fn configured() -> Self {
        Self {
            export: std::env::var_os("DAEDALUS_CONTROLLER_EXPORT").map(PathBuf::from),
            zoneinfo: "/etc/zoneinfo".into(),
            labels: std::env::var_os("DAEDALUS_CONTROLLER_IMAGE_LABELS").map(PathBuf::from),
            feeds: std::env::var_os("DAEDALUS_FEED_SOCKET").map(PathBuf::from),
            bridge_status: absolute("DAEDALUS_PROTON_BRIDGE_STATUS_FILE"),
            matrix_status: absolute("DAEDALUS_MATRIX_STATUS_FILE"),
        }
    }
}
fn absolute(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}

/// Every handler, by operation id. `catalog/rust-handlers.json` lists the
/// same ids (a test holds them equal): it is what `site/dispatch.json` is checked
/// against when the configuration evaluates.
const HANDLERS: &[(&str, Handler)] = &[
    ("settings.timezones", timezones_entry),
    ("updates.changelog", changelog_entry),
    ("updates.nixos_release", nixos_release_entry),
    ("communications.bridge_report", bridge_report_entry),
    ("communications.matrix_report", matrix_report_entry),
    ("claude.action", super::machines::claude_action_entry),
    ("league.history", super::machines::league_history_entry),
    ("nodes.session_host", super::machines::session_host_entry),
    (
        "providers.provider_action",
        super::machines::provider_action_entry,
    ),
    ("machines.machine_nodes", super::nodes::machine_nodes_entry),
    ("machine.list", super::nodes::machine_list_entry),
    ("claude.node_claude", super::nodes::node_claude_entry),
    ("nodes.nodes_change", super::nodes::nodes_change_entry),
    ("machine.report", super::nodes::machine_report_entry),
    (
        "machines.accessory_system",
        super::nodes::accessory_system_entry,
    ),
    ("nodes.provider_models", super::nodes::provider_models_entry),
    ("machines.box_head", super::nodes::box_head_entry),
    (
        "providers.provider_notes",
        super::nodes::provider_notes_entry,
    ),
    ("nodes.box_providers", super::nodes::box_providers_entry),
    ("league.league_key", super::frames::league_key_entry),
    ("league.screen", super::frames::league_screen_entry),
    ("league.now", super::frames::league_now_entry),
    ("league.match", super::frames::league_match_entry),
    ("aoe.now", super::frames::aoe_now_entry),
    ("aoe.history", super::frames::aoe_history_entry),
    ("aoe.match", super::frames::aoe_match_entry),
];

pub(super) fn handler(id: &str) -> Option<Handler> {
    HANDLERS.iter().find(|(key, _)| *key == id).map(|(_, h)| *h)
}

/// The input as the handler's type. The serde error is dropped: it can quote
/// the input.
/// The input of a read Node declares none for: its handler never reads
/// what it is given (callers send things), so neither does this one.
pub(super) fn ignored(_: Value) {}
pub(super) fn input<T: DeserializeOwned>(value: Value) -> Result<T, OpError> {
    serde_json::from_value(value).map_err(|_| OpError::Invalid)
}
pub(super) fn output<T: Serialize>(value: &T) -> Reply {
    serde_json::value::to_raw_value(value).map_err(|_| OpError::Failed)
}
/// The success body, byte for byte what Node writes.
pub(super) fn envelope(request_id: &str, value: &RawValue) -> Result<Vec<u8>, OpError> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Envelope<'a> {
        version: u32,
        request_id: &'a str,
        value: &'a RawValue,
    }
    serde_json::to_vec(&Envelope {
        version: 1,
        request_id,
        value,
    })
    .map_err(|_| OpError::Failed)
}

/// `both`: Node's reply, as it went to the browser, against the reply the
/// handler makes for the same request. Byte for byte, since the Rust reply
/// must be indistinguishable. Only this word is ever logged.
pub(super) fn verdict(id: &str, legacy: &[u8], request_id: &str, rust: Reply) -> &'static str {
    match rust.and_then(|value| envelope(request_id, &value)) {
        Ok(body)
            if body == legacy
                || on_their_clocks(id, &body, legacy)
                || super::machines::own_fields(id, &body, legacy)
                || super::nodes::own_fields(id, &body, legacy) =>
        {
            "match"
        }
        Ok(_) => "mismatch",
        Err(OpError::Invalid) => "rust-refused-input",
        Err(OpError::Failed) => "rust-failed",
    }
}
/// Fields of an operation's value that are each side's own clock when it
/// answered (`updates.nixos_release`'s `checkedAt`: Node's `new Date()`, the
/// feed reader's `now`): two separate reads a moment apart never agree to the
/// millisecond.
const CLOCKS: &[(&str, &str)] = &[("updates.nixos_release", "checkedAt")];
/// How far apart two clock readings of one request may be: Node's is taken
/// as its handler starts, the handler's after Node replied, within the
/// comparison's ten seconds.
const CLOCK_SKEW_MS: i64 = 30_000;

/// The handler's body with each clock field of `id` set to Node's reading,
/// when both are timestamps within `CLOCK_SKEW_MS`, is Node's byte for byte.
/// Everything else, key order included, is still compared as sent.
fn on_their_clocks(id: &str, rust: &[u8], legacy: &[u8]) -> bool {
    let fields: Vec<&str> = CLOCKS
        .iter()
        .filter(|(op, _)| *op == id)
        .map(|(_, field)| *field)
        .collect();
    if fields.is_empty() {
        return false;
    }
    let (Ok(ours), Ok(theirs)) = (
        serde_json::from_slice::<Value>(rust),
        serde_json::from_slice::<Value>(legacy),
    ) else {
        return false;
    };
    let mut body = rust.to_vec();
    for field in fields {
        let (Some(a), Some(b)) = (
            ours["value"][field].as_str(),
            theirs["value"][field].as_str(),
        ) else {
            return false;
        };
        let (Ok(at), Ok(bt)) = (
            chrono::DateTime::parse_from_rfc3339(a),
            chrono::DateTime::parse_from_rfc3339(b),
        ) else {
            return false;
        };
        if (at - bt).num_milliseconds().abs() > CLOCK_SKEW_MS {
            return false;
        }
        // Both are plain timestamps: serialized as written, no escapes.
        let from = format!("\"{field}\":\"{a}\"");
        let to = format!("\"{field}\":\"{b}\"");
        let Some(at) = body.windows(from.len()).position(|w| w == from.as_bytes()) else {
            return false;
        };
        body.splice(at..at + from.len(), to.bytes());
    }
    body == legacy
}

fn changelog_entry(
    ctx: &Context,
    input: Value,
) -> Pin<Box<dyn Future<Output = Reply> + Send + '_>> {
    Box::pin(super::feeds::changelog(ctx, input))
}
fn nixos_release_entry(
    ctx: &Context,
    input: Value,
) -> Pin<Box<dyn Future<Output = Reply> + Send + '_>> {
    Box::pin(super::feeds::nixos_release(ctx, input))
}

fn bridge_report_entry(
    ctx: &Context,
    input: Value,
) -> Pin<Box<dyn Future<Output = Reply> + Send + '_>> {
    Box::pin(report(
        ctx.bridge_status.as_deref(),
        super::reports::Report::Bridge,
        input,
    ))
}
fn matrix_report_entry(
    ctx: &Context,
    input: Value,
) -> Pin<Box<dyn Future<Output = Reply> + Send + '_>> {
    Box::pin(report(
        ctx.matrix_status.as_deref(),
        super::reports::Report::Matrix,
        input,
    ))
}
/// `communications.bridge_report` and `communications.matrix_report`
/// (`app/src/server/communications.ts`): the status file, read now. Node
/// declares no input, as for the time zones.
async fn report(
    path: Option<&std::path::Path>,
    which: super::reports::Report,
    value: Value,
) -> Reply {
    ignored(value);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|_| OpError::Failed)?
        .as_millis() as f64;
    super::reports::read(which, path, now).await
}

fn timezones_entry(
    ctx: &Context,
    input: Value,
) -> Pin<Box<dyn Future<Output = Reply> + Send + '_>> {
    Box::pin(timezones(ctx, input))
}
/// `settings.timezones` (`app/src/core/settings/timezones.ts`): the zone
/// names of the tzdata the host publishes. Node reads the same file, through
/// its `/export` mount. Its fallback is the container's own tzdata; the
/// controller's is the host's, which is the file the export copies. Node
/// declares no input, and ignores what it is given; so does this.
async fn timezones(ctx: &Context, value: Value) -> Reply {
    ignored(value);
    let sources = ctx.export.iter().map(|dir| dir.join("zone.tab"));
    for path in sources.chain([ctx.zoneinfo.join("zone.tab")]) {
        if let Some(bytes) = read_bounded(&path, 1024 * 1024).await {
            return output(&parse_zone_tab(&String::from_utf8_lossy(&bytes)));
        }
    }
    output(&Vec::<String>::new())
}
pub(super) async fn read_bounded(path: &std::path::Path, limit: u64) -> Option<Vec<u8>> {
    let file = tokio::fs::File::open(path).await.ok()?;
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes).await.ok()?;
    (bytes.len() as u64 <= limit).then_some(bytes)
}
/// `parseZoneTab` (`app/src/lib/timezones.ts`), to the code unit: JavaScript's
/// `trim` (which strips U+FEFF and keeps U+0085, unlike `str::trim`) and its
/// UTF-16 sort.
pub(super) fn parse_zone_tab(body: &str) -> Vec<String> {
    let trim = |s: &str| {
        s.trim_matches(|c: char| (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}')
            .to_owned()
    };
    let mut names = HashSet::from(["UTC".to_owned()]);
    for line in body.split('\n') {
        if line.starts_with('#') {
            continue;
        }
        let name = trim(line.split('\t').nth(2).unwrap_or(""));
        if !name.is_empty() {
            names.insert(name);
        }
    }
    let mut names: Vec<_> = names.into_iter().collect();
    names.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
    names
}

#[cfg(test)]
mod tests {
    use super::*;
    use daedalus_controller_core::operations::RUST_HANDLERS;

    #[test]
    fn registry_matches_the_exported_list() {
        let exported: Vec<String> = serde_json::from_str(RUST_HANDLERS).unwrap();
        let ids: Vec<_> = HANDLERS.iter().map(|(id, _)| id.to_string()).collect();
        assert_eq!(ids, exported);
        assert!(handler("apps.list").is_none());
    }

    /// Expected values are Node's own: `fixtures/timezones.json` is written by
    /// running the real `parseZoneTab` over each fixture, decoded as
    /// `readTimezones` decodes it, and `JSON.stringify` of the reply `invoke`
    /// sends: `fixtures/timezones.sh` writes it.
    #[tokio::test]
    async fn timezones_match_node() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/service/web/fixtures");
        let expected: Value =
            serde_json::from_slice(&std::fs::read(dir.join("timezones.json")).unwrap()).unwrap();
        for (name, path) in [
            ("zone.tab", "export/zone.tab"),
            ("zone-edge.tab", "zone-edge.tab"),
        ] {
            let body = std::fs::read(dir.join(path)).unwrap();
            let names = parse_zone_tab(&String::from_utf8_lossy(&body));
            assert_eq!(
                serde_json::to_value(&names).unwrap(),
                expected[name]["value"],
                "{name}"
            );
        }
        // The whole reply, through the handler: the export file first.
        let ctx = Context {
            export: Some(dir.join("export")),
            zoneinfo: dir.join("absent"),
            labels: None,
            feeds: None,
            bridge_status: None,
            matrix_status: None,
        };
        let value = handler("settings.timezones").unwrap()(&ctx, Value::Null)
            .await
            .unwrap();
        let body = envelope(expected["requestId"].as_str().unwrap(), &value).unwrap();
        assert_eq!(
            String::from_utf8(body).unwrap(),
            expected["zone.tab"]["reply"].as_str().unwrap()
        );
        // Neither source: an empty list, as Node answers.
        let ctx = Context {
            export: None,
            zoneinfo: dir.join("absent"),
            labels: None,
            feeds: None,
            bridge_status: None,
            matrix_status: None,
        };
        let value = handler("settings.timezones").unwrap()(&ctx, Value::Null)
            .await
            .unwrap();
        assert_eq!(value.get(), "[]");
        // The fallback when the export has not been published yet.
        let ctx = Context {
            export: Some(dir.join("absent")),
            zoneinfo: dir.join("export"),
            labels: None,
            feeds: None,
            bridge_status: None,
            matrix_status: None,
        };
        let fallback = handler("settings.timezones").unwrap()(&ctx, Value::Null)
            .await
            .unwrap();
        assert_eq!(fallback.get(), expected["zone.tab"]["value"].to_string());
    }

    #[test]
    fn comparison_is_byte_for_byte() {
        let value = || output(&["UTC"]);
        let node = br#"{"version":1,"requestId":"r","value":["UTC"]}"#;
        let id = "settings.timezones";
        assert_eq!(verdict(id, node, "r", value()), "match");
        assert_eq!(verdict(id, node, "other", value()), "mismatch");
        // Same value, another key order: the browser could tell them apart.
        let reordered = br#"{"requestId":"r","version":1,"value":["UTC"]}"#;
        assert_eq!(verdict(id, reordered, "r", value()), "mismatch");
        assert_eq!(
            verdict(id, node, "r", Err(OpError::Invalid)),
            "rust-refused-input"
        );
        assert_eq!(verdict(id, node, "r", Err(OpError::Failed)), "rust-failed");
    }

    #[test]
    fn clock_fields_are_each_sides_own() {
        let id = "updates.nixos_release";
        let rust = |at: &str, note: &str| {
            Ok(RawValue::from_string(format!(
                r#"{{"checkedAt":"{at}","running":null,"note":"{note}"}}"#
            ))
            .unwrap())
        };
        let node = br#"{"version":1,"requestId":"r","value":{"checkedAt":"2026-12-17T17:34:01.507Z","running":null,"note":"x"}}"#;
        assert_eq!(
            verdict(id, node, "r", rust("2026-12-17T17:34:09.912Z", "x")),
            "match"
        );
        // Another field differs: still a mismatch.
        assert_eq!(
            verdict(id, node, "r", rust("2026-12-17T17:34:09.912Z", "y")),
            "mismatch"
        );
        // Readings too far apart, or not a time.
        assert_eq!(
            verdict(id, node, "r", rust("2026-12-17T17:40:01.507Z", "x")),
            "mismatch"
        );
        assert_eq!(verdict(id, node, "r", rust("soon", "x")), "mismatch");
        // Another operation has no clock field.
        assert_eq!(
            verdict(
                "updates.changelog",
                node,
                "r",
                rust("2026-12-17T17:34:09.912Z", "x")
            ),
            "mismatch"
        );
    }

    #[tokio::test]
    async fn invalid_input_is_an_opaque_failure() {
        let ctx = Context {
            export: None,
            zoneinfo: "/nonexistent".into(),
            labels: None,
            feeds: None,
            bridge_status: None,
            matrix_status: None,
        };
        // A read that takes input refuses what is not it.
        let run = handler("updates.changelog").unwrap();
        for value in [
            serde_json::json!({"secret": "x"}),
            serde_json::json!("x"),
            serde_json::json!([]),
        ] {
            assert_eq!(run(&ctx, value).await.unwrap_err(), OpError::Invalid);
        }
        // One that takes none ignores what it is given, as Node does.
        let zones = handler("settings.timezones").unwrap();
        for value in [serde_json::json!({"secret": "x"}), serde_json::json!("x")] {
            assert!(zones(&ctx, value).await.is_ok());
        }
        assert_eq!(OpError::Invalid.status(), StatusCode::INTERNAL_SERVER_ERROR);
    }
}
