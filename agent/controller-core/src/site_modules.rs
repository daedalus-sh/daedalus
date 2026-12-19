//! Wave 6.5.5: the module keys the app kept in `site.json` move to their own
//! files (spec 1, "site/ file" table), and leave `site.json`.
//!
//! `site.json` `modules` held four keys the app wrote and nix read
//! (`platform/site.nix`):
//!
//! | key | today | moves to |
//! |---|---|---|
//! | `enabled.<id>` | the module's switch, at priority 60 | `modules.json` `modules.<id>.enabled` |
//! | `web.<app>.public` | `exposeRemotely`, at priority 60 | `network.json` `overrides.http.<app>.reach` |
//! | `web.<app>.label` | the hostname, at priority 60 | `modules.json` `modules.<app>.settings.label`, for a module's own id |
//! | `players.<id>`, `hiddenProjects.<id>` | a whole roster / list | `modules.json` `modules.<id>.settings.players` / `.hiddenProjects` |
//!
//! The values move unchanged; what changes is their priority (spec 1: the
//! `site.json` switch wins "until 6.5.5"), which is why the wave's proof is a
//! built system identical before and after. The roster, the hidden list and
//! the label are module settings (spec 1: a module's settings map), read by
//! the platform for any module that declares no option of that name
//! (`platform/lib/modules-lib.nix`). A key with no destination is never
//! dropped or invented: the migration refuses, by path, and nothing is
//! written. That is a label for a webApp that is not a module's own id, and
//! a reach for one that takes no site policy.
//!
//! A module the migration gives an entry it did not have gets the switch it
//! runs with (`/export/modules.json`), so the plain definition it adds is the
//! value already built.
//!
//! Called by every Apply with the controller as the writer of these keys
//! (`apply::modules`, `fleet.daedalus.modulesWriter = "core"`), on the
//! document the Apply would write: the first one moves what `site.json` still
//! holds, every later one moves the draft's edits.
//!
//! Pure: bytes in, bytes out. `site.json` keeps its own text with the one
//! member cut out (verified by parsing both); `modules.json` and, when it
//! changes, `network.json` are written as their managed form, the header line
//! and `jq -S` below it.
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};

pub struct Files<'a> {
    pub site: &'a [u8],
    pub modules: &'a [u8],
    pub network: &'a [u8],
}

