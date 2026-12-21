//! Node's own readings of the Apply's inputs, ported exactly (wave 6.10.1,
//! stream J2): the decoders of lib/contract/decode.ts as the manifest and
//! the apps export used them (`manifestApp`, `registryFileShape`, apps.ts
//! `shape`), `readSnapshot`'s missing-or-error split, `managedRegistry`
//! (lib/apps/desired.ts) with its messages, and the JSON round trip the
//! answer made from Node's `Response.json` to the controller's decoder.
use serde_json::{json, Map, Number, Value};

use daedalus_deploy::desired::PublicClientSettings;
use daedalus_deploy::js;
use daedalus_deploy::ojson::OJson;

/// One decoder: the value under its key (None: absent, `undefined`), or
/// None where Node's decoder throws.
type D<'a> = &'a dyn Fn(Option<&Value>) -> Option<Value>;

pub(super) fn str_(v: Option<&Value>) -> Option<Value> {
    v.filter(|v| v.is_string()).cloned()
}
/// `num`: any finite number (every number serde reads is finite).
fn num(v: Option<&Value>) -> Option<Value> {
    v.filter(|v| v.is_number()).cloned()
}
/// `int`: a safe integer, -0 as 0.
fn int(v: Option<&Value>) -> Option<Value> {
    let f = v?.as_f64()?;
    (f.fract() == 0.0 && f.abs() <= 9_007_199_254_740_991.0).then(|| json!(f as i64))
}
fn bool_(v: Option<&Value>) -> Option<Value> {
    v.filter(|v| v.is_boolean()).cloned()
}
fn literal(v: Option<&Value>, allowed: &[&str]) -> Option<Value> {
    let s = v?.as_str()?;
    allowed.contains(&s).then(|| json!(s))
}
fn nullable(v: Option<&Value>, d: D) -> Option<Value> {
    match v {
        Some(Value::Null) => Some(Value::Null),
        _ => d(v),
    }
}
fn optional(v: Option<&Value>, d: D, fallback: Value) -> Option<Value> {
    match v {
        None => Some(fallback),
        Some(_) => d(v),
    }
}
fn array_of(v: Option<&Value>, d: D) -> Option<Value> {
    v?.as_array()?
        .iter()
        .map(|item| d(Some(item)))
        .collect::<Option<Vec<_>>>()
        .map(Value::Array)
}
pub(super) fn record_of(v: Option<&Value>, d: D) -> Option<Value> {
    v?.as_object()?
        .iter()
        .map(|(k, item)| Some((k.clone(), d(Some(item))?)))
        .collect::<Option<Map<_, _>>>()
        .map(Value::Object)
}
fn obj(v: Option<&Value>, shape: &[(&str, D)]) -> Option<Value> {
    let source = v?.as_object()?;
    let mut out = Map::new();
    for (k, d) in shape {
        out.insert((*k).to_owned(), d(source.get(*k))?);
    }
    Some(Value::Object(out))
}

/// `optional(nullable(str), null)`.
fn ns(v: Option<&Value>) -> Option<Value> {
    optional(v, &|v| nullable(v, &str_), Value::Null)
}
/// `optional(nullable(num), null)`.
fn nn(v: Option<&Value>) -> Option<Value> {
    optional(v, &|v| nullable(v, &num), Value::Null)
}

/// lib/tasks.ts `DEFAULT_TASK_TIMEOUT_SEC`.
const DEFAULT_TASK_TIMEOUT_SEC: i64 = 900;
/// lib/app-modes.ts `SOURCE_MODES`.
const SOURCE_MODES: [&str; 2] = ["registry", "local"];

