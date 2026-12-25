//! Store 1 to 2: one writer. A store of version 1 also said which of two
//! control planes wrote each family (`owners`), kept a feed for the other one
//! and the rows of its enrollment that nothing reads. Version 2 drops them.
//!
//! One transaction: the file is version 1 or version 2, never between. What
//! would change a right or lose a run in flight is checked first, and a store
//! that fails a check is left as it is; the previous engine still opens it.
//! An older engine refuses version 2, so the way back is a copy taken before.
use super::*;
use rusqlite::OptionalExtension;

#[cfg(all(test, target_os = "linux"))]
mod compare;

/// A version 1 store as the code of its day wrote it: every table, with rows.
#[cfg(any(test, feature = "testing"))]
pub const V1: &str = include_str!("migrate/v1.sql");

pub(crate) fn run(db: &mut Connection) -> Result<()> {
    // `runs` is rebuilt under the tables that name it. The switch does
    // nothing inside a transaction: off before it, on again after.
    db.pragma_update(None, "foreign_keys", false)?;
    let done = (|| -> Result<()> {
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        // Another opening may have done it meanwhile.
        if tx.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))? == VERSION {
            return Ok(());
        }
        check(&tx).map_err(|e| {
            e.context("the store was not migrated to one writer and nothing in it changed")
        })?;
        change(&tx)?;
        intact(&tx)?;
        tx.commit()?;
        Ok(())
    })();
    db.pragma_update(None, "foreign_keys", true)?;
    done
}

fn intact(db: &Connection) -> Result<()> {
    let broken: i64 = db.query_row("SELECT count(*) FROM pragma_foreign_key_check", [], |r| {
        r.get(0)
    })?;
    ensure!(broken == 0, "{broken} rows name a row that is not there");
    Ok(())
}

fn none(db: &Connection, sql: &str, why: &str) -> Result<()> {
    let found: bool = db.query_row(&format!("SELECT EXISTS({sql})"), [], |r| r.get(0))?;
    ensure!(!found, "{why}");
    Ok(())
}

fn at(db: &Connection, area: &str, known: i64) -> Result<bool> {
    match version(db, area)? {
        None => Ok(false),
        Some(v) if v == known => Ok(true),
        Some(v) => anyhow::bail!("{area} is at version {v}, not {known}"),
    }
}

fn check(db: &Connection) -> Result<()> {
    intact(db)?;
    let owned = at(db, "ownership", 3)?;
    ensure!(
        owned == db.table_exists(None, "owners")?,
        "the families' record is damaged"
    );
    let machines = at(db, "machines", 3)?;
    let tokens = at(db, "mcp_tokens", 1)?;
    let updates = at(db, "updates", 1)?;
    let enrollment = at(db, "enrollment", 1)?;
    let grants = at(db, "enrollment_grants", 1)?;
    let deploy = db.table_exists(None, "deploy_origin")?;
    for (family, there) in [
        ("machines", machines),
        ("mcp_tokens", tokens),
        ("updates", updates),
        ("enrollment", enrollment),
        ("deploy", deploy),
    ] {
        let owner = owned
            && db.query_row(
                "SELECT EXISTS(SELECT 1 FROM owners WHERE family=?)",
                [family],
                |r| r.get(0),
            )?;
        ensure!(
            owner == there,
            "{family} has an owner or its tables, not both"
        );
    }
    if db.table_exists(None, "enrollment_witness")? {
        ensure!(
            machines && tokens && enrollment && grants,
            "an enrolled store without its machines or its tokens"
        );
    }
    if owned {
        none(
            db,
            "SELECT 1 FROM owners WHERE executor!='rust' OR paused!=0 OR checkpoint IS NULL",
            "a move between two writers is not finished",
        )?;
        none(
            db,
            "SELECT 1 FROM owners WHERE family NOT IN
               ('machines','mcp_tokens','updates','enrollment','deploy')",
            "an unknown family has an owner",
        )?;
        none(
            db,
            "SELECT 1 FROM runs LEFT JOIN owners USING(family) WHERE runs.state IN ('pending','uncertain')
               AND runs.generation IS NOT owners.generation",
            "an earlier writer's run is not settled",
        )?;
    }
    if grants {
        // Without its generation such a grant would hold again.
        none(
            db,
            "SELECT 1 FROM enrollment_grants g LEFT JOIN owners o ON o.family='enrollment'
             WHERE g.state!='ended' AND (g.generation IS NOT o.generation OR g.epoch IS NOT o.epoch)",
            "a grant of an earlier enrollment is still open",
        )?;
    }
    at(db, "preferences", 1)?;
    if at(db, "draft", 1)? {
        none(
            db,
            "SELECT 1 FROM site_draft WHERE owner NOT IN ('store','legacy')
               OR (owner='legacy' AND (document IS NOT NULL OR revision!=0))",
            "the site draft is being moved",
        )?;
    }
    Ok(())
}

