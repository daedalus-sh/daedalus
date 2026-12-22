//! The site draft: the unapplied site document.
//!
//! One row, one site. Every write names the revision it was read at and is
//! refused as a conflict when another write landed in between, so a second
//! tab, an MCP discard or a phone edit never silently drops the first. The
//! revision only grows, across discards too, so a stale reader can never
//! mistake an older draft for the current one. Nothing here ever logs or
//! echoes the document.
//!
//! The table is opt-in, like the Apply journal: `read` on a store that
//! never held a draft installs nothing and answers none at revision 0; the
//! first write installs it. Its `owner`, `generation`, `imported` and
//! `released` columns are from the handoff that moved the draft out of the
//! Node app: a write records the store as the owner, and the generation
//! stays part of an Apply's epoch.
use super::*;
use anyhow::Context;
use rusqlite::{params, OptionalExtension};

/// The largest draft kept: a site document is a few KiB.
pub const MAX_DOCUMENT: usize = 256 * 1024;
const VERSION: i64 = 1;

/// The draft as stored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Draft {
    pub generation: i64,
    pub revision: i64,
    pub document: Option<Vec<u8>>,
}

/// How a write ended. Only `Written` changed anything.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Write {
    Written {
        revision: i64,
    },
    /// Another write landed after the caller's read: read again.
    Conflict {
        revision: i64,
    },
}

fn schema(tx: &Connection) -> Result<()> {
    let v: Option<i64> = tx.query_row(
        "SELECT max(version) FROM migrations WHERE area='draft'",
        [],
        |r| r.get(0),
    )?;
    match v {
        None => tx.execute_batch(
            "CREATE TABLE site_draft(
       site TEXT PRIMARY KEY CHECK(site='site'),
       owner TEXT NOT NULL CHECK(owner IN('legacy','moving-in','store','moving-out')),
       generation INTEGER NOT NULL CHECK(generation>=0),
       revision INTEGER NOT NULL CHECK(revision>=0),
       document BLOB CHECK(document IS NULL OR length(document)<=262144),
       actor TEXT,
       imported TEXT,
       released TEXT,
       updated_at INTEGER NOT NULL DEFAULT(unixepoch()),
       CHECK(document IS NULL OR owner='store' OR owner='moving-out')
     ) STRICT;
     INSERT INTO site_draft(site,owner,generation,revision) VALUES('site','legacy',0,0);
     INSERT INTO migrations(area,version) VALUES('draft',1);",
        )?,
        Some(VERSION) => (),
        _ => anyhow::bail!("incompatible draft schema"),
    }
    Ok(())
}

fn installed(db: &Connection) -> Result<bool> {
    let v: Option<i64> = db.query_row(
        "SELECT max(version) FROM migrations WHERE area='draft'",
        [],
        |r| r.get(0),
    )?;
    match v {
        None => Ok(false),
        Some(VERSION) => Ok(true),
        _ => anyhow::bail!("incompatible draft schema"),
    }
}

fn row(db: &Connection) -> Result<Draft> {
    Ok(db.query_row(
        "SELECT generation,revision,document FROM site_draft WHERE site='site'",
        [],
        |r| {
            Ok(Draft {
                generation: r.get(0)?,
                revision: r.get(1)?,
                document: r.get(2)?,
            })
        },
    )?)
}

/// A document is a JSON object no larger than `MAX_DOCUMENT`. Its fields are
/// the app's decoder's to check: this side only refuses what is not one.
fn valid_document(bytes: &[u8]) -> Result<()> {
    ensure!(bytes.len() <= MAX_DOCUMENT, "the draft is too large");
    let value: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|_| anyhow::anyhow!("the draft is not JSON"))?;
    ensure!(value.is_object(), "the draft is not a JSON object");
    Ok(())
}
fn valid_actor(actor: &str) -> Result<()> {
    ensure!(
        !actor.is_empty() && actor.len() <= 200 && !actor.chars().any(char::is_control),
        "invalid actor"
    );
    Ok(())
}
impl Store {
    /// The draft. A store that never held one answers none at revision 0
    /// and installs nothing.
    pub fn draft_read(&self) -> Result<Draft> {
        if !installed(&self.0)? {
            return Ok(Draft {
                generation: 0,
                revision: 0,
                document: None,
            });
        }
        row(&self.0)
    }