/// host/nix-manifest.ts `manifestApp`, every key with its fallback filled in.
pub(super) fn manifest_app(v: Option<&Value>) -> Option<Value> {
    use daedalus_deploy::registry::{APP_STAGES, AUTH_MODES};
    obj(
        v,
        &[
            ("stage", &|v| literal(v, &APP_STAGES)),
            ("awaitingImage", &|v| optional(v, &bool_, json!(false))),
            ("sourceMode", &|v| {
                optional(v, &|v| literal(v, &SOURCE_MODES), json!("registry"))
            }),
            ("postgres", &bool_),
            ("objectStorage", &|v| optional(v, &bool_, json!(false))),
            ("litellm", &bool_),
            ("prometheus", &bool_),
            ("mail", &|v| optional(v, &bool_, json!(false))),
            ("hostname", &ns),
            ("deploy", &|v| {
                optional(
                    v,
                    &|v| nullable(v, &|v| obj(v, &[("enable", &bool_)])),
                    Value::Null,
                )
            }),
            ("image", &ns),
            ("egress", &|v| {
                optional(
                    v,
                    &|v| {
                        nullable(v, &|v| {
                            obj(
                                v,
                                &[("container", &str_), ("hostPort", &|v| nullable(v, &num))],
                            )
                        })
                    },
                    Value::Null,
                )
            }),
            ("env", &|v| {
                optional(
                    v,
                    &|v| {
                        array_of(v, &|v| {
                            obj(v, &[("key", &str_), ("value", &str_), ("note", &ns)])
                        })
                    },
                    json!([]),
                )
            }),
            ("auth", &|v| {
                obj(
                    v,
                    &[
                        ("mode", &|v| literal(v, &AUTH_MODES)),
                        ("healthPath", &ns),
                        ("isolated", &|v| optional(v, &bool_, json!(false))),
                        ("allowedGroups", &|v| {
                            optional(v, &|v| nullable(v, &|v| array_of(v, &str_)), Value::Null)
                        }),
                        ("bypassRule", &ns),
                    ],
                )
            }),
            ("presentation", &|v| obj(v, &[("description", &str_)])),
            ("resources", &|v| {
                optional(
                    v,
                    &|v| obj(v, &[("cpus", &nn), ("memoryMb", &nn), ("pids", &nn)]),
                    json!({"cpus": null, "memoryMb": null, "pids": null}),
                )
            }),
            ("tasks", &|v| {
                optional(
                    v,
                    &|v| {
                        array_of(v, &|v| {
                            obj(
                                v,
                                &[
                                    ("id", &str_),
                                    ("schedule", &str_),
                                    ("command", &|v| array_of(v, &str_)),
                                    ("timeoutSec", &|v| {
                                        optional(v, &int, json!(DEFAULT_TASK_TIMEOUT_SEC))
                                    }),
                                ],
                            )
                        })
                    },
                    json!([]),
                )
            }),
            ("notes", &|v| {
                optional(v, &|v| record_of(v, &str_), json!({}))
            }),
        ],
    )
}

/// What `nixApps()` answers: the decoded export, or the fallback with
/// whether that was an error (`error !== null`) or a missing file.
pub(super) enum Snap {
    Decoded(Value),
    Missing,
    Error,
}

/// host/contract/domains/apps.ts `shape`.
pub(super) fn nix_apps_shape(v: Option<&Value>) -> Option<Value> {
    obj(
        v,
        &[
            ("nixManaged", &|v| record_of(v, &manifest_app)),
            ("operatorSecretApps", &|v| {
                optional(v, &|v| array_of(v, &str_), json!([]))
            }),
            ("operatorSecretHashes", &|v| {
                optional(v, &|v| record_of(v, &str_), json!({}))
            }),
            ("publicClientSettings", &|v| {
                optional(v, &|v| record_of(v, &|v| record_of(v, &str_)), json!({}))
            }),
        ],
    )
}

