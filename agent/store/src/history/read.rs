//! Reads of the rows the machines' owner keeps, for the controller's
//! handlers: a second connection opened read-only, which can neither write
//! nor create the file, and refuses rows whose version it does not know.
//!
//! Every read is one SQLite read transaction. The rows are images in
//! PostgreSQL's `to_jsonb` spelling: a field is taken from them with
//! SQLite's JSON operators, so a large column (a game's timeline) is never
//! handed out to be tested for null.
use super::Table;
use anyhow::{ensure, Result};
use rusqlite::{Connection, OpenFlags};
use std::{path::Path, time::Duration};

/// One field of a row image.
#[derive(Clone, Copy, Debug)]
pub enum Field<'a> {
    /// The JSON text of the member at this path (`$.summary`): None when the
    /// image has no such member, `null` for a JSON null.
    Json(&'a str),
    /// Whether the member at this path is present and not JSON null.
    Present(&'a str),
}

pub struct Reader(Connection);

/// One consistent read of the rows.
pub struct View<'a>(&'a rusqlite::Transaction<'a>);

impl Reader {
    pub fn open(file: &Path) -> Result<Self> {
        let db = Connection::open_with_flags(
            file,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )?;
        db.busy_timeout(Duration::from_secs(2))?;
        db.pragma_update(None, "trusted_schema", false)?;
        db.pragma_update(None, "query_only", true)?;
        Ok(Self(db))
    }

    /// `each` over one read of the rows. None before the owner's first
    /// tick made their table; an unknown version is an error.
    pub fn read<T>(&mut self, each: impl FnOnce(&View<'_>) -> Result<T>) -> Result<Option<T>> {
        let tx = self.0.transaction()?;
        let version: Option<i64> = tx.query_row(
            "SELECT max(version) FROM migrations WHERE area='game_history'",
            [],
            |r| r.get(0),
        )?;
        let Some(version) = version else {
            return Ok(None);
        };
        ensure!(version == 1, "incompatible history version");
        let out = each(&View(&tx))?;
        tx.commit()?;
        Ok(Some(out))
    }

    /// `each` over the registry's rows (ownership/machines.rs), in one read
    /// and no particular order: the machines as the controller holds them,
    /// the only copy since 6.3.6. Each is the image Postgres's `nodes` row
    /// had (`to_jsonb`, column names). A registry never handed over is an
    /// error, never an empty list.
    pub fn machines(&mut self, mut each: impl FnMut(&str) -> Result<()>) -> Result<()> {
        let tx = self.0.transaction()?;
        {
            let mut query = tx.prepare("SELECT image FROM machines")?;
            let mut rows = query.query([])?;
            while let Some(row) = rows.next()? {
                each(row.get_ref(0)?.as_str()?)?;
            }
        }
        tx.commit()?;
        Ok(())
    }
}

impl View<'_> {
    /// The chosen fields of every row of `table`, in no particular order.
    pub fn rows(
        &self,
        table: Table,
        fields: &[Field<'_>],
        mut each: impl FnMut(&[Option<String>]) -> Result<()>,
    ) -> Result<()> {
        ensure!(!fields.is_empty() && fields.len() <= 32, "invalid fields");
        let columns: Vec<String> = (0..fields.len())
            .map(|i| match fields[i] {
                Field::Json(_) => format!("image->?{}", i + 2),
                Field::Present(_) => {
                    format!(
                    "CASE WHEN coalesce(json_type(image,?{}),'null')='null' THEN NULL ELSE '1' END",
                    i + 2
                )
                }
            })
            .collect();
        let sql = format!(
            "SELECT {} FROM game_history_rows WHERE source=?1",
            columns.join(",")
        );
        let mut query = self.0.prepare(&sql)?;
        let name = table.name();
        let mut bound: Vec<&dyn rusqlite::ToSql> = vec![&name];
        let paths: Vec<&str> = fields
            .iter()
            .map(|f| match f {
                Field::Json(p) | Field::Present(p) => *p,
            })
            .collect();
        for path in &paths {
            bound.push(path);
        }
        let mut rows = query.query(bound.as_slice())?;
        let mut values = vec![None; fields.len()];
        while let Some(row) = rows.next()? {
            for (i, value) in values.iter_mut().enumerate() {
                *value = row.get::<_, Option<String>>(i)?;
            }
            each(&values)?;
        }
        Ok(())
    }

    /// How many rows `table` holds and the bytes of their images.
    pub fn size(&self, table: Table) -> Result<(u64, u64)> {
        Ok(self.0.query_row(
            "SELECT count(*),coalesce(sum(length(CAST(image AS BLOB))),0)
             FROM game_history_rows WHERE source=?",
            [table.name()],
            |r| Ok((r.get::<_, i64>(0)? as u64, r.get::<_, i64>(1)? as u64)),
        )?)
    }
}

#[cfg(test)]
mod tests {
    use super::super::Change;
    use super::*;
    use crate::Store;

    fn store(dir: &Path) -> Result<std::path::PathBuf> {
        let file = dir.join("core.sqlite");
        Store::open(&file)?;
        Ok(file)
    }

    #[test]
    fn reads_the_rows_and_refuses_to_write() -> Result<()> {
        // macOS may name the system temp directory through /var. Resolve
        // only that parent, keeping SQLite's no-follow check on the file.
        let temp = std::env::temp_dir();
        #[cfg(unix)]
        let temp = temp.canonicalize()?;
        let dir = temp.join(format!("history-read-{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        let file = store(&dir)?;
        // Before the table is made there is nothing to read, and no error.
        assert!(Reader::open(&file)?.read(|_| Ok(()))?.is_none());
        let big = format!(
            "{{\"game_id\": 2, \"detail\": [{}], \"summary\": {{}}}}",
            "1,".repeat(100) + "1"
        );
        let mut db = Store::open(&file)?;
        let rust = super::super::own::tests::rust(&mut db)?;
        db.write_games(
            rust,
            &[
                Change {
                    table: Table::LeagueGames,
                    json: r#"{"game_id": 1, "detail": null, "summary": {"win": true, "kda": 1.50}}"#,
                    delete: false,
                },
                Change {
                    table: Table::LeagueGames,
                    json: &big,
                    delete: false,
                },
                Change {
                    table: Table::AoeNames,
                    json: r#"{"kind": "tech", "id": 906, "name": "x"}"#,
                    delete: false,
                },
            ],
        )?;
        let mut reader = Reader::open(&file)?;
        let mut rows = reader
            .read(|view| {
                let mut rows = vec![];
                view.rows(
                    Table::LeagueGames,
                    &[
                        Field::Json("$.game_id"),
                        Field::Json("$.summary"),
                        Field::Present("$.detail"),
                        Field::Json("$.absent"),
                    ],
                    |v| {
                        rows.push(v.to_vec());
                        Ok(())
                    },
                )?;
                assert_eq!(view.size(Table::AoeNames)?.0, 1);
                Ok(rows)
            })?
            .unwrap();
        rows.sort();
        assert_eq!(
            rows,
            vec![
                vec![
                    Some("1".into()),
                    Some(r#"{"win":true,"kda":1.50}"#.into()),
                    None,
                    None
                ],
                vec![Some("2".into()), Some("{}".into()), Some("1".into()), None],
            ]
        );
        // Read-only: the connection cannot write.
        assert!(reader
            .0
            .execute("DELETE FROM game_history_rows", [])
            .is_err());
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }
}
