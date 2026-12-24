//! The parts a machine is built of, as the person knows them (wave 7.9): the
//! ones they named, the pictures they added, and what the server is built of.
//!
//! The catalog of known products ships with the app. A row here has the id of
//! one of those, which it then replaces, or an id of its own. A picture belongs
//! to an id of either kind.
//!
//! The tables are opt-in: a read on a store that never held a part installs
//! nothing.
use super::*;
use rusqlite::{params, OptionalExtension};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

const VERSION: i64 = 1;
/// How the id of a part the person added starts; any other is the catalog's.
pub const OWN: &str = "own-";
pub const KINDS: [&str; 9] = [
    "case", "cooler", "psu", "board", "cpu", "gpu", "memory", "disk", "machine",
];
/// The kinds nothing in a machine reports, so a person chooses them.
pub const CHOSEN: [&str; 3] = ["case", "cooler", "psu"];
pub const PICTURE_TYPES: [&str; 3] = ["image/png", "image/jpeg", "image/webp"];
/// The most a picture weighs, and the most either side of it measures.
pub const MAX_PICTURE: usize = 1024 * 1024;
pub const MAX_SIDE: u32 = 2048;
/// The most parts, and the most pictures.
pub const MAX_PARTS: i64 = 200;
const MAX_FACTS: usize = 24;
const MAX_NAMES: usize = 16;

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fact {
    pub k: String,
    pub v: String,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Part {
    pub id: String,
    pub kind: String,
    pub name: String,
    pub detail: String,
    pub specs: Vec<Fact>,
    /// How a machine names it: any of these inside what it reports.
    #[serde(rename = "match")]
    pub matches: Vec<String>,
}

/// A picture without its bytes. `v` changes with every new one.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Shape {
    pub v: String,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    pub content_type: String,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct Parts {
    pub parts: Vec<Part>,
    pub pictures: BTreeMap<String, Shape>,
    /// What the server is built of, by kind.
    pub server: BTreeMap<String, String>,
}

/// An id of a part: small letters, digits and hyphens.
pub fn valid_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && !id.starts_with('-')
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn text(s: &str, min: usize, max: usize) -> bool {
    (min..=max).contains(&s.chars().count()) && s.trim() == s && !s.chars().any(char::is_control)
}

impl Part {
    pub fn valid(&self) -> bool {
        valid_id(&self.id)
            && KINDS.contains(&self.kind.as_str())
            && text(&self.name, 1, 80)
            && text(&self.detail, 0, 300)
            && self.specs.len() <= MAX_FACTS
            && self.specs.iter().all(|f| text(&f.k, 1, 40) && text(&f.v, 1, 120))
            && self.matches.len() <= MAX_NAMES
            // Two letters would be found inside nearly every name.
            && self.matches.iter().all(|m| text(m, 3, 120))
    }
}

fn installed(db: &Connection) -> Result<bool> {
    match version(db, "parts")? {
        None => Ok(false),
        Some(VERSION) => Ok(true),
        _ => anyhow::bail!("incompatible parts schema"),
    }
}

fn schema(tx: &Connection) -> Result<()> {
    if installed(tx)? {
        return Ok(());
    }
    tx.execute_batch(
        "CREATE TABLE parts(
           id TEXT PRIMARY KEY,
           part TEXT NOT NULL CHECK(length(part)<=32768),
           actor TEXT NOT NULL,
           updated_at INTEGER NOT NULL DEFAULT(unixepoch())
         ) STRICT;
         CREATE TABLE part_pictures(
           id TEXT PRIMARY KEY,
           content_type TEXT NOT NULL CHECK(content_type IN('image/png','image/jpeg','image/webp')),
           width INTEGER NOT NULL CHECK(width BETWEEN 1 AND 2048),
           height INTEGER NOT NULL CHECK(height BETWEEN 1 AND 2048),
           v TEXT NOT NULL,
           bytes BLOB NOT NULL CHECK(length(bytes) BETWEEN 1 AND 1048576),
           actor TEXT NOT NULL,
           updated_at INTEGER NOT NULL DEFAULT(unixepoch())
         ) STRICT;
         CREATE TABLE server_parts(
           kind TEXT PRIMARY KEY CHECK(kind IN('case','cooler','psu')),
           id TEXT NOT NULL,
           actor TEXT NOT NULL,
           updated_at INTEGER NOT NULL DEFAULT(unixepoch())
         ) STRICT;
         INSERT INTO migrations(area,version) VALUES('parts',1);",
    )?;
    Ok(())
}

