//! A build's detection as its page shows it: lib/build-detect.ts
//! `readDetection` / `detectionFromStatus` over the row's `detected`
//! (Railpack's `info` and `plan`, as the host agent wrote them).
//!
//! Node reads `detected` back from a Postgres jsonb column, which keeps an
//! object's keys shortest first, then bytewise: so where Node's answer
//! follows an object's own key order (the resolved packages after node and
//! pnpm, the secrets of a map), this follows [`jsonb_keys`].

use std::collections::BTreeSet;

use serde_json::{Map, Value};

use crate::ojson::OJson;

const INFO_KEYS: [&str; 6] = [
    "success",
    "railpackVersion",
    "resolvedPackages",
    "metadata",
    "detectedProviders",
    "logs",
];
const RUNTIME_APT_STEP: &str = "packages:apt:runtime";
const APT_NAME_PREFIX: &str = "install apt packages: ";
const APT_CMD: &str = "apt-get install -y ";

/// An object's keys in the order Postgres jsonb keeps them.
pub fn jsonb_keys(m: &Map<String, Value>) -> Vec<&String> {
    let mut keys: Vec<&String> = m.keys().collect();
    keys.sort_by(|a, b| a.len().cmp(&b.len()).then_with(|| a.cmp(b)));
    keys
}

/// `text`: a non-empty string.
fn text(v: Option<&Value>) -> Option<&str> {
    v.and_then(Value::as_str).filter(|s| !s.is_empty())
}

