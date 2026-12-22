//! The files the deploy platform's reads take beside the copy, read as Node's
//! container reads them: the same host paths, decoded by the same shapes,
//! keys in the decoder's order (`obj` builds its output field by field) and
//! the same fallbacks. Every path comes from a variable nix sets on the
//! controller only while the deploy copy is on (daedalus-deploy.nix); an
//! unset one reads as the file being absent, as Node reads a missing mount.
use daedalus_deploy::ojson::OJson;
use std::{
    io::Read,
    path::{Path, PathBuf},
};

/// The largest file read here; Node has no bound, the box's are kilobytes.
const MAX: u64 = 8 << 20;

/// A directory or file the host names, by variable.
pub(super) fn path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}

/// The export directory (`/export` in Node's container).
pub(super) fn export(name: &str) -> Option<PathBuf> {
    path("DAEDALUS_CONTROLLER_EXPORT").map(|d| d.join(name))
}

/// `readFile(path, 'utf8')`: what is not UTF-8 is replaced.
pub(super) fn text(path: &Path) -> Option<String> {
    let file = std::fs::File::open(path).ok()?;
    let mut bytes = Vec::new();
    file.take(MAX + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > MAX {
        return None;
    }
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// `JSON.parse` of a file, keys in the file's order.
pub(super) fn json(path: &Path) -> Option<OJson> {
    serde_json::from_str(&text(path)?).ok()
}

/// `readSnapshot`'s payload: an envelope's `data` when its schemaVersion is
/// one of `accept`, a bare document whole. None for missing, malformed or a
/// version not understood (Node's fallback then).
pub(super) fn snapshot(path: Option<PathBuf>, accept: &[f64]) -> Option<OJson> {
    let doc = json(&path?)?;
    match doc.get("daedalusExport") {
        None => Some(doc),
        Some(marker) => {
            number(marker)?;
            let version = number(doc.get("schemaVersion")?)?;
            if doc
                .get("generatedAt")
                .is_some_and(|g| !matches!(g, OJson::String(_)))
            {
                return None;
            }
            if !accept.is_empty() && !accept.contains(&version) {
                return None;
            }
            doc.get("data").cloned()
        }
    }
}

fn number(v: &OJson) -> Option<f64> {
    match v {
        OJson::Number(n) => n.as_f64().filter(|f| f.is_finite()),
        _ => None,
    }
}

// ── the decoders of lib/contract/decode.ts ─────────────────────────────────

/// One field's decoder. `O*` are `optional(…, default)`: an absent key
/// takes the default, a present one must decode.
#[derive(Clone, Copy)]
pub(super) enum F {
    S,
    B,
    /// `nullable(str)`
    NS,
    /// `nullable(num)`
    NN,
    /// `optional(str, d)`
    OS(&'static str),
    /// `optional(nullable(str), null)`
    Ons,
    /// `optional(bool, d)`
    OB(bool),
    /// `optional(literal(...), d)`
    OL(&'static [&'static str], &'static str),
    /// `nullable(bool)`
    NB,
    /// `optional(nullable(num), null)`
    Onn,
    /// `literal(...)`
    L(&'static [&'static str]),
    /// `obj(shape)`
    O(Shape),
    /// `optional(obj(shape), d)`, `d` written as JSON
    OO(Shape, &'static str),
    /// `optional(arrayOf(str), [])`
    Oas,
    /// `optional(arrayOf(obj(shape)), [])`
    Oao(Shape),
    /// `optional(recordOf(str), {})`
    Ors,
}

/// An `obj` decoder's fields, in its key order.
pub(super) type Shape = &'static [(&'static str, F)];

pub(super) fn field(f: F, v: Option<&OJson>) -> Option<OJson> {
    let s = |v: Option<&OJson>| {
        matches!(v, Some(OJson::String(_)))
            .then(|| v.cloned())
            .flatten()
    };
    let n = |v: Option<&OJson>| v.and_then(number).and(v.cloned());
    let null = |v: Option<&OJson>| matches!(v, Some(OJson::Null)).then_some(OJson::Null);
    match f {
        F::S => s(v),
        F::B => matches!(v, Some(OJson::Bool(_)))
            .then(|| v.cloned())
            .flatten(),
        F::NS => null(v).or_else(|| s(v)),
        F::NN => null(v).or_else(|| n(v)),
        F::OS(d) => match v {
            None => Some(OJson::str(d)),
            v => s(v),
        },
        F::Ons => match v {
            None => Some(OJson::Null),
            v => null(v).or_else(|| s(v)),
        },
        F::OB(d) => match v {
            None => Some(OJson::Bool(d)),
            v => field(F::B, v),
        },
        F::OL(allowed, d) => match v {
            None => Some(OJson::str(d)),
            v => field(F::L(allowed), v),
        },
        F::NB => null(v).or_else(|| field(F::B, v)),
        F::Onn => match v {
            None => Some(OJson::Null),
            v => field(F::NN, v),
        },
        F::L(allowed) => match v {
            Some(OJson::String(x)) if allowed.contains(&x.as_str()) => v.cloned(),
            _ => None,
        },
        F::O(shape) => obj(v?, shape),
        F::OO(shape, d) => match v {
            None => serde_json::from_str(d).ok(),
            Some(v) => obj(v, shape),
        },
        F::Oas => match v {
            None => Some(OJson::Array(Vec::new())),
            Some(OJson::Array(items)) => items
                .iter()
                .map(|i| s(Some(i)))
                .collect::<Option<Vec<_>>>()
                .map(OJson::Array),
            _ => None,
        },
        F::Oao(shape) => match v {
            None => Some(OJson::Array(Vec::new())),
            Some(OJson::Array(items)) => items
                .iter()
                .map(|i| obj(i, shape))
                .collect::<Option<Vec<_>>>()
                .map(OJson::Array),
            _ => None,
        },
        F::Ors => match v {
            None => Some(OJson::Object(Vec::new())),
            Some(OJson::Object(pairs)) => pairs
                .iter()
                .all(|(_, x)| matches!(x, OJson::String(_)))
                .then(|| v.cloned())
                .flatten(),
            _ => None,
        },
    }
}

/// `obj(shape)`: the shape's keys, in its order; None when any field fails
/// or the value is not an object.
pub(super) fn obj(v: &OJson, shape: &[(&str, F)]) -> Option<OJson> {
    if !matches!(v, OJson::Object(_)) {
        return None;
    }
    let mut out = Vec::with_capacity(shape.len());
    for (k, f) in shape {
        out.push(((*k).to_owned(), field(*f, v.get(k))?));
    }
    Some(OJson::Object(out))
}

pub(super) fn str_of(v: Option<&OJson>) -> Option<&str> {
    match v {
        Some(OJson::String(s)) => Some(s),
        _ => None,
    }
}

// ── the root verbs' status files (host/root-verb.ts) ──────────────────────

const STATES: &[&str] = &["idle", "running", "done", "failed"];

/// `APPLY_STATUS` (host/apply.ts).
pub(super) const APPLY: &[(&str, F)] = &[
    ("id", F::Ons),
    ("state", F::OL(STATES, "idle")),
    ("phase", F::OS("")),
    // apply_run.rs `Outcome` and its sentence; "" while running, and for a
    // run nobody saw end.
    ("outcome", F::OS("")),
    ("note", F::OS("")),
    ("error", F::OS("")),
    ("startedAt", F::Ons),
    ("finishedAt", F::Ons),
    ("commit", F::Ons),
];

/// `REGISTER_STATUS` (host/register.ts).
pub(super) const REGISTER: &[(&str, F)] = &[
    ("id", F::Ons),
    ("state", F::OL(STATES, "idle")),
    ("phase", F::OS("")),
    ("error", F::OS("")),
    ("commit", F::Ons),
];

/// `IMAGE_STATUS` (host/image-update.ts).
pub(super) const IMAGE_UPDATE: Shape = &[
    ("id", F::Ons),
    ("targets", F::Oas),
    ("state", F::OL(STATES, "idle")),
    ("phase", F::OS("")),
    ("error", F::OS("")),
    (
        "moves",
        F::Oao(&[
            ("container", F::S),
            ("repo", F::S),
            ("fromTag", F::S),
            ("fromDigest", F::S),
            ("toTag", F::S),
            ("toDigest", F::S),
            ("changed", F::B),
        ]),
    ),
    ("startedAt", F::Ons),
    ("finishedAt", F::Ons),
    ("commit", F::Ons),
];

/// `readFileStatus`: `<verb>-status.json` decoded, idle when missing or
/// broken.
pub(super) fn verb_status(verb: &str, shape: Shape) -> OJson {
    let idle = || obj(&OJson::Object(Vec::new()), shape).unwrap_or(OJson::Null);
    let Some(dir) = path("DAEDALUS_DEPLOY_VERBS") else {
        return idle();
    };
    json(&dir.join(format!("{verb}-status.json")))
        .and_then(|v| obj(&v, shape))
        .unwrap_or_else(idle)
}

// ── deploy state (host/deploy.ts, lib/apps/deployments.ts) ────────────────

fn deploy_dir() -> Option<PathBuf> {
    path("DAEDALUS_DEPLOY_STATE")
}

/// `lastDeploy`: `<app>.json`, enveloped, version 1; null otherwise.
pub(super) fn last_deploy(app: &str) -> OJson {
    const RECORD: &[(&str, F)] = &[
        ("app", F::S),
        ("digest", F::S),
        ("result", F::S),
        ("httpCode", F::NS),
        ("startedAt", F::NS),
        ("finishedAt", F::NS),
        ("durationMs", F::NN),
        ("previousDigest", F::NS),
    ];
    snapshot(deploy_dir().map(|d| d.join(format!("{app}.json"))), &[1.0])
        .and_then(|v| obj(&v, RECORD))
        .unwrap_or(OJson::Null)
}

/// `pullFailing`: the `<app>.pull` marker can be read.
pub(super) fn pull_failing(app: &str) -> bool {
    deploy_dir().is_some_and(|d| std::fs::File::open(d.join(format!("{app}.pull"))).is_ok())
}

/// The journal, `<app>.log`.
pub(super) fn journal(app: &str) -> Option<String> {
    text(&deploy_dir()?.join(format!("{app}.log")))
}

/// `latestDeploy`: the newest line Node's journal decoder takes, as `{at,
/// result, digest}`; null when none. Unlike the ledger's ingest, no
/// `Date.parse` of `startedAt` here: Node's reader has none.
pub(super) fn latest_deploy(app: &str) -> OJson {
    let Some(raw) = journal(app) else {
        return OJson::Null;
    };
    raw.split('\n')
        .filter(|l| !daedalus_deploy::js::trim(l).is_empty())
        .rev()
        .find_map(latest_line)
        .unwrap_or(OJson::Null)
}

fn latest_line(line: &str) -> Option<OJson> {
    let v: serde_json::Value = serde_json::from_str(line).ok()?;
    let o = v.as_object()?;
    let s = |k: &str| o.get(k).and_then(serde_json::Value::as_str);
    let optional = |k: &str| match o.get(k) {
        None => Some(""),
        Some(serde_json::Value::String(x)) => Some(x.as_str()),
        Some(_) => None,
    };
    let result = s("result").filter(|r| *r == "ok" || *r == "failed")?;
    if let Some(d) = o.get("durationMs") {
        d.as_f64().filter(|f| f.is_finite())?;
    }
    let (started, finished, digest) = (s("startedAt")?, s("finishedAt")?, s("digest")?);
    s("app")?;
    optional("previousDigest")?;
    optional("http")?;
    let full = daedalus_deploy::deployments::sha256_digest(digest);
    let short: String = full.trim_start_matches("sha256:").chars().take(7).collect();
    Some(OJson::obj(vec![
        (
            "at",
            OJson::str(if finished.is_empty() {
                started
            } else {
                finished
            }),
        ),
        ("result", OJson::str(result)),
        ("digest", OJson::str(short)),
    ]))
}

// ── the rest of an app's frame ─────────────────────────────────────────────

/// `readWorkspaces().data`: the root and the clones, `{root: '', []}` when
/// the snapshot cannot be read.
pub(super) fn workspaces() -> (String, Vec<OJson>) {
    snapshot(path("DAEDALUS_DEPLOY_WORKSPACES"), &[1.0])
        .as_ref()
        .and_then(decode_workspaces)
        .unwrap_or_default()
}

pub(super) fn decode_workspaces(data: &OJson) -> Option<(String, Vec<OJson>)> {
    const ONE: &[(&str, F)] = &[
        ("name", F::S),
        ("remote", F::NS),
        ("branch", F::NS),
        ("head", F::NS),
        ("headAt", F::NS),
        ("dirty", F::B),
        ("ahead", F::NN),
        ("behind", F::NN),
    ];
    const SYNC: &[(&str, F)] = &[("result", F::S), ("detail", F::S), ("at", F::S)];
    let root = str_of(data.get("root"))?.to_owned();
    let OJson::Array(list) = data.get("workspaces")? else {
        return None;
    };
    let mut out = Vec::with_capacity(list.len());
    for w in list {
        let OJson::Object(mut fields) = obj(w, ONE)? else {
            return None;
        };
        let sync = match w.get("sync") {
            None | Some(OJson::Null) => OJson::Null,
            Some(s) => obj(s, SYNC)?,
        };
        fields.push(("sync".into(), sync));
        out.push(OJson::Object(fields));
    }
    Some((root, out))
}

/// `publishingFacts()`: the hostnames taken and the reserved labels.
pub(super) fn publishing() -> (Vec<String>, OJson) {
    let data = snapshot(export("publishing.json"), &[1.0]);
    let taken = match data.as_ref().and_then(|d| d.get("takenHostnames")) {
        Some(OJson::Array(a)) => a
            .iter()
            .filter_map(|h| str_of(Some(h)).map(str::to_owned))
            .collect(),
        _ => Vec::new(),
    };
    let reserved = match data.as_ref().and_then(|d| d.get("reservedLabels")) {
        Some(r @ OJson::Object(_)) => r.clone(),
        _ => OJson::Object(Vec::new()),
    };
    (taken, reserved)
}

/// `deployShot`: the pointer shotter writes after a deploy; null when it
/// cannot be read.
pub(super) fn deploy_shot(name: &str) -> OJson {
    const SHAPE: &[(&str, F)] = &[
        ("runId", F::Ons),
        ("digest", F::Ons),
        ("ok", F::OB(false)),
        ("at", F::Ons),
    ];
    let Some(dir) = path("DAEDALUS_DEPLOY_SHOTTER") else {
        return OJson::Null;
    };
    let Some(d) =
        json(&dir.join("deploys").join(format!("{name}.json"))).and_then(|v| obj(&v, SHAPE))
    else {
        return OJson::Null;
    };
    let at = str_of(d.get("at"))
        .and_then(daedalus_deploy::deployments::parse_time)
        .map(OJson::int)
        .unwrap_or(OJson::Null);
    let v = match &at {
        OJson::Number(n) => n.to_string(),
        _ => "0".into(),
    };
    OJson::obj(vec![
        ("runId", d.get("runId").cloned().unwrap_or(OJson::Null)),
        ("digest", d.get("digest").cloned().unwrap_or(OJson::Null)),
        ("ok", d.get("ok").cloned().unwrap_or(OJson::Bool(false))),
        ("at", at),
        ("v", OJson::str(v)),
    ])
}

/// `readCommittedRegistry`: the site's apps.json, its `apps` object.
pub(super) fn committed_registry() -> Option<(String, OJson)> {
    let text = text(&path("DAEDALUS_CONTROLLER_SITE")?.join("apps.json"))?;
    let doc: OJson = serde_json::from_str(&text).ok()?;
    let apps = doc
        .get("apps")
        .filter(|a| matches!(a, OJson::Object(_)))?
        .clone();
    Some((text, apps))
}

/// `isAwaitingEntry`.
pub(super) fn awaiting_entry(entry: Option<&OJson>) -> bool {
    matches!(
        entry.and_then(|e| e.get("awaitingImage")),
        Some(OJson::Bool(true))
    )
}

/// `/proc/uptime`'s first field, seconds.
pub(super) fn uptime() -> Option<f64> {
    text(Path::new("/proc/uptime"))?
        .split(' ')
        .next()?
        .parse::<f64>()
        .ok()
        .filter(|f| f.is_finite())
}

/// `readSnapshot`'s whole answer, for the readers that say how fresh the
/// file was: the payload when it decoded, `generatedAt` (the envelope's,
/// else the file's mtime), and whether it is older than `max_age_ms`.
/// `broken` is Node's `error !== null`: the file was there and did not
/// parse, named a version not understood, or failed to decode.
pub(super) struct Snap {
    pub(super) data: Option<OJson>,
    pub(super) generated_at: Option<String>,
    pub(super) stale: bool,
    pub(super) broken: bool,
}

pub(super) fn read_snapshot(
    path: Option<PathBuf>,
    accept: &[f64],
    max_age_ms: Option<i64>,
    decode: impl FnOnce(&OJson) -> Option<OJson>,
) -> Snap {
    let missing = Snap {
        data: None,
        generated_at: None,
        stale: false,
        broken: false,
    };
    let Some(path) = path else {
        return missing;
    };
    let Ok(meta) = std::fs::metadata(&path) else {
        return missing;
    };
    let Some(raw) = text(&path) else {
        return missing;
    };
    let broken = Snap {
        broken: true,
        ..missing
    };
    let Ok(doc) = serde_json::from_str::<OJson>(&raw) else {
        return broken;
    };
    let mut generated = None;
    let payload = match doc.get("daedalusExport") {
        None => doc.clone(),
        Some(marker) => {
            let head = (|| {
                number(marker)?;
                let version = number(doc.get("schemaVersion")?)?;
                let at = match doc.get("generatedAt") {
                    None => String::new(),
                    Some(OJson::String(s)) => s.clone(),
                    Some(_) => return None,
                };
                Some((version, at))
            })();
            let Some((version, at)) = head else {
                return broken;
            };
            let at = Some(at).filter(|a| !a.is_empty());
            if !accept.is_empty() && !accept.contains(&version) {
                return Snap {
                    generated_at: at,
                    ..broken
                };
            }
            generated = at;
            doc.get("data").cloned().unwrap_or(OJson::Null)
        }
    };
    let Some(data) = decode(&payload) else {
        return Snap {
            generated_at: generated,
            ..broken
        };
    };
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64);
    let born = match &generated {
        Some(g) => daedalus_deploy::deployments::parse_time(g),
        None => mtime,
    };
    let now = chrono::Utc::now().timestamp_millis();
    let age = born.map(|b| (now - b).max(0));
    Snap {
        data: Some(data),
        generated_at: generated.or_else(|| mtime.map(daedalus_deploy::builds::iso)),
        stale: matches!((max_age_ms, age), (Some(max), Some(age)) if age > max),
        broken: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(s: &str) -> OJson {
        serde_json::from_str(s).unwrap()
    }

    #[test]
    fn an_object_decodes_in_the_shapes_order_with_its_defaults() {
        let v = parse(r#"{"commit":"abc","state":"done","extra":1,"id":null}"#);
        assert_eq!(
            obj(&v, APPLY).unwrap().compact(),
            r#"{"id":null,"state":"done","phase":"","outcome":"","note":"","error":"","startedAt":null,"finishedAt":null,"commit":"abc"}"#
        );
        // A present field of the wrong kind refuses the whole object.
        assert!(obj(&parse(r#"{"state":"later"}"#), APPLY).is_none());
        assert!(obj(&parse(r#"{"phase":3}"#), APPLY).is_none());
        assert!(obj(&parse("[]"), APPLY).is_none());
    }

    #[test]
    fn the_latest_deploy_is_the_newest_line_node_decodes() {
        let ok =
            r#"{"startedAt":"s","finishedAt":"","app":"a","digest":"abcdef0123","result":"ok"}"#;
        assert_eq!(
            latest_line(ok).unwrap().compact(),
            r#"{"at":"s","result":"ok","digest":"abcdef0"}"#
        );
        // No `Date.parse` here, unlike the ledger's ingest.
        assert!(latest_line(&ok.replace("\"s\"", "\"not a time\"")).is_some());
        assert!(latest_line(&ok.replace("ok", "maybe")).is_none());
        assert!(latest_line(&ok.replace("}", r#","durationMs":null}"#)).is_none());
        assert!(latest_line(&ok.replace("}", r#","http":4}"#)).is_none());
    }

    #[test]
    fn a_snapshot_is_its_envelope_s_data_at_a_known_version() {
        let dir = std::env::temp_dir().join(format!("deploy-files-{}", std::process::id()));
        let _ = std::fs::create_dir(&dir);
        let file = dir.join("s.json");
        std::fs::write(
            &file,
            r#"{"daedalusExport":1,"schemaVersion":1,"generatedAt":"t","data":{"b":1,"a":2}}"#,
        )
        .unwrap();
        assert_eq!(
            snapshot(Some(file.clone()), &[1.0]).unwrap().compact(),
            r#"{"b":1,"a":2}"#
        );
        assert!(snapshot(Some(file.clone()), &[2.0]).is_none());
        std::fs::write(&file, r#"{"bare":true}"#).unwrap();
        assert_eq!(
            snapshot(Some(file), &[1.0]).unwrap().compact(),
            r#"{"bare":true}"#
        );
        assert!(snapshot(Some(dir.join("absent.json")), &[1.0]).is_none());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
