//! JSON that keeps its key order, for the files whose bytes matter
//! (site/apps.json). The workspace's serde_json sorts object keys, and turning
//! on its `preserve_order` would change every other crate's output, so the
//! few values that must round-trip as written use this instead.

use std::fmt::Write as _;

use serde::de::{Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};
use serde::ser::{Serialize, SerializeMap, SerializeSeq, Serializer};
use serde_json::{Number, Value};

use crate::js;

#[derive(Clone, Debug, PartialEq)]
pub enum OJson {
    Null,
    Bool(bool),
    Number(Number),
    String(String),
    Array(Vec<OJson>),
    Object(Vec<(String, OJson)>),
}

impl OJson {
    pub fn obj(pairs: Vec<(&str, OJson)>) -> Self {
        OJson::Object(pairs.into_iter().map(|(k, v)| (k.to_owned(), v)).collect())
    }

    pub fn str(s: impl Into<String>) -> Self {
        OJson::String(s.into())
    }

    pub fn opt_str(s: Option<&str>) -> Self {
        s.map_or(OJson::Null, OJson::str)
    }

    pub fn int(n: i64) -> Self {
        OJson::Number(n.into())
    }

    pub fn get(&self, key: &str) -> Option<&OJson> {
        match self {
            OJson::Object(p) => p.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    /// The order-free value, for comparisons and for the sorted answers.
    pub fn value(&self) -> Value {
        match self {
            OJson::Null => Value::Null,
            OJson::Bool(b) => Value::Bool(*b),
            OJson::Number(n) => Value::Number(n.clone()),
            OJson::String(s) => Value::String(s.clone()),
            OJson::Array(a) => Value::Array(a.iter().map(OJson::value).collect()),
            OJson::Object(p) => {
                Value::Object(p.iter().map(|(k, v)| (k.clone(), v.value())).collect())
            }
        }
    }

    /// `JSON.stringify(v, null, 2)`.
    pub fn pretty(&self) -> String {
        let mut out = String::new();
        self.write(&mut out, 0);
        out
    }

    /// `JSON.stringify(v)`: what a server function's reply carries.
    pub fn compact(&self) -> String {
        let mut out = String::new();
        self.write_compact(&mut out);
        out
    }

    fn write_compact(&self, out: &mut String) {
        match self {
            OJson::Null => out.push_str("null"),
            OJson::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            OJson::Number(n) => out.push_str(&number(n)),
            OJson::String(s) => out.push_str(&quote(s)),
            OJson::Array(a) => {
                out.push('[');
                for (i, v) in a.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    v.write_compact(out);
                }
                out.push(']');
            }
            OJson::Object(p) => {
                out.push('{');
                for (i, (k, v)) in p.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    out.push_str(&quote(k));
                    out.push(':');
                    v.write_compact(out);
                }
                out.push('}');
            }
        }
    }

    fn write(&self, out: &mut String, depth: usize) {
        let pad = |out: &mut String, d: usize| {
            out.push('\n');
            out.extend(std::iter::repeat_n("  ", d));
        };
        match self {
            OJson::Null => out.push_str("null"),
            OJson::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            OJson::Number(n) => out.push_str(&number(n)),
            OJson::String(s) => out.push_str(&quote(s)),
            OJson::Array(a) if a.is_empty() => out.push_str("[]"),
            OJson::Object(p) if p.is_empty() => out.push_str("{}"),
            OJson::Array(a) => {
                out.push('[');
                for (i, v) in a.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    pad(out, depth + 1);
                    v.write(out, depth + 1);
                }
                pad(out, depth);
                out.push(']');
            }
            OJson::Object(p) => {
                out.push('{');
                for (i, (k, v)) in p.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    pad(out, depth + 1);
                    out.push_str(&quote(k));
                    out.push_str(": ");
                    v.write(out, depth + 1);
                }
                pad(out, depth);
                out.push('}');
            }
        }
    }
}

impl From<&Value> for OJson {
    /// Sorted keys, as serde_json holds them.
    fn from(v: &Value) -> Self {
        match v {
            Value::Null => OJson::Null,
            Value::Bool(b) => OJson::Bool(*b),
            Value::Number(n) => OJson::Number(n.clone()),
            Value::String(s) => OJson::String(s.clone()),
            Value::Array(a) => OJson::Array(a.iter().map(OJson::from).collect()),
            Value::Object(o) => {
                OJson::Object(o.iter().map(|(k, v)| (k.clone(), v.into())).collect())
            }
        }
    }
}

