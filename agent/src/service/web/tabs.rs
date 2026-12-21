//! `modules.tabs`: the control plane's rail from the modules' own manifests
//! (Daedalus 1.0, wave 6.6.1).
//!
//! Each `module.json` says which pages it fronts (`faces.pages`): the page's
//! category, its place there, the probes that dot it, or that it only joins
//! a page another module owns. The host exports that table with each
//! module's kind and switch (`/export/faces.json`, `nix/lib/manifest/
//! faces.nix`, which also refuses a page with two owners or a joined page
//! with none). This decides, from the table and nothing else, what the rail
//! offers only core pages and pages with an enabled contributor. Resolve
//! joins before filtering so a shared page survives a partial switch-off.
//!
//! The answer is ids and states only. How a page looks, and the code that
//! draws it, is the UI's reviewed release code, selected by the page id
//! (`app/src/lib/modules/faces.ts`). Node answers the same operation from the
//! UI's own tab lists (`legacyTabs`), byte for byte this shape, so `both`
//! compares the manifests against today's rail.
//!
//! A page that selects the generic view (6.6.2) carries that view's id, and
//! the name and mark from its subject, so the rail can label it before the
//! page loads; its subject itself is `modules.page`'s (`module_page.rs`).
//! Node's lists have no such page: `both` reports one as a mismatch.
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
pub(super) struct Data {
    pub(super) modules: BTreeMap<String, Module>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Module {
    pub(super) kind: String,
    pub(super) enabled: bool,
    pub(super) pages: BTreeMap<String, Page>,
    /// Named actions, on a module that is on (`module_page.rs`).
    #[serde(default)]
    pub(super) actions: BTreeMap<String, Action>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Page {
    pub(super) category: String,
    #[serde(default)]
    order: Option<i64>,
    #[serde(default)]
    probes: Vec<String>,
    #[serde(default)]
    join: bool,
    #[serde(default)]
    pub(super) view: Option<String>,
    /// A page its module draws: the tab's name, and the module's mark
    /// (`faces.nix`). A generic page's come from its subject.
    #[serde(default)]
    label: Option<String>,
    #[serde(default)]
    logo: Option<String>,
    /// A rule on the rail before the page.
    #[serde(default)]
    divider: bool,
    /// What a generic page shows (`faces.nix`): passed on as the host wrote it.
    #[serde(default)]
    pub(super) subject: Option<Value>,
}
/// One fixed root verb a module names (`faces.nix` checked it is the
/// module's own and takes no parameter).
#[derive(Deserialize, Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct Action {
    pub(super) label: String,
    pub(super) verb: String,
    pub(super) confirm: String,
    pub(super) unit: String,
    pub(super) timeout_sec: u64,
}

/// One offered page, in the key order Node writes.
#[derive(Serialize, Debug, PartialEq, Eq)]
pub(super) struct Tab {
    id: String,
    state: &'static str,
    owners: Vec<String>,
    probes: Vec<String>,
    /// The reviewed view a page selects; absent for a page drawn by its own.
    #[serde(skip_serializing_if = "Option::is_none")]
    view: Option<String>,
    /// A generic page's name and mark, from its subject, or the ones a page
    /// its module draws declares: plain text and a file name under the UI's
    /// own `public/`, never markup.
    #[serde(skip_serializing_if = "Option::is_none")]
    label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    logo: Option<String>,
    /// A rule on the rail before the page.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    divider: bool,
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
    output(&resolve(&read_faces(ctx).await?)?)
}

/// The modules the export says front one page, sorted (`frontedBy`,
/// host/modules.ts): none for a page it does not offer, or an export this
/// version cannot read.
pub(super) fn fronted_by(bytes: &[u8], category: &str, page: &str) -> Vec<String> {
    resolve(bytes)
        .ok()
        .and_then(|tabs| {
            let list = tabs.categories.get(category)?;
            Some(list.iter().find(|t| t.id == page)?.owners.clone())
        })
        .unwrap_or_default()
}

/// A text field of a generic page's subject.
fn subject_text(p: &Page, field: &str) -> Option<String> {
    let s = p.subject.as_ref()?.get(field)?.as_str()?;
    Some(s.to_owned())
}

/// The export's bytes, as the host wrote them.
pub(super) async fn read_faces(ctx: &Context) -> Result<Vec<u8>, OpError> {
    let path = ctx
        .export
        .as_ref()
        .ok_or(OpError::Failed)?
        .join("faces.json");
    read_bounded(&path, LIMIT).await.ok_or(OpError::Failed)
}

/// The table this version knows, or a failure: another domain or version,
/// or an unknown field anywhere in it.
pub(super) fn parse(bytes: &[u8]) -> Result<Data, OpError> {
    let export: Export = serde_json::from_slice(bytes).map_err(|_| OpError::Failed)?;
    if export.domain != "faces" || export.schema_version != 1 {
        return Err(OpError::Failed);
    }
    // Only the built-in generic view may be selected by a declaration.
    // A page drawn by release code has no view selector or generic subject.
    for module in export.data.modules.values() {
        for page in module.pages.values() {
            match (page.view.as_deref(), &page.subject) {
                (None, None) => {}
                (Some("generic"), Some(Value::Object(_))) if !page.join => {}
                _ => return Err(OpError::Failed),
            }
        }
    }
    Ok(export.data)
}

/// The rail from the export's bytes. Anything that is not the table this
/// version knows — another domain or version, an unknown field, a page with
/// two owners — is a failure, never a partial rail.
pub(super) fn resolve(bytes: &[u8]) -> Result<Tabs, OpError> {
    let data = parse(bytes)?;
    struct Owned {
        order: i64,
        probes: Vec<String>,
        view: Option<String>,
        label: Option<String>,
        logo: Option<String>,
        divider: bool,
        owners: Vec<String>,
        on: bool,
    }
    let mut pages: BTreeMap<(String, String), Owned> = BTreeMap::new();
    let modules = &data.modules;
    for (id, m) in modules {
        let core = m.kind == "core";
        for (key, p) in m.pages.iter().filter(|(_, p)| !p.join) {
            let Some(order) = p.order.filter(|o| *o >= 0) else {
                return Err(OpError::Failed);
            };
            let owned = Owned {
                order,
                probes: p.probes.clone(),
                view: p.view.clone(),
                label: p.label.clone().or_else(|| subject_text(p, "name")),
                logo: p.logo.clone().or_else(|| subject_text(p, "icon")),
                divider: p.divider,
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
        if !page.on {
            continue;
        }
        page.owners.sort();
        categories.entry(category).or_default().push(Tab {
            id,
            state: "on",
            owners: page.owners,
            probes: page.probes,
            view: page.view,
            label: page.label,
            logo: page.logo,
            divider: page.divider,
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
                r#"{"categories":{"media":[{"id":"jellyfin","state":"on","owners":["tv"],"probes":["jellyfin"]},"#,
                r#"{"id":"wanted","state":"on","owners":["seerr","tv"],"probes":["seerr","sonarr"]},"#,
                r#"{"id":"downloaders","state":"on","owners":["metube","tv"],"probes":[]}],"#,
                r#""system":[{"id":"host","state":"on","owners":[],"probes":[]},"#,
                r#"{"id":"memory","state":"on","owners":[],"probes":[]}]}}"#
            )
        );
    }

    // Resolve joins first. Only the last enabled contributor takes a tab away.
    #[test]
    fn switched_off_and_absent_modules_lose_their_tabs() {
        let on =
            export(json!({"a": {"kind": "app", "enabled": true, "pages": {"t": page("c", 1)}}}));
        let off =
            export(json!({"a": {"kind": "app", "enabled": false, "pages": {"t": page("c", 1)}}}));
        let gone = export(json!({}));
        assert_eq!(resolve(&on).unwrap().categories["c"][0].state, "on");
        assert!(resolve(&off).unwrap().categories.is_empty());
        assert!(resolve(&gone).unwrap().categories.is_empty());
    }

    #[test]
    fn generic_pages_require_a_bound_subject_and_a_trusted_view() {
        for p in [
            json!({"category":"c","order":1,"view":"generic"}),
            json!({"category":"c","order":1,"view":"custom","subject":{}}),
            json!({"category":"c","order":1,"subject":{}}),
        ] {
            let bytes = export(json!({"a":{"kind":"app","enabled":true,"pages":{"t":p}}}));
            assert!(parse(&bytes).is_err());
        }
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

    #[test]
    fn a_generic_page_carries_its_view_name_and_mark_and_no_other_does() {
        let bytes = export(json!({
            "zot": {"kind": "infrastructure", "enabled": true, "pages": {"zot": {
                "category": "system", "order": 110, "view": "generic", "probes": ["registry"],
                "subject": {"name": "Zot", "icon": "icon-zot.png", "runs": ["zot"]}}},
                "actions": {"restart": {"label": "Restart", "verb": "zot-restart",
                    "confirm": "Ends pulls.", "unit": "zot-restart.service", "timeoutSec": 60}}},
            "a": {"kind": "app", "enabled": true, "pages": {"a": page("system", 10)}}
        }));
        let text = serde_json::to_string(&resolve(&bytes).unwrap()).unwrap();
        assert_eq!(
            text,
            r#"{"categories":{"system":[{"id":"a","state":"on","owners":["a"],"probes":[]},{"id":"zot","state":"on","owners":["zot"],"probes":["registry"],"view":"generic","label":"Zot","logo":"icon-zot.png"}]}}"#
        );
    }

    #[test]
    fn a_page_its_module_draws_carries_its_label_mark_and_rule() {
        let bytes = export(json!({
            "m": {"kind": "feature", "enabled": true, "pages": {"t": {
                "category": "c", "order": 40, "label": "Tea", "logo": "icon-m.png", "divider": true}}}
        }));
        let text = serde_json::to_string(&resolve(&bytes).unwrap()).unwrap();
        assert_eq!(
            text,
            r#"{"categories":{"c":[{"id":"t","state":"on","owners":["m"],"probes":[],"label":"Tea","logo":"icon-m.png","divider":true}]}}"#
        );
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
