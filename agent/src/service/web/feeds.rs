//! `updates.changelog` and `updates.nixos_release`: the controller's half.
//!
//! What runs here is read the way Node reads it (`loadUpdateNotes`,
//! `imageVersion`, `siteIdentity` and the snapshot decoders under
//! `ui/src/host/contract/`): the export's `images.json` and `site.json`,
//! and the image labels. The network half is the feed reader's
//! (`daedalus-edge --feed-reader`, `agent/edge/src/feed/live.rs`), asked over
//! its private socket with a typed request. Its reply is decoded into the
//! wire types and encoded again, so the key order is Node's and nothing else
//! reaches the browser. A reader that is down, late or wrong fails that one
//! read as a failure with its reason.
//!
//! Known, deliberate differences from Node: a container curated by no feed
//! module gets no notes (Node falls back to the image's OCI source label,
//! which names the publisher's repository: `ui/src/lib/dashboard/
//! image-repos.ts` says why that is a guess); a container name that is a
//! member of `Object.prototype` (`constructor`, `toString`) is an ordinary
//! name here; a snapshot that fails to decode is read as Node reads it the
//! first time, with no earlier good copy kept in memory.
use super::operations::{ignored, output, Context, OpError, Reply};
mod local;
use daedalus_queries::release::wire::{
    ManualQuery, NixosQuery, NixosRelease, NotesQuery, Request, UpdateNotes, MAX_REPLY,
};
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// The reader's own budget is 30 s; a reply later than this is not waited for.
const READER_DEADLINE: Duration = Duration::from_secs(32);
/// An export file this large is not one the host wrote.
const MAX_SNAPSHOT: u64 = 16 * 1024 * 1024;

// ── the snapshot decoders (lib/contract/decode.ts) ────────────────────────
//
// `None` is a decode that throws. `optional` treats only an absent key as
// absent; `null` goes to the inner decoder.

fn string(v: Option<&Value>) -> Option<String> {
    v?.as_str().map(str::to_owned)
}
fn nullable_string(v: Option<&Value>) -> Option<Option<String>> {
    match v? {
        Value::Null => Some(None),
        Value::String(s) => Some(Some(s.clone())),
        _ => None,
    }
}
fn optional_nullable_string(v: Option<&Value>) -> Option<Option<String>> {
    v.map_or(Some(None), |v| nullable_string(Some(v)))
}
fn optional_bool(v: Option<&Value>) -> Option<()> {
    v.map_or(Some(()), |v| v.as_bool().map(drop))
}
fn optional_nullable_bool(v: Option<&Value>) -> Option<()> {
    v.map_or(Some(()), |v| (v.is_null() || v.is_boolean()).then_some(()))
}
fn optional_nullable_number(v: Option<&Value>) -> Option<()> {
    v.map_or(Some(()), |v| (v.is_null() || v.is_number()).then_some(()))
}
fn strings(v: Option<&Value>) -> Option<Vec<String>> {
    v?.as_array()?.iter().map(|s| string(Some(s))).collect()
}
fn optional_strings(v: Option<&Value>) -> Option<Vec<String>> {
    v.map_or(Some(vec![]), |v| strings(Some(v)))
}
fn object(v: Option<&Value>) -> Option<&Map<String, Value>> {
    v?.as_object()
}
fn record<T>(v: Option<&Value>, item: impl Fn(&Value) -> Option<T>) -> Option<BTreeMap<String, T>> {
    object(v)?
        .iter()
        .map(|(k, v)| Some((k.clone(), item(v)?)))
        .collect()
}
fn optional_record<T>(
    v: Option<&Value>,
    item: impl Fn(&Value) -> Option<T>,
) -> Option<BTreeMap<String, T>> {
    v.map_or(Some(BTreeMap::new()), |v| record(Some(v), item))
}
fn optional_object(
    v: Option<&Value>,
    check: impl Fn(&Map<String, Value>) -> Option<()>,
) -> Option<()> {
    v.map_or(Some(()), |v| check(object(Some(v))?))
}

