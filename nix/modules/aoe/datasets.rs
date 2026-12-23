//! The public names of the game's ids: SiegeEngineers' reference data, tech
//! tree and its English strings, as the tables the reads look ids up in.
//! Compiled into the edge by its line in agent/edge/src/feed/datasets.rs.
use super::{Ask, Datasets, Get, Read, RETRY};
use serde_json::{json, Map, Value};

const URLS: [&str; 3] = [
        "https://raw.githubusercontent.com/SiegeEngineers/aoc-reference-data/master/data/datasets/100.json",
        "https://raw.githubusercontent.com/SiegeEngineers/aoe2techtree/master/data/data.json",
        "https://raw.githubusercontent.com/SiegeEngineers/aoe2techtree/master/data/locales/en/strings.json",
];

pub(super) const DATASETS: Datasets = Datasets {
    id: "aoe",
    hosts: &[],
    within: 25,
    read: |_: &Ask, get: Get| {
        let bodies = URLS.map(get);
        Some(read(bodies.each_ref().map(Option::as_deref)))
    },
};

/// `text(v)`: a string, or an object's string `name`.
fn text(v: &Value) -> Option<&str> {
    match v {
        Value::String(s) => Some(s),
        Value::Object(o) => o.get("name").and_then(Value::as_str),
        _ => None,
    }
}

fn section<'a>(v: &'a Value, key: &str) -> Option<&'a Map<String, Value>> {
    v.get(key).and_then(Value::as_object)
}

/// `{id: name}` of one of the reference data's sections.
fn named(reference: &Value, key: &str) -> Value {
    let mut out = Map::new();
    for (id, v) in section(reference, key).into_iter().flatten() {
        if let Some(t) = text(v) {
            out.insert(id.clone(), Value::String(t.to_owned()));
        }
    }
    Value::Object(out)
}

fn finite(v: Option<&Value>) -> f64 {
    v.and_then(Value::as_f64)
        .filter(|n| n.is_finite())
        .unwrap_or(0.0)
}

/// JavaScript's `String(n)` for the tree's string ids.
fn js_key(n: f64) -> Option<String> {
    (n.fract() == 0.0 && n.abs() < 1e21).then(|| format!("{n:.0}"))
}

/// One of the tree's groups: `{id: [name | null, food, wood, gold, stone, seconds]}`.
fn group(tree: &Value, key: &str, strings: &Value, tech: bool) -> Value {
    let mut out = Map::new();
    let rows = tree.get("data").and_then(|d| section(d, key));
    for (id, row) in rows.into_iter().flatten() {
        let name = row
            .get("LanguageNameId")
            .and_then(Value::as_f64)
            .and_then(|sid| js_key(sid + 9000.0))
            .and_then(|k| strings.get(&k).and_then(text).map(str::to_owned));
        let c = row.get("Cost");
        let at = |k: &str| finite(c.and_then(|c| c.get(k)));
        let secs = finite(row.get(if tech { "ResearchTime" } else { "TrainTime" }));
        out.insert(
            id.clone(),
            json!([name, at("Food"), at("Wood"), at("Gold"), at("Stone"), secs]),
        );
    }
    Value::Object(out)
}

/// The tables, with any of the three missing; whole, and kept for a day,
/// when the reference data and the tree both answered.
fn read(bodies: [Option<&[u8]>; 3]) -> Read {
    let parsed = |i: usize| -> Option<Value> { serde_json::from_slice(bodies[i]?).ok() };
    let (reference, tree) = (parsed(0), parsed(1));
    let whole = reference.is_some() && tree.is_some();
    let any = reference.is_some() || tree.is_some();
    let (reference, tree) = (reference.unwrap_or_default(), tree.unwrap_or_default());
    let strings = parsed(2).unwrap_or_default();
    let mut terrain = Map::new();
    for (id, v) in section(&reference, "terrain").into_iter().flatten() {
        let level = v.get("colors").and_then(|c| c.get("level"));
        if let Some(level) = level.and_then(Value::as_str) {
            terrain.insert(id.clone(), Value::String(level.to_owned()));
        }
    }
    let tables = json!({
        "whole": whole,
        "objects": named(&reference, "objects"),
        "techs": named(&reference, "technologies"),
        "civs": named(&reference, "civilizations"),
        "maps": named(&reference, "maps"),
        "terrain": terrain,
        "unit": group(&tree, "Unit", &strings, false),
        "building": group(&tree, "Building", &strings, false),
        "tech": group(&tree, "Tech", &strings, true),
    });
    Read {
        keep: if whole { 24 * 60 * 60 } else { RETRY },
        tables: any.then_some(tables),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tree_names_what_the_reference_has_not_caught_up_with() {
        let reference = br##"{"objects":{"4":"Archer","5":{"name":"Hand Cannoneer"}},
            "technologies":{"22":"Loom"},"civilizations":{"1":"Britons"},
            "maps":{"9":"Arabia"},"terrain":{"0":{"colors":{"level":"#339727"}}}}"##;
        let tree = br#"{"data":{"Unit":{"1790":{"LanguageNameId":5001,"Cost":{"Food":60,"Gold":20},"TrainTime":12}},
            "Building":{},"Tech":{"906":{"LanguageNameId":7,"Cost":{"Wood":100},"ResearchTime":30}}}}"#;
        let strings = br#"{"14001":"New Unit","9007":"New Tech"}"#;
        let v = read([Some(reference), Some(tree), Some(strings)])
            .tables
            .unwrap();
        assert_eq!(v["whole"], json!(true));
        assert_eq!(v["objects"], json!({"4":"Archer","5":"Hand Cannoneer"}));
        assert_eq!(
            v["unit"]["1790"],
            json!(["New Unit", 60.0, 0.0, 20.0, 0.0, 12.0])
        );
        assert_eq!(
            v["tech"]["906"],
            json!(["New Tech", 0.0, 100.0, 0.0, 0.0, 30.0])
        );
        assert_eq!(v["terrain"], json!({"0":"#339727"}));
        let half = read([None, Some(tree), None]).tables.unwrap();
        assert_eq!(half["whole"], json!(false));
        assert_eq!(half["unit"]["1790"][0], Value::Null);
    }

    /// The datasets of the controller's fixture (controller/fixtures/reads.json), whose
    /// tables the Age of Empires reads answer from as Node's
    /// `parseNames` does: the reader makes the same tables of them.
    #[test]
    fn the_tables_are_the_ones_the_controller_is_tested_with() {
        fn numbers(v: Value) -> Value {
            match v {
                Value::Number(n) => json!(n.as_f64()),
                Value::Array(a) => Value::Array(a.into_iter().map(numbers).collect()),
                Value::Object(o) => {
                    Value::Object(o.into_iter().map(|(k, v)| (k, numbers(v))).collect())
                }
                other => other,
            }
        }
        let f: Value =
            serde_json::from_str(include_str!("controller/fixtures/reads.json")).unwrap();
        let [reference, tree, strings] =
            [0, 1, 2].map(|i| serde_json::to_vec(&f["datasets"][i]).unwrap());
        assert_eq!(
            numbers(
                read([Some(&reference), Some(&tree), Some(&strings)])
                    .tables
                    .unwrap()
            ),
            numbers(f["tables"].clone())
        );
    }
}
