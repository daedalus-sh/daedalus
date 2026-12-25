//! Apply bar wording. Entry IDs follow JS Array.sort (UTF-16, even for
//! numeric keys). Within a roster or project list preserve insertion order.
use super::super::Player;
use super::{BTreeMap, BTreeSet, Site};

/// The fields shown by what moved in them, in the bar's order.
pub(super) const WORDED: [&str; 5] = [
    "modules.enabled",
    "modules.web",
    "modules.players",
    "modules.hiddenProjects",
    "github.trustedAccounts",
];

fn ids<'a, T>(a: &'a BTreeMap<String, T>, b: &'a BTreeMap<String, T>) -> Vec<&'a String> {
    let mut keys: Vec<_> = a.keys().chain(b.keys()).collect();
    keys.sort_unstable_by(|x, y| x.encode_utf16().cmp(y.encode_utf16()));
    keys.dedup();
    keys
}

pub(super) fn bar(before: &Site, after: &Site, fields: &[&str]) -> Vec<String> {
    fields
        .iter()
        .flat_map(|f| {
            if WORDED.contains(f) {
                words(f, before, after)
            } else {
                vec![(*f).to_owned()]
            }
        })
        .collect()
}

/// What moved in one of the [`WORDED`] fields. Empty: nothing did.
pub(super) fn words(field: &str, before: &Site, after: &Site) -> Vec<String> {
    let mut out = Vec::new();
    let (a, b) = (&before.modules, &after.modules);
    match field {
        "modules.enabled" => {
            for id in ids(&a.enabled, &b.enabled) {
                if a.enabled.get(id) != b.enabled.get(id) {
                    let state = match b.enabled.get(id) {
                        Some(true) => "on",
                        Some(false) => "off",
                        None => "as the host says",
                    };
                    out.push(format!("{id} {state}"));
                }
            }
        }
        "modules.web" => {
            for id in ids(&a.web, &b.web) {
                let (old, new) = (a.web.get(id), b.web.get(id));
                let label = new.and_then(|w| w.label.as_deref());
                if old.and_then(|w| w.label.as_deref()) != label {
                    out.push(format!("{id} at {}", label.unwrap_or("its own name")));
                }
                let public = new.and_then(|w| w.public);
                if old.and_then(|w| w.public) != public {
                    let state = match public {
                        Some(true) => "public",
                        Some(false) => "on the LAN only",
                        None => "exposed as the host says",
                    };
                    out.push(format!("{id} {state}"));
                }
            }
        }
        "modules.players" => {
            for id in ids(&a.players, &b.players) {
                let old = a.players.get(id).map_or(&[][..], Vec::as_slice);
                let new = b.players.get(id).map_or(&[][..], Vec::as_slice);
                roster(&mut out, id, old, new);
            }
        }
        "modules.hiddenProjects" => {
            for id in ids(&a.hidden_projects, &b.hidden_projects) {
                let old = a.hidden_projects.get(id).map_or(&[][..], Vec::as_slice);
                let new = b.hidden_projects.get(id).map_or(&[][..], Vec::as_slice);
                for (roots, other, state) in [(new, old, "hidden"), (old, new, "shown")] {
                    let mut seen: BTreeSet<_> = other.iter().collect();
                    for root in roots {
                        if seen.insert(root) {
                            let name = root.rsplit('/').find(|s| !s.is_empty()).unwrap_or(root);
                            out.push(format!("{id}: {name} {state}"));
                        }
                    }
                }
            }
        }
        // By number: a renamed account is the same account.
        "github.trustedAccounts" => {
            let (old, new) = (
                &before.github.trusted_accounts,
                &after.github.trusted_accounts,
            );
            for (accounts, other, state) in [(new, old, "trusted"), (old, new, "untrusted")] {
                let known: BTreeSet<_> = other.iter().map(|a| a.id).collect();
                for account in accounts {
                    if !known.contains(&account.id) {
                        out.push(format!("github: {} {state}", account.login));
                    }
                }
            }
        }
        _ => {}
    }
    out
}

// JS Map keeps the first position and last value for a repeated UUID.
fn roster(out: &mut Vec<String>, id: &str, old: &[Player], new: &[Player]) {
    fn index(players: &[Player]) -> (Vec<&str>, BTreeMap<&str, &Player>) {
        let mut order = Vec::new();
        let mut by_id = BTreeMap::new();
        for p in players {
            if by_id.insert(p.uuid.as_str(), p).is_none() {
                order.push(p.uuid.as_str());
            }
        }
        (order, by_id)
    }
    let (previous, a) = index(old);
    let (current, b) = index(new);
    for uuid in current {
        let p = b[uuid];
        let state = match a.get(uuid) {
            None if p.op => "in as op",
            None => "in",
            Some(was) if was.op == p.op => continue,
            Some(_) if p.op => "op",
            Some(_) => "not op",
        };
        out.push(format!("{id}: {} {state}", p.name));
    }
    for uuid in previous {
        if !b.contains_key(uuid) {
            out.push(format!("{id}: {} out", a[uuid].name));
        }
    }
}
