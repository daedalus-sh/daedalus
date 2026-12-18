//! The module keys in the Apply (wave 6.5.5): with the controller as their
//! writer (`fleet.daedalus.modulesWriter = "core"`), the switches, rosters,
//! hidden lists, labels and reach an edit names are written to `modules.json`
//! and `network.json`, never to `site.json`, and the ones `site.json` still
//! holds leave it on the first Apply.
//!
//! The site draft keeps its shape: the editors write `modules.*` into the
//! draft's document as before. What changes is where an Apply puts them. The
//! desired document is rendered as the app renders it (`render::site`), and
//! `site_modules::migrate` cuts its `modules` member out and moves each value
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
    /// The bar's words for the keys the committed `site.json` still holds.
    pub moved: Vec<String>,
}

/// A file the box has not written yet: the managed form with nothing in it.
const EMPTY: &str = "{\"managedBy\":\"daedalus\",\"version\":1,\"modules\":{}}";
const EMPTY_NETWORK: &str = "{\"managedBy\":\"daedalus\",\"version\":1,\"overrides\":{}}";

/// Where the module keys go, for the desired document `desired_site`
/// (`render::site` of it) over the committed files. `network` is
/// `network.json` as the Apply would otherwise write it: the draft's network
/// edit when there is one, else the committed file. `committed` is the
/// committed `site.json` document, for the words of a first move.
///
/// Err: why the Apply is blocked.
pub fn split(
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
    let Some(m) = migrated else {
        return Ok(Split {
            site: desired_site.to_vec(),
            modules: None,
            network: None,
            moved: Vec::new(),
        });
    };
    let modules = match modules {
        Committed::Read(b) if b == m.modules.as_bytes() => None,
        _ => Some(m.modules),
    };
    let held = committed.and_then(|c| c.get("modules"));
    let moved = m
        .moved
        .iter()
        .filter(|path| held.is_some_and(|h| holds(h, path)))
        .filter_map(|path| words(path))
        .collect();
    Ok(Split {
        site: m.site.into_bytes(),
        modules,
        network: m.network,
        moved,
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
        let out = split(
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
        let out = split(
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
        let out = split(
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
        let again = split(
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
            split(s.as_bytes(), None, modules, Committed::Missing, facts)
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
            split(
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
            split(
                flat.as_bytes(),
                None,
                Committed::Read(MODULES.as_bytes()),
                Committed::Missing,
                Some(&o.facts())
            ),
            Err(LAYOUT)
        );
    }
}
