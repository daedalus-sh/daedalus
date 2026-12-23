//! The integrations: each is one folder of the catalog (`nix/modules/<id>/`)
//! compiled in here. The folder holds its manifest (`module.json`), the body
//! of its messages, the reader a machine runs and what the box keeps, reads
//! and answers. Registering one is its line in `ALL` and its `mod`; nothing
//! else in this crate names it.
//!
//! What the integrations share is here and beside: the reader's thread, its
//! queue (machine.rs) and its pictures (screen/) on the machine, and on the box who
//! may send, what is kept and for how long (service/web/integrations/). The
//! message is one type (link/wire.rs `IntegrationMessage`): an id, a
//! version, and a body only the integration reads.

use std::sync::LazyLock;

use serde::Deserialize;

#[cfg(feature = "controller")]
pub mod accept;
pub mod machine;
#[cfg(test)]
pub mod sample;
pub mod screen;

#[path = "../../../nix/modules/aoe/mod.rs"]
pub mod aoe;
#[path = "../../../nix/modules/league/mod.rs"]
pub mod league;

/// Every integration in this build.
pub const ALL: &[&Integration] = &[
    &aoe::INTEGRATION,
    &league::INTEGRATION,
    #[cfg(test)]
    &sample::INTEGRATION,
];

/// One integration, as its folder declares it.
pub struct Integration {
    /// Its module id: on the link, in config.toml's `allow`, in `/mcp/<id>`.
    pub id: &'static str,
    /// Its `module.json`.
    pub manifest: &'static str,
    /// What a machine runs.
    pub reader: machine::Reader,
    /// What the box does with it.
    #[cfg(feature = "controller")]
    pub controller: crate::service::web::integrations::Part,
}

impl Integration {
    pub fn declared(&self) -> &'static Declared {
        DECLARED
            .iter()
            .find(|(id, _)| *id == self.id)
            .map(|(_, d)| d)
            .expect("an integration outside ALL")
    }
}

/// What this crate reads of a manifest; the catalog's own reader checks the
/// whole of it.
#[derive(Debug, Deserialize)]
pub struct Declared {
    pub id: String,
    pub name: String,
    pub agent: Agent,
    pub settings: Settings,
    #[serde(default)]
    pub tools: Option<serde::de::IgnoredAny>,
    /// What the box keeps, by table.
    #[serde(default)]
    pub keeps: std::collections::BTreeMap<String, Keeps>,
}

/// Where it is read unless a machine's own row says otherwise.
#[derive(Debug, Deserialize)]
pub struct Settings {
    pub machines: Machines,
}

#[derive(Debug, Deserialize)]
pub struct Machines {
    pub default: bool,
}

#[derive(Debug, Deserialize)]
pub struct Agent {
    /// The version of its messages; another is refused.
    pub protocol: u32,
    /// The systems its reader runs on (`std::env::consts::OS`).
    pub systems: Vec<String>,
}

/// One table: its rows' key, and for a table of detail which table's rows it
/// belongs to, by which field, the days it is kept, and the owner's field that
/// counts it, set to 0 when it goes. A row that owns detail carries when it was:
/// `started_at`, or `updated_at`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Keeps {
    pub key: Vec<String>,
    pub detail_of: Option<String>,
    pub by: Option<String>,
    pub days: Option<u32>,
    pub count: Option<String>,
}

static DECLARED: LazyLock<Vec<(&'static str, Declared)>> = LazyLock::new(|| {
    ALL.iter()
        .map(|i| {
            let d = serde_json::from_str(i.manifest).expect("an integration's manifest");
            (i.id, d)
        })
        .collect()
});

pub fn find(id: &str) -> Option<&'static Integration> {
    ALL.iter().copied().find(|i| i.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_manifest_reads_and_names_its_own_id() {
        for i in ALL {
            let d = i.declared();
            assert_eq!(d.id, i.id);
            assert!(!d.agent.systems.is_empty(), "{}", i.id);
            for (table, k) in &d.keeps {
                assert!(!k.key.is_empty(), "{table}");
                // Detail says whose, by what and for how long, or nothing.
                assert_eq!(k.detail_of.is_some(), k.days.is_some(), "{table}");
                assert_eq!(k.detail_of.is_some(), k.by.is_some(), "{table}");
                assert!(k.count.is_none() || k.detail_of.is_some(), "{table}");
                if let Some(of) = &k.detail_of {
                    assert!(d.keeps.contains_key(of), "{table}");
                }
            }
        }
    }
}