/// `readSnapshot`'s data, or `None` where it answers its fallback: a file
/// that is missing, is not JSON, carries an envelope it does not accept, or
/// whose payload `decode` refuses.
pub(super) async fn snapshot<T>(
    path: &Path,
    accept: Option<&[f64]>,
    decode: impl Fn(Option<&Value>) -> Option<T>,
) -> Option<T> {
    let file = tokio::fs::File::open(path).await.ok()?;
    let mut bytes = Vec::new();
    file.take(MAX_SNAPSHOT + 1)
        .read_to_end(&mut bytes)
        .await
        .ok()?;
    if bytes.len() as u64 > MAX_SNAPSHOT {
        return None;
    }
    // `readFile(path, 'utf8')` replaces what is not UTF-8.
    let document: Value = serde_json::from_str(&String::from_utf8_lossy(&bytes)).ok()?;
    let payload = match document.as_object() {
        Some(head) if head.contains_key("daedalusExport") => {
            let number = |key: &str| head.get(key).and_then(Value::as_f64);
            number("daedalusExport")?;
            let version = number("schemaVersion")?;
            if head.get("generatedAt").is_some_and(|g| !g.is_string()) {
                return None;
            }
            if accept.is_some_and(|a| !a.contains(&version)) {
                return None;
            }
            head.get("data")
        }
        _ => Some(&document),
    };
    decode(payload)
}

// ── images.json and the labels (host/contract/domains/images.ts) ──────────

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Manual {
    pub(super) version: String,
    pub(super) upstream: Option<String>,
    pub(super) branch: Option<String>,
    pub(super) containers: Vec<String>,
    /// Notes from the configuration's own history (`local`), when the
    /// configuration holds the pin.
    pub(super) local: Option<Local>,
}
/// A `local` pin's file (`pinnedIn.path`) and its declared `sources`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Local {
    pub(super) path: String,
    pub(super) sources: Vec<String>,
}
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(super) struct Images {
    pub(super) tags: BTreeMap<String, String>,
    pub(super) manual: BTreeMap<String, Manual>,
}