/// `readSnapshot` over `path` with `decoder`: a file that cannot be read is
/// missing (no error); one that does not parse, an envelope that does not
/// decode or carries a version not in `accept`, and a payload the decoder
/// refuses are errors.
pub(super) fn read_snapshot(path: Option<&std::path::Path>, accept: &[f64], decoder: D) -> Snap {
    let Some(bytes) = path.and_then(|p| std::fs::read(p).ok()) else {
        return Snap::Missing;
    };
    let Ok(doc) = serde_json::from_str::<Value>(&String::from_utf8_lossy(&bytes)) else {
        return Snap::Error;
    };
    let payload = match doc.as_object().filter(|o| o.contains_key("daedalusExport")) {
        None => Some(&doc),
        Some(o) => {
            let head = obj(
                Some(&doc),
                &[
                    ("daedalusExport", &num),
                    ("schemaVersion", &num),
                    ("generatedAt", &|v| optional(v, &str_, json!(""))),
                ],
            );
            let Some(version) = head.as_ref().and_then(|h| h["schemaVersion"].as_f64()) else {
                return Snap::Error;
            };
            if !accept.is_empty() && !accept.contains(&version) {
                return Snap::Error;
            }
            o.get("data")
        }
    };
    decoder(payload).map_or(Snap::Error, Snap::Decoded)
}

/// `publicClientSettings()`: the export's approvals, none where it is not
/// available.
pub(super) fn policy(apps: &Snap) -> PublicClientSettings {
    match apps {
        Snap::Decoded(d) => PublicClientSettings::from_export(d),
        _ => PublicClientSettings::default(),
    }
}

/// `isRecord`.
fn record(v: Option<&Value>) -> Option<&Map<String, Value>> {
    v?.as_object()
}

/// The order `Object.entries` walks a parsed object: array-index keys
/// first, ascending, then the rest as written. A managed file is its
/// canonical text, so as written is byte order, which the map keeps.
fn entries(o: &Map<String, Value>) -> Vec<(&String, &Value)> {
    let index = |k: &str| {
        (k == "0" || (!k.starts_with('0') && k.bytes().all(|b| b.is_ascii_digit())))
            .then(|| k.parse::<u64>().ok())
            .flatten()
            .filter(|n| *n < u64::from(u32::MAX))
    };
    let mut out: Vec<_> = o.iter().collect();
    out.sort_by_key(|(k, _)| index(k).map_or((1, 0), |n| (0, n)));
    out
}

/// `canonical`: every map sorted by its keys' UTF-8 bytes, arrays as
/// authored, numbers as `JSON.stringify` writes them.
fn canonical(v: &Value) -> OJson {
    match v {
        Value::Null => OJson::Null,
        Value::Bool(b) => OJson::Bool(*b),
        Value::Number(n) => n
            .as_f64()
            .and_then(Number::from_f64)
            .map_or(OJson::Null, OJson::Number),
        Value::String(s) => OJson::String(s.clone()),
        Value::Array(a) => OJson::Array(a.iter().map(canonical).collect()),
        // serde_json's map is already in byte order.
        Value::Object(o) => {
            OJson::Object(o.iter().map(|(k, v)| (k.clone(), canonical(v))).collect())
        }
    }
}

/// `managedText`: the managed envelope's exact bytes for these apps.
fn managed_text(apps: &Value) -> String {
    let body = canonical(&json!({"apps": apps, "schemaVersion": 2})).pretty();
    format!(
        "{{\"managedBy\":\"daedalus\",\"version\":1,\n{}\n",
        body.get(2..).unwrap_or_default()
    )
}

