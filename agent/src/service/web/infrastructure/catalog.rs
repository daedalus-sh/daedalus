//! The catalog (wave 6.6.6): every app, connector and package this box can
//! run, on or off, with what each needs, the setup the operator does by hand
//! and what removing it keeps, read from the host's `catalog` export
//! (nix/lib/manifest/catalog-view.nix). Reads only: installing and removing
//! are the module switch that already exists (modules.set_module_enabled),
//! into the draft, landed by Apply.
//!
//! A setup step says whether the vault file it returns is there, never what
//! it holds. Anything that is not the table this version knows (another
//! domain or version, an unknown field) is a failure, never a partial page.

use super::super::operations::{ignored, input, output, read_bounded, Context, OpError, Reply};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::{future::Future, pin::Pin};

const LIMIT: u64 = 2 * 1024 * 1024;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Export {
    domain: String,
    schema_version: u32,
    data: Data,
}

#[derive(Deserialize, Serialize, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
struct Data {
    entries: BTreeMap<String, Entry>,
}

/// One need, and whether this box meets it now: `met` is null for a
/// capability, which a machine offers and the box cannot see from here.
#[derive(Deserialize, Serialize, Debug, PartialEq, Eq, Clone)]
#[serde(deny_unknown_fields)]
struct Need {
    need: String,
    kind: String,
    target: String,
    by: Option<String>,
    candidates: Vec<String>,
    missing: String,
    reason: String,
    met: Option<bool>,
}

/// One setup step, in order. `state`: `provided` or `missing` for a step
/// that returns a vault file, `manual` for one the box cannot check.
#[derive(Deserialize, Serialize, Debug, PartialEq, Clone)]
#[serde(deny_unknown_fields)]
struct Step {
    id: String,
    text: String,
    url: Option<String>,
    values: BTreeMap<String, Value>,
    slot: Option<String>,
    verify: Option<String>,
    state: String,
}

#[derive(Deserialize, Serialize, Debug, PartialEq, Eq, Clone)]
#[serde(deny_unknown_fields)]
struct Impact {
    runs: Vec<String>,
    units: Vec<String>,
}

/// What removing it keeps (spec 2: uninstall retains persistent resources).
#[derive(Deserialize, Serialize, Debug, PartialEq, Eq, Clone)]
#[serde(deny_unknown_fields)]
struct Retained {
    state: Vec<String>,
    databases: Vec<String>,
    slots: Vec<String>,
}

#[derive(Deserialize, Serialize, Debug, PartialEq, Clone)]
#[serde(deny_unknown_fields)]
struct Entry {
    name: String,
    icon: String,
    kind: String,
    form: String,
    enabled: bool,
    needs: Vec<Need>,
    setup: Vec<Step>,
    parts: Vec<String>,
    impact: Impact,
    retained: Retained,
}

#[derive(Serialize)]
struct ListOut<'a> {
    entries: &'a BTreeMap<String, Entry>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StepsIn {
    module: String,
}

#[derive(Serialize)]
struct StepsOut<'a> {
    module: &'a str,
    name: &'a str,
    enabled: bool,
    setup: &'a [Step],
    needs: &'a [Need],
    retained: &'a Retained,
}

/// The first step still to do of each thing that is on and waits for a file:
/// its id, its name and the step. One nobody can check is not asked for again.
pub(in super::super) async fn unfinished(ctx: &Context) -> Option<Vec<(String, String, String)>> {
    Some(still_to_do(read(ctx).await.ok()?))
}
fn still_to_do(data: Data) -> Vec<(String, String, String)> {
    let on = data.entries.into_iter().filter(|(_, e)| e.enabled);
    on.filter_map(|(id, e)| {
        let step = e.setup.into_iter().find(|s| s.state == "missing")?;
        Some((id, e.name, step.text))
    })
    .collect()
}

async fn read(ctx: &Context) -> Result<Data, OpError> {
    let path = ctx
        .export
        .as_ref()
        .ok_or(OpError::Failed)?
        .join("catalog.json");
    parse(&read_bounded(&path, LIMIT).await.ok_or(OpError::Failed)?)
}

fn parse(bytes: &[u8]) -> Result<Data, OpError> {
    let export: Export = serde_json::from_slice(bytes).map_err(|_| OpError::Failed)?;
    if export.domain != "catalog" || export.schema_version != 1 {
        return Err(OpError::Failed);
    }
    Ok(export.data)
}

/// `setup.steps`: one entry's steps, needs and what removal keeps. A module
/// the catalog does not list is a failure, as an unknown id is in Node.
fn steps<'a>(data: &'a Data, module: &'a str) -> Result<StepsOut<'a>, OpError> {
    let e = data.entries.get(module).ok_or(OpError::Failed)?;
    Ok(StepsOut {
        module,
        name: &e.name,
        enabled: e.enabled,
        setup: &e.setup,
        needs: &e.needs,
        retained: &e.retained,
    })
}

