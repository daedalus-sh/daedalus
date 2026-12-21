//! Comparison only. Input is the already resolved NodeForFile array from
//! nodesForFile (approved non-mobile machines, policy labels and ports).
//! Never use a committed file as enrollment or provider authority.
//!
//! Schema 2 (wave 6.6.6) adds the model bindings (specs/1-site-files.md:
//! "Bindings by alias → machine, kind, model, revision"): which machine
//! serves each alias, from which provider kind and model, and the revision
//! an assignment names (specs/4-operations.md `placement.assign`). The
//! revision is stored, starts at 1 and only grows. A binding whose machine is
//! withdrawn or left keeps its alias with `machine: null`, so a later
//! assignment never reuses an old revision. Schema 1 is still read (no
//! bindings) and is migrated to 2 by the controller's next write
//! (`nodes_file::plan`); every render is schema 2.
use super::{encode, ordered};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    num::NonZeroU16,
};

/// The schema every render writes.
pub const SCHEMA: u8 = 2;
/// What `machine` names for this box's own provider (its subgen), which is
/// not an enrolled node.
pub const BOX: &str = "box";

/// One alias's binding. `machine` None: no machine serves it (withdrawn, or
/// its machine left); kind and model are what it last served.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Binding {
    pub machine: Option<String>,
    pub kind: String,
    pub model: String,
    pub revision: u64,
}

/// Bindings by alias.
pub type Bindings = BTreeMap<String, Binding>;

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Document {
    schema_version: u8,
    nodes: Vec<Node>,
    // Schema 2 only; absent in schema 1.
    #[serde(default, deserialize_with = "bindings")]
    bindings: Option<Bindings>,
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

/// A map read without last-key-wins: a repeated key is an error.
fn unique<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
    input: D,
) -> Result<BTreeMap<String, T>, D::Error> {
    struct Unique<T>(std::marker::PhantomData<T>);
    impl<'de, T: Deserialize<'de>> serde::de::Visitor<'de> for Unique<T> {
        type Value = BTreeMap<String, T>;

        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("a map of unique keys")
        }

        fn visit_map<A: serde::de::MapAccess<'de>>(
            self,
            mut map: A,
        ) -> Result<Self::Value, A::Error> {
            let mut entries = BTreeMap::new();
            while let Some((name, value)) = map.next_entry::<String, T>()? {
                if entries.insert(name, value).is_some() {
                    return Err(serde::de::Error::custom("duplicate key"));
                }
            }
            Ok(entries)
        }
    }
    input.deserialize_map(Unique(std::marker::PhantomData))
}

// Avoid last-key-wins when an old file lists the same provider twice.
fn providers<'de, D: serde::Deserializer<'de>>(
    input: D,
) -> Result<BTreeMap<String, Provider>, D::Error> {
    unique(input)
}

fn bindings<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Option<Bindings>, D::Error> {
    unique(input).map(Some)
}

fn label(s: &str) -> bool {
    (1..=32).contains(&s.len())
        && !s.starts_with('-')
        && !s.ends_with('-')
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// A gateway alias, as the model policy checks it (controller
/// `decisions::model_policies`): 1 to 63 of `[a-z0-9._-]`, starting with a
/// letter or a digit.
pub fn alias(s: &str) -> bool {
    let b = s.as_bytes();
    (1..=63).contains(&b.len())
        && (b[0].is_ascii_lowercase() || b[0].is_ascii_digit())
        && b.iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || b"._-".contains(c))
}

/// A model id as a policy names one: 1 to 200 characters, none a control
/// character.
fn model_id(s: &str) -> bool {
    (1..=200).contains(&s.chars().count()) && !s.chars().any(char::is_control)
}

/// Every binding well formed, and each machine it names one of `ids` or
/// this box.
pub fn valid_bindings(bindings: &Bindings, ids: &BTreeSet<&str>) -> bool {
    bindings.iter().all(|(a, b)| {
        alias(a)
            && label(&b.kind)
            && model_id(&b.model)
            && b.revision >= 1
            && b.machine
                .as_deref()
                .is_none_or(|m| m == BOX || ids.contains(m))
    })
}

