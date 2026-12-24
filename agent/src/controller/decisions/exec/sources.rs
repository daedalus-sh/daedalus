//! The sync's other half: the models from outside the house. One turn reads
//! LiteLLM once, takes over what was added there by hand, and brings each
//! source's rows where the store says (`litellm::outside::follow`). A source
//! that cannot be followed keeps what already serves, says why on its own
//! record, and holds up no other.
use anyhow::Result;
use daedalus_controller_core::litellm::{
    outside::{self, Held, Outside, Source},
    Skipped, Summary,
};
use daedalus_store::Store;
use std::collections::BTreeSet;

/// Who the store says wrote what a sync found.
const ACTOR: &str = "daedalus";

/// One turn at `now` (milliseconds); what it did joins `out`.
pub fn sync(store: &mut Store, gw: &mut dyn Outside, now: i64, out: &mut Summary) -> Result<()> {
    let seen = gw
        .info()
        .and_then(|rows| Ok((outside::hands(gw, &rows)?, gw.credentials()?, rows)));
    let (hands, credentials, rows) = match seen {
        Ok(seen) => seen,
        Err(e) => {
            for kept in store.sources()? {
                store.source_followed(&kept.source.id, Some(&e), now / 1000)?;
            }
            out.error.get_or_insert(e);
            return Ok(());
        }
    };
    let known: BTreeSet<String> = ids(store)?;
    // A store that lost its record: LiteLLM's rows still say what it was.
    let owners: BTreeSet<&str> = rows.iter().filter_map(outside::owner).collect();
    for id in owners.into_iter().filter(|id| !known.contains(*id)) {
        store.add_source(&outside::recovered(id, &rows), ACTOR)?;
    }
    for hand in &hands {
        let id = hand.kind.prefix().unwrap_or_default();
        if store.source(id)?.is_none() {
            store.add_source(&outside::taken(hand.kind, &hands), ACTOR)?;
        } else {
            store.change_source(id, ACTOR, None, |s| {
                *s = outside::joined(s.clone(), &hands);
            })?;
        }
    }
    let held = Held {
        rows: &rows,
        hands: &hands,
        credentials: &credentials,
    };
    for kept in store.sources()? {
        let source = kept.source;
        match outside::follow(gw, &source, &held) {
            Ok(did) => {
                out.created.extend(did.added);
                out.deleted.extend(did.removed);
                out.kept.extend(did.kept);
                if source.leaving {
                    store.drop_source(&source.id)?;
                } else {
                    store.source_followed(&source.id, None, now / 1000)?;
                }
            }
            Err(why) => {
                store.source_followed(&source.id, Some(&why), now / 1000)?;
                out.skipped.push(Skipped {
                    alias: source.name,
                    why,
                });
            }
        }
    }
    // A key whose source is gone: a removal that stopped half way.
    let known = ids(store)?;
    for name in &credentials {
        let id = outside::credential_owner(name);
        if id.is_some_and(|id| !known.contains(id)) {
            if let Err(why) = gw.drop_credential(name) {
                out.error.get_or_insert(why);
            }
        }
    }
    Ok(())
}

fn ids(store: &Store) -> Result<BTreeSet<String>> {
    let id = |s: Source| s.id;
    Ok(store.sources()?.into_iter().map(|k| id(k.source)).collect())
}

#[cfg(test)]
mod tests;
