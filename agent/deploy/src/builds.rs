//! The root helper's `build` verb as data: the request this side writes, the
//! status the host writes back, and the vocabularies both speak. Ported from
//! ui/src/lib/builds.ts; the host's copy of each rule is
//! nix/stacks/daedalus/host/build.sh, which refuses on its own whatever this
//! refuses.
use crate::decode::{self, err, field, js_len, kind, DecodeError};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub const BUILD_STATUS_FILE: &str = "build-status.json";
/// A running build's status is rewritten at least this often; past it the
/// run is presumed dead.
pub const BUILD_STATUS_MAX_AGE_MS: i64 = 90_000;
pub const BUILD_ENV_VALUE_MAX: usize = 512;
pub const BUILD_ENV_ENTRIES_MAX: usize = 40;

macro_rules! words {
    ($(#[$m:meta])* $name:ident { $($variant:ident = $word:literal),+ $(,)? }) => {
        $(#[$m])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        pub enum $name { $(#[serde(rename = $word)] $variant),+ }
        impl $name {
            pub const ALL: &'static [$name] = &[$($name::$variant),+];
            pub const WORDS: &'static [&'static str] = &[$($word),+];
            pub fn word(self) -> &'static str { match self { $($name::$variant => $word),+ } }
            pub fn parse(s: &str) -> Option<Self> { match s { $($word => Some($name::$variant),)+ _ => None } }
        }
    };
}

words!(
    /// What a build asks for; the host resolves `auto`.
    Strategy { Auto = "auto", Railpack = "railpack", Dockerfile = "dockerfile" }
);
words!(Publish { Live = "live", Candidate = "candidate" });
words!(Lane { Main = "main", Pr = "pr" });
words!(Requester { Webhook = "webhook", Sweep = "sweep", Operator = "operator" });
words!(BuildState {
    Queued = "queued",
    Cloning = "cloning",
    Detecting = "detecting",
    Checking = "checking",
    Building = "building",
    Publishing = "publishing",
    Succeeded = "succeeded",
    Failed = "failed",
    Cancelled = "cancelled",
    Superseded = "superseded",
});

impl BuildState {
    /// Handed to the host and not finished. `queued` is not: nothing started.
    pub fn is_active(self) -> bool {
        matches!(
            self,
            Self::Cloning | Self::Detecting | Self::Checking | Self::Building | Self::Publishing
        )
    }
    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            Self::Succeeded | Self::Failed | Self::Cancelled | Self::Superseded
        )
    }
}

/// `^[0-9a-fA-F-]{1,64}$`: also the log file's stem, so a request can name no path.
pub fn is_build_id(s: &str) -> bool {
    (1..=64).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
}

/// `^[0-9a-f]{40}$`.
pub fn is_sha(s: &str) -> bool {
    s.len() == 40 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// lib/hostname.ts `isAppName`: one DNS label of at most 59 characters.
pub fn is_app_name(s: &str) -> bool {
    let b = s.as_bytes();
    let inner = |c: &u8| c.is_ascii_lowercase() || c.is_ascii_digit();
    !b.is_empty()
        && b.len() <= 59
        && inner(&b[0])
        && inner(&b[b.len() - 1])
        && b.iter().all(|c| inner(c) || *c == b'-')
}

/// `^RAILPACK_[A-Z0-9_]{1,55}$`.
pub fn is_railpack_name(s: &str) -> bool {
    s.strip_prefix("RAILPACK_").is_some_and(|rest| {
        (1..=55).contains(&rest.len())
            && rest
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
    })
}

/// One Railpack switch this box passes on, and what its value may be. The
/// patterns are build.sh's RAILPACK_KNOBS; written as plain code because one
/// of them needs a lookahead.
struct Knob {
    name: &'static str,
    says: &'static str,
    fits: fn(&str) -> bool,
}

fn flag(v: &str) -> bool {
    matches!(v, "true" | "false" | "1" | "0")
}
fn cache_names(v: &str) -> bool {
    v == "*"
        || v.split(' ').all(|t| {
            !t.is_empty()
                && t.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b':' | b'-'))
        })
}
fn spa_dir(v: &str) -> bool {
    (1..=200).contains(&v.len())
        && v.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'/' | b'-'))
        && !v.starts_with('/')
        && !v.split('/').any(|s| s == "..")
}
fn node_version(v: &str) -> bool {
    let parts: Vec<&str> = v.split('.').collect();
    parts.len() <= 3
        && parts.iter().enumerate().all(|(i, p)| {
            let max = if i == 0 { 3 } else { 4 };
            (1..=max).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit())
        })
}
fn apt_packages(v: &str) -> bool {
    v.split(' ').all(|t| {
        let (name, version) = match t.split_once('=') {
            Some((n, v)) => (n, Some(v)),
            None => (t, None),
        };
        let first = name.bytes().next();
        first.is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
            && name.bytes().all(|b| {
                b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'+' | b'.' | b'-')
            })
            && version.is_none_or(|v| {
                !v.is_empty()
                    && v.bytes().all(|b| {
                        b.is_ascii_alphanumeric() || matches!(b, b'.' | b'+' | b'~' | b':' | b'-')
                    })
            })
    })
}

