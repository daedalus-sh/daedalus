//! 6.3.4, dormant: Postgres's side of the game and runner tables while Rust
//! owns the machines. The journal of the game loop and the runner pass
//! (store history/own.rs) feeds the nine tables in order, as a passive
//! copy until 6.3.5, the same way the registry's feeds `nodes`: whole
//! rows typed through each table's row type, a replayed batch harmless,
//! the checkpoint moved only after Postgres committed. A frame sent is
//! then given its stored size, which only Postgres knows.
//!
//! The two copies are compared at both ends of a handoff, row by row, by
//! the SHA-256 of each image's text: the copy holds `to_jsonb(row)::text`
//! as the capture wrote it (UTC, frames with `body_bytes`) or as the game
//! loop spelled it the same way, and Postgres computes the same here.
use super::{literal, Sql};
use anyhow::{ensure, Context, Result};
use daedalus_store::{history::Table, Store};
use serde_json::Value;
use sha2::{Digest, Sha256};

const MAX_BATCH: usize = 16 * 1024 * 1024;

fn ident(k: &str) -> Result<String> {
    super::ident(k)
}

/// The statement that applies one journalled write.
fn statement(table: Table, delete: bool, image: &str) -> Result<String> {
    let name = ident(table.name())?;
    let keys = table
        .key_columns()
        .iter()
        .map(|k| ident(k))
        .collect::<Result<Vec<_>>>()?;
    let row = format!(
        "jsonb_populate_record(NULL::public.{name},{}::jsonb)",
        literal(image)?
    );
    if delete {
        return Ok(format!(
            "DELETE FROM public.{name} t USING {row} r WHERE {};\n",
            keys.iter()
                .map(|k| format!("t.{k}=r.{k}"))
                .collect::<Vec<_>>()
                .join(" AND ")
        ));
    }
    let Value::Object(columns) = serde_json::from_str(image)? else {
        anyhow::bail!("a game row that is not an object");
    };
    let set = columns
        .keys()
        .filter(|k| !table.key_columns().contains(&k.as_str()) && *k != "body_bytes")
        .map(|k| ident(k).map(|c| format!("{c}=EXCLUDED.{c}")))
        .collect::<Result<Vec<_>>>()?;
    let conflict = if set.is_empty() {
        "DO NOTHING".to_owned()
    } else {
        format!("DO UPDATE SET {}", set.join(","))
    };
    Ok(format!(
        "INSERT INTO public.{name} SELECT * FROM {row} ON CONFLICT ({}) {conflict};\n",
        keys.join(",")
    ))
}

/// One batch of the journal as one transaction, answering the stored size
/// of every frame it wrote, one `[game_id, n, bytes]` per line.
pub fn batch(entries: &[daedalus_store::history::GameEntry]) -> Result<String> {
    let mut sql = String::from("BEGIN;\nSET LOCAL statement_timeout='30s';\n");
    let mut frames = vec![];
    for e in entries {
        sql.push_str(&statement(e.table, e.delete, &e.json)?);
        if e.table == Table::LeagueFrames && !e.delete {
            let v: Value = serde_json::from_str(&e.json)?;
            let (Some(g), Some(n)) = (v["game_id"].as_i64(), v["n"].as_i64()) else {
                anyhow::bail!("a frame without its key");
            };
            frames.push(format!("({g},{n})"));
        }
    }
    if !frames.is_empty() {
        sql.push_str(&format!(
            "SELECT json_build_array(game_id,n,pg_column_size(body))::text FROM public.league_frames WHERE (game_id,n) IN ({});\n",
            frames.join(",")
        ));
    }
    sql.push_str("COMMIT;\n");
    Ok(sql)
}

/// Send what Postgres has not acknowledged, at most `limit` entries; how
/// many went. One push at a time in this process.
pub fn push(store: &mut Store, sql: &mut dyn Sql, limit: u32) -> Result<usize> {
    static PUSHING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = PUSHING.lock().unwrap_or_else(|p| p.into_inner());
    let (acked, _) = store.game_mirror_position()?;
    let mut entries = store.game_journal(acked, limit)?;
    // A game's row can be megabytes (its timeline): at most `MAX_BATCH`
    // of images go in one transaction, and always at least one.
    let mut bytes = 0;
    let fit = entries
        .iter()
        .position(|e| {
            bytes += e.json.len();
            bytes > MAX_BATCH
        })
        .unwrap_or(entries.len())
        .max(1);
    entries.truncate(fit);
    let (Some(first), Some(last)) = (entries.first(), entries.last()) else {
        return Ok(0);
    };
    let out = sql.run(&batch(&entries)?)?;
    store.ack_game_mirror(first.seq, last.seq)?;
    for line in out.iter().filter(|l| !l.is_empty()) {
        let v: Value = serde_json::from_str(line).context("a frame's size")?;
        if let (Some(g), Some(n), Some(b)) = (v[0].as_i64(), v[1].as_i64(), v[2].as_i64()) {
            store.frame_bytes(g, n, b)?;
        }
    }
    Ok(entries.len())
}