fn check_actor(actor: &str) -> Result<()> {
    ensure!(
        !actor.is_empty() && actor.len() <= 200 && !actor.chars().any(char::is_control),
        "invalid actor"
    );
    Ok(())
}

/// Whether `table` has room for `id`: it is there already, or one more fits.
fn room(tx: &Connection, table: &str, id: &str) -> Result<()> {
    let others: i64 = tx.query_row(
        &format!("SELECT count(*) FROM {table} WHERE id<>?1"),
        [id],
        |r| r.get(0),
    )?;
    ensure!(others < MAX_PARTS, "no room for another");
    Ok(())
}

impl Store {
    fn write_parts<T>(&mut self, f: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        schema(&tx)?;
        let out = f(&tx)?;
        tx.commit()?;
        Ok(out)
    }

    pub fn parts(&self) -> Result<Parts> {
        if !installed(&self.0)? {
            return Ok(Parts::default());
        }
        let parts = self
            .0
            .prepare("SELECT part FROM parts ORDER BY id")?
            .query_map([], |r| r.get::<_, String>(0))?
            .map(|s| Ok(serde_json::from_str(&s?)?))
            .collect::<Result<Vec<Part>>>()?;
        let pictures = self
            .0
            .prepare("SELECT id,v,width,height FROM part_pictures")?
            .query_map([], |r| {
                Ok((
                    r.get(0)?,
                    Shape {
                        v: r.get(1)?,
                        width: r.get(2)?,
                        height: r.get(3)?,
                    },
                ))
            })?
            .collect::<rusqlite::Result<_>>()?;
        let server = self
            .0
            .prepare("SELECT kind,id FROM server_parts")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(Parts {
            parts,
            pictures,
            server,
        })
    }

    /// Add `part`, or write it whole over the one with its id.
    pub fn save_part(&mut self, part: &Part, actor: &str) -> Result<()> {
        ensure!(part.valid(), "not a part");
        check_actor(actor)?;
        let json = serde_json::to_string(part)?;
        self.write_parts(|tx| {
            room(tx, "parts", &part.id)?;
            tx.execute(
                "INSERT INTO parts(id,part,actor) VALUES(?1,?2,?3)
                 ON CONFLICT(id) DO UPDATE SET part=excluded.part, actor=excluded.actor,
                   updated_at=unixepoch()",
                params![part.id, json, actor],
            )?;
            Ok(())
        })
    }

    /// Forget what the person said of `id`, its picture with it. False when
    /// there was nothing. A product of the catalog is then as it ships; any
    /// other is gone, from the server's build too.
    pub fn remove_part(&mut self, id: &str) -> Result<bool> {
        if !installed(&self.0)? {
            return Ok(false);
        }
        self.write_parts(|tx| {
            let gone = tx.execute("DELETE FROM parts WHERE id=?1", [id])?
                + tx.execute("DELETE FROM part_pictures WHERE id=?1", [id])?;
            if id.starts_with(OWN) {
                tx.execute("DELETE FROM server_parts WHERE id=?1", [id])?;
            }
            Ok(gone > 0)
        })
    }

    /// The caller read `width` and `height` from the bytes themselves.
    pub fn set_part_picture(
        &mut self,
        id: &str,
        picture: &Picture,
        (width, height): (u32, u32),
        actor: &str,
    ) -> Result<Shape> {
        ensure!(valid_id(id), "not a part");
        ensure!(
            PICTURE_TYPES.contains(&picture.content_type.as_str())
                && (1..=MAX_PICTURE).contains(&picture.bytes.len())
                && (1..=MAX_SIDE).contains(&width)
                && (1..=MAX_SIDE).contains(&height),
            "not a picture kept here"
        );
        check_actor(actor)?;
        let hash = Sha256::digest(&picture.bytes);
        let v: String = hash[..8].iter().map(|b| format!("{b:02x}")).collect();
        self.write_parts(|tx| {
            room(tx, "part_pictures", id)?;
            tx.execute(
                "INSERT INTO part_pictures(id,content_type,width,height,v,bytes,actor)
                 VALUES(?1,?2,?3,?4,?5,?6,?7)
                 ON CONFLICT(id) DO UPDATE SET content_type=excluded.content_type,
                   width=excluded.width, height=excluded.height, v=excluded.v,
                   bytes=excluded.bytes, actor=excluded.actor, updated_at=unixepoch()",
                params![
                    id,
                    picture.content_type,
                    width,
                    height,
                    v,
                    picture.bytes,
                    actor
                ],
            )?;
            Ok(())
        })?;
        Ok(Shape { v, width, height })
    }

