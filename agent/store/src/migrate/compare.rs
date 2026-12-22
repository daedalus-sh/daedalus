//! A proof for one store: migrate a copy of a version 1 file and say, table by
//! table, whether what stays is the same. It answers names and verdicts,
//! never a value. Only for tests and `examples/compare.rs`.
use super::*;
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Equal,
    /// Meant to go, and gone.
    Dropped,
    Different,
}

/// A version 1 store as the code of its day wrote it: every table, with rows.
pub const V1: &str = include_str!("v1.sql");

/// Tables nothing reads, and the columns that went from the others.
const TABLES: [&str; 6] = [
    "owners",
    "machine_mirror",
    "enrollment_tickets",
    "enrollment_codes",
    "preferences_carried",
    "deploy_origin",
];
const COLUMNS: [(&str, &str); 9] = [
    ("runs", "generation"),
    ("machine_journal", "generation"),
    ("enrollment_grants", "generation"),
    ("deploy_setup", "epoch"),
    ("deploy_setup", "generation"),
    ("site_draft", "owner"),
    ("site_draft", "generation"),
    ("site_draft", "imported"),
    ("site_draft", "released"),
];
/// The one trigger that only guarded a move, and the one that also emptied
/// `enrollment_codes`.
const TRIGGERS: [&str; 2] = ["drain_enrollment", "end_link"];
const OBSERVED: &str = "SELECT id FROM old.runs WHERE operation='machines.write.observed'";

/// `file` is only read, its `-wal` with it. `scratch` is an empty directory
/// of the caller's, for the two copies this works on.
pub fn compare(file: &Path, scratch: &Path) -> Result<Vec<(String, Verdict)>> {
    let copy = |name: &str| -> Result<std::path::PathBuf> {
        let to = scratch.join(name);
        std::fs::copy(file, &to)?;
        let beside = |p: &Path| std::path::PathBuf::from(format!("{}-wal", p.display()));
        if beside(file).exists() {
            std::fs::copy(beside(file), beside(&to))?;
        }
        Ok(to)
    };
    let (old, new) = (copy("old")?, copy("new")?);
    let before = Connection::open(&old)?;
    ensure!(
        before.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))? == 1,
        "not a version 1 store"
    );
    drop(before);
    let mut store = Store::open(&new)?;
    store
        .0
        .execute("ATTACH ? AS old", [old.to_string_lossy()])?;
    let mut out = rows(&store.0)?;
    out.extend(objects(&store.0)?);
    out.extend(reads(&mut store)?);
    Ok(out)
}

