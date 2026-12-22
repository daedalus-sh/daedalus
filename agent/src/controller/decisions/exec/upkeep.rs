//! What the machines' tables need besides their writes: a start on a store
//! without enrollment (an enrolled one has had them since its first start,
//! first_start.rs) and the daily delete of old game detail.
use crate::service::web::integrations;
use anyhow::Result;
use daedalus_store::{ownership::machines::FAMILY, Store};

/// How long a League game's second-by-second detail is kept (decision 13); its
/// summary is kept for good.
const DETAIL_DAYS: i64 = 90;

/// The daily delete of detail at `now`, League's past `DETAIL_DAYS` and each
/// integration's past its manifest's: how many rows went.
pub fn expire(store: &mut Store, now: chrono::DateTime<chrono::Utc>) -> Result<usize> {
    if !store.has_family(FAMILY)? {
        return Ok(0);
    }
    let before = now - chrono::Duration::days(DETAIL_DAYS);
    let games = store.expire_game_detail(&before.format("%Y-%m-%dT%H:%M:%S").to_string())?;
    Ok(games + integrations::expire(store, now)?)
}

/// Start an empty registry where there is none, and make the history rows'
/// table where that is missing.
pub fn converge(store: &mut Store) -> Result<()> {
    if !store.has_family(FAMILY)? {
        store.begin_machines()?;
    }
    store.converge_history()
}

/// A registry holding these images (`to_jsonb` text), for the readers' tests.
#[cfg(test)]
pub fn registry_for_tests(store: &mut Store, images: &[&str]) -> Result<()> {
    let rows = images
        .iter()
        .map(|i| match serde_json::from_str(i)? {
            serde_json::Value::Object(m) => Ok(m),
            _ => anyhow::bail!("a machine that is not an object"),
        })
        .collect::<Result<Vec<_>>>()?;
    store.stage_machines(&rows)
}

/// The history rows these changes make, for the readers' tests: after the
/// registry's own setup, or on a fresh store.
#[cfg(test)]
pub fn history_for_tests(
    store: &mut Store,
    changes: &[daedalus_store::history::Change<'_>],
) -> Result<()> {
    converge(store)?;
    store.write_games(changes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fresh_store_gets_an_empty_registry_once() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("upkeep-{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        let mut store = Store::open(&dir.join("core.sqlite"))?;
        assert_eq!(expire(&mut store, chrono::Utc::now())?, 0);
        for _ in 0..2 {
            converge(&mut store)?;
            assert!(store.machines()?.is_empty());
        }
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }
}