fn sha(text: &str) -> String {
    Sha256::digest(text.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Every row's digest of the nine tables in Postgres, in one snapshot.
pub const DIGESTS: &str = "BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY;
SET LOCAL statement_timeout='60s';
SET LOCAL TimeZone='UTC';
SET LOCAL extra_float_digits=1;
SELECT 'league_games '||encode(sha256(convert_to(to_jsonb(t)::text,'UTF8')),'hex') FROM public.league_games t;
SELECT 'league_frames '||encode(sha256(convert_to((to_jsonb(t)||jsonb_build_object('body_bytes',pg_column_size(t.body)))::text,'UTF8')),'hex') FROM public.league_frames t;
SELECT 'league_latest '||encode(sha256(convert_to(to_jsonb(t)::text,'UTF8')),'hex') FROM public.league_latest t;
SELECT 'aoe_clients '||encode(sha256(convert_to(to_jsonb(t)::text,'UTF8')),'hex') FROM public.aoe_clients t;
SELECT 'aoe_games '||encode(sha256(convert_to(to_jsonb(t)::text,'UTF8')),'hex') FROM public.aoe_games t;
SELECT 'aoe_ops '||encode(sha256(convert_to(to_jsonb(t)::text,'UTF8')),'hex') FROM public.aoe_ops t;
SELECT 'aoe_names '||encode(sha256(convert_to(to_jsonb(t)::text,'UTF8')),'hex') FROM public.aoe_names t;
SELECT 'runner_jobs '||encode(sha256(convert_to(to_jsonb(t)::text,'UTF8')),'hex') FROM public.runner_jobs t;
SELECT 'runners '||encode(sha256(convert_to(to_jsonb(t)::text,'UTF8')),'hex') FROM public.runners t;
COMMIT;";

/// The tables whose rows differ between the copy and Postgres, with how
/// many rows each side holds that the other does not.
pub fn differences(store: &Store, postgres: &[String]) -> Result<Vec<(Table, usize, usize)>> {
    let mut out = vec![];
    for table in Table::OWNED {
        let prefix = format!("{} ", table.name());
        let mut theirs: Vec<&str> = postgres
            .iter()
            .filter_map(|l| l.strip_prefix(&prefix))
            .collect();
        let mut ours: Vec<String> = store.game_images(table)?.iter().map(|i| sha(i)).collect();
        theirs.sort_unstable();
        ours.sort_unstable();
        let (mut i, mut j, mut only_ours, mut only_theirs) = (0, 0, 0, 0);
        while i < ours.len() || j < theirs.len() {
            match (ours.get(i), theirs.get(j)) {
                (Some(a), Some(b)) if a.as_str() == *b => {
                    i += 1;
                    j += 1;
                }
                (Some(a), Some(b)) if a.as_str() < *b => {
                    only_ours += 1;
                    i += 1;
                }
                (Some(_), None) => {
                    only_ours += 1;
                    i += 1;
                }
                _ => {
                    only_theirs += 1;
                    j += 1;
                }
            }
        }
        if only_ours > 0 || only_theirs > 0 {
            out.push((table, only_ours, only_theirs));
        }
    }
    Ok(out)
}

/// The copy's nine tables equal Postgres's, row by row.
pub fn equal(store: &Store, sql: &mut dyn Sql) -> Result<()> {
    let out = sql.run(DIGESTS)?;
    let differ = differences(store, &out)?;
    ensure!(
        differ.is_empty(),
        "the game copy differs from Postgres: {}",
        differ
            .iter()
            .map(|(t, ours, theirs)| format!(
                "{} ({ours} only in the copy, {theirs} only in Postgres)",
                t.name()
            ))
            .collect::<Vec<_>>()
            .join(", ")
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_write_is_one_typed_statement() -> Result<()> {
        let put = statement(
            Table::LeagueFrames,
            false,
            r#"{"n": 1, "at": "2026-12-17T21:00:00+00:00", "body": {"a": "it's"}, "game_id": 42}"#,
        )?;
        assert_eq!(
            put,
            "INSERT INTO public.\"league_frames\" SELECT * FROM jsonb_populate_record(NULL::public.\"league_frames\",'{\"n\": 1, \"at\": \"2026-12-17T21:00:00+00:00\", \"body\": {\"a\": \"it''s\"}, \"game_id\": 42}'::jsonb) ON CONFLICT (\"game_id\",\"n\") DO UPDATE SET \"at\"=EXCLUDED.\"at\",\"body\"=EXCLUDED.\"body\";\n"
        );
        let delete = statement(Table::AoeOps, true, r#"{"key": "g1", "first": 0}"#)?;
        assert_eq!(
            delete,
            "DELETE FROM public.\"aoe_ops\" t USING jsonb_populate_record(NULL::public.\"aoe_ops\",'{\"key\": \"g1\", \"first\": 0}'::jsonb) r WHERE t.\"key\"=r.\"key\" AND t.\"first\"=r.\"first\";\n"
        );
        // A column name that is not one is refused, never quoted in.
        assert!(statement(
            Table::AoeNames,
            false,
            r#"{"kind": "x", "id": 1, "Bad\"": 1}"#
        )
        .is_err());
        Ok(())
    }

    #[test]
    fn rows_are_compared_by_digest() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("games-mirror-{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        let store = Store::open(&dir.join("core.sqlite"))?;
        // An unseeded copy holds no game row: equal only to empty tables.
        assert!(differences(&store, &[])?.is_empty());
        let differ = differences(&store, &[format!("aoe_names {}", sha("{}"))])?;
        assert_eq!(differ, vec![(Table::AoeNames, 0, 1)]);
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }
}