    pub fn remove_part_picture(&mut self, id: &str) -> Result<bool> {
        if !installed(&self.0)? {
            return Ok(false);
        }
        self.write_parts(|tx| Ok(tx.execute("DELETE FROM part_pictures WHERE id=?1", [id])? > 0))
    }

    pub fn part_picture(&self, id: &str) -> Result<Option<Picture>> {
        if !installed(&self.0)? {
            return Ok(None);
        }
        Ok(self
            .0
            .query_row(
                "SELECT content_type,bytes FROM part_pictures WHERE id=?1",
                [id],
                |r| {
                    Ok(Picture {
                        content_type: r.get(0)?,
                        bytes: r.get(1)?,
                    })
                },
            )
            .optional()?)
    }

    /// What the server's `kind` is; `None` takes the choice away.
    pub fn choose_server_part(&mut self, kind: &str, id: Option<&str>, actor: &str) -> Result<()> {
        ensure!(CHOSEN.contains(&kind), "not a kind to choose");
        ensure!(id.is_none_or(valid_id), "not a part");
        check_actor(actor)?;
        self.write_parts(|tx| {
            match id {
                None => tx.execute("DELETE FROM server_parts WHERE kind=?1", [kind])?,
                Some(id) => tx.execute(
                    "INSERT INTO server_parts(kind,id,actor) VALUES(?1,?2,?3)
                     ON CONFLICT(kind) DO UPDATE SET id=excluded.id, actor=excluded.actor,
                       updated_at=unixepoch()",
                    params![kind, id, actor],
                )?,
            };
            Ok(())
        })
    }

