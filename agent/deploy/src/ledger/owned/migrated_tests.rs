//! A version 1 store, migrated: this crate's tables and reads are those of a
//! store that started fresh.
use super::*;
use daedalus_store::compare::V1;
use std::path::PathBuf;

struct Dir(PathBuf);
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn dir(name: &str) -> Result<Dir> {
    let dir = std::env::temp_dir().join(format!("deploy-{name}-{}", std::process::id()));
    std::fs::create_dir(&dir)?;
    Ok(Dir(dir))
}

/// Every deploy table's columns and every deploy index, whatever text made them.
fn shape(path: &Path) -> Result<Vec<String>> {
    let db = open(path)?;
    let mut stmt = db.prepare(
        "SELECT m.name||' '||c.cid||' '||c.name||' '||c.type||' '||c.\"notnull\"||' '||c.pk
           FROM sqlite_schema m, pragma_table_info(m.name) c
          WHERE m.type='table' AND m.name LIKE 'deploy\\_%' ESCAPE '\\'
         UNION ALL
         SELECT name||' '||sql FROM sqlite_schema
          WHERE type='index' AND sql IS NOT NULL AND tbl_name LIKE 'deploy\\_%' ESCAPE '\\'
         ORDER BY 1",
    )?;
    let rows = stmt.query_map([], |r| r.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

#[test]
fn a_migrated_ledger_is_a_fresh_one_with_its_rows() -> Result<()> {
    let old = dir("migrated")?;
    let path = old.0.join("core.sqlite");
    let db = Connection::open(&path)?;
    db.execute_batch(V1)?;
    // The reads refuse a file the store has not migrated.
    assert!(Ledger::open_owned(&path).is_err());
    let count = |table: &str| -> Result<usize> {
        Ok(db.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))?)
    };
    let (builds, deploys) = (count("deploy_builds")?, count("deploy_deployments")?);
    assert!(builds > 0 && deploys > 0);
    drop(db);
    // Already started: migrated, and nothing written over it.
    assert!(!Ledger::begin_owned(&path)?);

    let new = dir("fresh")?;
    let fresh = new.0.join("core.sqlite");
    Store::open(&fresh)?;
    assert!(Ledger::open_owned(&fresh).is_err());
    assert!(Ledger::begin_owned(&fresh)?);
    assert_eq!(shape(&path)?, shape(&fresh)?);

    let copy = Ledger::owned_snapshot(&path)?;
    let rows = Ledger::open_owned(&path)?.images()?;
    assert_eq!((rows[4].len(), rows[3].len()), (builds, deploys));
    assert_eq!(copy.apps.len(), 1);
    assert!(copy.settings.contains_key("builds.lastSweep"));
    let ledger = Ledger::open_owned(&path)?;
    assert_eq!(ledger.owned_apps()?, copy.apps);
    assert!(ledger.owned_setting("builds.lastSweep")?.is_some());
    ledger.setup_memory()?;
    let empty = Ledger::owned_snapshot(&fresh)?;
    assert!(empty.apps.is_empty() && empty.settings.is_empty());
    Ok(())
}
