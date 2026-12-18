//! The module keys in the Apply (wave 6.5.5): with the controller as their
//! writer (`fleet.daedalus.modulesWriter = "core"`), the switches, rosters,
//! hidden lists, labels and reach an edit names are written to `modules.json`
//! and `network.json`, never to `site.json`, and the ones `site.json` still
//! holds leave it on the first Apply.
//!
//! The site draft keeps its shape: the editors write `modules.*` into the
//! draft's document as before. What changes is where an Apply puts them. The
//! desired document is rendered as the app renders it (`render::site`), and
//! `sitemodules::migrate` cuts its `modules` member out and moves each value
//! to its own file, so every Apply builds the system the same document built
//! when `site.json` held the keys (the wave's proof, check-site-modules-built.sh).
//!
//! The legacy writer is the default and changes nothing here: `split` is not
//! called, and the plan is the one 6.5.4 made.
//!
//! Pure: bytes in, bytes out.
use super::network::Committed;
use crate::site_modules::{self, Facts, Files, Refusal};
use serde_json::Value;

/// The bar's entry name.
pub const NAME: &str = "modules";

/// Why an Apply cannot be planned with the module keys in their own files.
pub const UNREADABLE: &str = "Cannot read modules.json. Check file access before applying.";
pub const NO_FACTS: &str =
    "The running system's module switches cannot be read. Try again once the export is published.";
pub const INVALID: &str = "Invalid modules.json or network.json. Check the files before applying.";
pub const LAYOUT: &str =
    "site.json or its module keys are not in the shape Daedalus writes. Write it again from Settings › Site.";

/// Who writes the module keys.
#[derive(Clone, Copy)]
pub enum Writer<'a> {
    /// `site.json`, as before 6.5.5.
    Legacy,
    /// `modules.json` and `network.json`: the committed `modules.json` and
    /// what the running system says (None when it cannot be read).
    Core {
        modules: Committed<'a>,
        facts: Option<Facts<'a>>,
    },
}

/// What an Apply writes for the module keys.
#[derive(Debug, PartialEq, Eq)]
pub struct Split {
    /// `site.json` without the member: the bytes to write when it is written.
    pub site: Vec<u8>,
    /// `modules.json`, when it changes.
    pub modules: Option<String>,
    /// `network.json`, when the move changes it (over the draft's own
    /// network edit, when there is one).
    pub network: Option<String>,
    /// The bar's words for the keys the committed `site.json` still holds,
    /// and for each one a draft puts back to the host's word.
    pub moved: Vec<String>,
}

/// A file the box has not written yet: the managed form with nothing in it.
const EMPTY: &str = "{\"managedBy\":\"daedalus\",\"version\":1,\"modules\":{}}";
const EMPTY_NETWORK: &str = "{\"managedBy\":\"daedalus\",\"version\":1,\"overrides\":{}}";

