//! Where a folder of the plan is on one computer.
//!
//! The plan says which folders there are; the computer knows its own Daedalus
//! folder and, where one is kept elsewhere, the place recorded for it.
//! NixOS answers the same in nix/lib/plan/places.nix: one list of cases
//! (nix/tests/places.json) holds the two together.

use crate::document::{Folder, Kind};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// A folder that is not in the Daedalus folder.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Place {
    pub at: String,
    /// The ID of the file system it is on, so that an empty mount point or
    /// another disk is not taken for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disk: Option<String>,
}

/// By app, then by folder.
pub type Places = BTreeMap<String, BTreeMap<String, Place>>;

#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub path: String,
    /// It is where it was recorded to be, not in the Daedalus folder.
    pub recorded: bool,
    pub disk: Option<String>,
}

/// The folder's own name, without the part of it that is meant.
pub fn own_name(name: &str) -> &str {
    name.split_once('/').map_or(name, |(own, _)| own)
}

/// The place of the folder `name` of `app`, or why nobody knows it.
pub fn find(
    root: &str,
    places: &Places,
    app: &str,
    name: &str,
    f: &Folder,
) -> Result<Found, String> {
    let own = own_name(name);
    let part = &name[own.len()..];
    let recorded = |app: &str| places.get(app)?.get(own);
    let place = match (recorded(app), f.person()) {
        (Some(p), _) => Some(p),
        (None, Some(person)) => {
            return Err(format!(
                "nobody has said where {person}'s folder is on this computer"
            ))
        }
        (None, None) => recorded(&f.owner),
    };
    Ok(match place {
        Some(p) => Found {
            path: format!("{}{part}", p.at),
            recorded: true,
            disk: p.disk.clone(),
        },
        None => {
            let shelf = match f.kind {
                Kind::Cache => "cache",
                Kind::State | Kind::Library => "apps",
            };
            Found {
                path: format!("{root}/{shelf}/{}/{name}", f.owner),
                recorded: false,
                disk: None,
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Cases {
        root: String,
        places: Places,
        cases: Vec<Case>,
    }
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Case {
        app: String,
        name: String,
        folder: Folder,
        /// Absent: nobody knows.
        path: Option<String>,
        disk: Option<String>,
    }

    #[test]
    fn a_folder_is_where_it_was_recorded_or_in_the_daedalus_folder() {
        let c: Cases =
            serde_json::from_str(include_str!("../../../nix/tests/places.json")).unwrap();
        for case in c.cases {
            let found = find(&c.root, &c.places, &case.app, &case.name, &case.folder);
            let at = format!("{}/{}", case.app, case.name);
            assert_eq!(
                found.as_ref().ok().map(|f| &f.path),
                case.path.as_ref(),
                "{at}"
            );
            assert_eq!(found.ok().and_then(|f| f.disk), case.disk, "{at}");
        }
    }
}
