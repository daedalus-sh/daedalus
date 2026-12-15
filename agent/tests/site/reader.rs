use anyhow::{ensure, Context, Result};
use serde::{de, Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Inventory {
    managed_by: String,
    version: u32,
    #[serde(deserialize_with = "unique")]
    pub bindings: BTreeMap<String, Binding>,
    #[serde(deserialize_with = "unique")]
    pub nodes: BTreeMap<String, Node>,
}

#[derive(Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Node {
    pub name: String,
    os: String,
}

#[derive(Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Binding {
    kind: String,
    pub machine: String,
    pub(super) model: String,
    pub revision: u64,
}

// Struct fields already reject duplicates. Plain map deserialization would
// silently overwrite the first entry. Restrict fixture keys to portable IDs.
fn unique<'de, D, T>(deserializer: D) -> Result<BTreeMap<String, T>, D::Error>
where
    D: de::Deserializer<'de>,
    T: Deserialize<'de>,
{
    struct Map<T>(std::marker::PhantomData<T>);
    impl<'de, T: Deserialize<'de>> de::Visitor<'de> for Map<T> {
        type Value = BTreeMap<String, T>;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("unique IDs")
        }
        fn visit_map<A: de::MapAccess<'de>>(self, mut input: A) -> Result<Self::Value, A::Error> {
            let mut map = BTreeMap::new();
            while let Some((id, value)) = input.next_entry::<String, T>()? {
                if id.is_empty()
                    || !id
                        .bytes()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
                {
                    return Err(de::Error::custom(format!("invalid fixture ID: {id}")));
                }
                if map.insert(id.clone(), value).is_some() {
                    return Err(de::Error::custom(format!("duplicate ID: {id}")));
                }
            }
            Ok(map)
        }
    }
    deserializer.deserialize_map(Map(std::marker::PhantomData))
}

impl Inventory {
    pub fn new() -> Self {
        Self {
            managed_by: "daedalus".into(),
            version: 1,
            bindings: BTreeMap::new(),
            nodes: BTreeMap::new(),
        }
    }

    pub fn read(input: Option<&str>, enrolled: &[&str]) -> Result<Self> {
        let data: Self = serde_json::from_str(input.context("missing tracked nodes.json")?)?;
        ensure!(
            data.managed_by == "daedalus" && data.version == 1,
            "unsupported nodes.json"
        );
        for (id, node) in &data.nodes {
            ensure!(enrolled.contains(&id.as_str()), "nodes.{id}: not enrolled");
            ensure!(
                !node.name.trim().is_empty() && !node.os.trim().is_empty(),
                "nodes.{id}: incomplete"
            );
        }
        for (alias, binding) in &data.bindings {
            ensure!(
                data.nodes.contains_key(&binding.machine),
                "bindings.{alias}.machine: unknown"
            );
            ensure!(
                binding.revision > 0
                    && !binding.kind.trim().is_empty()
                    && !binding.model.trim().is_empty(),
                "bindings.{alias}: incomplete"
            );
        }
        Ok(data)
    }

    pub fn json(&self) -> String {
        serde_json::to_string(self).expect("string keys") + "\n"
    }
}

#[derive(Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Site {
    managed_by: String,
    version: u32,
    identity: Identity,
}

#[derive(Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Identity {
    id: String,
}

impl Site {
    pub fn read(input: Option<&str>, expected: &str) -> Result<Self> {
        let site: Self = serde_json::from_str(input.context("missing tracked site.json")?)?;
        ensure!(
            site.managed_by == "daedalus" && site.version == 1,
            "unsupported site.json"
        );
        ensure!(
            !expected.is_empty() && site.identity.id == expected,
            "site.identity.id mismatch"
        );
        Ok(site)
    }
}