pub(in super::super) fn list_entry(
    ctx: &Context,
    input: Value,
) -> Pin<Box<dyn Future<Output = Reply> + Send + '_>> {
    Box::pin(async move {
        ignored(input);
        let data = read(ctx).await?;
        output(&ListOut {
            entries: &data.entries,
        })
    })
}

pub(in super::super) fn steps_entry(
    ctx: &Context,
    value: Value,
) -> Pin<Box<dyn Future<Output = Reply> + Send + '_>> {
    Box::pin(async move {
        let asked: StepsIn = input(value)?;
        let data = read(ctx).await?;
        output(&steps(&data, &asked.module)?)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn export(data: Value) -> Vec<u8> {
        serde_json::to_vec(&json!({"domain": "catalog", "schemaVersion": 1, "data": data})).unwrap()
    }

    fn sample() -> Value {
        json!({"entries": {
            "tracker-mcp": {
                "name": "Tracker", "icon": "tracker", "kind": "feature", "form": "connector",
                "enabled": true,
                "needs": [{"need": "litellm", "kind": "module", "target": "litellm",
                    "by": "litellm", "candidates": ["litellm"], "missing": "block", "reason": "Served through the gateway.",
                    "met": true}],
                "setup": [{"id": "key", "text": "Create an API key in Tracker.",
                    "url": "https://tracker.example.com/settings/api", "values": {},
                    "slot": "env.sops", "verify": null, "state": "provided"}],
                "parts": [],
                "impact": {"runs": ["tracker-mcp"], "units": []},
                "retained": {"state": [], "databases": [], "slots": ["env.sops"]}
            },
            "myspeed": {
                "name": "MySpeed", "icon": "myspeed", "kind": "app", "form": "app",
                "enabled": false, "needs": [],
                "setup": [{"id": "schedule", "text": "Move the test off the hour.",
                    "url": null, "values": {"cron": "7 * * * *"}, "slot": null,
                    "verify": "The minute is not 0.", "state": "manual"}],
                "parts": [],
                "impact": {"runs": ["myspeed"], "units": []},
                "retained": {"state": ["myspeed"], "databases": [], "slots": []}
            }
        }})
    }

    #[test]
    fn lists_every_entry_with_its_setup() {
        let data = parse(&export(sample())).unwrap();
        assert_eq!(data.entries.len(), 2);
        let out = serde_json::to_value(ListOut {
            entries: &data.entries,
        })
        .unwrap();
        assert_eq!(
            out["entries"]["tracker-mcp"]["setup"][0]["state"],
            json!("provided")
        );
        assert_eq!(out["entries"]["myspeed"]["setup"][0]["url"], Value::Null);
        assert_eq!(
            out["entries"]["myspeed"]["retained"]["state"],
            json!(["myspeed"])
        );
    }

    #[test]
    fn one_entrys_steps_and_an_unknown_one() {
        let data = parse(&export(sample())).unwrap();
        let out = serde_json::to_value(steps(&data, "myspeed").unwrap()).unwrap();
        assert_eq!(out["module"], "myspeed");
        assert!(!out["enabled"].as_bool().unwrap());
        assert_eq!(out["setup"][0]["values"]["cron"], "7 * * * *");
        assert!(out.get("impact").is_none());
        assert!(steps(&data, "nope").is_err());
        assert!(input::<StepsIn>(json!({"module": "x", "other": 1})).is_err());
    }

    #[test]
    fn only_a_missing_file_of_what_is_on_is_still_to_do() {
        let mut v = sample();
        let left = |v: &Value| still_to_do(parse(&export(v.clone())).unwrap());
        assert!(left(&v).is_empty());
        v["entries"]["tracker-mcp"]["setup"][0]["state"] = json!("missing");
        v["entries"]["myspeed"]["setup"][0]["state"] = json!("missing");
        let got = left(&v);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].1, "Tracker");
    }

    #[test]
    fn refuses_another_table() {
        let mut other = sample();
        other["entries"]["myspeed"]["setup"][0]["value"] = json!("secret");
        assert!(parse(&export(other)).is_err());
        let mut v: Value = serde_json::from_slice(&export(sample())).unwrap();
        v["schemaVersion"] = json!(2);
        assert!(parse(&serde_json::to_vec(&v).unwrap()).is_err());
        v["schemaVersion"] = json!(1);
        v["domain"] = json!("infrastructure");
        assert!(parse(&serde_json::to_vec(&v).unwrap()).is_err());
    }
}