/// `managedRegistry(text, policy)`: whether the committed file is the
/// managed format, or Node's error.
pub(super) fn managed_registry(
    text: &str,
    policy: &PublicClientSettings,
) -> Result<bool, &'static str> {
    let doc: Value = serde_json::from_str(text).map_err(|_| "Malformed apps.json")?;
    let (Some(d), Some(apps)) = (record(Some(&doc)), record(doc.get("apps"))) else {
        return Err("Invalid apps.json");
    };
    let is_num = |v: Option<&Value>, n: f64| v.and_then(Value::as_f64) == Some(n);
    if !d.contains_key("managedBy") && !d.contains_key("version") {
        if !is_num(d.get("schemaVersion"), 2.0)
            || apps.values().any(|e| {
                record(Some(e))
                    .is_none_or(|e| e.contains_key("variables") || e.contains_key("build"))
            })
        {
            return Err("Invalid legacy apps.json");
        }
        return Ok(false);
    }
    if d.get("managedBy").and_then(Value::as_str) != Some("daedalus")
        || !is_num(d.get("version"), 1.0)
        || !is_num(d.get("schemaVersion"), 2.0)
        || managed_text(&doc["apps"]) != text
    {
        return Err("Invalid managed apps.json");
    }
    for (name, entry) in entries(apps) {
        let fine = (|| {
            let e = record(Some(entry))?;
            (e.get("sourceMode").and_then(Value::as_str) == Some("registry")).then_some(())?;
            let env = e.get("env")?.as_array()?;
            for v in env {
                let v = record(Some(v))?;
                let key = v.get("key")?.as_str()?;
                let value = v.get("value")?.as_str()?;
                policy.permits(name, key, value).then_some(())?;
            }
            let variables = record(e.get("variables"))?;
            let bundle = format!("vault/apps/{name}-env.sops");
            (variables.get("optionalBundle").and_then(Value::as_str) == Some(bundle.as_str()))
                .then_some(())?;
            let build = record(e.get("build"))?;
            let mut keys: Vec<&str> = build.keys().map(String::as_str).collect();
            keys.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
            (keys.join(",") == "buildOnBox,buildPublish,buildStrategy,railpackEnv").then_some(build)
        })();
        let Some(build) = fine else {
            return Err("Invalid apps.json source, vault reference or build");
        };
        // `{ app: name, ...entry.build }`.
        let mut settings = Map::new();
        settings.insert("app".into(), json!(name));
        settings.extend(build.iter().map(|(k, v)| (k.clone(), v.clone())));
        if daedalus_deploy::registry::validate_build_settings(&Value::Object(settings)).is_err() {
            return Err("Invalid apps.build settings");
        }
    }
    Ok(true)
}

/// The answer as the controller decoded it off Node's socket:
/// `Response.json` wrote every number as JavaScript does (a whole number
/// bare, past 2^53 rounded to its double), and serde read that text back.
pub(super) fn wire(v: Value) -> Value {
    match v {
        Value::Number(n) => {
            let f = n.as_f64().unwrap_or(0.0);
            if f.fract() == 0.0 && f.abs() < 9_007_199_254_740_992.0 {
                json!(f as i64)
            } else {
                serde_json::from_str(&js::number(f)).unwrap_or(Value::Null)
            }
        }
        Value::Array(a) => Value::Array(a.into_iter().map(wire).collect()),
        Value::Object(o) => Value::Object(o.into_iter().map(|(k, v)| (k, wire(v))).collect()),
        v => v,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entries_walk_as_object_entries_does() {
        let o: Map<String, Value> =
            serde_json::from_str(r#"{"b": 1, "10": 2, "a": 3, "2": 4, "01": 5, "4294967295": 6}"#)
                .unwrap();
        let keys: Vec<&str> = entries(&o).into_iter().map(|(k, _)| k.as_str()).collect();
        // Array indexes first, ascending; "01" and 2^32-1 are plain keys.
        assert_eq!(keys, ["2", "10", "01", "4294967295", "a", "b"]);
    }

    #[test]
    fn the_managed_text_is_the_controller_s_own_rendering() {
        let apps = json!({"b": {"z": [1, {"y": 2, "x": "\u{1}"}], "a": {}}, "a": []});
        let ours = managed_text(&apps);
        let map: std::collections::BTreeMap<String, Value> = serde_json::from_value(apps).unwrap();
        let theirs = daedalus_controller_core::render::registry::managed_document(map).unwrap();
        assert_eq!(ours.as_bytes(), theirs.as_slice());
        // A whole double is written as JSON.stringify writes it, so a file
        // holding `2.0` is not its canonical text (Node refused it too).
        let float = managed_text(&json!({"b": {"y": 2.0}}));
        assert!(float.contains("\"y\": 2\n"));
        assert!(managed_registry(
            &float.replace(": 2\n", ": 2.0\n"),
            &PublicClientSettings::default()
        )
        .is_err());
    }
}