const FLAG: &str = "true, false, 1 or 0";
const APT: &str = "Debian package names, one space apart";
const KNOBS: &[Knob] = &[
    Knob {
        name: "RAILPACK_PRUNE_DEPS",
        says: FLAG,
        fits: flag,
    },
    Knob {
        name: "RAILPACK_NODE_PLAYWRIGHT_INSTALL",
        says: FLAG,
        fits: flag,
    },
    Knob {
        name: "RAILPACK_NO_SPA",
        says: FLAG,
        fits: flag,
    },
    Knob {
        name: "RAILPACK_DISABLE_CACHES",
        says: "cache names one space apart, or *",
        fits: cache_names,
    },
    Knob {
        name: "RAILPACK_SPA_OUTPUT_DIR",
        says: "a directory inside the repo, such as dist",
        fits: spa_dir,
    },
    Knob {
        name: "RAILPACK_NODE_VERSION",
        says: "a Node version number, such as 24 or 24.18.1",
        fits: node_version,
    },
    Knob {
        name: "RAILPACK_BUILD_APT_PACKAGES",
        says: APT,
        fits: apt_packages,
    },
    Knob {
        name: "RAILPACK_DEPLOY_APT_PACKAGES",
        says: APT,
        fits: apt_packages,
    },
];

pub fn railpack_knob_names() -> Vec<&'static str> {
    KNOBS.iter().map(|k| k.name).collect()
}

/// Why a well-formed name is still refused, as the rest of "<NAME> is …".
pub fn build_env_name_refusal(name: &str) -> Option<String> {
    if name.ends_with("_CMD") {
        return Some(
            "a command, and start, build and install commands belong in the repo's railpack.json"
                .into(),
        );
    }
    if !KNOBS.iter().any(|k| k.name == name) {
        return Some(format!(
            "not a Railpack switch this home passes on ({})",
            railpack_knob_names().join(", ")
        ));
    }
    None
}

/// What a switch's value must be when this one is not; None when it fits.
pub fn railpack_value_refusal(name: &str, value: &str) -> Option<&'static str> {
    let knob = KNOBS.iter().find(|k| k.name == name)?;
    (!(knob.fits)(value)).then_some(knob.says)
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BuildEnv {
    pub railpack: Map<String, Value>,
}

/// The request's exact shape, in its key order (the bytes the host reads).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BuildRequest {
    pub version: u8,
    pub id: String,
    pub app: String,
    pub sha: String,
    pub repo_id: i64,
    pub strategy: Strategy,
    pub publish: Publish,
    pub requested_by: Requester,
    pub at: String,
    pub build_env: BuildEnv,
}

/// `serializeBuildRequest`: JSON.stringify(req, null, 2) and a newline.
pub fn serialize_build_request(req: &BuildRequest) -> String {
    let mut s = serde_json::to_string_pretty(req).expect("a request serializes");
    s.push('\n');
    s
}

