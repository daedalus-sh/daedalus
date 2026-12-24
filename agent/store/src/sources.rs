//! The models from outside the house (wave 7.10): one row per source, what
//! `litellm::outside::Source` says plus what the last sync found. The key is
//! never here: LiteLLM holds it, and `keyed_at` only says since when.
//!
//! The table is opt-in, like the preferences': a read on a store that never
//! held a source installs nothing.
use super::*;
use daedalus_controller_core::litellm::outside::{Chosen, Kind, Offered, Source};
use rusqlite::{params, OptionalExtension, Row};
use serde::{de::DeserializeOwned, Serialize};

const AREA: &str = "sources";
const VERSION: i64 = 1;
/// The most sources one house has.
const MOST: i64 = 32;

/// One source, and how it is with LiteLLM.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kept {
    pub source: Source,
    /// When its key was given here; None for one LiteLLM already held.
    pub keyed_at: Option<i64>,
    /// Why LiteLLM does not serve it as asked, since the last sync.
    pub problem: Option<String>,
    /// The last sync that reached it.
    pub followed_at: Option<i64>,
}

fn installed(db: &Connection) -> Result<bool> {
    match version(db, AREA)? {
        None => Ok(false),
        Some(VERSION) => Ok(true),
        _ => anyhow::bail!("incompatible sources schema"),
    }
}

fn schema(tx: &Connection) -> Result<()> {
    if installed(tx)? {
        return Ok(());
    }
    tx.execute_batch(
        "CREATE TABLE sources(
       id TEXT PRIMARY KEY CHECK(length(id) BETWEEN 1 AND 32),
       kind TEXT NOT NULL,
       name TEXT NOT NULL CHECK(length(name) BETWEEN 1 AND 60),
       base TEXT,
       active INTEGER NOT NULL CHECK(active IN(0,1)),
       every INTEGER NOT NULL CHECK(every IN(0,1)),
       chosen TEXT NOT NULL,
       models TEXT NOT NULL,
       leaving INTEGER NOT NULL DEFAULT 0 CHECK(leaving IN(0,1)),
       keyed_at INTEGER,
       problem TEXT,
       followed_at INTEGER,
       actor TEXT NOT NULL,
       created_at INTEGER NOT NULL DEFAULT(unixepoch()),
       updated_at INTEGER NOT NULL DEFAULT(unixepoch())
     ) STRICT;
     INSERT INTO migrations(area,version) VALUES('sources',1);",
    )?;
    Ok(())
}

fn check(source: &Source, actor: &str) -> Result<()> {
    ensure!(
        !actor.is_empty() && actor.len() <= 200 && !actor.chars().any(char::is_control),
        "invalid actor"
    );
    ensure!(
        source.kind.prefix().is_none_or(|p| p == source.id)
            && (source.kind.prefix().is_some() || Kind::of_prefix(&source.id).is_none())
            && source.base.is_some() == source.kind.prefix().is_none(),
        "a source whose id or address is not its kind's"
    );
    Ok(())
}

fn text<T: Serialize>(v: &T) -> Result<String> {
    Ok(serde_json::to_string(v)?)
}

fn read(row: &Row) -> rusqlite::Result<Kept> {
    fn json<T: DeserializeOwned>(at: usize, text: &str) -> rusqlite::Result<T> {
        serde_json::from_str(text).map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(at, rusqlite::types::Type::Text, Box::new(e))
        })
    }
    let kind: String = row.get(1)?;
    let chosen: String = row.get(6)?;
    let models: String = row.get(7)?;
    Ok(Kept {
        source: Source {
            id: row.get(0)?,
            kind: json::<Kind>(1, &format!("\"{kind}\""))?,
            name: row.get(2)?,
            base: row.get(3)?,
            on: row.get(4)?,
            every: row.get(5)?,
            chosen: json::<Vec<Chosen>>(6, &chosen)?,
            models: json::<Vec<Offered>>(7, &models)?,
            leaving: row.get(8)?,
        },
        keyed_at: row.get(9)?,
        problem: row.get(10)?,
        followed_at: row.get(11)?,
    })
}

