//! Read-only inventory for the reference host. Unknown nested settings are
//! retained for their area readers. This projection cannot write a site.
use anyhow::{ensure, Context, Result};
use serde::{
    de::{self, DeserializeOwned},
    Deserialize,
};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::Read,
    path::Path,
};

type Map<T> = BTreeMap<String, T>;
type Object = Map<Value>;
const LIMIT: u64 = 8 * 1024 * 1024;

// serde_json::Value would silently replace duplicate object members.
// Validate every level before projecting the owned fields.
struct Unique;
impl<'de> Deserialize<'de> for Unique {
    fn deserialize<D: de::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Visitor;
        impl<'de> de::Visitor<'de> for Visitor {
            type Value = Unique;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("JSON with unique keys")
            }
            fn visit_map<A: de::MapAccess<'de>>(self, mut m: A) -> Result<Unique, A::Error> {
                let mut keys = BTreeSet::new();
                while let Some(k) = m.next_key::<String>()? {
                    if !keys.insert(k) {
                        return Err(de::Error::custom("duplicate JSON key"));
                    }
                    m.next_value::<Unique>()?;
                }
                Ok(Unique)
            }
            fn visit_seq<A: de::SeqAccess<'de>>(self, mut s: A) -> Result<Unique, A::Error> {
                while s.next_element::<Unique>()?.is_some() {}
                Ok(Unique)
            }
            fn visit_bool<E>(self, _: bool) -> Result<Unique, E> {
                Ok(Unique)
            }
            fn visit_u64<E>(self, _: u64) -> Result<Unique, E> {
                Ok(Unique)
            }
            fn visit_i64<E>(self, _: i64) -> Result<Unique, E> {
                Ok(Unique)
            }
            fn visit_f64<E>(self, _: f64) -> Result<Unique, E> {
                Ok(Unique)
            }
            fn visit_str<E>(self, _: &str) -> Result<Unique, E> {
                Ok(Unique)
            }
            fn visit_unit<E>(self) -> Result<Unique, E> {
                Ok(Unique)
            }
        }
        d.deserialize_any(Visitor)
    }
}

fn read<T: DeserializeOwned>(dir: &Path, name: &str) -> Result<T> {
    let mut bytes = Vec::new();
    File::open(dir.join(name))?
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= LIMIT, "oversized {name}");
    serde_json::from_slice::<Unique>(&bytes).with_context(|| name.to_owned())?;
    serde_json::from_slice(&bytes).with_context(|| name.to_owned())
}

macro_rules! document {
    ($name:ident { $($key:ident : $ty:ty),* })=>{
        #[derive(Deserialize)]
        #[serde(rename_all="camelCase",deny_unknown_fields)]
        pub struct $name { $(pub $key:$ty),* }
    };
}
document!(Modules {managed_by:String,version:u32,modules:Map<Module>});
document!(Module {enabled:bool,parts:Map<bool>,settings:Object});
document!(Images {managed_by:String,version:u32,images:Map<Pin>});
document!(Pin {
    repository: String,
    tag: String,
    digest: String
});
document!(Storage {managed_by:String,version:u32,arc_max_bytes:u64,datasets:Map<Object>,replications:Map<Object>,roots:Map<String>});
document!(Network {managed_by:String,version:u32,allocations:Object,overrides:Object,exits:Map<Object>});
// Schema 2 (wave 6.6.6) adds the model bindings; schema 1 has none.
document!(Nodes {schema_version:u32,nodes:Vec<Node>,bindings:Option<Map<Value>>});
#[derive(Deserialize)]
pub struct Node {
    pub id: String,
    pub name: String,
    pub os: String,
    #[serde(default)]
    pub providers: Object,
}
#[derive(Deserialize)]
pub struct Apps {
    #[serde(rename = "schemaVersion")]
    pub schema_version: u32,
    pub apps: Map<Object>,
}
#[derive(Deserialize)]
pub struct Site {
    #[serde(rename = "schemaVersion")]
    pub schema_version: u32,
    pub identity: Identity,
    pub network: Object,
    pub modules: Object,
}
#[derive(Deserialize)]
pub struct Identity {
    pub hostname: String,
    #[serde(rename = "baseDomain")]
    pub base_domain: String,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Export<T> {
    pub daedalus_export: u32,
    pub schema_version: u32,
    pub domain: String,
    pub revision: String,
    pub data: T,
}
fn export<T: DeserializeOwned>(dir: &Path, domain: &str, version: u32) -> Result<Export<T>> {
    let item: Export<T> = read(dir, &format!("{domain}.json"))?;
    ensure!(
        item.domain == domain
            && item.schema_version == version
            && item.daedalus_export == 1
            && !item.revision.is_empty(),
        "invalid {domain} export"
    );
    Ok(item)
}
pub struct Catalog {
    pub site: Site,
    pub nodes: Nodes,
    pub apps: Apps,
    pub modules: Modules,
    pub storage: Storage,
    pub network: Network,
    pub images: Images,
    pub active: Export<Map<bool>>,
    pub domains: Map<Export<Object>>,
    pub applied: Apps,
}
impl Catalog {
    pub fn load(site_dir: &Path, export_dir: &Path) -> Result<Self> {
        let site: Site = read(site_dir, "site.json")?;
        let nodes: Nodes = read(site_dir, "nodes.json")?;
        let apps: Apps = read(site_dir, "apps.json")?;
        let applied: Apps = read(export_dir, "applied.json")?;
        ensure!(
            site.schema_version == 1
                && matches!(
                    (nodes.schema_version, &nodes.bindings),
                    (1, None) | (2, Some(_))
                )
                && apps.schema_version == 2
                && applied.schema_version == 2,
            "unsupported legacy schema"
        );
        let mut ids = BTreeSet::new();
        for node in &nodes.nodes {
            ensure!(
                !node.id.is_empty() && ids.insert(&node.id),
                "invalid or repeated node ID"
            )
        }
        let modules: Modules = read(site_dir, "modules.json")?;
        let storage: Storage = read(site_dir, "storage.json")?;
        let network: Network = read(site_dir, "network.json")?;
        let images: Images = read(site_dir, "images.lock.json")?;
        for (name, owner, version) in [
            ("modules", &modules.managed_by, modules.version),
            ("storage", &storage.managed_by, storage.version),
            ("network", &network.managed_by, network.version),
            ("images", &images.managed_by, images.version),
        ] {
            ensure!(
                owner == "daedalus" && version == 1,
                "invalid {name} document"
            );
        }
        let active = export(export_dir, "modules", 1)?;
        let mut domains = Map::new();
        for domain in [
            "apps",
            "images",
            "jobs",
            "network",
            "publishing",
            "site",
            "sso",
            "switches",
        ] {
            let item = export(export_dir, domain, if domain == "images" { 2 } else { 1 })?;
            ensure!(item.revision == active.revision, "mixed export revisions");
            domains.insert(domain.to_owned(), item);
        }
        Ok(Self {
            site,
            nodes,
            apps,
            modules,
            storage,
            network,
            images,
            active,
            domains,
            applied,
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nested_duplicate_is_refused() {
        assert!(serde_json::from_str::<Unique>(r#"{"a":[{"b":1,"b":2}]}"#).is_err());
    }
}