fn pin(v: &Value) -> Option<()> {
    let o = object(Some(v))?;
    for key in ["image", "repo", "tag", "digest"] {
        string(o.get(key))?;
    }
    optional_bool(o.get("updatable"))?;
    optional_strings(o.get("lockstep"))?;
    optional_nullable_string(o.get("ceremony"))?;
    optional_nullable_string(o.get("majorCeremony"))?;
    Some(())
}
fn manual(v: &Value) -> Option<Manual> {
    let o = object(Some(v))?;
    for key in ["image", "repo", "tag", "digest"] {
        nullable_string(o.get(key))?;
    }
    let version = string(o.get("version"))?;
    let upstream = optional_nullable_string(o.get("upstream"))?;
    let branch = optional_nullable_string(o.get("branch"))?;
    let local = o.get("local").map_or(Some(false), Value::as_bool)?;
    let sources = optional_strings(o.get("sources"))?;
    optional_record(o.get("parts"), |p| string(Some(p)))?;
    let containers = optional_strings(o.get("containers"))?;
    optional_nullable_string(o.get("note"))?;
    let pinned_in = object(o.get("pinnedIn"))?;
    if !matches!(
        pinned_in.get("repo").and_then(Value::as_str),
        Some("engine" | "config")
    ) {
        return None;
    }
    let path = string(pinned_in.get("path"))?;
    let in_config = pinned_in.get("repo").and_then(Value::as_str) == Some("config");
    optional_bool(o.get("updatable"))?;
    optional_nullable_string(o.get("ceremony"))?;
    optional_nullable_string(o.get("majorCeremony"))?;
    Some(Manual {
        version,
        upstream,
        branch,
        containers,
        local: (local && in_config).then_some(Local { path, sources }),
    })
}
pub(super) fn decode_images(v: Option<&Value>) -> Option<Images> {
    let o = object(v)?;
    let tags = optional_record(o.get("tags"), |t| string(Some(t)))?;
    optional_record(o.get("pins"), pin)?;
    let manual = optional_record(o.get("manual"), manual)?;
    Some(Images { tags, manual })
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(super) struct Labels {
    pub(super) version: Option<String>,
    pub(super) revision: Option<String>,
    pub(super) config_version: Option<String>,
}
pub(super) fn decode_labels(v: Option<&Value>) -> Option<BTreeMap<String, Labels>> {
    record(v, |l| {
        let o = object(Some(l))?;
        optional_nullable_string(o.get("source"))?;
        optional_nullable_string(o.get("created"))?;
        Some(Labels {
            version: optional_nullable_string(o.get("version"))?,
            revision: optional_nullable_string(o.get("revision"))?,
            config_version: optional_nullable_string(o.get("configVersion"))?,
        })
    })
}

/// `asVersion`: `/^v?(\d+\.\d+(?:\.\d+)*)/`'s capture.
pub(super) fn as_version(raw: Option<&str>) -> Option<String> {
    let raw = raw?;
    let rest = raw.strip_prefix('v').unwrap_or(raw);
    let mut end = 0;
    let mut segments = 0;
    let bytes = rest.as_bytes();
    loop {
        let start = end;
        while end < bytes.len() && bytes[end].is_ascii_digit() {
            end += 1;
        }
        if end == start {
            // A dot with no digits after it is not part of the match.
            end = start.saturating_sub(1);
            break;
        }
        segments += 1;
        if end < bytes.len() && bytes[end] == b'.' {
            end += 1;
        } else {
            break;
        }
    }
    (segments >= 2).then(|| rest[..end].to_owned())
}

/// `refine(pinned, configVersion)`.
fn refine(pinned: &str, config: Option<&str>) -> Option<String> {
    let config = config?;
    let a: Vec<&str> = pinned.split('.').collect();
    let b: Vec<&str> = config.split('.').collect();
    (b.len() > a.len() && a.iter().zip(&b).all(|(x, y)| x == y)).then(|| config.to_owned())
}

/// `String.prototype.slice(0, 7)`: a cut through a surrogate pair stops
/// before it.
fn slice7(s: &str) -> String {
    let mut units = 0;
    for (index, c) in s.char_indices() {
        units += c.len_utf16();
        if units > 7 {
            return s[..index].to_owned();
        }
    }
    s.to_owned()
}

/// `imageVersion(container)`: (version, revision).
pub(super) fn image_version(
    images: &Images,
    labels: &BTreeMap<String, Labels>,
    container: &str,
) -> (Option<String>, Option<String>) {
    let none = Labels::default();
    let label = labels.get(container).unwrap_or(&none);
    let revision = label.revision.as_deref().map(slice7);
    if let Some(pinned) = as_version(images.tags.get(container).map(String::as_str)) {
        let version = refine(&pinned, label.config_version.as_deref()).unwrap_or(pinned);
        return (Some(version), revision);
    }
    let version = as_version(label.version.as_deref())
        .or_else(|| as_version(label.config_version.as_deref()));
    (version, revision)
}

/// `loadUpdateNotes(container)`'s local half.
pub(super) fn notes_query(
    images: &Images,
    labels: &BTreeMap<String, Labels>,
    container: &str,
) -> NotesQuery {
    match images.manual.get(container) {
        Some(pin) => {
            let revision = if pin.upstream.is_some() {
                Some(pin.version.clone())
            } else {
                let first = pin.containers.first().map_or(container, String::as_str);
                image_version(images, labels, first).1
            };
            NotesQuery {
                container: container.to_owned(),
                version: Some(pin.version.clone()),
                revision,
                manual: Some(ManualQuery {
                    upstream: pin.upstream.clone(),
                    branch: pin.branch.clone(),
                    containers: pin.containers.clone(),
                    version: pin.version.clone(),
                }),
            }
        }
        None => {
            let (version, revision) = image_version(images, labels, container);
            NotesQuery {
                container: container.to_owned(),
                version,
                revision,
                manual: None,
            }
        }
    }
}

// ── site.json (host/contract/domains/site.ts) ─────────────────────────────

/// `site.data.nixos`'s two facts, or `None` where Node reads `NO_SITE`.
pub(super) fn decode_site(v: Option<&Value>) -> Option<NixosQuery> {
    let o = object(v)?;
    for key in [
        "hostname",
        "baseDomain",
        "wanHost",
        "lanIp",
        "stateRoot",
        "timezone",
        "owner",
        "registryUrl",
        "grafanaUrl",
    ] {
        if let Some(value) = o.get(key) {
            string(Some(value))?;
        }
    }
    let nixos = object(o.get("nixos"))?;
    for key in ["version", "release", "codeName", "kernel", "stateVersion"] {
        string(nixos.get(key))?;
    }
    let release = string(nixos.get("release"))?;
    let revision = nullable_string(nixos.get("revision"))?;
    optional_object(o.get("network"), |n| {
        optional_nullable_string(n.get("interface"))?;
        optional_nullable_string(n.get("gateway")).map(drop)
    })?;
    optional_object(o.get("operator"), |op| {
        for key in ["user", "group"] {
            if let Some(value) = op.get(key) {
                string(Some(value))?;
            }
        }
        optional_nullable_number(op.get("uid"))
    })?;
    optional_object(o.get("mail"), |m| {
        for key in ["sender", "alertTo", "smtpHost"] {
            if let Some(value) = m.get(key) {
                string(Some(value))?;
            }
        }
        optional_nullable_number(m.get("smtpPort"))?;
        for key in ["tls", "starttls", "auth"] {
            optional_nullable_bool(m.get(key))?;
        }
        for key in ["trustFile", "user"] {
            optional_nullable_string(m.get(key))?;
        }
        optional_object(m.get("notifiers"), |n| {
            optional_nullable_bool(n.get("smartd"))?;
            optional_nullable_bool(n.get("zed"))
        })
    })?;
    let plane = object(o.get("controlPlane"))?;
    for key in ["label", "previousLabel", "hostname"] {
        nullable_string(plane.get(key))?;
    }
    strings(plane.get("aliases"))?;
    let git = object(o.get("git"))?;
    for who in ["box", "operator"] {
        let identity = object(git.get(who))?;
        string(identity.get("name"))?;
        string(identity.get("email"))?;
    }
    Some(NixosQuery { release, revision })
}

// ── the reader ────────────────────────────────────────────────────────────

/// One request to the feed reader, its reply decoded as `T`.
pub(super) async fn ask<T: DeserializeOwned>(socket: &Path, request: &Request) -> Option<T> {
    let body = serde_json::to_vec(request).ok()?;
    let exchange = async {
        let mut stream = crate::os::neighbours::UnixStream::connect(socket)
            .await
            .ok()?;
        // The reader runs as a user of its own (`DAEDALUS_FEEDS_UID`): a
        // socket served by anyone else is not answered.
        let peer = stream.peer_cred().ok()?.uid();
        (Some(peer) == super::super::edge::adapter_uid("FEEDS")).then_some(())?;
        stream.write_all(&body).await.ok()?;
        stream.shutdown().await.ok()?;
        let mut reply = Vec::new();
        (&mut stream)
            .take(MAX_REPLY as u64 + 1)
            .read_to_end(&mut reply)
            .await
            .ok()?;
        (!reply.is_empty() && reply.len() <= MAX_REPLY).then_some(reply)
    };
    let reply = tokio::time::timeout(READER_DEADLINE, exchange)
        .await
        .ok()??;
    serde_json::from_slice(&reply).ok()
}

/// `fetchUpdateNotes`' input: an object whose `container` is a non-empty
/// string. Other keys are ignored, as `obj` ignores them.
fn container(value: &Value) -> Result<String, OpError> {
    match value.as_object().and_then(|o| o.get("container")) {
        Some(Value::String(s)) if !s.is_empty() => Ok(s.clone()),
        _ => Err(OpError::Invalid),
    }
}

pub(super) async fn changelog(ctx: &Context, value: Value) -> Reply {
    let container = container(&value)?;
    let socket = ctx.feeds.as_deref().ok_or(OpError::Failed)?;
    let images = match &ctx.export {
        Some(dir) => snapshot(&dir.join("images.json"), Some(&[2.0]), decode_images).await,
        None => None,
    }
    .unwrap_or_default();
    if let Some(pin) = images.manual.get(&container) {
        if let Some(at) = &pin.local {
            let git = std::env::var_os("DAEDALUS_GIT").map(PathBuf::from);
            let site = std::env::var_os("DAEDALUS_CONTROLLER_SITE").map(PathBuf::from);
            let notes = local_notes(git, site, &container, at, &pin.version).await;
            return output(&notes);
        }
    }
    let labels = match &ctx.labels {
        Some(path) => snapshot(path, None, decode_labels).await,
        None => None,
    }
    .unwrap_or_default();
    let query = notes_query(&images, &labels, &container);
    let notes: UpdateNotes = ask(socket, &Request::Notes(query))
        .await
        .ok_or(OpError::Failed)?;
    if notes.container != container {
        return Err(OpError::Failed);
    }
    output(&notes)
}

/// A `local` pin's notes (`feeds/local.rs`): the configuration checkout is
/// the site directory's parent, as the host sets both.
async fn local_notes(
    git: Option<PathBuf>,
    site: Option<PathBuf>,
    container: &str,
    at: &Local,
    version: &str,
) -> UpdateNotes {
    let repo = site
        .as_deref()
        .and_then(Path::parent)
        .map(Path::to_path_buf);
    let facts = match (git, repo) {
        (Some(git), Some(repo)) => {
            let (at, version) = (at.clone(), version.to_owned());
            tokio::task::spawn_blocking(move || {
                local::read(&git, &repo, &at.path, &at.sources, &version)
            })
            .await
            .ok()
            .flatten()
        }
        _ => None,
    };
    UpdateNotes {
        container: container.to_owned(),
        gap: None,
        build: Some(local::gap(facts.as_ref(), &at.path, version)),
        repo: None,
        anonymous: None,
    }
}

pub(super) async fn nixos_release(ctx: &Context, value: Value) -> Reply {
    ignored(value);
    let facts = match &ctx.export {
        Some(dir) => snapshot(&dir.join("site.json"), Some(&[1.0]), decode_site).await,
        None => None,
    };
    let release: NixosRelease = match facts {
        Some(query) if !query.release.is_empty() => {
            let socket = ctx.feeds.as_deref().ok_or(OpError::Failed)?;
            ask(socket, &Request::Nixos(query))
                .await
                .ok_or(OpError::Failed)?
        }
        _ => NixosRelease::export_missing(
            chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
        ),
    };
    output(&release)
}

#[cfg(all(test, unix))]
mod tests {
    //! Against Node, with the edge reader's frozen fixture (`agent/edge/src/
    //! feed/fixtures/feeds.json`, recorded until 6.2.4 removed Node's readers):
    //! the request this side builds from the export must be the one Node's
    //! own reads gave, and the reply the browser gets must be Node's, byte
    //! for byte, once the reader answered Node's value.
    use super::*;
    use crate::service::web::operations::{envelope, handler};
    use std::path::PathBuf;

    const FIXTURE: &str = include_str!("../../../edge/src/feed/fixtures/feeds.json");

    #[derive(serde::Deserialize)]
    struct Case {
        name: String,
        op: String,
        container: Option<String>,
        site: Option<String>,
        query: Option<Value>,
        value: Option<String>,
        reply: Option<String>,
        #[serde(rename = "requestId")]
        request_id: String,
    }

    fn dir() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("edge/src/feed/fixtures/feeds")
    }

    /// A reader that answers one request with `reply` and hands back what
    /// it was asked.
    async fn reader(reply: Option<String>) -> (PathBuf, tokio::task::JoinHandle<Vec<u8>>) {
        let socket = std::env::temp_dir().join(format!(
            "feeds-{}-{}.sock",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let listener = tokio::net::UnixListener::bind(&socket).unwrap();
        let task = tokio::spawn(async move {
            let (mut client, _) = listener.accept().await.unwrap();
            let mut asked = Vec::new();
            client.read_to_end(&mut asked).await.unwrap();
            if let Some(reply) = reply {
                client.write_all(reply.as_bytes()).await.unwrap();
            }
            client.shutdown().await.unwrap();
            asked
        });
        (socket, task)
    }

    #[tokio::test]
    async fn requests_and_replies_match_node() {
        let cases: Vec<Case> = serde_json::from_str(FIXTURE).unwrap();
        assert!(cases.len() > 30);
        for case in cases {
            let site = dir().join(case.site.as_deref().unwrap_or("export"));
            let request = match case.op.as_str() {
                "notes" => {
                    let images = snapshot(
                        &dir().join("export/images.json"),
                        Some(&[2.0]),
                        decode_images,
                    )
                    .await
                    .unwrap();
                    let labels = snapshot(&dir().join("labels.json"), None, decode_labels)
                        .await
                        .unwrap();
                    let query = notes_query(&images, &labels, case.container.as_deref().unwrap());
                    assert_eq!(
                        Some(serde_json::to_value(&query).unwrap()),
                        case.query,
                        "{}",
                        case.name
                    );
                    Some(Request::Notes(query))
                }
                _ => {
                    let facts = snapshot(&site.join("site.json"), Some(&[1.0]), decode_site).await;
                    let query = facts.filter(|q| !q.release.is_empty());
                    assert_eq!(
                        query.as_ref().map(|q| serde_json::to_value(q).unwrap()),
                        case.query,
                        "{}",
                        case.name
                    );
                    query.map(Request::Nixos)
                }
            };
            let (socket, asked) = reader(case.value.clone()).await;
            let ctx = Context {
                export: Some(site),
                zoneinfo: dir().join("absent"),
                labels: Some(dir().join("labels.json")),
                feeds: Some(socket.clone()),
                bridge_status: None,
                matrix_status: None,
            };
            let input = match case.op.as_str() {
                "notes" => serde_json::json!({ "container": case.container, "ignored": 1 }),
                _ => Value::Null,
            };
            let id = if case.op == "notes" {
                "updates.changelog"
            } else {
                "updates.nixos_release"
            };
            let result = handler(id).unwrap()(&ctx, input).await;
            match &request {
                Some(request) => {
                    let asked = asked.await.unwrap();
                    assert_eq!(asked, serde_json::to_vec(request).unwrap(), "{}", case.name);
                }
                None => asked.abort(),
            }
            let _ = std::fs::remove_file(&socket);
            let Some(expected) = case.reply else {
                assert_eq!(result.err(), Some(OpError::Failed), "{}", case.name);
                continue;
            };
            let body =
                String::from_utf8(envelope(&case.request_id, &result.unwrap()).unwrap()).unwrap();
            if request.is_none() {
                // Answered here, at this moment: only the clock differs.
                let at = |s: &str| s.find("\"checkedAt\":\"").unwrap() + 13;
                let (b, e) = (at(&body), at(&expected));
                assert_eq!(body[..b], expected[..e], "{}", case.name);
                assert_eq!(body[b + 24..], expected[e + 24..], "{}", case.name);
            } else {
                assert_eq!(body, expected, "{}", case.name);
            }
        }
    }

    #[tokio::test]
    async fn input_and_reader_failures_are_the_empty_500() {
        let ctx = Context {
            export: Some(dir().join("export")),
            zoneinfo: dir().join("absent"),
            labels: None,
            feeds: Some(dir().join("absent.sock")),
            bridge_status: None,
            matrix_status: None,
        };
        let changelog = handler("updates.changelog").unwrap();
        for bad in [
            Value::Null,
            serde_json::json!([]),
            serde_json::json!({}),
            serde_json::json!({ "container": "" }),
            serde_json::json!({ "container": 7 }),
        ] {
            assert_eq!(changelog(&ctx, bad).await.err(), Some(OpError::Invalid));
        }
        // No reader: the read fails, the browser sees a failure.
        let input = serde_json::json!({ "container": "grafana" });
        assert_eq!(changelog(&ctx, input).await.err(), Some(OpError::Failed));
        let nixos = handler("updates.nixos_release").unwrap();
        // No input declared: what it is given is ignored, as Node does.
        assert_eq!(
            nixos(&ctx, serde_json::json!({})).await.err(),
            Some(OpError::Failed)
        );
        assert_eq!(nixos(&ctx, Value::Null).await.err(), Some(OpError::Failed));
        // A reply that is not the wire type is not passed on.
        let (socket, _) = reader(Some(
            r#"{"container":"grafana","gap":null,"build":null,"repo":null,"extra":1}"#.into(),
        ))
        .await;
        let ctx = Context {
            feeds: Some(socket.clone()),
            bridge_status: None,
            matrix_status: None,
            ..ctx
        };
        let input = serde_json::json!({ "container": "grafana" });
        assert_eq!(changelog(&ctx, input).await.err(), Some(OpError::Failed));
        let _ = std::fs::remove_file(socket);
    }
}

#[cfg(test)]
mod versions {
    use super::*;

    #[test]
    fn versions_read_as_node_reads_them() {
        for (raw, version) in [
            ("v1.2", Some("1.2")),
            ("1.2.", Some("1.2")),
            ("10.11.2ubu2404-ls12", Some("10.11.2")),
            ("6.0.4.10291-ls290", Some("6.0.4.10291")),
            ("8", None),
            ("latest", None),
            ("vv1.2", None),
            ("1..2", None),
            ("", None),
        ] {
            assert_eq!(as_version(Some(raw)).as_deref(), version, "{raw:?}");
        }
        assert_eq!(refine("3.13", Some("3.13.1")).as_deref(), Some("3.13.1"));
        assert_eq!(refine("2.10.1", Some("24.04")), None);
        assert_eq!(refine("3.13", Some("3.13")), None);
        assert_eq!(slice7("𝒜bcdefgh"), "𝒜bcdef");
    }
}