fn railpack_record(v: Option<&Value>, path: &str) -> Result<Map<String, Value>, DecodeError> {
    let m = decode::object(v, path)?;
    if m.len() > BUILD_ENV_ENTRIES_MAX {
        return err(path, format!("more than {BUILD_ENV_ENTRIES_MAX} names"));
    }
    let mut out = Map::new();
    for (k, value) in m {
        if !is_railpack_name(k) {
            return err(path, "expected RAILPACK_* names");
        }
        if let Some(refused) = build_env_name_refusal(k) {
            return err(path, format!("{k} is {refused}"));
        }
        let at = format!("{path}.{k}");
        let Value::String(s) = value else {
            return err(&at, "expected a string");
        };
        if js_len(s) > BUILD_ENV_VALUE_MAX {
            return err(&at, format!("longer than {BUILD_ENV_VALUE_MAX} characters"));
        }
        if s.contains(['\0', '\r', '\n']) {
            return err(&at, "contains a line break or a NUL character");
        }
        if let Some(shape) = railpack_value_refusal(k, s) {
            return err(&at, format!("expected {shape}"));
        }
        out.insert(k.clone(), value.clone());
    }
    Ok(out)
}

fn version_one(v: Option<&Value>, path: &str) -> Result<u8, DecodeError> {
    if v.and_then(Value::as_f64) == Some(1.0) {
        return Ok(1);
    }
    // JavaScript's `typeof`, which calls null and an array "object".
    let what = match v {
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Null | Value::Array(_)) => "object".to_owned(),
        other => kind(other).to_owned(),
    };
    err(path, format!("unsupported version {what}"))
}

fn matching<'a>(
    v: Option<&'a Value>,
    path: &str,
    ok: fn(&str) -> bool,
    what: &str,
) -> Result<&'a str, DecodeError> {
    let s = decode::string(v, path)?;
    if !ok(s) {
        return err(path, format!("expected {what}"));
    }
    Ok(s)
}

/// `buildRequestDecoder`: the request validated field by field, in the
/// decoder's order, so the first refusal is Node's first refusal.
pub fn decode_build_request(v: &Value) -> Result<BuildRequest, DecodeError> {
    let o = decode::object(Some(v), "")?;
    let g = |k: &str| o.get(k);
    let version = version_one(g("version"), "version")?;
    let id = matching(g("id"), "id", is_build_id, "a build id")?;
    let app = decode::string(g("app"), "app")?;
    if !is_app_name(app) {
        return err("app", "expected an app name");
    }
    let sha = matching(g("sha"), "sha", is_sha, "a 40-hex commit sha")?;
    let repo_id = decode::number(g("repoId"), "repoId")?;
    if repo_id.fract() != 0.0 || repo_id <= 0.0 || repo_id > 9_007_199_254_740_991.0 {
        return err("repoId", "expected a positive integer");
    }
    let strategy = decode::literal(g("strategy"), "strategy", Strategy::WORDS)?;
    let publish = decode::literal(g("publish"), "publish", Publish::WORDS)?;
    let requested_by = decode::literal(g("requestedBy"), "requestedBy", Requester::WORDS)?;
    let at = decode::string(g("at"), "at")?;
    let env = decode::object(g("buildEnv"), "buildEnv")?;
    let railpack = railpack_record(env.get("railpack"), &field("buildEnv", "railpack"))?;
    Ok(BuildRequest {
        version,
        id: id.into(),
        app: app.into(),
        sha: sha.into(),
        repo_id: repo_id as i64,
        strategy: Strategy::parse(strategy).expect("checked"),
        publish: Publish::parse(publish).expect("checked"),
        requested_by: Requester::parse(requested_by).expect("checked"),
        at: at.into(),
        build_env: BuildEnv { railpack },
    })
}

/// JavaScript's `Date.prototype.toISOString` of a millisecond time.
pub fn iso(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .expect("a time in range")
        .format("%Y-%m-%dT%H:%M:%S%.3fZ")
        .to_string()
}

/// `Date.parse` for the forms the host and this code write (RFC 3339).
pub fn parse_time(s: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(s)
        .ok()
        .map(|t| t.timestamp_millis())
}