const COLUMNS: &str =
    "id,kind,name,base,active,every,chosen,models,leaving,keyed_at,problem,followed_at";

impl Store {
    /// Every source, in the order they were added.
    pub fn sources(&self) -> Result<Vec<Kept>> {
        if !installed(&self.0)? {
            return Ok(vec![]);
        }
        let mut ask = self.0.prepare(&format!(
            "SELECT {COLUMNS} FROM sources ORDER BY created_at, rowid"
        ))?;
        let rows = ask.query_map([], read)?.collect::<Result<_, _>>()?;
        Ok(rows)
    }

    pub fn source(&self, id: &str) -> Result<Option<Kept>> {
        if !installed(&self.0)? {
            return Ok(None);
        }
        let ask = format!("SELECT {COLUMNS} FROM sources WHERE id=?1");
        Ok(self.0.query_row(&ask, params![id], read).optional()?)
    }

    /// Keep a new source. False when one has its id already.
    pub fn add_source(&mut self, source: &Source, actor: &str) -> Result<bool> {
        check(source, actor)?;
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        schema(&tx)?;
        let held: i64 = tx.query_row("SELECT count(*) FROM sources", [], |r| r.get(0))?;
        ensure!(held < MOST, "there are already {MOST} sources");
        let kind = text(&source.kind)?;
        let added = tx.execute(
            "INSERT INTO sources(id,kind,name,base,active,every,chosen,models,leaving,actor)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10) ON CONFLICT(id) DO NOTHING",
            params![
                source.id,
                kind.trim_matches('"'),
                source.name,
                source.base,
                source.on,
                source.every,
                text(&source.chosen)?,
                text(&source.models)?,
                source.leaving,
                actor
            ],
        )?;
        tx.commit()?;
        Ok(added == 1)
    }

    /// Change the source `id` with `change`, read and written in one step:
    /// the sync and a press never write over each other. `keyed` is when a
    /// key was given with it. What the last sync said is of what it was, so it
    /// goes: LiteLLM has not followed this yet. False when there is none, or it is leaving.
    pub fn change_source(
        &mut self,
        id: &str,
        actor: &str,
        keyed: Option<i64>,
        change: impl FnOnce(&mut Source),
    ) -> Result<bool> {
        if !installed(&self.0)? {
            return Ok(false);
        }
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let ask = format!("SELECT {COLUMNS} FROM sources WHERE id=?1 AND leaving=0");
        let Some(held) = tx.query_row(&ask, params![id], read).optional()? else {
            return Ok(false);
        };
        let mut source = held.source.clone();
        change(&mut source);
        ensure!(
            source.id == held.source.id && source.kind == held.source.kind,
            "a source keeps its id and kind"
        );
        check(&source, actor)?;
        if source != held.source || keyed.is_some() {
            tx.execute(
                "UPDATE sources SET name=?2, active=?3, every=?4, chosen=?5, models=?6,
                   leaving=?7, keyed_at=coalesce(?8,keyed_at), actor=?9, updated_at=unixepoch(),
                   problem=NULL, followed_at=NULL
                 WHERE id=?1",
                params![
                    id,
                    source.name,
                    source.on,
                    source.every,
                    text(&source.chosen)?,
                    text(&source.models)?,
                    source.leaving,
                    keyed,
                    actor
                ],
            )?;
        }
        tx.commit()?;
        Ok(true)
    }

    /// What a sync found of the source `id`, at `now` (seconds).
    pub fn source_followed(&mut self, id: &str, problem: Option<&str>, now: i64) -> Result<()> {
        self.0.execute(
            "UPDATE sources SET problem=?2, followed_at=?3 WHERE id=?1",
            params![id, problem, now],
        )?;
        Ok(())
    }

