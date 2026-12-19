//! The site draft (wave 6.5.3): the unapplied site document, kept here
//! instead of the app's `site.draft` setting once the host moves it.
//!
//! One row, one site. Every write names the revision it was read at and is
//! refused as a conflict when another write landed in between, so a second
//! tab, an MCP discard or a phone edit never silently drops the first. The
//! revision only grows, across discards and handoffs too, so a stale reader
//! can never mistake an older draft for the current one.
//!
//! **Who owns the draft** is recorded beside it, with a generation that
//! grows on every change of owner (handoff.md, "Before writing state"):
//!
//! | owner | meaning |
//! |---|---|
//! | `legacy` | the app's setting holds it; this row holds nothing |
//! | `moving-in` | a handoff to the store started: writes paused here |
//! | `store` | this row is the draft |
//! | `moving-out` | the way back started: writes paused here |
//!
//! `import` lands the legacy draft and flips the owner to `store` in one
//! transaction; `release` empties the row and flips it back. The digest of
//! the document each one moved is kept, so a caller that crashed after the
//! flip but before it finished its own side can tell its leftover from a
//! newer edit. Nothing here ever logs or echoes the document.
//!
//! The tables are opt-in, like the Apply journal: `read` on a store that
//! never held a draft installs nothing and answers `legacy`.
use super::*;
use anyhow::Context;
use rusqlite::{params, OptionalExtension};
use sha2::{Digest, Sha256};

/// The largest draft kept: a site document is a few KiB.
pub const MAX_DOCUMENT: usize = 256 * 1024;
const VERSION: i64 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Owner {
    Legacy,
    MovingIn,
    Store,
    MovingOut,
}
impl Owner {
    fn name(self) -> &'static str {
        match self {
            Self::Legacy => "legacy",
            Self::MovingIn => "moving-in",
            Self::Store => "store",
            Self::MovingOut => "moving-out",
        }
    }
    fn parse(s: &str) -> Result<Self> {
        Ok(match s {
            "legacy" => Self::Legacy,
            "moving-in" => Self::MovingIn,
            "store" => Self::Store,
            "moving-out" => Self::MovingOut,
            _ => anyhow::bail!("invalid draft owner"),
        })
    }
}

/// The draft as stored, and who owns it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Draft {
    pub owner: Owner,
    pub generation: i64,
    pub revision: i64,
    pub document: Option<Vec<u8>>,
    /// The digest of the document the last `import` landed (`absent`: none).
    pub imported: Option<String>,
    /// The digest of the document the last `release` handed back.
    pub released: Option<String>,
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
    /// The store does not own the draft (a handoff is running or done).
    NotOwner {
        owner: Owner,
    },
}