/// Where the module keys go, for the desired document `desired` (the draft
/// over the committed document, before rendering: its nulls are the
/// operator's "back to the host's word", which rendering drops) and
/// `desired_site`, `render::site` of it, over the committed files. `network` is
/// `network.json` as the Apply would otherwise write it: the draft's network
/// edit when there is one, else the committed file. `committed` is the
/// committed `site.json` document, for the words of a first move.
///
/// Err: why the Apply is blocked.
pub fn split(
    desired: &Value,
    desired_site: &[u8],
    committed: Option<&Value>,
    modules: Committed<'_>,
    network: Committed<'_>,
    facts: Option<&Facts<'_>>,
) -> Result<Split, &'static str> {
    let facts = facts.ok_or(NO_FACTS)?;
    let modules_bytes = match modules {
        Committed::Read(b) => b,
        Committed::Missing => EMPTY.as_bytes(),
        Committed::Unreadable => return Err(UNREADABLE),
    };
    let network_bytes = match network {
        Committed::Read(b) => b,
        Committed::Missing => EMPTY_NETWORK.as_bytes(),
        Committed::Unreadable => return Err(super::network::UNREADABLE),
    };
    let migrated = site_modules::migrate(
        &Files {
            site: desired_site,
            modules: modules_bytes,
            network: network_bytes,
        },
        facts,
    )
    .map_err(|r| match r {
        Refusal::Invalid("site.json") | Refusal::Layout => LAYOUT,
        Refusal::Invalid(_) => INVALID,
        // The words name the path; the reason a static string can carry is
        // the kind (the path is the operator's own value, never echoed).
        Refusal::NoDestination(_) => NO_DESTINATION,
        Refusal::Unknown(_) => UNKNOWN,
    })?;
    // None: the rendered document names no module key. A draft whose only
    // edit is a reset renders so (rendering drops a null), and still takes
    // the key out of its file below.
    let (site, migrated_modules, migrated_network, mut moved) = match migrated {
        Some(m) => {
            let held = committed.and_then(|c| c.get("modules"));
            let moved = m
                .moved
                .iter()
                .filter(|path| held.is_some_and(|h| holds(h, path)))
                .filter_map(|path| words(path))
                .collect();
            (m.site.into_bytes(), Some(m.modules), m.network, moved)
        }
        None => (desired_site.to_vec(), None, None, Vec::new()),
    };
    let modules_before = match &migrated_modules {
        Some(text) => text.as_bytes(),
        None => modules_bytes,
    };
    let network_before = migrated_network
        .as_deref()
        .map_or(network_bytes, str::as_bytes);
    let reset = back_to_host(desired, committed, modules_before, network_before)?;
    moved.extend(reset.words);
    let modules_text = reset.modules.or(migrated_modules);
    let modules = modules_text.filter(|text| match modules {
        Committed::Read(b) => b != text.as_bytes(),
        _ => true,
    });
    Ok(Split {
        site,
        modules,
        network: reset.network.or(migrated_network),
        moved,
    })
}

/// What a draft's "back to the host's word" takes out of the moved files.
struct Reset {
    /// `modules.json` without the labels, when one was taken out.
    modules: Option<String>,
    /// `network.json` without the reach, when one was taken out.
    network: Option<String>,
    words: Vec<String>,
}

/// A label or reach the draft sets to null goes back to the host's word: the
/// key leaves `modules.json` or `network.json`, where `migrate` would keep
/// it (a null there moves nothing). A null the committed `site.json` holds
/// too is not an edit but the file's own "not set here", and over its first
/// move keeps meaning that: whatever the files hold stands, as the built
/// system had it.
fn back_to_host(
    desired: &Value,
    committed: Option<&Value>,
    modules: &[u8],
    network: &[u8],
) -> Result<Reset, &'static str> {
    let web_of = |doc: Option<&Value>| {
        doc.and_then(|d| d.get("modules"))
            .and_then(|m| m.get("web"))
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default()
    };
    let (desired_web, committed_web) = (web_of(Some(desired)), web_of(committed));
    let none = Reset {
        modules: None,
        network: None,
        words: Vec::new(),
    };
    // No null in the draft: nothing to take out, and no file to read.
    if !desired_web.values().any(|row| {
        ["label", "public"]
            .iter()
            .any(|f| row.get(*f).is_some_and(Value::is_null))
    }) {
        return Ok(none);
    }
    let mut modules_body = site_modules::managed(modules, "modules.json").map_err(|_| INVALID)?;
    let mut network_body = site_modules::managed(network, "network.json").map_err(|_| INVALID)?;
    let (mut modules_changed, mut network_changed) = (false, false);
    let mut words = Vec::new();
    for (app, row) in &desired_web {
        for field in ["label", "public"] {
            if !row.get(field).is_some_and(Value::is_null) {
                continue;
            }
            let before = committed_web.get(app).and_then(|r| r.get(field));
            if before.is_some_and(Value::is_null) {
                continue;
            }
            let removed = if field == "label" {
                modules_body
                    .get_mut("modules")
                    .and_then(|m| m.get_mut(app))
                    .and_then(|e| e.get_mut("settings"))
                    .and_then(Value::as_object_mut)
                    .is_some_and(|s| s.remove("label").is_some())
            } else {
                let rows = network_body
                    .get_mut("overrides")
                    .and_then(|o| o.get_mut("http"))
                    .and_then(Value::as_object_mut);
                rows.is_some_and(|rows| {
                    let (removed, empty) = match rows.get_mut(app).and_then(Value::as_object_mut) {
                        Some(r) => (r.remove("reach").is_some(), r.is_empty()),
                        None => (false, false),
                    };
                    // A row that held nothing but its reach goes with it.
                    if empty {
                        rows.remove(app);
                    }
                    removed
                })
            };
            modules_changed |= removed && field == "label";
            network_changed |= removed && field == "public";
            // A value site.json held leaves with the member; say so either way.
            if removed || before.is_some() {
                words.push(if field == "label" {
                    format!("{app} hostname label goes back to the host's word")
                } else {
                    format!("{app} reach goes back to the host's word")
                });
            }
        }
    }
    Ok(Reset {
        modules: modules_changed.then(|| site_modules::render(&modules_body)),
        network: network_changed.then(|| site_modules::render(&network_body)),
        words,
    })
}