/// The input of `buildRequest`: what dispatch knows of a queued row and its app.
pub struct RequestInput<'a> {
    pub id: &'a str,
    pub app: &'a str,
    pub sha: &'a str,
    pub repo_id: i64,
    pub strategy: Strategy,
    pub publish: Publish,
    pub requested_by: Requester,
    pub at: i64,
    pub railpack: &'a Map<String, Value>,
}

/// `buildRequest`: built, then validated as the host would.
pub fn build_request(input: &RequestInput) -> Result<BuildRequest, DecodeError> {
    decode_build_request(&serde_json::json!({
        "version": 1,
        "id": input.id,
        "app": input.app,
        "sha": input.sha,
        "repoId": input.repo_id,
        "strategy": input.strategy,
        "publish": input.publish,
        "requestedBy": input.requested_by,
        "at": iso(input.at),
        "buildEnv": { "railpack": input.railpack },
    }))
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildChecks {
    pub ran: Vec<String>,
    pub failed: Option<String>,
}

/// What the host says of the build it runs (build-status.json).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildStatus {
    pub version: u8,
    pub id: String,
    pub app: String,
    pub sha: String,
    pub state: BuildState,
    pub phase: String,
    pub strategy: Strategy,
    pub tip: Option<String>,
    pub digest: Option<String>,
    pub image_ref: Option<String>,
    pub size_bytes: Option<f64>,
    pub pinned: bool,
    pub candidate: bool,
    pub detected: Value,
    pub repo: Value,
    pub image: Value,
    pub build: Value,
    pub checks: Option<BuildChecks>,
    pub error: Option<String>,
    pub timings: Map<String, Value>,
    pub updated_at: String,
}

fn opt<'a>(o: &'a Map<String, Value>, k: &str) -> Option<&'a Value> {
    o.get(k)
}

/// `buildStatusDecoder`: tolerant where Node is (the undecoded keys, every
/// optional default), strict where it is (version, id, state).
pub fn decode_build_status(v: &Value) -> Result<BuildStatus, DecodeError> {
    let o = decode::object(Some(v), "")?;
    let version = version_one(o.get("version"), "version")?;
    let id = matching(o.get("id"), "id", is_build_id, "a build id")?.to_owned();
    let app = decode::string(o.get("app"), "app")?.to_owned();
    let sha = decode::string(o.get("sha"), "sha")?.to_owned();
    let state = BuildState::parse(decode::literal(o.get("state"), "state", BuildState::WORDS)?)
        .expect("checked");
    let phase = match opt(o, "phase") {
        None => String::new(),
        v => decode::string(v, "phase")?.to_owned(),
    };
    let strategy = match opt(o, "strategy") {
        None => Strategy::Auto,
        v => Strategy::parse(decode::literal(v, "strategy", Strategy::WORDS)?).expect("checked"),
    };
    let tip = match opt(o, "tip") {
        None | Some(Value::Null) => None,
        v => Some(matching(v, "tip", is_sha, "a 40-hex commit sha")?.to_owned()),
    };
    let nullable_str = |k: &str| -> Result<Option<String>, DecodeError> {
        match opt(o, k) {
            None | Some(Value::Null) => Ok(None),
            v => Ok(Some(decode::string(v, k)?.to_owned())),
        }
    };
    let digest = nullable_str("digest")?;
    let image_ref = nullable_str("imageRef")?;
    let size_bytes = match opt(o, "sizeBytes") {
        None | Some(Value::Null) => None,
        v => Some(decode::number(v, "sizeBytes")?),
    };
    let flag = |k: &str| -> Result<bool, DecodeError> {
        match opt(o, k) {
            None => Ok(false),
            v => decode::boolean(v, k),
        }
    };
    let pinned = flag("pinned")?;
    let candidate = flag("candidate")?;
    let raw = |k: &str| opt(o, k).cloned().unwrap_or(Value::Null);
    let checks = match opt(o, "checks") {
        None | Some(Value::Null) => None,
        v => {
            let c = decode::object(v, "checks")?;
            let ran = match c.get("ran") {
                None => Vec::new(),
                Some(Value::Array(a)) => a
                    .iter()
                    .enumerate()
                    .map(|(i, x)| {
                        decode::string(Some(x), &format!("checks.ran[{i}]")).map(str::to_owned)
                    })
                    .collect::<Result<_, _>>()?,
                other => {
                    return err(
                        "checks.ran",
                        format!("expected an array, got {}", kind(other)),
                    )
                }
            };
            let failed = match c.get("failed") {
                None | Some(Value::Null) => None,
                v => Some(decode::string(v, "checks.failed")?.to_owned()),
            };
            Some(BuildChecks { ran, failed })
        }
    };
    let error = nullable_str("error")?.map(|e| daedalus_redact::redact(&e));
    let timings = match opt(o, "timings") {
        None => Map::new(),
        v => {
            let m = decode::object(v, "timings")?;
            for (k, t) in m {
                decode::number(Some(t), &format!("timings.{k}"))?;
            }
            m.clone()
        }
    };
    let updated_at = decode::string(o.get("updatedAt"), "updatedAt")?.to_owned();
    Ok(BuildStatus {
        version,
        id,
        app,
        sha,
        state,
        phase,
        strategy,
        tip,
        digest,
        image_ref,
        size_bytes,
        pinned,
        candidate,
        detected: raw("detected"),
        repo: raw("repo"),
        image: raw("image"),
        build: raw("build"),
        checks,
        error,
        timings,
        updated_at,
    })
}

