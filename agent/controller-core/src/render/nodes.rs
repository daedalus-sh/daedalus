//! Comparison only. Input is the already resolved NodeForFile array from
//! nodesForFile (approved non-mobile machines, policy labels and ports).
//! Never use a committed file as enrollment or provider authority.
use super::{encode, ordered};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    num::NonZeroU16,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Document {
    schema_version: u8,
    nodes: Vec<Node>,
    // The public example file includes a human-readable annotation.
    #[serde(rename = "_why")]
    _why: Option<String>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Node {
    id: String,
    name: String,
    os: String,
    #[serde(default, serialize_with = "ordered", deserialize_with = "providers")]
    providers: BTreeMap<String, Provider>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Provider {
    port: NonZeroU16,
}

// Avoid last-key-wins when an old file lists the same provider twice.
fn providers<'de, D: serde::Deserializer<'de>>(
    input: D,
) -> Result<BTreeMap<String, Provider>, D::Error> {
    struct Ports;
    impl<'de> serde::de::Visitor<'de> for Ports {
        type Value = BTreeMap<String, Provider>;

        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("a map of unique provider names to ports")
        }

        fn visit_map<A: serde::de::MapAccess<'de>>(
            self,
            mut map: A,
        ) -> Result<Self::Value, A::Error> {
            let mut entries = BTreeMap::new();
            while let Some((name, value)) = map.next_entry::<String, Provider>()? {
                if entries.insert(name, value).is_some() {
                    return Err(serde::de::Error::custom("duplicate provider"));
                }
            }
            Ok(entries)
        }
    }
    input.deserialize_map(Ports)
}

fn label(s: &str) -> bool {
    (1..=32).contains(&s.len())
        && !s.starts_with('-')
        && !s.ends_with('-')
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

impl Document {
    fn valid(&self) -> bool {
        let mut ids = BTreeSet::new();
        let mut names = BTreeSet::new();
        self.schema_version == 1
            && self.nodes.iter().all(|n| {
                n.id.len() == 16
                    && n.id
                        .bytes()
                        .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
                    && ids.insert(&n.id)
                    && label(&n.name)
                    && names.insert(&n.name)
                    && matches!(n.os.as_str(), "linux" | "windows" | "macos")
                    && n.providers.keys().all(|k| label(k))
            })
    }

    fn desired(rows: &Value) -> Option<Self> {
        let mut nodes = Vec::new();
        for row in rows.as_array()? {
            let mut providers = BTreeMap::new();
            for (kind, policy) in row["providers"].as_object()? {
                if policy["offer"].as_bool()? {
                    let port = NonZeroU16::new(policy["port"].as_u64()?.try_into().ok()?)?;
                    providers.insert(kind.clone(), Provider { port });
                }
            }
            nodes.push(Node {
                id: row["id"].as_str()?.into(),
                name: row["name"].as_str()?.into(),
                os: row["os"].as_str()?.into(),
                providers,
            });
        }
        let doc = Self {
            schema_version: 1,
            nodes,
            _why: None,
        };
        doc.valid().then_some(doc)
    }

    fn bytes(&self) -> Option<Vec<u8>> {
        // Preview follows the supplied order. Only bytes are sorted by ID.
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct File<'a> {
            schema_version: u8,
            nodes: Vec<&'a Node>,
        }
        let mut nodes: Vec<_> = self.nodes.iter().collect();
        nodes.sort_unstable_by_key(|n| &n.id);
        encode(&File {
            schema_version: 1,
            nodes,
        })
    }
}

pub fn render(rows: &Value) -> Option<Vec<u8>> {
    Document::desired(rows)?.bytes()
}

#[derive(Debug, Serialize)]
pub struct Preview {
    pub text: String,
    pub changed: bool,
    pub fields: Vec<String>,
}

/// Only pass None for a confirmed absent file. Any read error must block
/// the caller. A rejected input yields no replacement bytes, even on an
/// unrelated Apply.
pub fn preview(rows: &Value, committed: Option<&[u8]>) -> Option<Preview> {
    compare(rows, committed).ok()
}