#[derive(Debug, PartialEq, Eq)]
pub struct Migrated {
    pub site: String,
    pub modules: String,
    /// None: `network.json` is left as it is.
    pub network: Option<String>,
    /// Every path moved, `site.json`-relative (`modules.enabled.n8n`).
    pub moved: Vec<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Refusal {
    /// A file that is not what this wave reads: its name.
    Invalid(&'static str),
    /// A value the spec gives no destination yet: its `site.json` path.
    NoDestination(String),
    /// A key under `site.json` `modules` this wave does not know.
    Unknown(String),
    /// `site.json` is not in the shape the app writes it in, so the member
    /// cannot be cut out without rewriting the rest.
    Layout,
}

/// What the built system says, for the moves that need it.
#[derive(Clone, Copy)]
pub struct Facts<'a> {
    /// The web apps whose reach `network.json` may set
    /// (`fleet.webApps.<n>.sitePolicy` present).
    pub http: &'a BTreeSet<String>,
    /// Every declared module and the switch it runs with
    /// (`/export/modules.json`).
    pub switches: &'a BTreeMap<String, bool>,
}

/// None: `site.json` holds no `modules`, so there is nothing to move (a
/// second run after a committed migration).
pub fn migrate(files: &Files<'_>, facts: &Facts<'_>) -> Result<Option<Migrated>, Refusal> {
    let site: Value =
        serde_json::from_slice(files.site).map_err(|_| Refusal::Invalid("site.json"))?;
    let site = site.as_object().ok_or(Refusal::Invalid("site.json"))?;
    let Some(legacy) = site.get("modules") else {
        return Ok(None);
    };
    let legacy = legacy.as_object().ok_or(Refusal::Invalid("site.json"))?;
    let mut modules = managed(files.modules, "modules.json")?;
    let mut network = managed(files.network, "network.json")?;
    let network_before = network.clone();
    let mut moved = Vec::new();

    for (key, value) in legacy {
        if !matches!(
            key.as_str(),
            "enabled" | "web" | "players" | "hiddenProjects"
        ) {
            return Err(Refusal::Unknown(format!("modules.{key}")));
        }
        value.as_object().ok_or(Refusal::Invalid("site.json"))?;
    }
    let section = |key: &str| legacy.get(key).and_then(Value::as_object);

    // The switches first, so a setting moved below lands in the entry with
    // the switch the site named.
    for (id, on) in section("enabled").into_iter().flatten() {
        let on = on.as_bool().ok_or(Refusal::Invalid("site.json"))?;
        entry(&mut modules, id, on)?.insert("enabled".into(), Value::Bool(on));
        moved.push(format!("modules.enabled.{id}"));
    }

    for (app, w) in section("web").into_iter().flatten() {
        let w = w.as_object().ok_or(Refusal::Invalid("site.json"))?;
        for (field, v) in w {
            match (field.as_str(), v) {
                (_, Value::Null) => {}
                ("public", Value::Bool(public)) if facts.http.contains(app) => {
                    let overrides = object_at(&mut network, "overrides", "network.json")?;
                    let all = overrides
                        .entry("http")
                        .or_insert_with(|| Value::Object(Map::new()))
                        .as_object_mut()
                        .ok_or(Refusal::Invalid("network.json"))?;
                    let row = all
                        .entry(app.clone())
                        .or_insert_with(|| Value::Object(Map::new()))
                        .as_object_mut()
                        .ok_or(Refusal::Invalid("network.json"))?;
                    // The legacy value wins today (lib/http-policy.nix).
                    let reach = if *public { "public" } else { "home" };
                    row.insert("reach".into(), Value::String(reach.into()));
                    moved.push(format!("modules.web.{app}.public"));
                }
                ("label", Value::String(_)) if facts.switches.contains_key(app) => {
                    setting(&mut modules, facts, app, "label", v.clone())?;
                    moved.push(format!("modules.web.{app}.label"));
                }
                ("public" | "label", _) => {
                    return Err(Refusal::NoDestination(format!("modules.web.{app}.{field}")));
                }
                _ => return Err(Refusal::Unknown(format!("modules.web.{app}.{field}"))),
            }
        }
    }

    for key in ["players", "hiddenProjects"] {
        for (id, list) in section(key).into_iter().flatten() {
            if !list.is_array() {
                return Err(Refusal::Invalid("site.json"));
            }
            // An empty list moves too: while site.json names it, it wins
            // over whatever modules.json holds.
            setting(&mut modules, facts, id, key, list.clone())?;
            moved.push(format!("modules.{key}.{id}"));
        }
    }

    Ok(Some(Migrated {
        site: without_member(files.site, site, "modules")?,
        modules: render(&modules),
        network: (network != network_before).then(|| render(&network)),
        moved,
    }))
}

/// `modules.<id>` in `modules.json`, made with `enabled` when it is missing.
fn entry<'m>(
    modules: &'m mut Map<String, Value>,
    id: &str,
    enabled: bool,
) -> Result<&'m mut Map<String, Value>, Refusal> {
    object_at(modules, "modules", "modules.json")?
        .entry(id.to_string())
        .or_insert_with(|| serde_json::json!({ "enabled": enabled, "parts": {}, "settings": {} }))
        .as_object_mut()
        .ok_or(Refusal::Invalid("modules.json"))
}

/// One setting of a declared module. A module with no entry yet gets the
/// switch it runs with; a module the box does not declare has no settings
/// to take the value, so the path is refused.
fn setting(
    modules: &mut Map<String, Value>,
    facts: &Facts<'_>,
    id: &str,
    key: &str,
    value: Value,
) -> Result<(), Refusal> {
    let Some(&on) = facts.switches.get(id) else {
        return Err(Refusal::NoDestination(match key {
            "label" => format!("modules.web.{id}.label"),
            _ => format!("modules.{key}.{id}"),
        }));
    };
    entry(modules, id, on)?
        .entry("settings")
        .or_insert_with(|| Value::Object(Map::new()))
        .as_object_mut()
        .ok_or(Refusal::Invalid("modules.json"))?
        .insert(key.to_string(), value);
    Ok(())
}