/// A value the spec gives no file yet: a label for a webApp that is not a
/// module's own, reach for one that takes no site policy, a roster for a
/// module this box does not declare.
pub const NO_DESTINATION: &str = "A module key in site.json has no file to move to (a label or reach for a hostname no module owns, or a roster for a module this box does not have). Remove it from site.json before applying.";
pub const UNKNOWN: &str =
    "site.json holds a module key Daedalus does not know. Remove it before applying.";

/// Whether the committed `modules` member holds `path` (`modules.<a>.<b>[.<c>]`).
fn holds(member: &Value, path: &str) -> bool {
    let mut parts = path.split('.').skip(1);
    let (Some(section), Some(id)) = (parts.next(), parts.next()) else {
        return false;
    };
    let Some(v) = member.get(section).and_then(|s| s.get(id)) else {
        return false;
    };
    match parts.next() {
        None => true,
        Some(field) => v.get(field).is_some_and(|f| !f.is_null()),
    }
}

/// The bar's words for one move.
fn words(path: &str) -> Option<String> {
    let parts: Vec<&str> = path.split('.').collect();
    Some(match parts.as_slice() {
        ["modules", "enabled", id] => format!("{id} switch moves to modules.json"),
        ["modules", "web", app, "label"] => format!("{app} hostname label moves to modules.json"),
        ["modules", "web", app, "public"] => format!("{app} reach moves to network.json"),
        ["modules", "players", id] => format!("{id} players move to modules.json"),
        ["modules", "hiddenProjects", id] => format!("{id} hidden projects move to modules.json"),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `split` of a document given as its text, as the executor hands it both.
    fn split_text(
        site: &[u8],
        committed: Option<&Value>,
        modules: Committed<'_>,
        network: Committed<'_>,
        facts: Option<&Facts<'_>>,
    ) -> Result<Split, &'static str> {
        let desired: Value = serde_json::from_slice(site).unwrap_or(Value::Null);
        split(&desired, site, committed, modules, network, facts)
    }
    use std::collections::{BTreeMap, BTreeSet};

    const MODULES: &str = "{\"managedBy\":\"daedalus\",\"version\":1,\n  \"modules\": {\n    \"n8n\": {\n      \"enabled\": true,\n      \"parts\": {},\n      \"settings\": {}\n    }\n  }\n}\n";

    fn site(member: &str) -> String {
        format!("{{\n  \"identity\": {{\n    \"timezone\": \"UTC\"\n  }}{member}\n}}\n")
    }

    struct Owned {
        http: BTreeSet<String>,
        switches: BTreeMap<String, bool>,
    }

    impl Owned {
        fn facts(&self) -> Facts<'_> {
            Facts {
                http: &self.http,
                switches: &self.switches,
            }
        }
    }

    fn owned() -> Owned {
        Owned {
            http: BTreeSet::from(["grocy".to_string()]),
            switches: BTreeMap::from([("n8n".to_string(), true), ("grocy".to_string(), true)]),
        }
    }

    #[test]
    fn a_document_without_module_keys_writes_no_module_file() {
        let o = owned();
        let s = site("");
        let out = split_text(
            s.as_bytes(),
            None,
            Committed::Read(MODULES.as_bytes()),
            Committed::Missing,
            Some(&o.facts()),
        )
        .unwrap();
        assert_eq!(out.site, s.as_bytes());
        assert_eq!((out.modules, out.network), (None, None));
        assert!(out.moved.is_empty());
    }

    #[test]
    fn the_keys_leave_site_json_for_their_files() {
        let o = owned();
        let s = site(",\n  \"modules\": {\n    \"enabled\": {\n      \"n8n\": false\n    },\n    \"web\": {\n      \"grocy\": {\n        \"public\": true\n      }\n    }\n  }");
        let committed: Value = serde_json::from_str(&s).unwrap();
        let out = split_text(
            s.as_bytes(),
            Some(&committed),
            Committed::Read(MODULES.as_bytes()),
            Committed::Missing,
            Some(&o.facts()),
        )
        .unwrap();
        assert_eq!(out.site, site("").as_bytes());
        let modules: Value = serde_json::from_str(out.modules.as_deref().unwrap()).unwrap();
        assert_eq!(modules["modules"]["n8n"]["enabled"], false);
        let network: Value = serde_json::from_str(out.network.as_deref().unwrap()).unwrap();
        assert_eq!(network["overrides"]["http"]["grocy"]["reach"], "public");
        assert_eq!(
            out.moved,
            [
                "n8n switch moves to modules.json",
                "grocy reach moves to network.json"
            ]
        );
    }

    #[test]
    fn an_edit_after_the_move_has_no_move_words() {
        let o = owned();
        // The committed document no longer holds the key: the draft's edit
        // lands in modules.json, worded by the site entry, not here.
        let s = site(",\n  \"modules\": {\n    \"enabled\": {\n      \"n8n\": false\n    }\n  }");
        let committed: Value = serde_json::from_str(&site("")).unwrap();
        let out = split_text(
            s.as_bytes(),
            Some(&committed),
            Committed::Read(MODULES.as_bytes()),
            Committed::Missing,
            Some(&o.facts()),
        )
        .unwrap();
        assert!(out.moved.is_empty());
        assert!(out.modules.is_some());
        // The same value as committed: modules.json unchanged.
        let on = site(",\n  \"modules\": {\n    \"enabled\": {\n      \"n8n\": true\n    }\n  }");
        let again = split_text(
            on.as_bytes(),
            Some(&committed),
            Committed::Read(MODULES.as_bytes()),
            Committed::Missing,
            Some(&o.facts()),
        )
        .unwrap();
        assert_eq!(again.modules, None);
    }

    #[test]
    fn what_cannot_be_read_or_moved_blocks() {
        let o = owned();
        let s = site(",\n  \"modules\": {\n    \"enabled\": {\n      \"n8n\": false\n    }\n  }");
        let run = |modules, facts: Option<&Facts<'_>>| {
            split_text(s.as_bytes(), None, modules, Committed::Missing, facts)
        };
        assert_eq!(
            run(Committed::Read(MODULES.as_bytes()), None),
            Err(NO_FACTS)
        );
        assert_eq!(
            run(Committed::Unreadable, Some(&o.facts())),
            Err(UNREADABLE)
        );
        assert_eq!(
            run(Committed::Read(b"{}"), Some(&o.facts())),
            Err(INVALID),
            "a modules.json without its header"
        );
        // No modules.json yet: one is made.
        let made = run(Committed::Missing, Some(&o.facts())).unwrap();
        assert!(made
            .modules
            .unwrap()
            .starts_with("{\"managedBy\":\"daedalus\",\"version\":1,\n"));
        let roster =
            site(",\n  \"modules\": {\n    \"players\": {\n      \"factorio\": []\n    }\n  }");
        assert_eq!(
            split_text(
                roster.as_bytes(),
                None,
                Committed::Read(MODULES.as_bytes()),
                Committed::Missing,
                Some(&o.facts())
            ),
            Err(NO_DESTINATION)
        );
        let flat = "{\"identity\":{},\"modules\":{\"enabled\":{\"n8n\":false}}}";
        assert_eq!(
            split_text(
                flat.as_bytes(),
                None,
                Committed::Read(MODULES.as_bytes()),
                Committed::Missing,
                Some(&o.facts())
            ),
            Err(LAYOUT)
        );
    }

    /// `modules.json` and `network.json` after the move: grocy's label and
    /// reach live there, and the reach row holds nothing else.
    const MOVED_MODULES: &str = "{\"managedBy\":\"daedalus\",\"version\":1,\n  \"modules\": {\n    \"grocy\": {\n      \"enabled\": true,\n      \"parts\": {},\n      \"settings\": {\n        \"label\": \"food\"\n      }\n    }\n  }\n}\n";
    const MOVED_NETWORK: &str = "{\"managedBy\":\"daedalus\",\"version\":1,\n  \"overrides\": {\n    \"http\": {\n      \"grocy\": {\n        \"reach\": \"public\"\n      }\n    }\n  }\n}\n";
    const NULLS: &str = ",\n  \"modules\": {\n    \"web\": {\n      \"grocy\": {\n        \"label\": null,\n        \"public\": null\n      }\n    }\n  }";

    #[test]
    fn back_to_the_host_s_word_takes_the_key_out_of_its_file() {
        let o = owned();
        // The cog's reset after the move: site.json holds no modules member,
        // the draft names both fields null.
        let committed: Value = serde_json::from_str(&site("")).unwrap();
        let out = split_text(
            site(NULLS).as_bytes(),
            Some(&committed),
            Committed::Read(MOVED_MODULES.as_bytes()),
            Committed::Read(MOVED_NETWORK.as_bytes()),
            Some(&o.facts()),
        )
        .unwrap();
        assert_eq!(out.site, site("").as_bytes());
        let modules: Value = serde_json::from_str(out.modules.as_deref().unwrap()).unwrap();
        assert_eq!(
            modules["modules"]["grocy"]["settings"],
            serde_json::json!({})
        );
        assert_eq!(modules["modules"]["grocy"]["enabled"], true);
        let network: Value = serde_json::from_str(out.network.as_deref().unwrap()).unwrap();
        assert_eq!(network["overrides"]["http"], serde_json::json!({}));
        assert!(out
            .network
            .unwrap()
            .starts_with("{\"managedBy\":\"daedalus\",\"version\":1,"));
        assert_eq!(
            out.moved,
            [
                "grocy hostname label goes back to the host's word",
                "grocy reach goes back to the host's word"
            ]
        );
        // Nothing left to take out: no file changes, no words.
        let bare = split_text(
            site(NULLS).as_bytes(),
            Some(&committed),
            Committed::Read(MODULES.as_bytes()),
            Committed::Missing,
            Some(&o.facts()),
        )
        .unwrap();
        assert_eq!((bare.modules, bare.network), (None, None));
        assert!(bare.moved.is_empty());
    }

    #[test]
    fn a_null_site_json_holds_keeps_the_files_values_over_the_move() {
        let o = owned();
        // site.json's own "not set here", carried into the draft unchanged:
        // the first move keeps what the files hold, as the built system had it.
        let committed: Value = serde_json::from_str(&site(NULLS)).unwrap();
        let out = split_text(
            site(NULLS).as_bytes(),
            Some(&committed),
            Committed::Read(MOVED_MODULES.as_bytes()),
            Committed::Read(MOVED_NETWORK.as_bytes()),
            Some(&o.facts()),
        )
        .unwrap();
        assert_eq!(out.site, site("").as_bytes());
        assert_eq!((out.modules, out.network), (None, None));
        assert!(out.moved.is_empty());
        // A value site.json held, put back to the host's word in the same
        // draft: it leaves with the member, and the bar says so.
        let held = site(",\n  \"modules\": {\n    \"web\": {\n      \"grocy\": {\n        \"label\": \"pantry\"\n      }\n    }\n  }");
        let committed: Value = serde_json::from_str(&held).unwrap();
        let out = split_text(
            site(NULLS).as_bytes(),
            Some(&committed),
            Committed::Read(MODULES.as_bytes()),
            Committed::Missing,
            Some(&o.facts()),
        )
        .unwrap();
        assert_eq!(
            out.moved,
            ["grocy hostname label goes back to the host's word"]
        );
    }
}