/// Separate bad resolved inputs (no comparison possible) from a committed
/// file that cannot be replaced (report a blocker in the combined preview).
pub(super) enum Invalid {
    Desired,
    Committed,
}

pub(super) fn compare(rows: &Value, committed: Option<&[u8]>) -> Result<Preview, Invalid> {
    let wanted = Document::desired(rows).ok_or(Invalid::Desired)?;
    let text =
        String::from_utf8(wanted.bytes().ok_or(Invalid::Desired)?).map_err(|_| Invalid::Desired)?;
    diff(wanted, text, committed).ok_or(Invalid::Committed)
}

fn diff(wanted: Document, text: String, committed: Option<&[u8]>) -> Option<Preview> {
    if committed == Some(text.as_bytes()) || (committed.is_none() && wanted.nodes.is_empty()) {
        return Some(unchanged(text));
    }
    let before = match committed {
        None => vec![],
        Some(bytes) => parse(bytes)?,
    };
    Some(fields(wanted, text, before))
}

fn unchanged(text: String) -> Preview {
    Preview {
        text,
        changed: false,
        fields: vec![],
    }
}

/// A committed (or built) file, read strictly: object syntax at every level,
/// no duplicate providers, a valid v1 document.
fn parse(bytes: &[u8]) -> Option<Vec<Node>> {
    // serde structs also accept positional arrays. Require object
    // syntax at every level before the duplicate-checking typed pass.
    let raw: Value = serde_json::from_slice(bytes).ok()?;
    for node in raw.get("nodes")?.as_array()? {
        node.as_object()?;
        if let Some(providers) = node.get("providers") {
            for provider in providers.as_object()?.values() {
                provider.as_object()?;
            }
        }
    }
    let doc: Document = serde_json::from_slice(bytes).ok()?;
    doc.valid().then_some(doc.nodes)
}

/// Name the machines' difference from `before` in the bar's words.
fn fields(wanted: Document, text: String, before: Vec<Node>) -> Preview {
    let mut previous: BTreeMap<_, _> = before.iter().map(|n| (&n.id, n)).collect();
    let mut fields = Vec::new();
    for n in &wanted.nodes {
        let name = &n.name;
        let Some(was) = previous.remove(&n.id) else {
            let offers = n.providers.keys().cloned().collect::<Vec<_>>().join(", ");
            fields.push(if offers.is_empty() {
                format!("{name} joined")
            } else {
                format!("{name} joined (offers {offers})")
            });
            continue;
        };
        if was.name != *name {
            fields.push(format!("{} renamed {name}", was.name));
        }
        for kind in n.providers.keys() {
            if !was.providers.contains_key(kind) {
                fields.push(format!("{name} offers {kind}"));
            }
        }
        for kind in was.providers.keys() {
            if !n.providers.contains_key(kind) {
                fields.push(format!("{name} stops offering {kind}"));
            }
        }
    }
    for old in before.iter().filter(|n| previous.contains_key(&n.id)) {
        fields.push(format!("{} left", old.name));
    }
    if fields.is_empty() {
        fields.push(format!("{} nodes", wanted.nodes.len()));
    }
    Preview {
        text,
        changed: true,
        fields,
    }
}

/// Why the machines cannot be compared with the controller as the writer.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Core {
    /// The rows do not render a valid file.
    Desired,
    /// The committed file is not the table yet: the controller commits it.
    Pending,
    /// The built generation's machines cannot be read.
    Built,
}

