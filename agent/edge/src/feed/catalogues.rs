//! The two games' public catalogues, read for the controller's game pages
//! (wave 6.3.2) as Node reads them, and handed over as the few facts the
//! pages use, never the datasets whole:
//!
//! - League: `worthOf()` (`app/src/core/league/catalogue.ts`), Data Dragon's
//!   item list for a client patch, as each purchasable Summoner's Rift
//!   item's full cost (`parseCatalogue`, `lib/league/items.ts`).
use serde_json::{json, Map, Value};

pub(super) const DDRAGON: &str = "https://ddragon.leagueoflegends.com";

/// `versionOf`'s list: Data Dragon's versions, its strings only. None when
/// the answer is not a list (Node's `null`, which it does not count as a
/// failure).
pub(super) fn versions(bytes: &[u8]) -> Result<Option<Vec<String>>, ()> {
    let v: Value = serde_json::from_slice(bytes).map_err(|_| ())?;
    Ok(v.as_array().map(|list| {
        list.iter()
            .filter_map(|x| x.as_str().map(str::to_owned))
            .collect()
    }))
}

/// The version for a client patch ("16.23" → "16.23.1"); the newest without one.
pub(super) fn version_of(list: &[String], patch: Option<&str>) -> Option<String> {
    patch
        .and_then(|p| list.iter().find(|v| v.starts_with(&format!("{p}."))))
        .or_else(|| list.first())
        .cloned()
}

/// JavaScript's `Number(key)` for an object key, when finite.
fn js_number(key: &str) -> Option<f64> {
    let t = key.trim();
    let n = if t.is_empty() {
        0.0
    } else if t
        .bytes()
        .all(|b| b.is_ascii_digit() || b"+-.eE".contains(&b))
    {
        t.parse::<f64>().ok()?
    } else {
        return None;
    };
    n.is_finite().then_some(n)
}

/// `Number(x)` for what an item's `from` and `into` lists hold.
fn js_value_number(x: &Value) -> Option<f64> {
    match x {
        Value::Null => Some(0.0),
        Value::Bool(b) => Some(f64::from(u8::from(*b))),
        Value::Number(n) => n.as_f64(),
        Value::String(s) => js_number(s),
        Value::Array(a) if a.is_empty() => Some(0.0),
        Value::Array(a) if a.len() == 1 && !a[0].is_object() && !a[0].is_array() => match &a[0] {
            Value::Null => Some(0.0),
            Value::Bool(_) => None,
            v => js_value_number(v),
        },
        _ => None,
    }
    .filter(|n| n.is_finite())
}

/// `ids(v)`: an array's members as finite numbers.
fn ids(v: Option<&Value>) -> Value {
    match v {
        Some(Value::Array(a)) => Value::Array(
            a.iter()
                .filter_map(js_value_number)
                .map(|n| json!(n))
                .collect(),
        ),
        _ => json!([]),
    }
}