    /// Replace the draft (`Some`) or drop it (`None`), if it is still the
    /// revision the caller read.
    pub fn draft_write(
        &mut self,
        expected: i64,
        document: Option<&[u8]>,
        actor: &str,
    ) -> Result<Write> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let result = Self::draft_write_in(&tx, expected, document, actor)?;
        tx.commit()?;
        Ok(result)
    }

    /// The registry discard uses the same immediate transaction for its
    /// manifest rows and the draft. A conflict leaves the newer draft intact.
    pub fn draft_write_in(
        tx: &rusqlite::Transaction<'_>,
        expected: i64,
        document: Option<&[u8]>,
        actor: &str,
    ) -> Result<Write> {
        valid_actor(actor)?;
        if let Some(bytes) = document {
            valid_document(bytes)?;
        }
        schema(tx)?;
        let now = row(tx)?;
        if now.revision != expected {
            return Ok(Write::Conflict {
                revision: now.revision,
            });
        }
        let revision = now.revision.checked_add(1).context("draft revision")?;
        tx.execute(
            "UPDATE site_draft SET owner='store',revision=?,document=?,actor=?,updated_at=unixepoch() WHERE site='site'",
            params![revision, document, actor],
        )?;
        Ok(Write::Written { revision })
    }

    /// The revision a store-owned draft was last written at by `actor`,
    /// for diagnostics. Never the document.
    pub fn draft_actor(&self) -> Result<Option<String>> {
        if !installed(&self.0)? {
            return Ok(None);
        }
        Ok(self
            .0
            .query_row("SELECT actor FROM site_draft WHERE site='site'", [], |r| {
                r.get::<_, Option<String>>(0)
            })
            .optional()?
            .flatten())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store(name: &str) -> (std::path::PathBuf, Store) {
        let dir = std::env::temp_dir().join(format!("draft-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir(&dir).unwrap();
        let file = dir.canonicalize().unwrap().join("core.sqlite");
        let s = Store::open(&file).unwrap();
        (dir, s)
    }
    fn reopen(dir: &std::path::Path) -> Store {
        Store::open(&dir.canonicalize().unwrap().join("core.sqlite")).unwrap()
    }
    const A: &[u8] = br#"{"identity":{"baseDomain":"a.example"}}"#;
    const B: &[u8] = br#"{"identity":{"baseDomain":"b.example"}}"#;

    /// A new host: nothing has ever moved a draft into its store.
    #[test]
    fn a_fresh_store_reads_empty_and_takes_the_first_write() {
        let (dir, mut s) = store("fresh");
        let d = s.draft_read().unwrap();
        assert_eq!((d.generation, d.revision, d.document), (0, 0, None));
        assert!(!installed(&s.0).unwrap());
        assert_eq!(
            s.draft_write(0, Some(A), "op").unwrap(),
            Write::Written { revision: 1 }
        );
        drop(s);
        let s = reopen(&dir);
        let d = s.draft_read().unwrap();
        assert_eq!((d.revision, d.document.as_deref()), (1, Some(A)));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn concurrent_edits_conflict_and_a_discard_never_drops_a_newer_edit() {
        let (dir, mut s) = store("cas");
        let r0 = s.draft_read().unwrap().revision;
        // Two tabs read r0; the first wins, the second conflicts.
        assert_eq!(
            s.draft_write(r0, Some(A), "tab1").unwrap(),
            Write::Written { revision: r0 + 1 }
        );
        assert_eq!(
            s.draft_write(r0, Some(B), "tab2").unwrap(),
            Write::Conflict { revision: r0 + 1 }
        );
        // A discard decided on r0 is refused too.
        assert_eq!(
            s.draft_write(r0, None, "mcp").unwrap(),
            Write::Conflict { revision: r0 + 1 }
        );
        assert_eq!(s.draft_read().unwrap().document.as_deref(), Some(A));
        // A discard of the current revision drops it, and the revision grows.
        assert_eq!(
            s.draft_write(r0 + 1, None, "mcp").unwrap(),
            Write::Written { revision: r0 + 2 }
        );
        assert_eq!(s.draft_read().unwrap().document, None);
        // Not JSON, not an object, too large: refused before any write.
        for bad in [&b"nope"[..], b"[1]", &vec![b' '; MAX_DOCUMENT + 1]] {
            assert!(s.draft_write(r0 + 2, Some(bad), "op").is_err());
        }
        assert!(s.draft_write(r0 + 2, Some(A), "a\nb").is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_later_schema_is_refused() {
        let (dir, mut s) = store("schema");
        s.draft_write(0, Some(A), "op").unwrap();
        s.0.execute("INSERT INTO migrations(area,version) VALUES('draft',2)", [])
            .unwrap();
        assert!(s.draft_read().is_err());
        assert!(s.draft_write(1, None, "op").is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