    /// One time, at a start: `chosen` for a store that never held a part.
    /// False when it has.
    pub fn first_server_parts(&mut self, chosen: &BTreeMap<String, String>) -> Result<bool> {
        if installed(&self.0)? {
            return Ok(false);
        }
        for (kind, id) in chosen {
            ensure!(
                CHOSEN.contains(&kind.as_str()) && valid_id(id),
                "not a build of the server"
            );
        }
        for (kind, id) in chosen {
            self.choose_server_part(kind, Some(id), "first start")?;
        }
        Ok(!chosen.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store(name: &str) -> (std::path::PathBuf, Store) {
        let dir = std::env::temp_dir().join(format!("parts-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir(&dir).unwrap();
        let s = Store::open(&dir.join("core.sqlite")).unwrap();
        (dir, s)
    }
    fn part(id: &str) -> Part {
        Part {
            id: id.into(),
            kind: "disk".into(),
            name: "The big one".into(),
            detail: String::new(),
            specs: vec![Fact {
                k: "Size".into(),
                v: "8 TB".into(),
            }],
            matches: vec!["ACME-8000".into()],
        }
    }
    fn picture(bytes: &[u8]) -> Picture {
        Picture {
            content_type: "image/png".into(),
            bytes: bytes.into(),
        }
    }

    #[test]
    fn nothing_until_written_then_whole_and_durable() {
        let (dir, mut s) = store("rw");
        assert_eq!(s.parts().unwrap(), Parts::default());
        assert_eq!(s.part_picture("own-1").unwrap(), None);
        assert!(!s.remove_part("own-1").unwrap());
        assert!(!s.remove_part_picture("own-1").unwrap());
        assert!(!installed(&s.0).unwrap(), "a read installs nothing");

        s.save_part(&part("own-1"), "op").unwrap();
        let first = s
            .set_part_picture("own-1", &picture(b"one"), (4, 3), "op")
            .unwrap();
        s.choose_server_part("case", Some("own-1"), "op").unwrap();
        drop(s);

        let mut s = Store::open(&dir.join("core.sqlite")).unwrap();
        let all = s.parts().unwrap();
        assert_eq!(all.parts, [part("own-1")]);
        assert_eq!(all.pictures["own-1"], first);
        assert_eq!(all.server["case"], "own-1");
        assert_eq!(s.part_picture("own-1").unwrap(), Some(picture(b"one")));

        // Written again: one row, and another version of the picture.
        let renamed = Part {
            name: "Archive".into(),
            ..part("own-1")
        };
        s.save_part(&renamed, "op").unwrap();
        let second = s
            .set_part_picture("own-1", &picture(b"two"), (4, 3), "op")
            .unwrap();
        assert_ne!(first.v, second.v);
        assert_eq!(s.parts().unwrap().parts, [renamed]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_part_goes_with_its_picture_and_its_place_in_the_server() {
        let (dir, mut s) = store("rm");
        for id in ["own-1", "shipped"] {
            s.save_part(&part(id), "op").unwrap();
            s.set_part_picture(id, &picture(b"x"), (1, 1), "op")
                .unwrap();
        }
        s.choose_server_part("case", Some("own-1"), "op").unwrap();
        s.choose_server_part("psu", Some("shipped"), "op").unwrap();
        assert!(s.remove_part("own-1").unwrap());
        // One of the catalog is still there to be chosen.
        assert!(s.remove_part("shipped").unwrap());
        let left = s.parts().unwrap();
        assert!(left.parts.is_empty() && left.pictures.is_empty());
        assert_eq!(left.server.len(), 1);
        assert_eq!(left.server["psu"], "shipped");
        s.choose_server_part("psu", None, "op").unwrap();
        assert!(s.parts().unwrap().server.is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn what_is_no_part_is_refused() {
        let (dir, mut s) = store("bad");
        let with = |f: &dyn Fn(&mut Part)| {
            let mut p = part("own-1");
            f(&mut p);
            p
        };
        for bad in [
            with(&|p| p.id = "../x".into()),
            with(&|p| p.id = "-x".into()),
            with(&|p| p.id = String::new()),
            with(&|p| p.kind = "keyboard".into()),
            with(&|p| p.name = String::new()),
            with(&|p| p.name = "a\nb".into()),
            with(&|p| p.name = "x".repeat(81)),
            with(&|p| p.matches = vec!["ab".into()]),
            with(&|p| p.matches = vec!["abc".into(); MAX_NAMES + 1]),
            with(&|p| p.specs = vec![p.specs[0].clone(); MAX_FACTS + 1]),
        ] {
            assert!(s.save_part(&bad, "op").is_err(), "{bad:?}");
        }
        assert!(s.save_part(&part("own-1"), "").is_err());
        assert!(s.choose_server_part("disk", Some("own-1"), "op").is_err());
        assert!(s.choose_server_part("case", Some("A b"), "op").is_err());
        assert_eq!(s.parts().unwrap(), Parts::default());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_picture_is_bounded() {
        let (dir, mut s) = store("limits");
        let most = picture(&vec![0; MAX_PICTURE]);
        assert!(s
            .set_part_picture("a", &most, (MAX_SIDE, MAX_SIDE), "op")
            .is_ok());
        let over = picture(&vec![0; MAX_PICTURE + 1]);
        assert!(s.set_part_picture("a", &over, (1, 1), "op").is_err());
        assert!(s
            .set_part_picture("a", &picture(b""), (1, 1), "op")
            .is_err());
        for size in [(0, 1), (1, 0), (MAX_SIDE + 1, 1), (1, MAX_SIDE + 1)] {
            assert!(s.set_part_picture("a", &picture(b"x"), size, "op").is_err());
        }
        let svg = Picture {
            content_type: "image/svg+xml".into(),
            bytes: b"<svg/>".to_vec(),
        };
        assert!(s.set_part_picture("a", &svg, (1, 1), "op").is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn there_is_an_end_to_them_and_the_last_can_still_change() {
        let (dir, mut s) = store("room");
        for n in 0..MAX_PARTS {
            s.save_part(&part(&format!("own-{n}")), "op").unwrap();
        }
        assert!(s.save_part(&part("one-more"), "op").is_err());
        s.save_part(&part("own-0"), "op").unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_first_build_is_taken_once() {
        let (dir, mut s) = store("first");
        let build = BTreeMap::from([("case".to_owned(), "a-case".to_owned())]);
        let bad = BTreeMap::from([("disk".to_owned(), "a-disk".to_owned())]);
        assert!(s.first_server_parts(&bad).is_err());
        assert!(!s.first_server_parts(&BTreeMap::new()).unwrap());
        assert!(s.first_server_parts(&build).unwrap());
        s.choose_server_part("case", None, "op").unwrap();
        assert!(
            !s.first_server_parts(&build).unwrap(),
            "what was taken away stays away"
        );
        assert!(s.parts().unwrap().server.is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }
}