/// A managed file's body: the header's two fields checked and removed.
pub(crate) fn managed(bytes: &[u8], name: &'static str) -> Result<Map<String, Value>, Refusal> {
    let text = std::str::from_utf8(bytes).map_err(|_| Refusal::Invalid(name))?;
    if !text.starts_with("{\"managedBy\":\"daedalus\",\"version\":1,") {
        return Err(Refusal::Invalid(name));
    }
    let Ok(Value::Object(mut body)) = serde_json::from_str(text) else {
        return Err(Refusal::Invalid(name));
    };
    body.remove("managedBy");
    body.remove("version");
    Ok(body)
}

fn object_at<'m>(
    body: &'m mut Map<String, Value>,
    key: &str,
    name: &'static str,
) -> Result<&'m mut Map<String, Value>, Refusal> {
    body.entry(key)
        .or_insert_with(|| Value::Object(Map::new()))
        .as_object_mut()
        .ok_or(Refusal::Invalid(name))
}

/// The managed form: the header line, then `jq -S` of the body.
pub(crate) fn render(body: &Map<String, Value>) -> String {
    render_version(body, 1)
}

/// Same canonical encoding for a staged engine migration. Selecting the
/// version is the migration planner's job, never a change to Apply's writer.
pub fn render_version(body: &Map<String, Value>, version: u32) -> String {
    let mut pretty = String::new();
    jq_sorted(&Value::Object(body.clone()), 0, &mut pretty);
    let rest = pretty.split_once('\n').map_or("", |(_, r)| r);
    format!("{{\"managedBy\":\"daedalus\",\"version\":{version},\n{rest}\n")
}

/// `jq -S .`: two-space indent, keys sorted at every level, `[]`/`{}` empty.
fn jq_sorted(v: &Value, indent: usize, out: &mut String) {
    let pad = |n: usize| " ".repeat(n);
    match v {
        Value::Object(map) if !map.is_empty() => {
            out.push_str("{\n");
            for (i, (k, val)) in map.iter().enumerate() {
                out.push_str(&pad(indent + 2));
                out.push_str(&serde_json::to_string(k).unwrap_or_default());
                out.push_str(": ");
                jq_sorted(val, indent + 2, out);
                if i + 1 < map.len() {
                    out.push(',');
                }
                out.push('\n');
            }
            out.push_str(&pad(indent));
            out.push('}');
        }
        Value::Array(items) if !items.is_empty() => {
            out.push_str("[\n");
            for (i, item) in items.iter().enumerate() {
                out.push_str(&pad(indent + 2));
                jq_sorted(item, indent + 2, out);
                if i + 1 < items.len() {
                    out.push(',');
                }
                out.push('\n');
            }
            out.push_str(&pad(indent));
            out.push(']');
        }
        Value::Object(_) => out.push_str("{}"),
        Value::Array(_) => out.push_str("[]"),
        other => out.push_str(&serde_json::to_string(other).unwrap_or_default()),
    }
}