fn change(db: &Connection) -> Result<()> {
    if version(db, "machines")?.is_some() {
        // The former app's own writes, as the store saw them: the journal
        // holds each that is named there, and nothing reads the others.
        db.execute_batch(
            "UPDATE runs SET state='applied' WHERE operation='machines.write.observed' AND state='unknown'
               AND id IN (SELECT run FROM machine_journal);
             DELETE FROM machine_doubts WHERE run IN
               (SELECT id FROM runs WHERE operation='machines.write.observed');
             DELETE FROM runs WHERE operation='machines.write.observed'
               AND id NOT IN (SELECT run FROM machine_journal)
               AND id NOT IN (SELECT run FROM route_leases);
             DROP TABLE machine_mirror;
             ALTER TABLE machine_journal DROP COLUMN generation;
             INSERT INTO migrations(area,version) VALUES('machines',4);",
        )?;
    }
    if version(db, "enrollment")?.is_some() {
        // Dropped with its table: the trigger that kept a move waiting.
        db.execute_batch(ownership::enrollment::AUTHORITY)?;
        db.execute_batch(
            "INSERT INTO enrollment_authority(one,epoch) SELECT 1,epoch FROM owners WHERE family='enrollment';",
        )?;
        let ends: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='trigger' AND name='end_link')",
            [],
            |r| r.get(0),
        )?;
        if ends {
            db.execute_batch("DROP TRIGGER end_link;")?;
            db.execute_batch(ownership::enrollment::END_LINK)?;
        }
        db.execute_batch(
            "DROP TABLE enrollment_tickets;
             DROP TABLE enrollment_codes;
             INSERT INTO migrations(area,version) VALUES('enrollment',2);",
        )?;
    }
    if db.table_exists(None, "deploy_origin")? {
        db.execute_batch(
            "DELETE FROM deploy_setup WHERE NOT EXISTS(SELECT 1 FROM owners o WHERE o.family='deploy'
               AND o.epoch=deploy_setup.epoch AND o.generation=deploy_setup.generation);
             ALTER TABLE deploy_setup DROP COLUMN epoch;
             ALTER TABLE deploy_setup DROP COLUMN generation;
             DROP TABLE deploy_origin;
             INSERT INTO migrations(area,version) VALUES('deploy',1);",
        )?;
    }
    if version(db, "ownership")?.is_some() {
        let last: Option<i64> = db
            .query_row(
                "SELECT seq FROM sqlite_sequence WHERE name='runs'",
                [],
                |r| r.get(0),
            )
            .optional()?;
        db.execute_batch(
            "DROP TABLE owners;
             CREATE TEMP TABLE runs_1 AS SELECT * FROM main.runs;
             DROP TABLE main.runs;",
        )?;
        db.execute_batch(include_str!("ownership.sql"))?;
        db.execute_batch(
            "INSERT INTO main.runs(id,family,principal,operation,target,request_key,intent,state)
               SELECT id,family,principal,operation,target,request_key,intent,state FROM temp.runs_1 ORDER BY id;
             DROP TABLE temp.runs_1;",
        )?;
        // An id is never given twice, also after its row was deleted.
        if let Some(last) = last {
            db.execute("DELETE FROM sqlite_sequence WHERE name='runs'", [])?;
            db.execute(
                "INSERT INTO sqlite_sequence(name,seq) VALUES('runs',?)",
                [last],
            )?;
        }
    }
    if version(db, "enrollment_grants")?.is_some() {
        db.execute_batch(
            "ALTER TABLE enrollment_grants DROP COLUMN generation;
             INSERT INTO migrations(area,version) VALUES('enrollment_grants',2);",
        )?;
    }
    if version(db, "preferences")?.is_some() {
        db.execute_batch(
            "DROP TABLE preferences_carried;
             INSERT INTO migrations(area,version) VALUES('preferences',2);",
        )?;
    }
    if version(db, "draft")?.is_some() {
        db.execute_batch("ALTER TABLE site_draft RENAME TO site_draft_1;")?;
        db.execute_batch(draft::TABLE)?;
        db.execute_batch(
            "INSERT INTO site_draft(site,revision,document,actor,updated_at)
               SELECT site,revision,document,actor,updated_at FROM site_draft_1;
             DROP TABLE site_draft_1;
             INSERT INTO migrations(area,version) VALUES('draft',2);",
        )?;
    }
    ownership::updates::upgrade(db)?;
    db.execute_batch(
        "INSERT INTO migrations(area,version) VALUES('core',2);
         PRAGMA user_version=2;",
    )?;
    Ok(())
}

#[cfg(all(test, target_os = "linux"))]
mod tests;