/// lib/build-facts.ts `readBuildFacts`: the status's `image` and `build`
/// keys as one value, or None when it said nothing in either.
pub fn read_build_facts(image: &Value, build: &Value) -> Option<Value> {
    use serde_json::json;
    let text = |v: Option<&Value>| match v {
        Some(Value::String(s)) if !s.is_empty() => json!(s),
        _ => Value::Null,
    };
    let count = |v: Option<&Value>| match v {
        Some(Value::Number(n)) => json!(n),
        _ => Value::Null,
    };
    let flag = |v: Option<&Value>| match v {
        Some(Value::Bool(b)) => json!(b),
        _ => Value::Null,
    };
    let list = |v: Option<&Value>, keep: fn(&Value) -> bool| match v {
        Some(Value::Array(a)) => Value::Array(a.iter().filter(|x| keep(x)).cloned().collect()),
        _ => json!([]),
    };
    let said = |v: Value| {
        let any = v.as_object().expect("an object").values().any(|x| match x {
            Value::Array(a) => !a.is_empty(),
            x => !x.is_null(),
        });
        any.then_some(v)
    };
    let image = image.as_object().and_then(|r| {
        said(json!({
            "tags": list(r.get("tags"), |x| x.as_str().is_some_and(|s| !s.is_empty())),
            "layers": count(r.get("layers")),
            "layerSizes": list(r.get("layerSizes"), Value::is_number),
            "configSize": count(r.get("configSize")),
            "mediaType": text(r.get("mediaType")),
        }))
    });
    let run = build.as_object().and_then(|r| {
        said(json!({
            "runner": text(r.get("runner")),
            "cacheImported": flag(r.get("cacheImported")),
            "cacheExported": flag(r.get("cacheExported")),
            "stepsCached": count(r.get("stepsCached")),
            "stepsTotal": count(r.get("stepsTotal")),
        }))
    });
    if image.is_none() && run.is_none() {
        return None;
    }
    Some(json!({ "image": image, "run": run }))
}

/// Where a build's log lives, or None for an id that could name anything else.
pub fn build_log_path(id: &str, dir: Option<&str>) -> Option<String> {
    if !is_build_id(id) {
        return None;
    }
    let dir = dir.unwrap_or("/builds").trim_end_matches('/');
    Some(format!("{dir}/{id}.log"))
}

/// The bytes read from a log's end, as text; a read that did not start at
/// the file's beginning drops its partial first line.
pub fn tail_from_bytes(bytes: &[u8], cut_at_start: bool) -> String {
    let text = String::from_utf8_lossy(bytes);
    if !cut_at_start {
        return text.into_owned();
    }
    match text.find('\n') {
        None => String::new(),
        Some(nl) => text[nl + 1..].to_owned(),
    }
}