/// `it.name.replace(/<[^>]+>/g, '')`.
fn untagged(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut rest = name;
    while let Some(i) = rest.find('<') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        match after.find('>') {
            Some(j) if j > 0 => rest = &after[j + 1..],
            _ => {
                out.push('<');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// `Object.entries(data)`'s order: the keys that are array indices first,
/// ascending, then the rest (here in the map's own order).
fn js_entries(data: &Map<String, Value>) -> Vec<(&String, &Value)> {
    let index = |k: &str| {
        k.parse::<u32>()
            .ok()
            .filter(|n| *n != u32::MAX && n.to_string() == k)
    };
    let mut indices: Vec<_> = data
        .iter()
        .filter_map(|e| index(e.0).map(|n| (n, e)))
        .collect();
    indices.sort_by_key(|(n, _)| *n);
    indices
        .into_iter()
        .map(|(_, e)| e)
        .chain(data.iter().filter(|e| index(e.0).is_none()))
        .collect()
}

/// `parseCatalogue(json)`: the totals, `[[id, total], …]`, which the pages'
/// prices read, and the items whole, `[[id, name, total, from, into, tags],
/// …]`, which the League tools' shop sums read, both in the catalogue's
/// order. None when no item qualifies (Node then answers without a
/// catalogue).
pub(super) fn catalogue(bytes: &[u8]) -> Result<Option<(Value, Value)>, ()> {
    let v: Value = serde_json::from_slice(bytes).map_err(|_| ())?;
    let mut out: Vec<(f64, Value)> = vec![];
    if let Some(data) = v.get("data").and_then(Value::as_object) {
        for (key, it) in js_entries(data) {
            let Some(id) = js_number(key) else { continue };
            let gold = it.get("gold");
            let purchasable = gold.and_then(|g| g.get("purchasable")) == Some(&Value::Bool(true));
            let rift = it.get("maps").and_then(|m| m.get("11")) == Some(&Value::Bool(true));
            let name = it.get("name").and_then(Value::as_str);
            let total = gold.and_then(|g| g.get("total")).filter(|t| t.is_number());
            if let (true, true, Some(name), Some(total)) = (purchasable, rift, name, total) {
                let tags = match it.get("tags") {
                    Some(Value::Array(t)) => {
                        Value::Array(t.iter().filter(|t| t.is_string()).cloned().collect())
                    }
                    _ => json!([]),
                };
                let item = json!([
                    id,
                    untagged(name),
                    total,
                    ids(it.get("from")),
                    ids(it.get("into")),
                    tags
                ]);
                // A Map keeps a key's first place and its last value.
                match out.iter_mut().find(|(i, _)| *i == id) {
                    Some(slot) => slot.1 = item,
                    None => out.push((id, item)),
                }
            }
        }
    }
    if out.is_empty() {
        return Ok(None);
    }
    let totals = out.iter().map(|(id, it)| json!([id, it[2]])).collect();
    let items = out.into_iter().map(|(_, it)| it).collect();
    Ok(Some((Value::Array(totals), Value::Array(items))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shop_keeps_purchasable_rift_items_only() {
        let body = br#"{"data":{
            "1001":{"name":"Boots","gold":{"purchasable":true,"total":300},"maps":{"11":true}},
            "1002":{"name":"Hidden","gold":{"purchasable":false,"total":1},"maps":{"11":true}},
            "1003":{"name":"Arena","gold":{"purchasable":true,"total":1},"maps":{"11":false}},
            "x":{"name":"Bad","gold":{"purchasable":true,"total":1},"maps":{"11":true}},
            "3006":{"name":"<b>Greaves</b>","gold":{"purchasable":true,"total":1100},"maps":{"11":true}}
        }}"#;
        let (totals, items) = catalogue(body).unwrap().unwrap();
        assert_eq!(totals, json!([[1001.0, 300], [3006.0, 1100]]));
        assert_eq!(
            items,
            json!([
                [1001.0, "Boots", 300, [], [], []],
                [3006.0, "Greaves", 1100, [], [], []]
            ])
        );
        assert_eq!(catalogue(br#"{"data":{}}"#).unwrap(), None);
        assert!(catalogue(b"<html>").is_err());
        // The ids in numeric order (Object.entries), recipes as numbers,
        // tags strings only.
        let body = br#"{"data":{
            "3020":{"name":"Sorc","gold":{"purchasable":true,"total":1100},"maps":{"11":true},
                    "from":["1001","x",1052],"into":[],"tags":["Boots",7]},
            "222":{"name":"a<br>b <i","gold":{"purchasable":true,"total":5},"maps":{"11":true}}
        }}"#;
        let (_, items) = catalogue(body).unwrap().unwrap();
        assert_eq!(
            items,
            json!([
                [222.0, "ab <i", 5, [], [], []],
                [3020.0, "Sorc", 1100, [1001.0, 1052.0], [], ["Boots"]]
            ])
        );
        let list = vec!["16.24.1".to_owned(), "16.23.1".to_owned()];
        assert_eq!(version_of(&list, Some("16.23")).as_deref(), Some("16.23.1"));
        assert_eq!(version_of(&list, None).as_deref(), Some("16.24.1"));
        assert_eq!(version_of(&list, Some("9.1")).as_deref(), Some("16.24.1"));
    }
}