fn names(db: &Connection, sql: &str) -> Result<BTreeSet<String>> {
    let mut stmt = db.prepare(sql)?;
    let rows = stmt.query_map([], |r| r.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn verdict(same: bool) -> Verdict {
    if same {
        Verdict::Equal
    } else {
        Verdict::Different
    }
}

pub(super) fn same(db: &Connection, old: &str, new: &str) -> Result<Verdict> {
    let equal: bool = db.query_row(
        &format!(
            "SELECT (SELECT count(*) FROM ({old}))=(SELECT count(*) FROM ({new}))
               AND NOT EXISTS({old} EXCEPT {new}) AND NOT EXISTS({new} EXCEPT {old})"
        ),
        [],
        |r| r.get(0),
    )?;
    Ok(verdict(equal))
}

fn rows(db: &Connection) -> Result<Vec<(String, Verdict)>> {
    let list = |at: &str| {
        names(
            db,
            &format!("SELECT name FROM {at}.sqlite_schema WHERE type='table'"),
        )
    };
    let columns = |at: &str, table: &str| {
        names(
            db,
            &format!("SELECT name FROM pragma_table_info('{table}','{at}')"),
        )
    };
    let (old, new) = (list("old")?, list("main")?);
    let mut out = vec![];
    for t in &old {
        if !new.contains(t) {
            out.push((
                t.clone(),
                if TABLES.contains(&t.as_str()) {
                    Verdict::Dropped
                } else {
                    Verdict::Different
                },
            ));
            continue;
        }
        let (had, has) = (columns("old", t)?, columns("main", t)?);
        let expected = has.is_subset(&had)
            && had
                .difference(&has)
                .all(|c| COLUMNS.contains(&(t.as_str(), c.as_str())));
        let kept: Vec<String> = had.intersection(&has).map(|c| format!("\"{c}\"")).collect();
        let kept = kept.join(",");
        // What the migration changes on purpose, left out on both sides.
        let but = |at: &str| {
            match t.as_str() {
            "runs" => format!("WHERE id NOT IN ({OBSERVED})"),
            "machine_doubts" => format!("WHERE run NOT IN ({OBSERVED})"),
            "migrations" if at == "main" => {
                "WHERE (area,version) IN (SELECT area,version FROM old.migrations)".into()
            }
            "deploy_setup" if at == "old" => {
                "WHERE (epoch,generation) IN (SELECT epoch,generation FROM old.owners WHERE family='deploy')"
                    .into()
            }
            _ => String::new(),
        }
        };
        let read = |at: &str| format!("SELECT {kept} FROM {at}.\"{t}\" {}", but(at));
        let found = same(db, &read("old"), &read("main"))?;
        out.push((t.clone(), if expected { found } else { Verdict::Different }));
    }
    if old.contains("machine_journal") {
        let kept = "id,principal,target,request_key,intent";
        let read = |at: &str| {
            format!(
                "SELECT {kept} FROM {at}.runs WHERE id IN ({OBSERVED})
                 AND id IN (SELECT run FROM old.machine_journal)"
            )
        };
        out.push((
            "runs named by the journal".into(),
            same(db, &read("old"), &read("main"))?,
        ));
    }
    if old.contains("owners") && new.contains("enrollment_authority") {
        out.push((
            "the enrollment's host record".into(),
            same(
                db,
                "SELECT epoch FROM old.owners WHERE family='enrollment'",
                "SELECT epoch FROM main.enrollment_authority",
            )?,
        ));
    }
    Ok(out)
}

/// Every index, trigger and view by its text: the ones that end a withdrawn
/// right are the point.
fn objects(db: &Connection) -> Result<Vec<(String, Verdict)>> {
    let mut stmt = db.prepare(
        "SELECT o.name,o.sql,n.sql FROM old.sqlite_schema o LEFT JOIN main.sqlite_schema n USING(type,name)
         WHERE o.type!='table' AND o.sql IS NOT NULL AND o.tbl_name NOT IN (SELECT value FROM json_each(?))
         ORDER BY o.name",
    )?;
    let rows = stmt.query_map([serde_json::to_string(&TABLES[1..])?], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, Option<String>>(2)?,
        ))
    })?;
    let mut out = vec![];
    for row in rows {
        let (name, old, new) = row?;
        let v = match new {
            None if name == TRIGGERS[0] => Verdict::Dropped,
            None => Verdict::Different,
            Some(new) if name == TRIGGERS[1] => {
                let line = "DELETE FROM enrollment_codes WHERE node_id=new.id;";
                verdict(text(&old.replace(line, "")) == text(&new))
            }
            Some(new) => verdict(text(&old) == text(&new)),
        };
        out.push((name, v));
    }
    Ok(out)
}

/// The schema's text without its layout.
pub(super) fn text(sql: &str) -> String {
    sql.chars()
        .filter(|c| !c.is_whitespace() && *c != '"')
        .collect::<String>()
        .replace("IFNOTEXISTS", "")
}

/// The readers the pages use, over the migrated store: each must answer.
fn reads(s: &mut Store) -> Result<Vec<(String, Verdict)>> {
    let has = |s: &Store, area: &str| Ok::<_, anyhow::Error>(version(&s.0, area)?.is_some());
    let mut out = vec![];
    let mut read = |name: &str, r: Result<()>| {
        out.push((format!("read: {name}"), verdict(r.is_ok())));
    };
    if has(s, "machines")? {
        read("machines", s.machines().map(drop));
        read("runs in doubt", s.doubts().map(drop));
        read("runs without an outcome", s.unknown_runs(64).map(drop));
        read("routes", s.routes().map(drop));
    }
    if has(s, "mcp_tokens")? {
        read("MCP tokens", s.mcp_list().map(drop));
    }
    if has(s, "updates")? {
        read("update queue", s.update_queue().map(drop));
        read("update runs", s.last_update_runs("compare", 64).map(drop));
        for list in ownership::updates::LISTS {
            read(list, s.update_list(list).map(drop));
        }
    }
    if has(s, "enrollment")? {
        read("standing rights", s.standing_rights().map(drop));
        let origin = s.enrollment_origin()?.0;
        read("withdrawn tunnels", s.withdrawn_tunnels(&origin).map(drop));
    }
    read("applies", s.apply_op_last().map(drop));
    read("draft", s.draft_read().map(drop));
    Ok(out)
}
