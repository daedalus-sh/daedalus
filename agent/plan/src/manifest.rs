//! The reader of `module.json`: its fields and their meaning are the
//! schema's (nix/lib/manifest/schema.json), and every refusal names the module
//! and the field. Nix has its own reader, because NixOS needs a module's
//! options before there is a site to resolve; one list of cases
//! (nix/tests/manifest-refusals.json) holds the two to the same refusals.
use crate::{names, parts};
use serde_json::{json, Value};

type Result<T> = std::result::Result<T, String>;

macro_rules! bail {
    ($($at:tt)+) => {
        return Err(refusal(&format!($($at)+), "is not valid"))
    };
}
macro_rules! ensure {
    ($ok:expr, $($at:tt)+) => {
        if !$ok {
            bail!($($at)+);
        }
    };
}

fn refusal(path: &str, why: &str) -> String {
    match path.strip_prefix("root.") {
        Some(field) => format!("{field} {why}"),
        None => format!("module.json {why}"),
    }
}

/// A module's manifest from its file's text, with every default filled in.
pub fn parse(folder: &str, source: &str) -> Result<Value> {
    let invalid = |e: serde_json::Error| format!("{folder}: module.json is not valid: {e}");
    serde_json::from_str::<Unique>(source).map_err(invalid)?;
    read(folder, serde_json::from_str(source).map_err(invalid)?)
}

/// The same, already JSON.
pub fn read(folder: &str, m: Value) -> Result<Value> {
    let newest = schema()["version"].as_i64().unwrap_or_default();
    // First, so a newer file is called that and not a bad field.
    if let Some(version) = m["version"].as_i64().filter(|v| *v > newest) {
        return Err(format!(
            "{folder}: module.json uses version {version} of the words, and this Daedalus knows {newest}. Update Daedalus first. Nothing was changed"
        ));
    }
    check(folder, m).map_err(|why| format!("{folder}: {why}"))
}

fn schema() -> Value {
    serde_json::from_str(include_str!("../../../nix/lib/manifest/schema.json")).unwrap()
}

fn id(x: &str) -> bool {
    x.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
        && x.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

fn subnet(x: &str) -> bool {
    x.strip_prefix("10.")
        .and_then(|x| x.strip_suffix(".0/24"))
        .is_some_and(|x| x.split('.').count() == 2 && x.split('.').all(|p| p.parse::<u8>().is_ok()))
}

/// The role one of the app's own needs names. An app says another only so,
/// never by its container.
pub(crate) fn role<'a>(m: &'a Value, need: &Value) -> Option<&'a str> {
    m["needs"][need.as_str()?]["role"].as_str()
}

fn needs(m: &Value, role: &str) -> bool {
    let mut all = m["needs"].as_object().into_iter().flatten();
    all.any(|(_, n)| n["role"] == role)
}

/// What a module does for others: which of its runs answers, where, and the
/// GET that says it is ready. Infrastructure does not list its runs.
fn offer(m: &Value, p: &Value) -> bool {
    let runs = m["runs"].as_object().unwrap();
    let port = |v: &Value| v.as_i64().is_some_and(|p| (1..=65535).contains(&p));
    p.get("run").map_or(p.get("port").is_none(), |r| {
        runs.is_empty() || runs.contains_key(r.as_str().unwrap())
    }) && p.get("port").map_or(p.get("path").is_none(), port)
        && p.get("path")
            .is_none_or(|v| accepts(&json!({"type":"path"}), v))
}

pub(crate) fn accepts(spec: &Value, x: &Value) -> bool {
    match spec["type"].as_str().unwrap_or("") {
        "boolean" => x.is_boolean(),
        "integer" | "duration" => x.as_i64().is_some_and(|i| {
            (spec["type"] != "duration" || i >= 0)
                && i >= spec["min"].as_i64().unwrap_or(i64::MIN)
                && i <= spec["max"].as_i64().unwrap_or(i64::MAX)
        }),
        "string" => x.is_string(),
        "enum" => spec["choices"].as_array().is_some_and(|a| a.contains(x)),
        "stringList" => x.as_array().is_some_and(|a| a.iter().all(Value::is_string)),
        "path" => x
            .as_str()
            .is_some_and(|p| p.starts_with('/') && !p.split('/').any(|v| v == "..")),
        "reference" => x.as_object().is_some_and(|o| {
            o.len() == 2
                && o.contains_key("kind")
                && x["kind"] == spec["target"]
                && x["id"].as_str().is_some_and(id)
        }),
        _ => false,
    }
}