/// `text` with one top-level member cut out, the rest byte for byte. The app
/// writes `site.json` with a two-space indent (`JSON.stringify(doc, null, 2)`),
/// so a top-level member starts at `\n  "key": ` and an object value ends at
/// the next line that is `  }` or `  },`. Refused unless the result parses
/// to the original without that member.
fn without_member(bytes: &[u8], parsed: &Map<String, Value>, key: &str) -> Result<String, Refusal> {
    let text = std::str::from_utf8(bytes).map_err(|_| Refusal::Invalid("site.json"))?;
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let opener = format!("  {}: {{", serde_json::to_string(key).unwrap_or_default());
    let start = lines
        .iter()
        .position(|l| l.trim_end_matches(['\n', '\r']) == opener)
        .ok_or(Refusal::Layout)?;
    let end = (start + 1..lines.len())
        .find(|&i| matches!(lines[i].trim_end_matches(['\n', '\r']), "  }" | "  },"))
        .ok_or(Refusal::Layout)?;
    let last = !lines[end].trim_end().ends_with(',');
    let mut kept: Vec<String> = lines[..start].iter().map(|l| (*l).to_string()).collect();
    if last {
        // The member was the last: the one before it loses its comma.
        let previous = kept.last_mut().ok_or(Refusal::Layout)?;
        let body = previous.trim_end_matches(['\n', '\r']);
        let ending = &previous[body.len()..];
        *previous = format!("{}{ending}", body.strip_suffix(',').ok_or(Refusal::Layout)?);
    }
    kept.extend(lines[end + 1..].iter().map(|l| (*l).to_string()));
    let out = kept.concat();
    let mut want = parsed.clone();
    want.remove(key);
    match serde_json::from_str::<Value>(&out) {
        Ok(Value::Object(got)) if got == want => Ok(out),
        _ => Err(Refusal::Layout),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MODULES: &str = "{\"managedBy\":\"daedalus\",\"version\":1,\n  \"modules\": {\n    \"stirling-pdf\": {\n      \"enabled\": true,\n      \"parts\": {},\n      \"settings\": {\n        \"authGroups\": [\n          \"admins\"\n        ]\n      }\n    }\n  }\n}\n";
    const NETWORK: &str = "{\"managedBy\":\"daedalus\",\"version\":1,\n  \"exits\": {\"b\": {\"vault\": \"x\"}, \"a\": {\"vault\": \"y\"}},\n  \"overrides\": {}\n}\n";

    fn site(modules: &str) -> String {
        format!(
            "{{\n  \"_generated\": \"Managed by daedalus.\",\n  \"identity\": {{\n    \"timezone\": \"UTC\"\n  }},\n  \"modules\": {modules},\n  \"github\": {{\n    \"owner\": \"alice\"\n  }}\n}}\n"
        )
    }

    /// The modules this test box declares, and the switch each runs with.
    fn switches() -> BTreeMap<String, bool> {
        [
            ("grocy", true),
            ("minecraft", true),
            ("n8n", true),
            ("stirling-pdf", true),
            ("t3code", false),
        ]
        .into_iter()
        .map(|(id, on)| (id.to_string(), on))
        .collect()
    }

    fn run(site: &str, http: &[&str]) -> Result<Option<Migrated>, Refusal> {
        let http = http.iter().map(|s| (*s).to_string()).collect();
        migrate(
            &Files {
                site: site.as_bytes(),
                modules: MODULES.as_bytes(),
                network: NETWORK.as_bytes(),
            },
            &Facts {
                http: &http,
                switches: &switches(),
            },
        )
    }

    #[test]
    fn switches_move_into_modules_json_and_leave_site_json() {
        let s = site(
            "{\n    \"enabled\": {\n      \"n8n\": false,\n      \"stirling-pdf\": true\n    },\n    \"players\": {\n      \"minecraft\": []\n    }\n  }",
        );
        let m = run(&s, &[]).unwrap().unwrap();
        assert_eq!(
            m.site,
            "{\n  \"_generated\": \"Managed by daedalus.\",\n  \"identity\": {\n    \"timezone\": \"UTC\"\n  },\n  \"github\": {\n    \"owner\": \"alice\"\n  }\n}\n"
        );
        assert_eq!(
            m.moved,
            [
                "modules.enabled.n8n",
                "modules.enabled.stirling-pdf",
                "modules.players.minecraft"
            ]
        );
        assert!(m.network.is_none(), "nothing moved into network.json");
        let modules: Value = serde_json::from_str(&m.modules).unwrap();
        assert_eq!(
            modules["modules"]["n8n"],
            serde_json::json!({"enabled": false, "parts": {}, "settings": {}})
        );
        // An empty roster moves too: while site.json named it, it won.
        assert_eq!(
            modules["modules"]["minecraft"]["settings"]["players"],
            serde_json::json!([])
        );
        // An existing entry keeps its settings; the switch is the site's.
        assert_eq!(
            modules["modules"]["stirling-pdf"]["settings"]["authGroups"][0],
            "admins"
        );
        assert!(m
            .modules
            .starts_with("{\"managedBy\":\"daedalus\",\"version\":1,\n  \"modules\": {\n"));
        // Run again on what was written: nothing left to move.
        let again = migrate(
            &Files {
                site: m.site.as_bytes(),
                modules: m.modules.as_bytes(),
                network: NETWORK.as_bytes(),
            },
            &Facts {
                http: &BTreeSet::new(),
                switches: &switches(),
            },
        );
        assert_eq!(again, Ok(None));
    }

    #[test]
    fn rosters_lists_and_labels_become_the_module_s_settings() {
        let s = site(concat!(
            "{\n    \"hiddenProjects\": {\n      \"t3code\": [\n        \"/p/a\"\n      ]\n    },\n",
            "    \"players\": {\n      \"minecraft\": [\n        {\n          \"name\": \"alice\",\n",
            "          \"uuid\": \"u\",\n          \"op\": true\n        }\n      ]\n    },\n",
            "    \"web\": {\n      \"grocy\": {\n        \"label\": \"food\",\n        \"public\": null\n",
            "      }\n    }\n  }"
        ));
        let m = run(&s, &[]).unwrap().unwrap();
        assert_eq!(
            m.moved,
            [
                "modules.web.grocy.label",
                "modules.players.minecraft",
                "modules.hiddenProjects.t3code"
            ]
        );
        let modules: Value = serde_json::from_str(&m.modules).unwrap();
        // Entries the file lacked take the switch the box runs with.
        assert_eq!(
            modules["modules"]["minecraft"],
            serde_json::json!({"enabled": true, "parts": {}, "settings": {
                "players": [{"name": "alice", "uuid": "u", "op": true}]}})
        );
        assert_eq!(
            modules["modules"]["t3code"],
            serde_json::json!({"enabled": false, "parts": {}, "settings": {"hiddenProjects": ["/p/a"]}})
        );
        assert_eq!(modules["modules"]["grocy"]["settings"]["label"], "food");
        assert!(m.network.is_none());
        assert!(!m.site.contains("\"modules\""));
    }

    #[test]
    fn the_modules_member_may_be_last() {
        let s = "{\n  \"identity\": {\n    \"timezone\": \"UTC\"\n  },\n  \"modules\": {\n    \"enabled\": {}\n  }\n}\n";
        let m = run(s, &[]).unwrap().unwrap();
        assert_eq!(
            m.site,
            "{\n  \"identity\": {\n    \"timezone\": \"UTC\"\n  }\n}\n"
        );
    }

    #[test]
    fn reach_moves_into_network_json_for_an_app_that_takes_it() {
        let s = site("{\n    \"web\": {\n      \"grocy\": {\n        \"label\": null,\n        \"public\": false\n      }\n    }\n  }");
        let m = run(&s, &["grocy"]).unwrap().unwrap();
        let net: Value = serde_json::from_str(m.network.as_deref().unwrap()).unwrap();
        assert_eq!(
            net["overrides"]["http"]["grocy"],
            serde_json::json!({"reach": "home"})
        );
        assert_eq!(
            net["exits"]["b"]["vault"], "x",
            "the rest of the file is kept"
        );
        assert_eq!(m.moved, ["modules.web.grocy.public"]);
    }

    #[test]
    fn a_value_with_no_destination_is_refused_by_path() {
        // A module the box does not declare has no settings to take it.
        let roster = site("{\n    \"players\": {\n      \"factorio\": [\n        {\n          \"name\": \"alice\"\n        }\n      ]\n    }\n  }");
        assert_eq!(
            run(&roster, &[]),
            Err(Refusal::NoDestination("modules.players.factorio".into()))
        );
        // A webApp that is not a module's own id.
        let label = site("{\n    \"web\": {\n      \"grafana\": {\n        \"label\": \"charts\"\n      }\n    }\n  }");
        assert_eq!(
            run(&label, &["grafana"]),
            Err(Refusal::NoDestination("modules.web.grafana.label".into()))
        );
        let reach = site(
            "{\n    \"web\": {\n      \"grocy\": {\n        \"public\": true\n      }\n    }\n  }",
        );
        assert_eq!(
            run(&reach, &[]),
            Err(Refusal::NoDestination("modules.web.grocy.public".into()))
        );
        let unknown = site("{\n    \"colours\": {}\n  }");
        assert_eq!(
            run(&unknown, &[]),
            Err(Refusal::Unknown("modules.colours".into()))
        );
    }

    #[test]
    fn a_site_json_in_another_layout_is_refused() {
        let s = "{\"identity\":{},\"modules\":{\"enabled\":{}}}";
        assert_eq!(run(s, &[]), Err(Refusal::Layout));
        assert_eq!(run("{\"identity\":{}}", &[]), Ok(None));
        let broken =
            "{\n  \"modules\": {\n    \"enabled\": {\n      \"n8n\": \"yes\"\n    }\n  }\n}\n";
        assert_eq!(run(broken, &[]), Err(Refusal::Invalid("site.json")));
    }
}