/// With the controller as the writer of nodes.json (wave 6.3.3): the
/// committed file must BE the table rendered, and the change is measured
/// from the file the running generation was built from (`built_sha`, the
/// export's digest, None when there was none, and its machines). Mirrors the
/// app's `nodesChange` with writer `core`.
pub(super) fn compare_built(
    rows: &Value,
    committed: Option<&[u8]>,
    built_sha: Option<&str>,
    built: &Value,
) -> Result<Preview, Core> {
    let wanted = Document::desired(rows).ok_or(Core::Desired)?;
    let text =
        String::from_utf8(wanted.bytes().ok_or(Core::Desired)?).map_err(|_| Core::Desired)?;
    let as_table =
        committed == Some(text.as_bytes()) || (committed.is_none() && wanted.nodes.is_empty());
    if !as_table {
        return Err(Core::Pending);
    }
    let sha = committed.map(crate::nodes_file::sha256_hex);
    if sha.as_deref() == built_sha {
        return Ok(unchanged(text));
    }
    let doc = serde_json::to_vec(&serde_json::json!({"schemaVersion": 1, "nodes": built}))
        .map_err(|_| Core::Built)?;
    let before = parse(&doc).ok_or(Core::Built)?;
    Ok(fields(wanted, text, before))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn rows() -> Value {
        json!([{"id":"aaaaaaaaaaaaaaaa","name":"gpu-1","os":"windows","mac":"discard","providers":{
            "lemonade":{"port":13305,"offer":true,"url":"discard"},"hidden":{"port":9000,"offer":false}
        }},{"id":"0000000000000000","name":"desktop","os":"linux","providers":{}}])
    }
    #[test]
    fn only_offered_ports_and_stable_bytes() {
        let input = rows();
        let bytes = render(&input).unwrap();
        let doc: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(doc["nodes"][0]["name"], "desktop");
        assert_eq!(
            doc["nodes"][1],
            json!({"id":"aaaaaaaaaaaaaaaa","name":"gpu-1","os":"windows","providers":{"lemonade":{"port":13305}}})
        );
        assert_eq!(bytes.last(), Some(&b'\n'));
        let unchanged = preview(&input, Some(&bytes)).unwrap();
        assert!(!unchanged.changed);
        assert!(unchanged.fields.is_empty());
        assert!(!preview(&json!([]), None).unwrap().changed);
        let result = preview(&input, None).unwrap();
        assert_eq!(
            result.fields,
            ["gpu-1 joined (offers lemonade)", "desktop joined"]
        );
    }
    #[test]
    fn preview_moves_and_blocks_bad_committed_documents() {
        let mut input = rows();
        let bytes = render(&input).unwrap();
        input[0]["name"] = json!("worker");
        input[0]["providers"]["lemonade"]["offer"] = json!(false);
        input.as_array_mut().unwrap().pop();
        let result = preview(&input, Some(&bytes)).unwrap();
        assert_eq!(
            result.fields,
            [
                "gpu-1 renamed worker",
                "worker stops offering lemonade",
                "desktop left"
            ]
        );
        for bad in ["", "null", "{}", "{\"schemaVersion\":2,\"nodes\":[]}"] {
            assert!(preview(&input, Some(bad.as_bytes())).is_none());
        }
    }
    #[test]
    fn block_positional_and_duplicate_provider_entries() {
        for bad in [
            r#"[1,[],null]"#,
            r#"{"schemaVersion":1,"nodes":[["0000000000000000","box","linux",{}]]}"#,
            r#"{"schemaVersion":1,"nodes":[{"id":"0000000000000000","name":"box","os":"linux","providers":{"a":[1]}}]}"#,
            r#"{"schemaVersion":1,"nodes":[{"id":"0000000000000000","name":"box","os":"linux","providers":{"a":{"port":1},"a":{"port":2}}}]}"#,
        ] {
            assert!(preview(&rows(), Some(bad.as_bytes())).is_none());
        }
    }
    #[test]
    fn reject_ambiguous_or_unpublishable_nodes() {
        for (field, value) in [
            ("name", "desktop"),
            ("id", "0000000000000000"),
            ("name", "not.valid"),
            ("os", "ios"),
            ("id", "bad.watch"),
        ] {
            let mut input = rows();
            input[0][field] = json!(value);
            assert!(render(&input).is_none());
        }
        for invalid in [0, 65536] {
            let mut input = rows();
            input[0]["providers"]["lemonade"]["port"] = json!(invalid);
            assert!(render(&input).is_none());
        }
    }
}