/// Names are only where a value is (names.rs): a variable, or the text of a
/// file, of an app whose module has no code of its own to fill them in.
fn named(m: &Value) -> Result<()> {
    fn elsewhere(path: &str, v: &Value) -> Result<()> {
        let inside = |key: &str, v: &Value| elsewhere(&format!("{path}.{key}"), v);
        match v {
            Value::String(text) => match names::all(text).next() {
                None => Ok(()),
                Some(name) => Err(refusal(
                    path,
                    &format!("asks for {name}. Only a variable or a file can"),
                )),
            },
            Value::Array(all) => {
                let mut all = all.iter().enumerate();
                all.try_for_each(|(i, v)| inside(&i.to_string(), v))
            }
            Value::Object(all) => all.iter().try_for_each(|(key, v)| {
                let at: Vec<&str> = path.split('.').skip(1).collect();
                match (&at[..], key.as_str()) {
                    (["runs", _], "environment") | (["resources", _], "text") => Ok(()),
                    _ => inside(key, v),
                }
            }),
            _ => Ok(()),
        }
    }
    elsewhere("root", m)?;
    for (at, text, file) in names::values(m) {
        if names::all(text).next().is_none() {
            continue;
        }
        if m.get("native").is_some() {
            return Err(format!(
                "{at} asks for a value by its name, and this app's own code fills in its values"
            ));
        }
        if m["version"] == 1 {
            return Err(format!(
                "{at} asks for a value by its name, and those are version 2 of the words. Say \"version\": 2"
            ));
        }
        names::check(m, &at, text, file)?;
    }
    Ok(())
}

fn validate(s: &Value, kind: &str, path: &str, v: &Value) -> Result<()> {
    let valid = match kind {
        "id" => v.as_str().is_some_and(id),
        "string" => v.as_str().is_some_and(|x| !x.is_empty()),
        "literal" => v.is_string(),
        "boolean" => v.is_boolean(),
        "integer" => v.as_i64().is_some(),
        "value" => true,
        "list" => v.as_array().is_some_and(|l| l.iter().all(Value::is_string)),
        _ if kind.starts_with("list:") => {
            let Some(items) = v.as_array() else {
                bail!("{path}")
            };
            for (i, x) in items.iter().enumerate() {
                validate(s, &kind["list:".len()..], &format!("{path}.{i}"), x)?;
            }
            true
        }
        _ => {
            let Some(map) = v.as_object() else {
                bail!("{path}")
            };
            if let Some(inner) = kind.strip_prefix("map:") {
                for (k, x) in map {
                    ensure!(id(k), "{path}.{k}");
                    validate(s, inner, &format!("{path}.{k}"), x)?;
                }
            } else {
                let fields = if kind == "manifest" {
                    &s["fields"]
                } else {
                    &s["records"][kind]
                };
                for key in s["required"][kind].as_array().into_iter().flatten() {
                    let key = key.as_str().unwrap();
                    if !map.contains_key(key) {
                        return Err(refusal(&format!("{path}.{key}"), "is missing"));
                    }
                }
                for (k, x) in map {
                    let Some(ty) = fields[k].as_str() else {
                        return Err(refusal(&format!("{path}.{k}"), "is not a field"));
                    };
                    validate(s, ty, &format!("{path}.{k}"), x)?;
                }
            }
            true
        }
    };
    ensure!(valid, "{path}");
    Ok(())
}