fn strings(v: Option<&Value>) -> Vec<&str> {
    v.and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

fn strs(v: Vec<&str>) -> OJson {
    OJson::Array(v.into_iter().map(OJson::str).collect())
}

/// `pin`: `{version, requested, source}`, or `None` with no version.
fn pin(resolved: Option<&Value>, name: &str) -> Option<Vec<(&'static str, OJson)>> {
    let pkg = resolved?.as_object()?.get(name)?.as_object()?;
    let requested = text(pkg.get("requestedVersion"));
    let version = text(pkg.get("resolvedVersion")).or(requested)?;
    Some(vec![
        ("version", OJson::str(version)),
        ("requested", OJson::opt_str(requested)),
        (
            "source",
            OJson::str(text(pkg.get("source")).unwrap_or("unknown")),
        ),
    ])
}

fn pin_json(p: Option<Vec<(&'static str, OJson)>>) -> OJson {
    p.map_or(OJson::Null, OJson::obj)
}

fn packages(resolved: Option<&Value>) -> OJson {
    let Some(m) = resolved.and_then(Value::as_object) else {
        return OJson::Array(Vec::new());
    };
    let mut names: Vec<&str> = vec!["node", "pnpm"];
    for k in jsonb_keys(m) {
        if !names.contains(&k.as_str()) {
            names.push(k);
        }
    }
    OJson::Array(
        names
            .into_iter()
            .filter_map(|name| {
                pin(resolved, name).map(|p| {
                    let mut o = vec![("name", OJson::str(name))];
                    o.extend(p);
                    OJson::obj(o)
                })
            })
            .collect(),
    )
}

fn secrets(plan: Option<&Value>) -> OJson {
    let s = plan.and_then(|p| p.get("secrets"));
    match s {
        Some(Value::Array(_)) => strs(strings(s)),
        Some(Value::Object(m)) => OJson::Array(jsonb_keys(m).into_iter().map(OJson::str).collect()),
        _ => OJson::Array(Vec::new()),
    }
}

/// `/apt-get install -y ([^'"&|;]+)/.exec(cmd)?.[1]`.
fn apt_from_cmd(cmd: &str) -> Option<&str> {
    cmd.match_indices(APT_CMD).find_map(|(i, _)| {
        let rest = &cmd[i + APT_CMD.len()..];
        let end = rest.find(['\'', '"', '&', '|', ';']).unwrap_or(rest.len());
        (end > 0).then(|| &rest[..end])
    })
}

fn apt_packages(plan: Option<&Value>) -> OJson {
    let Some(steps) = plan.and_then(|p| p.get("steps")).and_then(Value::as_array) else {
        return OJson::Array(Vec::new());
    };
    let mut found: Vec<&str> = Vec::new();
    let mut seen = BTreeSet::new();
    for step in steps {
        if step.get("name").and_then(Value::as_str) != Some(RUNTIME_APT_STEP) {
            continue;
        }
        let Some(commands) = step.get("commands").and_then(Value::as_array) else {
            continue;
        };
        for command in commands.iter().filter(|c| c.is_object()) {
            let custom = text(command.get("customName"));
            let list = match custom.and_then(|c| c.strip_prefix(APT_NAME_PREFIX)) {
                Some(l) => l,
                None => apt_from_cmd(text(command.get("cmd")).unwrap_or_default()).unwrap_or(""),
            };
            for p in list.split(crate::js::is_space).filter(|p| !p.is_empty()) {
                if seen.insert(p) {
                    found.push(p);
                }
            }
        }
    }
    strs(found)
}

fn logs(v: Option<&Value>) -> OJson {
    let Some(entries) = v.and_then(Value::as_array) else {
        return OJson::Array(Vec::new());
    };
    OJson::Array(
        entries
            .iter()
            .filter(|e| e.is_object())
            .filter_map(|e| {
                let message = text(e.get("Msg"))
                    .or_else(|| text(e.get("msg")))
                    .or_else(|| text(e.get("message")))?;
                Some(OJson::obj(vec![
                    (
                        "level",
                        OJson::str(
                            text(e.get("Level"))
                                .or_else(|| text(e.get("level")))
                                .unwrap_or("info"),
                        ),
                    ),
                    ("message", OJson::str(daedalus_redact::redact(message))),
                    (
                        "docsPath",
                        OJson::opt_str(text(e.get("DocsPath")).or_else(|| text(e.get("docsPath")))),
                    ),
                ]))
            })
            .collect(),
    )
}

/// `readDetection`: `Null` when `info` is no Railpack info at all.
pub fn read_detection(info: &Value, plan: Option<&Value>) -> OJson {
    let Some(i) = info.as_object() else {
        return OJson::Null;
    };
    if !INFO_KEYS.iter().any(|k| i.contains_key(*k)) {
        return OJson::Null;
    }
    let metadata = i.get("metadata").filter(|m| m.is_object());
    let meta = |k: &str| metadata.and_then(|m| m.get(k));
    let providers = i.get("detectedProviders").filter(|p| p.is_array());
    let plan = plan.filter(|p| p.is_object());
    let start = plan
        .and_then(|p| p.get("deploy"))
        .filter(|d| d.is_object())
        .and_then(|d| text(d.get("startCommand")));
    let resolved = i.get("resolvedPackages");
    let spa = matches!(meta("nodeIsSPA"), Some(Value::Bool(true)))
        || meta("nodeIsSPA").and_then(Value::as_str) == Some("true");
    OJson::obj(vec![
        (
            "provider",
            OJson::opt_str(text(providers.and_then(|p| p.get(0)))),
        ),
        ("providers", strs(strings(providers))),
        ("framework", OJson::opt_str(text(meta("nodeRuntime")))),
        ("node", pin_json(pin(resolved, "node"))),
        ("pnpm", pin_json(pin(resolved, "pnpm"))),
        ("packages", packages(resolved)),
        ("startCommand", OJson::opt_str(start)),
        ("aptPackages", apt_packages(plan)),
        ("secrets", secrets(plan)),
        ("spa", OJson::Bool(spa)),
        (
            "railpackVersion",
            OJson::opt_str(text(i.get("railpackVersion"))),
        ),
        (
            "success",
            OJson::Bool(i.get("success") == Some(&Value::Bool(true))),
        ),
        ("logs", logs(i.get("logs"))),
    ])
}

/// `detectionFromStatus`: the row's `detected`, `{info, plan}`.
pub fn detection_from_status(detected: &Value) -> OJson {
    match detected.as_object() {
        Some(d) => read_detection(d.get("info").unwrap_or(&Value::Null), d.get("plan")),
        None => OJson::Null,
    }
}