    /// Forget the source `id`: LiteLLM holds nothing of it.
    pub fn drop_source(&mut self, id: &str) -> Result<()> {
        if installed(&self.0)? {
            self.0
                .execute("DELETE FROM sources WHERE id=?1", params![id])?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store(name: &str) -> (std::path::PathBuf, Store) {
        let dir = std::env::temp_dir().join(format!("sources-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir(&dir).unwrap();
        let s = Store::open(&dir.join("core.sqlite")).unwrap();
        (dir, s)
    }

    fn source(id: &str, kind: Kind) -> Source {
        Source {
            id: id.into(),
            kind,
            name: "A name".into(),
            base: kind
                .prefix()
                .is_none()
                .then(|| "https://models.example/v1".into()),
            on: false,
            every: false,
            chosen: vec![Chosen {
                id: "m/1".into(),
                name: format!("{id}/m/1"),
            }],
            models: vec![Offered {
                id: "m/1".into(),
                name: "M 1".into(),
                mode: Some("embedding".into()),
            }],
            leaving: false,
        }
    }

    #[test]
    fn kept_whole_in_order_and_once() {
        let (dir, mut s) = store("rw");
        assert_eq!(s.sources().unwrap(), vec![]);
        assert_eq!(s.source("openai").unwrap(), None);
        assert!(!s.change_source("openai", "op", None, |_| ()).unwrap());
        s.drop_source("openai").unwrap();
        assert!(!installed(&s.0).unwrap(), "a read installs nothing");
        let (a, b) = (
            source("vercel_ai_gateway", Kind::Vercel),
            source("home-lab", Kind::Compatible),
        );
        assert!(s.add_source(&a, "op").unwrap());
        assert!(s.add_source(&b, "op").unwrap());
        assert!(!s.add_source(&a, "op").unwrap(), "one of each service");
        drop(s);
        let s = Store::open(&dir.join("core.sqlite")).unwrap();
        let held: Vec<Source> = s.sources().unwrap().into_iter().map(|k| k.source).collect();
        assert_eq!(held, [a, b]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_change_keeps_the_key_s_day_and_a_leaving_one_is_closed() {
        let (dir, mut s) = store("change");
        s.add_source(&source("openai", Kind::Openai), "op").unwrap();
        s.change_source("openai", "op", Some(7), |x| x.on = true)
            .unwrap();
        s.change_source("openai", "op", None, |x| x.name = "Ours".into())
            .unwrap();
        s.source_followed("openai", Some("no key"), 9).unwrap();
        let held = s.source("openai").unwrap().unwrap();
        assert!(held.source.on && held.source.name == "Ours");
        assert_eq!((held.keyed_at, held.followed_at), (Some(7), Some(9)));
        assert_eq!(held.problem.as_deref(), Some("no key"));
        s.change_source("openai", "op", None, |_| ()).unwrap();
        assert_eq!(s.source("openai").unwrap().unwrap(), held, "no change");
        s.change_source("openai", "op", None, |x| x.leaving = true)
            .unwrap();
        let held = s.source("openai").unwrap().unwrap();
        assert_eq!((held.problem, held.followed_at), (None, None));
        assert!(!s
            .change_source("openai", "op", None, |x| x.on = true)
            .unwrap());
        s.drop_source("openai").unwrap();
        assert_eq!(s.sources().unwrap(), vec![]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn an_id_and_an_address_are_their_kind_s() {
        let (dir, mut s) = store("bad");
        assert!(s
            .add_source(&source("openrouter", Kind::Vercel), "op")
            .is_err());
        assert!(s
            .add_source(&source("openai", Kind::Compatible), "op")
            .is_err());
        let mut bare = source("home-lab", Kind::Compatible);
        bare.base = None;
        assert!(s.add_source(&bare, "op").is_err());
        assert!(s
            .add_source(&source("home-lab", Kind::Compatible), "")
            .is_err());
        let _ = std::fs::remove_dir_all(dir);
    }
}