fn check(folder: &str, mut m: Value) -> Result<Value> {
    let s = schema();
    validate(&s, "manifest", "root", &m)?;
    ensure!(m["version"].as_i64().is_some_and(|v| v > 0), "root.version");
    ensure!(m["id"] == folder, "root.id");
    ensure!(
        s["kinds"].as_array().unwrap().contains(&m["kind"]),
        "root.kind"
    );
    let icon = m["icon"].as_str().unwrap();
    ensure!(
        !icon.starts_with('/') && !icon.split('/').any(|p| p == ".."),
        "root.icon"
    );
    if m["private"] == true && m["version"].as_i64() < Some(4) {
        return Err("private is version 4 of the words. Say \"version\": 4".into());
    }
    for (field, default) in s["defaults"].as_object().unwrap() {
        m.as_object_mut()
            .unwrap()
            .entry(field)
            .or_insert_with(|| default.clone());
    }
    if let Some(why) = parts::refusal(&m) {
        return Err(why);
    }
    for (key, spec) in m["settings"].as_object().unwrap() {
        ensure!(
            matches!(spec["scope"].as_str(), Some("box" | "machine")),
            "root.settings.{key}.scope"
        );
        ensure!(
            accepts(spec, &spec["default"]),
            "root.settings.{key}.default"
        );
    }
    for (key, n) in m["needs"].as_object().unwrap() {
        ensure!(
            ["module", "role", "capability"]
                .iter()
                .filter(|k| n.get(**k).is_some())
                .count()
                == 1
                && n["version"].as_u64().is_some_and(|v| v > 0)
                && matches!(n["missing"].as_str(), Some("block" | "degrade")),
            "root.needs.{key}"
        );
    }
    for (key, p) in m["provides"].as_object().unwrap() {
        ensure!(offer(&m, p), "root.provides.{key}");
    }
    for (key, r) in m["runs"].as_object().unwrap() {
        ensure!(
            m["components"]
                .get(r["component"].as_str().unwrap())
                .is_some(),
            "root.runs.{key}.component"
        );
        let mut seen = std::collections::BTreeSet::new();
        for mount in r["mounts"].as_array().unwrap() {
            let name = mount.as_str().unwrap();
            ensure!(
                seen.insert(name) && m["resources"].get(name).is_some(),
                "root.runs.{key}.mounts"
            );
        }
    }
    let strings = |v: &Value| -> Vec<String> {
        v.as_array()
            .into_iter()
            .flatten()
            .map(|v| v.as_str().unwrap().into())
            .collect()
    };
    let variable = |v: &Value| {
        let v = v.as_str().unwrap().as_bytes();
        v.first().is_some_and(u8::is_ascii_uppercase)
            && v.iter()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || *b == b'_')
    };
    let file = |v: &Value| {
        v.as_str()
            .unwrap()
            .split('/')
            .all(|x| !matches!(x, "" | "." | ".."))
    };
    for (key, r) in m["runs"].as_object().unwrap() {
        let secrets = strings(&r["secrets"]);
        ensure!(
            secrets.iter().all(|k| m["secrets"].get(k).is_some())
                && secrets
                    .iter()
                    .collect::<std::collections::HashSet<_>>()
                    .len()
                    == secrets.len(),
            "root.runs.{key}.secrets"
        );
        ensure!(
            r.get("waitsFor").is_none_or(|w| role(&m, w).is_some()),
            "root.runs.{key}.waitsFor"
        );
        ensure!(
            r["dependsOn"]
                .as_array()
                .into_iter()
                .flatten()
                .all(|d| m["runs"].get(d.as_str().unwrap()).is_some() || role(&m, d).is_some()),
            "root.runs.{key}.dependsOn"
        );
        ensure!(
            r["limits"].as_object().is_none_or(|l| !l.is_empty()
                && l.values().all(|v| v.as_i64().unwrap() > 0)
                && (!l.contains_key("swapMb") || l.contains_key("memoryMb"))),
            "root.runs.{key}.limits"
        );
    }
    named(&m)?;
    let by_name = m["version"] != 1;
    let said = names::in_manifest(&m);
    // An asset can name one too; the resolver has its text.
    let mut resources = m["resources"].as_object().unwrap().values();
    let assets = by_name && resources.any(|r| r.get("asset").is_some());
    for (key, secret) in m["secrets"].as_object().unwrap() {
        let source = secret["source"].as_str().unwrap();
        let mut all = m["runs"].as_object().unwrap().values();
        let handed = all.any(|r| strings(&r["secrets"]).contains(key));
        let says = secret.get("variable").is_some();
        let variable_fits = match source {
            "generated" | "mail" => says || !handed && by_name,
            // The line of the file that is meant, where it is named.
            "entered" => !says || by_name,
            _ => !says,
        };
        ensure!(
            matches!(source, "entered" | "generated" | "database" | "mail")
                && variable_fits
                && secret.get("variable").is_none_or(variable)
                && (secret.get("required").or(secret.get("restarts")).is_none()
                    || source == "entered")
                && (handed || assets || said.contains(&names::Name::Secret(key)))
                // What another gives it is a need, with what happens without.
                && (!matches!(source, "database" | "mail") || needs(&m, source)),
            "root.secrets.{key}"
        );
    }
    for (key, d) in m["dashboards"].as_object().unwrap() {
        ensure!(
            file(&d["file"]) && !d["folder"].as_str().unwrap().contains('/'),
            "root.dashboards.{key}"
        );
    }
    // A folder's name, and the part of it that is meant.
    let folder = |key: &str, r: &Value| -> String { r["folder"].as_str().unwrap_or(key).into() };
    let mut folders = std::collections::BTreeMap::new();
    for (key, r) in m["resources"].as_object().unwrap() {
        let has = |k: &str| r.get(k).is_some();
        let none = |keys: &[&str]| keys.iter().all(|k| !has(k));
        let sources = ["kind", "native", "text", "asset", "repository"];
        ensure!(
            sources.iter().filter(|k| has(k)).count() == 1
                && match r["kind"].as_str() {
                    // The app's own, unless it names another that lends it.
                    Some(kind) =>
                        matches!(kind, "state" | "library" | "cache")
                            && file(&json!(folder(key, r)))
                            && !folder(key, r).contains(':')
                            && if has("owner") {
                                none(&["uid"]) && r["owner"] != m["id"]
                            } else {
                                has("uid") || m.get("native").is_some()
                            },
                    None => none(&["uid", "owner", "folder"]),
                }
                && (has("kind") || has("native") || none(&["mode"]))
                && r.get("uid").is_none_or(|v| v.as_u64().is_some())
                && r.get("gid").is_none_or(|v| v.as_u64().is_some())
                && (!has("gid") || has("uid"))
                && r.get("mode")
                    .is_none_or(|v| matches!(v.as_str(), Some("ro" | "rw")))
                && r.get("native")
                    .is_none_or(|v| matches!(v.as_str(), Some("generated" | "runtime" | "host")))
                && r.get("asset").is_none_or(file)
                && has("repository") == has("path")
                && has("repository") == has("option")
                && r.get("repository").is_none_or(|v| v
                    .as_str()
                    .unwrap()
                    .split_once('/')
                    .is_some_and(|(a, b)| id(a) && id(b))
                    && file(&r["path"]))
                && match r.get("target") {
                    Some(t) =>
                        !t.as_str().unwrap().contains(':') && accepts(&json!({"type":"path"}), t),
                    None => has("uid"),
                },
            "root.resources.{key}"
        );
        if has("kind") {
            // One folder is one kind and one owner's, however often it is named.
            let name = folder(key, r);
            let own = name.split('/').next().unwrap_or_default().to_string();
            let is = (r["kind"].clone(), r["owner"].clone());
            ensure!(
                *folders.entry(own).or_insert_with(|| is.clone()) == is,
                "root.resources.{key}"
            );
        }
    }
    let runs = m["runs"].as_object().unwrap();
    let native = m.get("native").is_some();
    if m["kind"] == "app" {
        ensure!(
            (!runs.is_empty()
                || m["native"]["units"]
                    .as_array()
                    .is_some_and(|v| !v.is_empty())),
            "root.workload"
        );
        for (k, r) in m["resources"].as_object().unwrap() {
            ensure!(
                r.get("target").is_some()
                    == runs
                        .values()
                        .any(|r| r["mounts"].as_array().unwrap().contains(&json!(k))),
                "root.workload"
            );
        }
    }
    for (k, c) in m["components"].as_object().unwrap() {
        ensure!(
            c.get("pin").is_some() != c.get("build").is_some()
                && (native
                    || (c["pin"].is_string()
                        && c["repository"].is_string()
                        && c["project"].is_string())),
            "root.components.{k}"
        );
        ensure!(
            m["kind"] != "app" || runs.values().any(|r| r["component"] == *k),
            "root.workload"
        );
    }
    let path = |v: &Value| accepts(&json!({"type":"path"}), v);
    if let Some(scrape) = m.get("scrape") {
        ensure!(
            (if scrape.get("port").is_some() {
                runs.contains_key(scrape["run"].as_str().unwrap_or(""))
                    && scrape["port"]
                        .as_i64()
                        .is_some_and(|p| (1..=65535).contains(&p))
            } else {
                scrape.get("run").is_none() && m["services"]["web"].is_object()
            }) && scrape.get("path").is_none_or(path)
                && scrape.get("interval").is_none_or(|i| {
                    i.as_str()
                        .and_then(|i| i.strip_suffix('s'))
                        .is_some_and(|n| {
                            !n.is_empty()
                                && !n.starts_with('0')
                                && n.bytes().all(|b| b.is_ascii_digit())
                        })
                }),
            "root.scrape"
        );
    }
    if let Some(n) = m.get("native") {
        let effects = n["requires"].as_object().unwrap();
        ensure!(
            !effects.is_empty()
                && effects
                    .keys()
                    .all(|k| s["effects"].as_array().unwrap().contains(&json!(k)))
                && (strings(&n["databases"]).is_empty() || needs(&m, "database")),
            "root.native"
        );
        for route in n["routes"].as_object().unwrap().values() {
            ensure!(
                matches!(route["reach"].as_str(), Some("home" | "tunnel")),
                "root.native"
            );

            ensure!(
                (runs.contains_key(route["run"].as_str().unwrap())
                    || n["units"].as_array().unwrap().contains(&route["run"]))
                    && matches!(route["auth"].as_str(), Some("oidc" | "none"))
                    && route
                        .get("port")
                        .is_none_or(|v| (1..=65535).contains(&v.as_i64().unwrap()))
                    && (route["probe"] == "default" || path(&route["probe"])),
                "root.native"
            );
        }
        for (k, v) in n["listeners"].as_object().unwrap() {
            ensure!(
                runs.contains_key(k)
                    && role(&m, &v["exit"]).is_some()
                    && (v["probe"] == "default" || path(&v["probe"])),
                "root.native"
            );
        }
    }
    for (key, w) in m["services"].as_object().unwrap() {
        ensure!(
            m["runs"].get(w["run"].as_str().unwrap()).is_some(),
            "root.services.{key}.run"
        );
        ensure!(
            (1..=65535).contains(&w["port"].as_i64().unwrap()),
            "root.services.{key}.port"
        );
        ensure!(
            if w["signIn"] == "box" {
                w["description"].is_string()
                    && m["settings"][w["groups"].as_str().unwrap_or("")]["type"] == "stringList"
            } else {
                [
                    "groups",
                    "description",
                    "unauthenticatedGet",
                    "allowPublic",
                    "open",
                    "signedInAs",
                ]
                .iter()
                .all(|k| w.get(*k).is_none())
            },
            "root.services.{key}.groups"
        );
        ensure!(
            w.get("subnet")
                .is_none_or(|v| w["isolated"] == true && subnet(v.as_str().unwrap())),
            "root.services.{key}.subnet"
        );
        let header = |v: &Value| {
            v.as_str().is_some_and(|v| {
                v.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
                    && v.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            })
        };
        if let Some(open) = w.get("open") {
            let each = |k: &str| open[k].as_array().into_iter().flatten();
            ensure!(
                !open.as_object().unwrap().is_empty()
                    && w.get("unauthenticatedGet").is_none()
                    && each("prefixes").chain(each("paths")).all(|v| {
                        let v = v.as_str().unwrap();
                        v.len() > 1
                            && v.starts_with('/')
                            && v.bytes().all(|b| {
                                b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'/' | b'-')
                            })
                    })
                    && each("headers").all(header),
                "root.services.{key}.open"
            );
        }
        ensure!(
            w.get("signedInAs").is_none_or(|a| w["isolated"] == true
                && header(&a["header"])
                && ["user", "setting", "claim"]
                    .iter()
                    .filter(|k| a.get(**k).is_some())
                    .count()
                    == 1
                && a.get("claim").is_none_or(|c| c == "email")
                && a.get("setting")
                    .is_none_or(|s| m["settings"][s.as_str().unwrap()]["type"] == "string")),
            "root.services.{key}.signedInAs"
        );
        ensure!(
            w.get("host").is_none_or(|h| {
                let h = h.as_str().unwrap();
                !h.starts_with('-')
                    && !h.ends_with('-')
                    && h.bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            }),
            "root.services.{key}.host"
        );
        ensure!(
            w.get("healthKey")
                .is_none_or(|k| header(&k["header"]) && variable(&k["variable"])),
            "root.services.{key}.healthKey"
        );
        ensure!(
            w.get("remote")
                .is_none_or(|s| m["settings"][s.as_str().unwrap()]["type"] == "boolean"),
            "root.services.{key}.remote"
        );
        ensure!(
            w.get("unauthenticatedGet").is_none_or(|p| p
                .as_str()
                .unwrap()
                .strip_prefix('/')
                .is_some_and(|x| !x.is_empty()
                    && x.bytes()
                        .all(|v| v.is_ascii_alphanumeric() || matches!(v, b'-' | b'_'))))
                && w["reach"] == "home"
                && matches!(w["signIn"].as_str(), Some("box" | "own"))
                && accepts(&json!({"type":"path"}), &w["healthPath"]),
            "root.services.{key}"
        );
    }
    // What an integration keeps, as default.nix checks it.
    let reader = m.get("agent").is_some();
    ensure!(reader || m.get("tools").is_none(), "root.tools");
    let keeps = m["keeps"].as_object().unwrap();
    ensure!(reader || keeps.is_empty(), "root.keeps");
    for (key, k) in keeps {
        let at = format!("root.keeps.{key}");
        let says = |f: &str| k.get(f).is_some();
        ensure!(!k["key"].as_array().unwrap().is_empty(), "{at}.key");
        ensure!(
            says("detailOf") == says("by") && says("by") == says("days"),
            "{at}"
        );
        ensure!(!says("count") || says("detailOf"), "{at}.count");
        ensure!(
            k.get("detailOf")
                .is_none_or(|of| keeps.contains_key(of.as_str().unwrap())),
            "{at}.detailOf"
        );
        ensure!(
            k.get("days").is_none_or(|d| d.as_i64().unwrap() > 0),
            "{at}.days"
        );
    }
    if let Some(calls) = m.get("calls") {
        ensure!(
            calls["calls"].as_object().unwrap().values().all(|c| {
                let fields = strings(&c["fields"]);
                calls["services"]
                    .get(c["service"].as_str().unwrap())
                    .is_some()
                    && c["path"].as_str().unwrap().starts_with('/')
                    && !fields.is_empty()
                    && fields.iter().all(|f| f.starts_with('/'))
            }),
            "root.calls"
        );
    }
    for (key, c) in m["clients"].as_object().unwrap() {
        let paths = |k: &str| c[k].as_array().into_iter().flatten().collect::<Vec<_>>();
        ensure!(
            m["services"]["web"].is_object()
                && !paths("callbacks").is_empty()
                && paths("callbacks").into_iter().all(path)
                && paths("logout").into_iter().all(path)
                && c.get("launch").is_none_or(path)
                && c.get("groups")
                    .is_none_or(|g| m["settings"][g.as_str().unwrap()]["type"] == "stringList")
                && c.get("credentials")
                    .is_none_or(|c| runs.contains_key(c["run"].as_str().unwrap())
                        && variable(&c["secret"])
                        && c.get("id").is_none_or(variable)),
            "root.clients.{key}"
        );
    }
    // Setup steps (wave 6.6.6), as default.nix checks them.
    let steps = m["setup"].as_array().unwrap();
    let plain = |v: &Value| {
        v.as_str()
            .is_some_and(|t| (1..=400).contains(&t.chars().count()) && !t.contains(['<', '>']))
    };
    for (i, st) in steps.iter().enumerate() {
        let at = format!("root.setup.{i}");
        ensure!(
            steps.iter().filter(|o| o["id"] == st["id"]).count() == 1,
            "{at}.id"
        );
        ensure!(plain(&st["text"]), "{at}.text");
        ensure!(
            st.get("url").is_none_or(|u| st.get("service").is_none()
                && u.as_str()
                    .and_then(|u| u.strip_prefix("https://"))
                    .is_some_and(|rest| !rest.is_empty()
                        && !rest.contains(|c: char| c.is_whitespace() || "<>\"".contains(c)))),
            "{at}.url"
        );
        ensure!(
            st.get("service")
                .is_none_or(|v| m["services"].get(v.as_str().unwrap()).is_some()),
            "{at}.service"
        );
        ensure!(
            st.get("path").is_none_or(|p| st.get("service").is_some()
                && path(p)
                && !p.as_str().unwrap().contains("//")),
            "{at}.path"
        );
        ensure!(
            st.get("slot").is_none_or(|v| v
                .as_str()
                .and_then(|s| s.strip_suffix(".sops"))
                .is_some_and(
                    |n| n.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
                        && n.bytes()
                            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
                )),
            "{at}.slot"
        );
        ensure!(
            (st.get("slot").is_some() || st.get("verify").is_some())
                && st.get("verify").is_none_or(plain),
            "{at}.verify"
        );
    }
    Ok(m)
}