/// A number as JavaScript writes it: integers bare, floats by `String(n)`.
fn number(n: &Number) -> String {
    if n.is_f64() {
        js::number(n.as_f64().unwrap_or(0.0))
    } else {
        n.to_string()
    }
}

/// `JSON.stringify` of a string.
pub fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

impl Serialize for OJson {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            OJson::Null => s.serialize_unit(),
            OJson::Bool(b) => s.serialize_bool(*b),
            OJson::Number(n) => n.serialize(s),
            OJson::String(v) => s.serialize_str(v),
            OJson::Array(a) => {
                let mut seq = s.serialize_seq(Some(a.len()))?;
                for v in a {
                    seq.serialize_element(v)?;
                }
                seq.end()
            }
            OJson::Object(p) => {
                let mut map = s.serialize_map(Some(p.len()))?;
                for (k, v) in p {
                    map.serialize_entry(k, v)?;
                }
                map.end()
            }
        }
    }
}

impl<'de> Deserialize<'de> for OJson {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = OJson;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("JSON")
            }
            fn visit_unit<E>(self) -> Result<OJson, E> {
                Ok(OJson::Null)
            }
            fn visit_none<E>(self) -> Result<OJson, E> {
                Ok(OJson::Null)
            }
            fn visit_bool<E>(self, b: bool) -> Result<OJson, E> {
                Ok(OJson::Bool(b))
            }
            fn visit_i64<E>(self, n: i64) -> Result<OJson, E> {
                Ok(OJson::Number(n.into()))
            }
            fn visit_u64<E>(self, n: u64) -> Result<OJson, E> {
                Ok(OJson::Number(n.into()))
            }
            fn visit_f64<E>(self, n: f64) -> Result<OJson, E> {
                Ok(Number::from_f64(n).map_or(OJson::Null, OJson::Number))
            }
            fn visit_str<E>(self, s: &str) -> Result<OJson, E> {
                Ok(OJson::String(s.to_owned()))
            }
            fn visit_string<E>(self, s: String) -> Result<OJson, E> {
                Ok(OJson::String(s))
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut a: A) -> Result<OJson, A::Error> {
                let mut out = Vec::new();
                while let Some(v) = a.next_element()? {
                    out.push(v);
                }
                Ok(OJson::Array(out))
            }
            fn visit_map<A: MapAccess<'de>>(self, mut a: A) -> Result<OJson, A::Error> {
                let mut out: Vec<(String, OJson)> = Vec::new();
                while let Some((k, v)) = a.next_entry::<String, OJson>()? {
                    // JSON.parse keeps the first position and the last value.
                    match out.iter_mut().find(|(x, _)| *x == k) {
                        Some(slot) => slot.1 = v,
                        None => out.push((k, v)),
                    }
                }
                Ok(OJson::Object(out))
            }
        }
        d.deserialize_any(V)
    }
}

/// An object's keys in the order Postgres jsonb keeps them, and so the
/// order Node reads a jsonb column back in: shortest first, then bytewise.
pub fn jsonb_keys(m: &serde_json::Map<String, Value>) -> Vec<&String> {
    let mut keys: Vec<&String> = m.keys().collect();
    keys.sort_by(|a, b| a.len().cmp(&b.len()).then_with(|| a.cmp(b)));
    keys
}

impl OJson {
    /// A value as Node reads it back from a jsonb column: every object's
    /// keys in [`jsonb_keys`] order.
    pub fn jsonb(v: &Value) -> Self {
        match v {
            Value::Array(a) => OJson::Array(a.iter().map(OJson::jsonb).collect()),
            Value::Object(o) => OJson::Object(
                jsonb_keys(o)
                    .into_iter()
                    .map(|k| (k.clone(), OJson::jsonb(&o[k])))
                    .collect(),
            ),
            other => OJson::from(other),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_writes_what_json_stringify_writes() {
        let v: OJson = serde_json::from_str(
            r#"{"b":1,"a":[],"c":{},"d":[1.5,"x\u0001"],"e":{"z":null,"y":true}}"#,
        )
        .unwrap();
        assert_eq!(
            v.pretty(),
            "{\n  \"b\": 1,\n  \"a\": [],\n  \"c\": {},\n  \"d\": [\n    1.5,\n    \"x\\u0001\"\n  ],\n  \"e\": {\n    \"z\": null,\n    \"y\": true\n  }\n}"
        );
        assert_eq!(
            serde_json::to_string(&v).unwrap(),
            r#"{"b":1,"a":[],"c":{},"d":[1.5,"x\u0001"],"e":{"z":null,"y":true}}"#
        );
    }
}
