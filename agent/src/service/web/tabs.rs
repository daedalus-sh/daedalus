//! `modules.tabs`: the control plane's rail from the modules' own manifests
//! (Daedalus 1.0, wave 6.6.1).
//!
//! Each `module.json` says which pages it fronts (`faces.pages`): the page's
//! category, its place there, the probes that dot it, or that it only joins
//! a page another module owns. The host exports that table with each
//! module's kind and switch (`/export/faces.json`, `nix/lib/manifest/
//! faces.nix`, which also refuses a page with two owners or a joined page
//! with none). This decides, from the table and nothing else, what the rail
//! offers: per category, the owned pages in their order, each `on` when the
//! box's own (`core`) or when any module fronting it is switched on, `off`
//! when every one is off. A page no definition declares is not offered.
//!
//! The answer is ids and states only. How a page looks, and the code that
//! draws it, is the UI's reviewed release code, selected by the page id
//! (`app/src/lib/modules/faces.ts`). Node answers the same operation from the
//! UI's own tab lists (`legacyTabs`), byte for byte this shape, so `both`
//! compares the manifests against today's rail.
use super::operations::{ignored, output, read_bounded, Context, OpError, Reply};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::{future::Future, pin::Pin};

/// The largest export this reads; today's is a few kilobytes.
const LIMIT: u64 = 1024 * 1024;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Export {
    domain: String,
    schema_version: u32,
    data: Data,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Data {
    modules: BTreeMap<String, Module>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Module {
    kind: String,
    enabled: bool,
    pages: BTreeMap<String, Page>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Page {
    category: String,
    #[serde(default)]
    order: Option<i64>,
    #[serde(default)]
    probes: Vec<String>,
    #[serde(default)]
    join: bool,
    #[serde(default)]
    view: Option<String>,
}

/// One offered page, in the key order Node writes.
#[derive(Serialize, Debug, PartialEq, Eq)]
pub(super) struct Tab {
    id: String,
    state: &'static str,
    owners: Vec<String>,
    probes: Vec<String>,
}
#[derive(Serialize, Debug, PartialEq, Eq)]
pub(super) struct Tabs {
    categories: BTreeMap<String, Vec<Tab>>,
}

pub(super) fn tabs_entry(
    ctx: &Context,
    input: Value,
) -> Pin<Box<dyn Future<Output = Reply> + Send + '_>> {
    Box::pin(tabs(ctx, input))
}
async fn tabs(ctx: &Context, input: Value) -> Reply {
    ignored(input);
    let path = ctx
        .export
        .as_ref()
        .ok_or(OpError::Failed)?
        .join("faces.json");
    let bytes = read_bounded(&path, LIMIT).await.ok_or(OpError::Failed)?;
    output(&resolve(&bytes)?)
}

/// The rail from the export's bytes. Anything that is not the table this
/// version knows — another domain or version, an unknown field, a page with
/// two owners — is a failure, never a partial rail.
pub(super) fn resolve(bytes: &[u8]) -> Result<Tabs, OpError> {
    let export: Export = serde_json::from_slice(bytes).map_err(|_| OpError::Failed)?;
    if export.domain != "faces" || export.schema_version != 1 {
        return Err(OpError::Failed);
    }
    struct Owned {
        order: i64,
        probes: Vec<String>,
        owners: Vec<String>,
        on: bool,
    }
    let mut pages: BTreeMap<(String, String), Owned> = BTreeMap::new();
    let modules = &export.data.modules;
    for (id, m) in modules {
        let core = m.kind == "core";
        for (key, p) in m.pages.iter().filter(|(_, p)| !p.join) {
            let Some(order) = p.order.filter(|o| *o >= 0) else {
                return Err(OpError::Failed);
            };
            // A page that selects a view other than its own is the generic
            // module page (6.6.2); the rail offers it like any other.
            let _ = &p.view;
            let owned = Owned {
                order,
                probes: p.probes.clone(),
                owners: if core { vec![] } else { vec![id.clone()] },
                on: core || m.enabled,
            };
            if pages
                .insert((p.category.clone(), key.clone()), owned)
                .is_some()
            {
                return Err(OpError::Failed);
            }
        }
    }
    for (id, m) in modules {
        for (key, p) in m.pages.iter().filter(|(_, p)| p.join) {
            // A joined page whose owner the host does not have: the host's
            // evaluation refuses it, so it never reaches here; skipped all
            // the same, as a page no definition owns.
            let Some(owned) = pages.get_mut(&(p.category.clone(), key.clone())) else {
                continue;
            };
            if m.kind != "core" {
                owned.owners.push(id.clone());
            }
            owned.on |= m.kind == "core" || m.enabled;
        }
    }
    let mut ordered: Vec<_> = pages.into_iter().collect();
    ordered.sort_by(|((ca, ka), a), ((cb, kb), b)| {
        ca.cmp(cb).then(a.order.cmp(&b.order)).then(ka.cmp(kb))
    });
    let mut categories: BTreeMap<String, Vec<Tab>> = BTreeMap::new();
    for ((category, id), mut page) in ordered {
        page.owners.sort();
        categories.entry(category).or_default().push(Tab {
            id,
            state: if page.on { "on" } else { "off" },
            owners: page.owners,
            probes: page.probes,
        });
    }
    Ok(Tabs { categories })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn export(modules: Value) -> Vec<u8> {
        serde_json::to_vec(&json!({
            "daedalusExport": 1, "domain": "faces", "schemaVersion": 1, "source": "nix",
            "revision": null, "data": {"modules": modules}
        }))
        .unwrap()
    }
    fn page(category: &str, order: i64) -> Value {
        json!({"category": category, "order": order})
    }

    #[test]
    fn orders_joins_and_switches() {
        let bytes = export(json!({
            "daedalus": {"kind": "core", "enabled": true, "pages": {
                "host": page("system", 10), "memory": page("system", 20)
            }},
            "tv": {"kind": "app", "enabled": true, "pages": {
                "wanted": {"category": "media", "order": 40, "probes": ["seerr", "sonarr"]},
                "jellyfin": {"category": "media", "order": 10, "probes": ["jellyfin"]},
                "downloaders": {"category": "media", "join": true}
            }},
            "seerr": {"kind": "app", "enabled": false, "pages": {
                "wanted": {"category": "media", "join": true}
            }},
            "metube": {"kind": "app", "enabled": false, "pages": {
                "downloaders": {"category": "media", "order": 60}
            }},
            "stirling-pdf": {"kind": "app", "enabled": false, "pages": {
                "tools": {"category": "home", "order": 60, "probes": ["stirling-pdf"]}
            }}
        }));
        let body = serde_json::to_string(&resolve(&bytes).unwrap()).unwrap();
        assert_eq!(
            body,
            concat!(
                r#"{"categories":{"home":[{"id":"tools","state":"off","owners":["stirling-pdf"],"probes":["stirling-pdf"]}],"#,
                r#""media":[{"id":"jellyfin","state":"on","owners":["tv"],"probes":["jellyfin"]},"#,
                r#"{"id":"wanted","state":"on","owners":["seerr","tv"],"probes":["seerr","sonarr"]},"#,
                r#"{"id":"downloaders","state":"on","owners":["metube","tv"],"probes":[]}],"#,
                r#""system":[{"id":"host","state":"on","owners":[],"probes":[]},"#,
                r#"{"id":"memory","state":"on","owners":[],"probes":[]}]}}"#
            )
        );
    }

    /// A module switched off in a test evaluation: its page stays offered,
    /// marked off (the page draws its switch); a module the host does not
    /// import declares nothing, so its page is gone.
    #[test]
    fn a_switched_off_module_turns_its_page_off_and_an_absent_one_loses_it() {
        let on =
            export(json!({"a": {"kind": "app", "enabled": true, "pages": {"t": page("c", 1)}}}));
        let off =
            export(json!({"a": {"kind": "app", "enabled": false, "pages": {"t": page("c", 1)}}}));
        let gone = export(json!({}));
        assert_eq!(resolve(&on).unwrap().categories["c"][0].state, "on");
        assert_eq!(resolve(&off).unwrap().categories["c"][0].state, "off");
        assert!(resolve(&gone).unwrap().categories.is_empty());
    }

    #[test]
    fn refuses_what_it_does_not_know() {
        let two_owners = export(json!({
            "a": {"kind": "app", "enabled": true, "pages": {"t": page("c", 1)}},
            "b": {"kind": "app", "enabled": true, "pages": {"t": page("c", 2)}}
        }));
        let no_order = export(
            json!({"a": {"kind": "app", "enabled": true, "pages": {"t": {"category": "c"}}}}),
        );
        let code = export(
            json!({"a": {"kind": "app", "enabled": true, "pages": {"t": {"category": "c", "order": 1, "script": "x"}}}}),
        );
        let wrong = br#"{"domain":"modules","schemaVersion":1,"data":{"modules":{}}}"#;
        let newer = br#"{"domain":"faces","schemaVersion":2,"data":{"modules":{}}}"#;
        for bytes in [&two_owners[..], &no_order, &code, wrong, newer, b"not json"] {
            assert!(resolve(bytes).is_err());
        }
    }

    #[test]
    fn an_orphan_join_is_not_offered() {
        let bytes = export(
            json!({"b": {"kind": "app", "enabled": true, "pages": {"t": {"category": "c", "join": true}}}}),
        );
        assert!(resolve(&bytes).unwrap().categories.is_empty());
    }

    #[tokio::test]
    async fn without_the_export_it_fails() {
        let dir = std::env::temp_dir().join(format!("tabs-{}", std::process::id()));
        let ctx = Context {
            export: Some(dir),
            zoneinfo: "/nonexistent".into(),
            labels: None,
            feeds: None,
            bridge_status: None,
            matrix_status: None,
        };
        assert!(matches!(
            tabs(&ctx, Value::Null).await,
            Err(OpError::Failed)
        ));
    }
}