// Check object keys before Value collapses duplicates. Decoding the key also
// catches spellings which differ only by JSON escapes.
struct Unique;
impl<'de> serde::Deserialize<'de> for Unique {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        d.deserialize_any(Unique)
    }
}
impl<'de> serde::de::Visitor<'de> for Unique {
    type Value = Self;
    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("JSON with unique keys")
    }
    fn visit_map<A: serde::de::MapAccess<'de>>(
        self,
        mut map: A,
    ) -> std::result::Result<Self, A::Error> {
        let mut seen = std::collections::HashSet::new();
        while let Some(key) = map.next_key::<String>()? {
            if !seen.insert(key.clone()) {
                return Err(serde::de::Error::custom(format!("duplicate key {key}")));
            }
            map.next_value::<Self>()?;
        }
        Ok(self)
    }
    fn visit_seq<A: serde::de::SeqAccess<'de>>(
        self,
        mut seq: A,
    ) -> std::result::Result<Self, A::Error> {
        while seq.next_element::<Self>()?.is_some() {}
        Ok(self)
    }
    fn visit_str<E>(self, _: &str) -> std::result::Result<Self, E> {
        Ok(self)
    }
    fn visit_i64<E>(self, _: i64) -> std::result::Result<Self, E> {
        Ok(self)
    }
    fn visit_u64<E>(self, _: u64) -> std::result::Result<Self, E> {
        Ok(self)
    }
    fn visit_f64<E>(self, _: f64) -> std::result::Result<Self, E> {
        Ok(self)
    }
    fn visit_unit<E>(self) -> std::result::Result<Self, E> {
        Ok(self)
    }
    fn visit_bool<E>(self, _: bool) -> std::result::Result<Self, E> {
        Ok(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

    /// Refused, with the module and the field in the reason.
    fn names(folder: &str, m: Value, field: &str) {
        let why = read(folder, m).unwrap_err();
        assert!(why.starts_with(&format!("{folder}: {field} is ")), "{why}");
    }

    #[test]
    fn setup_steps_are_ordered_records_with_a_completion_check() {
        let speed: Value =
            serde_json::from_str(include_str!("../../../nix/modules/myspeed/module.json")).unwrap();
        let facts = read("myspeed", speed.clone()).unwrap();
        assert_eq!(facts["setup"][0]["id"], "schedule");
        for (step, bad) in [
            (json!({"id": "a"}), "setup.0.text"),
            (json!({"id": "a", "text": "x"}), "setup.0.verify"),
            (
                json!({"id": "a", "text": "<b>x</b>", "verify": "v"}),
                "setup.0.text",
            ),
            (
                json!({"id": "a", "text": "x", "verify": "v", "url": "http://x"}),
                "setup.0.url",
            ),
            (
                json!({"id": "a", "text": "x", "verify": "v", "url": "https://x", "service": "web"}),
                "setup.0.url",
            ),
            (
                json!({"id": "a", "text": "x", "verify": "v", "service": "nope"}),
                "setup.0.service",
            ),
            (
                json!({"id": "a", "text": "x", "verify": "v", "path": "/a"}),
                "setup.0.path",
            ),
            (
                json!({"id": "a", "text": "x", "slot": "../env.sops"}),
                "setup.0.slot",
            ),
            (
                json!({"id": "a", "text": "x", "slot": "env"}),
                "setup.0.slot",
            ),
            (
                json!({"id": "a", "text": "x", "verify": "v", "values": {"k": 1}}),
                "setup.0.values.k",
            ),
            (
                json!({"id": "a", "text": "x", "verify": "v", "secret": "s"}),
                "setup.0.secret",
            ),
        ] {
            let mut input = speed.clone();
            input["setup"] = json!([step]);
            names("myspeed", input, bad);
        }
        let mut twice = speed.clone();
        twice["setup"] = json!([
            {"id": "a", "text": "x", "verify": "v"},
            {"id": "a", "text": "y", "verify": "v"}
        ]);
        names("myspeed", twice, "setup.0.id");
        let mut good = speed;
        good["setup"] = json!([
            {"id": "a", "text": "x", "service": "web", "path": "/settings", "verify": "v"},
            {"id": "b", "text": "y", "url": "https://example.com/k", "values": {"name": "box"}, "slot": "env.sops"}
        ]);
        assert!(read("myspeed", good).is_ok());
    }

    #[test]
    fn shared_forms_and_setting_bounds() {
        let cases: Vec<Value> =
            serde_json::from_str(include_str!("../../../nix/lib/manifest/cases.json")).unwrap();
        for spec in cases {
            for field in ["valid", "invalid"] {
                for x in spec[field].as_array().unwrap() {
                    assert_eq!(accepts(&spec, x), field == "valid", "{spec}: {x}");
                }
            }
        }
    }

    /// Each word refused where it makes no sense: the list nix/tests/manifest.nix
    /// reads too, so both readers refuse the same.
    #[test]
    fn every_word_is_refused_where_it_makes_no_sense() -> Result<()> {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../nix");
        let cases: Vec<(String, Vec<String>, Value)> =
            serde_json::from_str(include_str!("../../../nix/tests/manifest-refusals.json"))?;
        for (folder, path, value) in cases {
            let file = root.join("modules").join(&folder).join("module.json");
            let mut m: Value = serde_json::from_str(&std::fs::read_to_string(file)?)?;
            let (last, parents) = path.split_last().unwrap();
            let parent = parents.iter().fold(&mut m, |v, key| &mut v[key.as_str()]);
            parent[last.as_str()] = value.clone();
            assert!(
                read(&folder, m).is_err(),
                "accepted: {folder} {path:?} {value}"
            );
        }
        Ok(())
    }

    /// A name that cannot be: the list and the words are nix/tests/manifest.nix's
    /// too.
    #[test]
    fn every_name_an_app_does_not_have_is_refused_with_why() -> Result<()> {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../nix");
        let cases: Vec<Value> =
            serde_json::from_str(include_str!("../../../nix/tests/name-refusals.json"))?;
        for case in cases {
            let app = case["app"].as_str().unwrap();
            let file = root.join("modules").join(app).join("module.json");
            let mut m: Value = serde_json::from_str(&std::fs::read_to_string(file)?)?;
            for change in case["with"].as_array().unwrap() {
                let path = change[0].as_array().unwrap().iter();
                let at = path.fold(&mut m, |v, key| &mut v[key.as_str().unwrap()]);
                *at = change[1].clone();
            }
            let why = format!("{app}: {}", case["why"].as_str().unwrap());
            assert_eq!(read(app, m).unwrap_err(), why);
        }
        Ok(())
    }

    /// The parts of one app that cannot run together: the list and the words
    /// are nix/tests/manifest.nix's too.
    #[test]
    fn parts_that_cannot_run_together_are_refused_with_why() -> Result<()> {
        let board = include_str!("../../../nix/tests/parts/modules/board/module.json");
        assert!(parse("board", board).is_ok());
        let cases: Vec<Value> =
            serde_json::from_str(include_str!("../../../nix/tests/part-refusals.json"))?;
        for case in cases {
            let mut m: Value = serde_json::from_str(board)?;
            for change in case["with"].as_array().unwrap() {
                let path = change[0].as_array().unwrap().iter();
                let at = path.fold(&mut m, |v, key| &mut v[key.as_str().unwrap()]);
                *at = change[1].clone();
            }
            let why = format!("board: {}", case["why"].as_str().unwrap());
            assert_eq!(read("board", m).unwrap_err(), why);
        }
        Ok(())
    }

    /// A secret only named is the app's all the same.
    #[test]
    fn a_secret_is_used_by_its_name_alone() {
        let ryot: Value =
            serde_json::from_str(include_str!("../../../nix/modules/ryot/module.json")).unwrap();
        let mut m = ryot.clone();
        m["secrets"]["cache"] = json!({"source": "generated"});
        assert!(read("ryot", m.clone()).is_err());
        m["runs"]["ryot"]["environment"]["CACHE"] = json!("redis://:@secret.cache@@cache");
        assert!(read("ryot", m).is_ok());
        // Handed whole, it needs the name its container reads.
        let mut m = ryot;
        m["secrets"]["admin"] = json!({"source": "generated"});
        names("ryot", m, "secrets.admin");
    }

    #[test]
    fn an_integration_says_what_it_keeps() {
        let sample = || -> Value {
            serde_json::from_str(include_str!("../../src/integrations/sample.json")).unwrap()
        };
        assert!(read("sample", sample()).is_ok());
        for (path, value, bad) in [
            ("/keeps/sample_rows/key", json!([]), "keeps.sample_rows.key"),
            (
                "/keeps/sample_detail/days",
                json!(0),
                "keeps.sample_detail.days",
            ),
            (
                "/keeps/sample_detail/detailOf",
                json!("nothing"),
                "keeps.sample_detail.detailOf",
            ),
            (
                "/keeps/sample_rows",
                json!({"key": ["key"], "days": 7}),
                "keeps.sample_rows",
            ),
            (
                "/keeps/sample_rows",
                json!({"key": ["key"], "count": "rows"}),
                "keeps.sample_rows.count",
            ),
        ] {
            let mut m = sample();
            *m.pointer_mut(path).unwrap() = value;
            names("sample", m, bad);
        }
        let mut m = sample();
        m.as_object_mut().unwrap().remove("agent");
        names("sample", m, "tools");
    }

    #[test]
    fn normalized_manifest_and_diagnostics() {
        let pdf: Value = serde_json::from_str(include_str!(
            "../../../nix/modules/stirling-pdf/module.json"
        ))
        .unwrap();
        let facts = read("stirling-pdf", pdf.clone()).unwrap();
        assert_eq!(
            facts["settings"]["authGroups"]["default"],
            json!(["admins"])
        );
        assert_eq!(facts["resources"]["training-data"]["uid"], 0);
        assert_eq!(facts["multiple"], false);
        for (path, bad) in [
            ("/version", json!(0)),
            ("/services/web/port", json!(0)),
            ("/settings/authGroups/default", json!(false)),
            ("/runs/stirling-pdf/mounts", json!(["missing"])),
        ] {
            let mut input = pdf.clone();
            *input.pointer_mut(path).unwrap() = bad;
            names("stirling-pdf", input, &path[1..].replace('/', "."));
        }
        let mut unknown = pdf;
        unknown["unknown"] = json!(true);
        names("stirling-pdf", unknown, "unknown");
    }

    #[test]
    fn catalog_and_core_match_the_portable_reader() -> Result<()> {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../nix");
        for group in ["modules", "stacks"] {
            for dir in std::fs::read_dir(root.join(group))? {
                let dir = dir?;
                if dir.file_type()?.is_dir() {
                    let file = dir.path().join("module.json");
                    parse(
                        &dir.file_name().to_string_lossy(),
                        &std::fs::read_to_string(file)?,
                    )?;
                }
            }
        }
        let duplicate = r#"{"needs":[{"name":1,"\u006eame":2}]}"#;
        assert!(parse("test", duplicate)
            .unwrap_err()
            .contains("duplicate key name"));
        Ok(())
    }

    #[test]
    fn app_coverage_and_platform_limits() -> Result<()> {
        let header = json!({"version":1,"id":"myspeed","kind":"app","name":"MySpeed","icon":"icon-chromium.svg"});
        assert!(read("myspeed", header).is_err());
        let speed: Value =
            serde_json::from_str(include_str!("../../../nix/modules/myspeed/module.json"))?;
        for path in [
            "/services/web/healthPath",
            "/runs/myspeed",
            "/resources/data",
        ] {
            let mut m = speed.clone();
            let (parent, key) = path.rsplit_once('/').unwrap();
            m.pointer_mut(parent)
                .unwrap()
                .as_object_mut()
                .unwrap()
                .remove(key);
            assert!(read("myspeed", m).is_err());
        }
        let mut exposed = speed;
        exposed["services"]["web"]["reach"] = json!("public");
        assert!(read("myspeed", exposed).is_err());
        let mut game: Value =
            serde_json::from_str(include_str!("../../../nix/modules/factorio/module.json"))?;
        game["native"]["requires"]["unknown"] = json!("not supported");
        assert!(read("factorio", game).is_err());
        if let Some(root) = std::env::var_os("PRIVATE_MODULES") {
            for dir in std::fs::read_dir(root)? {
                let dir = dir?;
                if dir.file_type()?.is_dir() {
                    let m = parse(
                        &dir.file_name().to_string_lossy(),
                        &std::fs::read_to_string(dir.path().join("module.json"))?,
                    )?;
                    if let Some(n) = m.get("native") {
                        assert!(!n["requires"].as_object().unwrap().is_empty());
                    }
                }
            }
        }
        Ok(())
    }
}