impl Document {
    fn valid(&self) -> bool {
        let mut ids = BTreeSet::new();
        let mut names = BTreeSet::new();
        let nodes = self.nodes.iter().all(|n| {
            n.id.len() == 16
                && n.id
                    .bytes()
                    .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
                && ids.insert(n.id.as_str())
                && label(&n.name)
                && names.insert(&n.name)
                && matches!(n.os.as_str(), "linux" | "windows" | "macos")
                && n.providers.keys().all(|k| label(k))
        });
        nodes
            && match (self.schema_version, &self.bindings) {
                (1, None) => true,
                (2, Some(b)) => valid_bindings(b, &ids),
                _ => false,
            }
    }

    fn bindings(&self) -> Bindings {
        self.bindings.clone().unwrap_or_default()
    }

    fn desired(rows: &Value, bindings: &Bindings) -> Option<Self> {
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
            schema_version: SCHEMA,
            nodes,
            bindings: Some(bindings.clone()),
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
            bindings: &'a Bindings,
        }
        let mut nodes: Vec<_> = self.nodes.iter().collect();
        nodes.sort_unstable_by_key(|n| &n.id);
        let empty = Bindings::new();
        encode(&File {
            schema_version: SCHEMA,
            nodes,
            bindings: self.bindings.as_ref().unwrap_or(&empty),
        })
    }

    /// The same machines as schema 1 bytes: what the committed file of an
    /// engine before 6.6.6 holds for them.
    fn v1_bytes(&self) -> Option<Vec<u8>> {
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

/// The ids of the resolved rows (`id` of each).
fn row_ids(rows: &Value) -> BTreeSet<&str> {
    rows.as_array()
        .into_iter()
        .flatten()
        .filter_map(|r| r["id"].as_str())
        .collect()
}

/// `bindings` as the rows can carry them: a binding whose machine is no
/// longer among the rows (it left, or turned into a phone) is unassigned,
/// with its revision moved on.
pub fn carry(bindings: &Bindings, rows: &Value) -> Bindings {
    let ids = row_ids(rows);
    bindings
        .iter()
        .map(|(alias, b)| {
            let gone = b
                .machine
                .as_deref()
                .is_some_and(|m| m != BOX && !ids.contains(m));
            let b = if gone {
                Binding {
                    machine: None,
                    revision: b.revision.saturating_add(1),
                    ..b.clone()
                }
            } else {
                b.clone()
            };
            (alias.clone(), b)
        })
        .collect()
}

/// The bindings of a committed (or built) file, read strictly; schema 1
/// has none. None when the file is not a valid document.
pub fn bindings_of(bytes: &[u8]) -> Option<Bindings> {
    parse(bytes).map(|doc| doc.bindings())
}

/// The committed file IS the table: the rows rendered with the file's own
/// bindings carried, or the same machines as schema 1 bytes (an engine
/// before 6.6.6 wrote them; the controller's next write migrates them).
pub fn same_as_table(rows: &Value, file: &[u8]) -> bool {
    let Some(wanted) = Document::desired(rows, &carried(rows, Some(file))) else {
        return false;
    };
    wanted.bytes().as_deref() == Some(file) || wanted.v1_bytes().as_deref() == Some(file)
}

/// The file the rows render with no bindings: what an engine with no
/// bindings in its hands writes (the legacy Apply). A committed file's
/// bindings are carried by `render_with`.
pub fn render(rows: &Value) -> Option<Vec<u8>> {
    render_with(rows, &Bindings::new())
}

/// The file the rows render with these bindings (already carried).
pub fn render_with(rows: &Value, bindings: &Bindings) -> Option<Vec<u8>> {
    Document::desired(rows, bindings)?.bytes()
}

#[derive(Debug, Serialize)]
pub struct Preview {
    pub text: String,
    pub changed: bool,
    pub fields: Vec<String>,
}

/// Only pass None for a confirmed absent file. Any read error must block
/// the caller. A rejected input yields no replacement bytes, even on an
/// unrelated Apply. The committed file's bindings are carried.
pub fn preview(rows: &Value, committed: Option<&[u8]>) -> Option<Preview> {
    compare(rows, committed).ok()
}

/// The same with the bindings the write will hold (`nodes_file::plan`).
pub fn preview_with(
    rows: &Value,
    bindings: &Bindings,
    committed: Option<&[u8]>,
) -> Option<Preview> {
    let wanted = Document::desired(rows, bindings)?;
    let text = String::from_utf8(wanted.bytes()?).ok()?;
    diff(wanted, text, committed)
}

/// Separate bad resolved inputs (no comparison possible) from a committed
/// file that cannot be replaced (report a blocker in the combined preview).
pub(super) enum Invalid {
    Desired,
    Committed,
}

/// The committed file's bindings as the rows carry them; a file that is not
/// a document has none to carry (and is refused by the comparison).
fn carried(rows: &Value, committed: Option<&[u8]>) -> Bindings {
    let held = committed.and_then(bindings_of).unwrap_or_default();
    carry(&held, rows)
}

pub(super) fn compare(rows: &Value, committed: Option<&[u8]>) -> Result<Preview, Invalid> {
    let wanted = Document::desired(rows, &carried(rows, committed)).ok_or(Invalid::Desired)?;
    let text =
        String::from_utf8(wanted.bytes().ok_or(Invalid::Desired)?).map_err(|_| Invalid::Desired)?;
    diff(wanted, text, committed).ok_or(Invalid::Committed)
}

fn diff(wanted: Document, text: String, committed: Option<&[u8]>) -> Option<Preview> {
    if committed == Some(text.as_bytes())
        || (committed.is_none() && wanted.nodes.is_empty() && wanted.bindings().is_empty())
    {
        return Some(unchanged(text));
    }
    let before = match committed {
        None => Before::default(),
        Some(bytes) => {
            let doc = parse(bytes)?;
            Before {
                schema: doc.schema_version,
                bindings: Some(doc.bindings()),
                nodes: doc.nodes,
            }
        }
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
/// no duplicate providers or bindings, a valid schema 1 or 2 document.
fn parse(bytes: &[u8]) -> Option<Document> {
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
    if let Some(bindings) = raw.get("bindings") {
        for binding in bindings.as_object()?.values() {
            binding.as_object()?;
        }
    }
    let doc: Document = serde_json::from_slice(bytes).ok()?;
    doc.valid().then_some(doc)
}

/// What a file held before: its machines, and its bindings when known (the
/// export of a built generation carries only the machines).
#[derive(Default)]
struct Before {
    schema: u8,
    nodes: Vec<Node>,
    bindings: Option<Bindings>,
}

/// A machine id in the bar's words: its name in `names`, else the id.
fn named<'a>(names: &'a BTreeMap<&str, &str>, machine: &'a str) -> &'a str {
    if machine == BOX {
        return "this box";
    }
    names.get(machine).copied().unwrap_or(machine)
}

/// The bindings' difference from `was` in the bar's words; `names` turns a
/// machine id into its name.
pub fn binding_fields(was: &Bindings, now: &Bindings, names: &BTreeMap<&str, &str>) -> Vec<String> {
    let mut fields = Vec::new();
    for (alias, b) in now {
        if was.get(alias) == Some(b) {
            continue;
        }
        let moved = was.get(alias).map(|w| &w.machine) != Some(&b.machine);
        fields.push(match (&b.machine, moved) {
            (Some(m), _) => format!("{alias} served from {}", named(names, m)),
            (None, true) => format!("{alias} unassigned"),
            (None, false) => format!("{alias} binding updated"),
        });
    }
    for alias in was.keys().filter(|a| !now.contains_key(*a)) {
        fields.push(format!("{alias} binding removed"));
    }
    fields
}

/// Name the machines' difference from `before` in the bar's words.
fn fields(wanted: Document, text: String, before: Before) -> Preview {
    let mut previous: BTreeMap<_, _> = before.nodes.iter().map(|n| (&n.id, n)).collect();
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
    for old in before.nodes.iter().filter(|n| previous.contains_key(&n.id)) {
        fields.push(format!("{} left", old.name));
    }
    let now = wanted.bindings();
    if let Some(was) = &before.bindings {
        let mut names: BTreeMap<&str, &str> = before
            .nodes
            .iter()
            .map(|n| (n.id.as_str(), n.name.as_str()))
            .collect();
        names.extend(
            wanted
                .nodes
                .iter()
                .map(|n| (n.id.as_str(), n.name.as_str())),
        );
        fields.extend(binding_fields(was, &now, &names));
        if before.schema == 1 {
            fields.push("nodes.json format 2 (model bindings)".into());
        }
    }
    if fields.is_empty() {
        fields.push(if now.is_empty() {
            format!("{} nodes", wanted.nodes.len())
        } else {
            "model bindings".into()
        });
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
/// committed file must BE the table rendered (with its own bindings, or as
/// schema 1 bytes until the controller's next write migrates it), and the
/// change is measured from the file the running generation was built from
/// (`built_sha`, the export's digest, None when there was none, its
/// machines, and its model bindings: None when not known, which names a
/// binding change only as "model bindings"). Mirrors the app's `nodesChange`
/// with writer `core`.
pub(super) fn compare_built(
    rows: &Value,
    committed: Option<&[u8]>,
    built_sha: Option<&str>,
    built: &Value,
    built_bindings: Option<&Value>,
) -> Result<Preview, Core> {
    let wanted = Document::desired(rows, &carried(rows, committed)).ok_or(Core::Desired)?;
    let text =
        String::from_utf8(wanted.bytes().ok_or(Core::Desired)?).map_err(|_| Core::Desired)?;
    let v1 = wanted.v1_bytes().ok_or(Core::Desired)?;
    let as_table = committed == Some(text.as_bytes())
        || (committed == Some(v1.as_slice()))
        || (committed.is_none() && wanted.nodes.is_empty());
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
    let bindings = built_bindings
        .map(|b| serde_json::from_value::<Bindings>(b.clone()))
        .transpose()
        .map_err(|_| Core::Built)?;
    Ok(fields(
        wanted,
        text,
        Before {
            schema: 2,
            nodes: before.nodes,
            bindings,
        },
    ))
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
    fn bound(machine: Option<&str>, revision: u64) -> Bindings {
        Bindings::from([(
            "chat".to_owned(),
            Binding {
                machine: machine.map(str::to_owned),
                kind: "lemonade".into(),
                model: "Qwen3-8B-GGUF".into(),
                revision,
            },
        )])
    }
    #[test]
    fn only_offered_ports_and_stable_bytes() {
        let input = rows();
        let bytes = render(&input).unwrap();
        let doc: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(doc["schemaVersion"], 2);
        assert_eq!(doc["bindings"], json!({}));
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
        for bad in [
            "",
            "null",
            "{}",
            "{\"schemaVersion\":3,\"nodes\":[],\"bindings\":{}}",
            "{\"schemaVersion\":2,\"nodes\":[]}",
            "{\"schemaVersion\":1,\"nodes\":[],\"bindings\":{}}",
        ] {
            assert!(preview(&input, Some(bad.as_bytes())).is_none(), "{bad}");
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
    #[test]
    fn bindings_round_trip_and_are_carried() {
        let input = rows();
        let held = bound(Some("aaaaaaaaaaaaaaaa"), 3);
        let bytes = render_with(&input, &held).unwrap();
        let text = String::from_utf8(bytes.clone()).unwrap();
        assert!(text.ends_with(
            "  \"bindings\": {\n    \"chat\": {\n      \"machine\": \"aaaaaaaaaaaaaaaa\",\n      \"kind\": \"lemonade\",\n      \"model\": \"Qwen3-8B-GGUF\",\n      \"revision\": 3\n    }\n  }\n}\n"
        ));
        assert_eq!(bindings_of(&bytes).unwrap(), held);
        // Any other write of the same rows carries them unchanged.
        let again = preview(&input, Some(&bytes)).unwrap();
        assert!(!again.changed);
        assert_eq!(again.text.as_bytes(), bytes.as_slice());
        // The machine leaves: the binding is unassigned, its revision moves on.
        let mut gone = input.clone();
        gone.as_array_mut().unwrap().remove(0);
        let after = preview(&gone, Some(&bytes)).unwrap();
        assert_eq!(after.fields, ["gpu-1 left", "chat unassigned"]);
        assert_eq!(bindings_of(after.text.as_bytes()).unwrap(), bound(None, 4));
        // This box's own provider is a valid machine.
        assert!(render_with(&input, &bound(Some(BOX), 1)).is_some());
    }
    #[test]
    fn reject_bad_bindings() {
        let input = rows();
        let base = bound(Some("aaaaaaaaaaaaaaaa"), 1);
        let mut cases: Vec<Bindings> = vec![bound(Some("ffffffffffffffff"), 1), bound(None, 0)];
        for alias in ["", "Chat", "-x", "a b", &"a".repeat(64)] {
            cases.push(Bindings::from([(alias.to_owned(), base["chat"].clone())]));
        }
        let mut kind = base.clone();
        kind.get_mut("chat").unwrap().kind = "Not A Label".into();
        let mut model = base.clone();
        model.get_mut("chat").unwrap().model = String::new();
        cases.extend([kind, model]);
        for b in cases {
            assert!(render_with(&input, &b).is_none(), "{b:?}");
        }
        let doc = String::from_utf8(render_with(&input, &base).unwrap()).unwrap();
        for bad in [
            doc.replace("\"revision\": 1", "\"revision\": 1, \"revision\": 2"),
            doc.replace("\"revision\": 1", "\"revision\": 1, \"extra\": 2"),
            doc.replace(
                "\"bindings\": {",
                "\"bindings\": {\"chat\": {\"machine\": null, \"kind\": \"k\", \"model\": \"m\", \"revision\": 1},",
            ),
            doc.replace("\"chat\": {", "\"chat\": [").replace("    }\n  }", "    ]\n  }"),
        ] {
            assert!(bindings_of(bad.as_bytes()).is_none(), "{bad}");
        }
    }
    #[test]
    fn a_schema_1_file_migrates_on_the_next_write() {
        let input = rows();
        let v1 = Document::desired(&input, &Bindings::new())
            .unwrap()
            .v1_bytes()
            .unwrap();
        assert_eq!(bindings_of(&v1).unwrap(), Bindings::new());
        let p = preview(&input, Some(&v1)).unwrap();
        assert!(p.changed);
        assert_eq!(p.fields, ["nodes.json format 2 (model bindings)"]);
        assert_eq!(p.text.as_bytes(), render(&input).unwrap().as_slice());
        // Until then the controller's measure takes the schema 1 bytes as
        // the table.
        let built = json!([]);
        assert!(compare_built(&input, Some(&v1), None, &built, None).is_ok());
    }
    #[test]
    fn the_built_bindings_name_a_binding_change_by_alias() {
        let input = rows();
        let gpu = Some("aaaaaaaaaaaaaaaa");
        let committed = Document::desired(&input, &bound(gpu, 1))
            .unwrap()
            .bytes()
            .unwrap();
        // Built from the same machines, before the binding was stored.
        let built = serde_json::from_slice::<Value>(&committed).unwrap()["nodes"].clone();
        let none = json!({});
        let p = compare_built(&input, Some(&committed), Some("older"), &built, Some(&none));
        let p = p.unwrap();
        assert!(p.changed);
        assert_eq!(p.fields, ["chat served from gpu-1"]);
        // Withdrawn since the build: named too.
        let was = serde_json::to_value(bound(gpu, 1)).unwrap();
        let withdrawn = Document::desired(&input, &bound(None, 2))
            .unwrap()
            .bytes()
            .unwrap();
        let p = compare_built(&input, Some(&withdrawn), Some("older"), &built, Some(&was));
        assert_eq!(p.unwrap().fields, ["chat unassigned"]);
        // A generation whose bindings are not known: the generic word.
        let p = compare_built(&input, Some(&committed), Some("older"), &built, None);
        assert_eq!(p.unwrap().fields, ["model bindings"]);
        // Bindings the export cannot hold are refused, as its machines are.
        let bad = json!({"chat": {"machine": 1}});
        let p = compare_built(&input, Some(&committed), Some("older"), &built, Some(&bad));
        assert!(matches!(p, Err(Core::Built)));
    }
}