/// The sha256 of a document, as lowercase hex; `absent` for none.
pub fn digest(document: Option<&[u8]>) -> String {
    match document {
        None => "absent".into(),
        Some(bytes) => Sha256::digest(bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect(),
    }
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
    let (draft, owner) = db.query_row(
        "SELECT owner,generation,revision,document,imported,released FROM site_draft WHERE site='site'",
        [],
        |r| {
            let owner: String = r.get(0)?;
            Ok((
                Draft {
                    owner: Owner::Legacy,
                    generation: r.get(1)?,
                    revision: r.get(2)?,
                    document: r.get(3)?,
                    imported: r.get(4)?,
                    released: r.get(5)?,
                },
                owner,
            ))
        },
    )?;
    Ok(Draft {
        owner: Owner::parse(&owner)?,
        ..draft
    })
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
fn valid_digest(d: &str) -> bool {
    d == "absent" || (d.len() == 64 && d.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')))
}

impl Store {
    /// The draft and its owner. A store that never held a draft answers
    /// `legacy` at generation 0 and installs nothing.
    pub fn draft_read(&self) -> Result<Draft> {
        if !installed(&self.0)? {
            return Ok(Draft {
                owner: Owner::Legacy,
                generation: 0,
                revision: 0,
                document: None,
                imported: None,
                released: None,
            });
        }
        row(&self.0)
    }

    /// Replace the draft (`Some`) or drop it (`None`), if it is still the
    /// revision the caller read and the store owns it.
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
        if !installed(tx)? {
            return Ok(Write::NotOwner {
                owner: Owner::Legacy,
            });
        }
        let now = row(tx)?;
        if now.owner != Owner::Store {
            return Ok(Write::NotOwner { owner: now.owner });
        }
        if now.revision != expected {
            return Ok(Write::Conflict {
                revision: now.revision,
            });
        }
        let revision = now.revision.checked_add(1).context("draft revision")?;
        tx.execute(
            "UPDATE site_draft SET revision=?,document=?,actor=?,updated_at=unixepoch() WHERE site='site'",
            params![revision, document, actor],
        )?;
        Ok(Write::Written { revision })
    }

    /// Start a change of owner: `to` is `Store` (the handoff) or `Legacy`
    /// (the way back). Writes pause here until `import` or `release`. A
    /// second `begin` in the same direction returns the running generation;
    /// one that finds the owner already there returns its generation too.
    /// A way back that was handed over on the app's side but never released
    /// here (`moving-out`) may be followed by a new handoff, which then
    /// overwrites what the row kept.
    pub fn draft_begin(&mut self, to: Owner) -> Result<(Owner, i64)> {
        ensure!(
            matches!(to, Owner::Store | Owner::Legacy),
            "a draft moves to the store or back"
        );
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        schema(&tx)?;
        let now = row(&tx)?;
        let next = match (to, now.owner) {
            (Owner::Store, Owner::Store) | (Owner::Legacy, Owner::Legacy) => {
                return Ok((now.owner, now.generation))
            }
            (Owner::Store, Owner::MovingIn) | (Owner::Legacy, Owner::MovingOut) => {
                return Ok((now.owner, now.generation))
            }
            (Owner::Store, Owner::Legacy | Owner::MovingOut) => Owner::MovingIn,
            (Owner::Legacy, Owner::Store) => Owner::MovingOut,
            // A handoff that never landed: nothing moved, so the way back
            // is just the end of the pause.
            (Owner::Legacy, Owner::MovingIn) => Owner::Legacy,
            _ => unreachable!(),
        };
        let generation = now.generation.checked_add(1).context("draft generation")?;
        // Entering moving-in drops whatever an unreleased way back kept:
        // the app's side is the draft from here until `import`.
        tx.execute(
            "UPDATE site_draft SET owner=?,generation=?,
               document=CASE WHEN ?='moving-in' THEN NULL ELSE document END,
               revision=revision+1,updated_at=unixepoch() WHERE site='site'",
            params![next.name(), generation, next.name()],
        )?;
        tx.commit()?;
        Ok((next, generation))
    }

    /// Land the app's draft (`None`: it had none) and make the store its
    /// owner, in one step. `digest` is the app's own digest of what it read,
    /// checked here so a truncated transfer is refused.
    pub fn draft_import(
        &mut self,
        generation: i64,
        document: Option<&[u8]>,
        digest_hex: &str,
        actor: &str,
    ) -> Result<i64> {
        valid_actor(actor)?;
        if let Some(bytes) = document {
            valid_document(bytes)?;
        }
        ensure!(valid_digest(digest_hex), "invalid digest");
        ensure!(
            digest(document) == digest_hex,
            "the draft is not its digest"
        );
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        ensure!(installed(&tx)?, "no handoff started");
        let now = row(&tx)?;
        ensure!(
            now.owner == Owner::MovingIn && now.generation == generation,
            "stale handoff"
        );
        let revision = now.revision.checked_add(1).context("draft revision")?;
        tx.execute(
            "UPDATE site_draft SET owner='store',revision=?,document=?,actor=?,imported=?,updated_at=unixepoch() WHERE site='site'",
            params![revision, document, actor, digest_hex],
        )?;
        tx.commit()?;
        Ok(revision)
    }

    /// The way back's last step: the app holds `digest` now, which must be
    /// the draft this row kept. The row empties and the app owns it again.
    pub fn draft_release(&mut self, generation: i64, digest_hex: &str) -> Result<()> {
        ensure!(valid_digest(digest_hex), "invalid digest");
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        ensure!(installed(&tx)?, "no way back started");
        let now = row(&tx)?;
        ensure!(
            now.owner == Owner::MovingOut && now.generation == generation,
            "stale way back"
        );
        ensure!(
            digest(now.document.as_deref()) == digest_hex,
            "the app does not hold the latest draft"
        );
        let generation = generation.checked_add(1).context("draft generation")?;
        tx.execute(
            "UPDATE site_draft SET owner='legacy',generation=?,revision=revision+1,document=NULL,released=?,updated_at=unixepoch() WHERE site='site'",
            params![generation, digest_hex],
        )?;
        tx.commit()?;
        Ok(())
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

    #[test]
    fn a_fresh_store_is_legacy_and_installs_nothing() {
        let (dir, mut s) = store("fresh");
        let d = s.draft_read().unwrap();
        assert_eq!(
            (d.owner, d.generation, d.revision, d.document),
            (Owner::Legacy, 0, 0, None)
        );
        assert!(!installed(&s.0).unwrap());
        assert_eq!(
            s.draft_write(0, Some(A), "op").unwrap(),
            Write::NotOwner {
                owner: Owner::Legacy
            }
        );
        assert!(!installed(&s.0).unwrap());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn handoff_in_and_back_keeps_the_latest_revision() {
        let (dir, mut s) = store("handoff");
        let (owner, g) = s.draft_begin(Owner::Store).unwrap();
        assert_eq!(owner, Owner::MovingIn);
        // Paused while moving.
        assert_eq!(
            s.draft_write(s.draft_read().unwrap().revision, Some(B), "op")
                .unwrap(),
            Write::NotOwner {
                owner: Owner::MovingIn
            }
        );
        // A digest that is not the document's is refused.
        assert!(s.draft_import(g, Some(A), &digest(Some(B)), "op").is_err());
        assert!(s
            .draft_import(g + 1, Some(A), &digest(Some(A)), "op")
            .is_err());
        let r = s.draft_import(g, Some(A), &digest(Some(A)), "op").unwrap();
        let d = s.draft_read().unwrap();
        assert_eq!(d.owner, Owner::Store);
        assert_eq!(d.document.as_deref(), Some(A));
        assert_eq!(d.imported.as_deref(), Some(digest(Some(A)).as_str()));
        // A second import of the same generation is stale.
        assert!(s.draft_import(g, Some(A), &digest(Some(A)), "op").is_err());
        // An edit in the store.
        assert_eq!(
            s.draft_write(r, Some(B), "op").unwrap(),
            Write::Written { revision: r + 1 }
        );
        // The way back: the latest revision, B, is what must be released.
        let (owner, g2) = s.draft_begin(Owner::Legacy).unwrap();
        assert_eq!(owner, Owner::MovingOut);
        assert!(g2 > g);
        assert_eq!(
            s.draft_write(r + 1, None, "op").unwrap(),
            Write::NotOwner {
                owner: Owner::MovingOut
            }
        );
        assert!(s.draft_release(g2, &digest(Some(A))).is_err());
        s.draft_release(g2, &digest(Some(B))).unwrap();
        let d = s.draft_read().unwrap();
        assert_eq!((d.owner, d.document), (Owner::Legacy, None));
        assert!(d.generation > g2 && d.revision > r + 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn concurrent_edits_conflict_and_a_discard_never_drops_a_newer_edit() {
        let (dir, mut s) = store("cas");
        let (_, g) = s.draft_begin(Owner::Store).unwrap();
        let r0 = s.draft_import(g, None, "absent", "op").unwrap();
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

    /// Reopen the store between every step of both directions: the state
    /// a crash leaves is the one the next start reads, and each step is
    /// either repeated safely or refused, never applied twice.
    #[test]
    fn every_handoff_step_survives_a_restart() {
        let (dir, mut s) = store("restart");
        let (_, g) = s.draft_begin(Owner::Store).unwrap();
        drop(s);
        let mut s = reopen(&dir);
        // The repeated begin returns the running handoff.
        assert_eq!(s.draft_begin(Owner::Store).unwrap(), (Owner::MovingIn, g));
        s.draft_import(g, Some(A), &digest(Some(A)), "op").unwrap();
        drop(s);
        let mut s = reopen(&dir);
        let d = s.draft_read().unwrap();
        assert_eq!(d.owner, Owner::Store);
        // The app crashed before finishing its side: the digest it kept
        // tells its leftover from a newer edit.
        assert_eq!(d.imported.unwrap(), digest(Some(A)));
        assert_eq!(s.draft_begin(Owner::Store).unwrap(), (Owner::Store, g));
        let (_, g2) = s.draft_begin(Owner::Legacy).unwrap();
        drop(s);
        let mut s = reopen(&dir);
        assert_eq!(
            s.draft_begin(Owner::Legacy).unwrap(),
            (Owner::MovingOut, g2)
        );
        // The app wrote A back on its side, then crashed before release,
        // then was switched to the store again: a new handoff starts
        // from what the app holds, and the kept row is dropped.
        let (owner, g3) = s.draft_begin(Owner::Store).unwrap();
        assert_eq!(owner, Owner::MovingIn);
        assert!(g3 > g2);
        assert_eq!(s.draft_read().unwrap().document, None);
        assert!(s.draft_release(g2, &digest(Some(A))).is_err());
        s.draft_import(g3, Some(B), &digest(Some(B)), "op").unwrap();
        // A handoff that never landed is ended by the way back with
        // nothing to hand over.
        let (_, g4) = s.draft_begin(Owner::Legacy).unwrap();
        s.draft_release(g4, &digest(Some(B))).unwrap();
        let (_, g5) = s.draft_begin(Owner::Store).unwrap();
        assert_eq!(
            s.draft_begin(Owner::Legacy).unwrap(),
            (Owner::Legacy, g5 + 1)
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_later_schema_is_refused() {
        let (dir, mut s) = store("schema");
        s.draft_begin(Owner::Store).unwrap();
        s.0.execute("INSERT INTO migrations(area,version) VALUES('draft',2)", [])
            .unwrap();
        assert!(s.draft_read().is_err());
        assert!(s.draft_begin(Owner::Legacy).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
