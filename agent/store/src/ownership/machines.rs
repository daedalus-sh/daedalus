//! 6.3.4, dormant: the machines registry as the store holds it once Rust
//! owns the family `machines`, and the ordered journal that feeds
//! Postgres's `nodes` table as a passive copy until 6.3.5.
//!
//! Store::open does not install these tables; the first import does. A row
//! is the image of one `nodes` row by Postgres column name. Every write
//! journals the whole image (or its deletion) in order, so the mirror
//! replays idempotently: a repeated batch is harmless, a missing one is a
//! gap the checkpoint refuses. The way back pauses the Rust owner, waits for
//! the mirror to catch up, and hands Node the digest Postgres must match.
//! `node_tokens` and `node_tunnels` are not here: Node keeps them until
//! 6.4.3.
use super::*;
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

pub const FAMILY: &str = "machines";
/// One `nodes` row, by Postgres column name.
pub type Image = Map<String, Value>;
/// One journalled write: its sequence, the machine, its new image (None:
/// deleted).
pub type Entry = (i64, String, Option<Image>);

fn schema(tx: &Connection) -> Result<()> {
    let v: Option<i64> = tx.query_row(
        "SELECT max(version) FROM migrations WHERE area='machines'",
        [],
        |r| r.get(0),
    )?;
    match v {
        None => tx.execute_batch(
            "CREATE TABLE machines(
       id TEXT PRIMARY KEY,
       image TEXT NOT NULL CHECK(json_valid(image))
     ) STRICT;
     CREATE TABLE machine_journal(
       seq INTEGER PRIMARY KEY AUTOINCREMENT,
       generation INTEGER NOT NULL,
       run INTEGER NOT NULL REFERENCES runs(id),
       id TEXT NOT NULL,
       image TEXT CHECK(image IS NULL OR json_valid(image))
     ) STRICT;
     CREATE TABLE machine_mirror(
       one INTEGER PRIMARY KEY CHECK(one=1),
       acked INTEGER NOT NULL CHECK(acked>=0)
     ) STRICT;
     INSERT INTO machine_mirror(one,acked) VALUES(1,0);
     INSERT INTO migrations(area,version) VALUES('machines',1);",
        )?,
        Some(1) | Some(2) => (),
        _ => anyhow::bail!("incompatible machines schema"),
    }
    routes::schema(tx)
}

pub(super) fn installed(db: &Connection) -> Result<()> {
    ensure!(
        db.query_row(
            "SELECT max(version) FROM migrations WHERE area='machines'",
            [],
            |r| r.get::<_, Option<i64>>(0)
        )? == Some(routes::VERSION),
        "the machines registry was never imported"
    );
    Ok(())
}

/// A node id: sixteen lowercase hex characters.
pub fn valid_node_id(id: &str) -> bool {
    valid_id(id)
}
fn valid_id(id: &str) -> bool {
    id.len() == 16 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn checked(image: &Image) -> Result<&str> {
    let id = image
        .get("id")
        .and_then(Value::as_str)
        .filter(|id| valid_id(id))
        .context("an image without a node id")?;
    for k in ["public_key", "state", "hostname", "os"] {
        ensure!(
            image.get(k).is_some_and(Value::is_string),
            "{id}: {k} is not text"
        );
    }
    Ok(id)
}

/// The digest of a set of images: sorted by id, each as canonical JSON (a
/// serde_json map is ordered by key). Both copies are compared by it.
pub fn digest(images: &[Image]) -> Result<[u8; 32]> {
    let mut rows: Vec<(&str, String)> = images
        .iter()
        .map(|i| Ok((checked(i)?, serde_json::to_string(i)?)))
        .collect::<Result<_>>()?;
    rows.sort();
    ensure!(
        rows.windows(2).all(|w| w[0].0 != w[1].0),
        "a machine twice in one set"
    );
    let mut h = Sha256::new();
    for (_, json) in rows {
        h.update((json.len() as u64).to_be_bytes());
        h.update(json.as_bytes());
    }
    Ok(h.finalize().into())
}

fn images(db: &Connection) -> Result<Vec<Image>> {
    let mut stmt = db.prepare("SELECT image FROM machines ORDER BY id")?;
    let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
    rows.map(|json| Ok(serde_json::from_str(&json?)?)).collect()
}

/// Who owns the family now, as the shared `owners` row says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Owner {
    pub executor: Executor,
    pub generation: i64,
    pub paused: bool,
    /// The outside recovery epoch the row was enrolled with.
    pub epoch: String,
}
impl Owner {
    /// The fence this owner acts under.
    pub fn fence(&self) -> Fence<'_> {
        Fence {
            family: FAMILY,
            epoch: &self.epoch,
            executor: self.executor,
            generation: self.generation,
        }
    }
}

impl Store {
    /// The family's owner; none before it was enrolled. Installs nothing.
    pub fn machines_owner(&self) -> Result<Option<Owner>> {
        let enrolled: Option<i64> = self.0.query_row(
            "SELECT max(version) FROM migrations WHERE area='ownership'",
            [],
            |r| r.get(0),
        )?;
        if enrolled.is_none() {
            return Ok(None);
        }
        let row: Option<(String, i64, bool, String)> = self
            .0
            .query_row(
                "SELECT executor,generation,paused,epoch FROM owners WHERE family=?",
                [FAMILY],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?;
        row.map(|(executor, generation, paused, epoch)| {
            Ok(Owner {
                executor: match executor.as_str() {
                    "legacy" => Executor::Legacy,
                    "rust" => Executor::Rust,
                    _ => anyhow::bail!("invalid executor"),
                },
                generation,
                paused,
                epoch,
            })
        })
        .transpose()
    }

    /// The checkpoint a paused owner was handed at its transfer: what a
    /// crash between the transfer and the resume resumes with.
    pub fn machines_checkpoint(&self, f: Fence) -> Result<[u8; 32]> {
        ensure!(f.family == FAMILY, "not the machines fence");
        let tx = self.0.unchecked_transaction()?;
        require(&tx, f, true)?;
        let sum: Option<Vec<u8>> = tx.query_row(
            "SELECT checkpoint FROM owners WHERE family=?",
            [FAMILY],
            |r| r.get(0),
        )?;
        sum.and_then(|s| s.try_into().ok())
            .context("no checkpoint was handed")
    }

    /// The handoff's first half, under a paused owner: the registry becomes
    /// this snapshot of Postgres's `nodes`, and its digest is what the
    /// transfer compares. Refused while the mirror owes Postgres a write.
    pub fn import_machines(&mut self, f: Fence, rows: &[Image]) -> Result<[u8; 32]> {
        ensure!(f.family == FAMILY, "not the machines fence");
        let sum = digest(rows)?;
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        require(&tx, f, true)?;
        schema(&tx)?;
        let (acked, last): (i64, i64) = tx.query_row(
            "SELECT acked,(SELECT coalesce(max(seq),0) FROM machine_journal) FROM machine_mirror",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        ensure!(acked == last, "the mirror is behind: {acked} of {last}");
        tx.execute("DELETE FROM machines", [])?;
        for image in rows {
            tx.execute(
                "INSERT INTO machines(id,image) VALUES(?,?)",
                params![checked(image)?, serde_json::to_string(image)?],
            )?;
        }
        tx.commit()?;
        Ok(sum)
    }

    /// Every machine, by id.
    pub fn machines(&self) -> Result<Vec<Image>> {
        let tx = self.0.unchecked_transaction()?;
        installed(&tx)?;
        images(&tx)
    }

    /// One machine, or none.
    pub fn machine(&self, id: &str) -> Result<Option<Image>> {
        let tx = self.0.unchecked_transaction()?;
        installed(&tx)?;
        let json: Option<String> = tx
            .query_row("SELECT image FROM machines WHERE id=?", [id], |r| r.get(0))
            .optional()?;
        json.map(|j| Ok(serde_json::from_str(&j)?)).transpose()
    }

    /// One batch of a run's registry writes, under the Rust owner, in one
    /// transaction: each image replaces its row (None deletes it) and is
    /// journalled in order. The run must be the caller's, begun
    /// (`begin_effect`) under this generation and not yet settled: a
    /// fenced-off worker, a paused family or a settled run changes nothing.
    pub fn write_machines(
        &mut self,
        f: Fence,
        run: i64,
        writes: &[(String, Option<Image>)],
    ) -> Result<()> {
        ensure!(
            f.family == FAMILY && f.executor == Executor::Rust,
            "only the Rust owner writes the registry"
        );
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        require(&tx, f, false)?;
        installed(&tx)?;
        ensure!(
            tx.query_row(
                "SELECT count(*) FROM runs WHERE id=? AND family=? AND generation=? AND state='uncertain'",
                params![run, f.family, f.generation],
                |r| r.get::<_, i64>(0)
            )? == 1,
            "not a begun run of this owner"
        );
        for (id, image) in writes {
            ensure!(valid_id(id), "not a node id");
            match image {
                Some(image) => {
                    ensure!(checked(image)? == id, "an image under another id");
                    let json = serde_json::to_string(image)?;
                    tx.execute(
                        "INSERT INTO machines(id,image) VALUES(?1,?2)
                         ON CONFLICT(id) DO UPDATE SET image=?2",
                        params![id, json],
                    )?;
                    tx.execute(
                        "INSERT INTO machine_journal(generation,run,id,image) VALUES(?,?,?,?)",
                        params![f.generation, run, id, json],
                    )?;
                }
                None => {
                    tx.execute("DELETE FROM machines WHERE id=?", [id])?;
                    tx.execute(
                        "INSERT INTO machine_journal(generation,run,id,image) VALUES(?,?,?,NULL)",
                        params![f.generation, run, id],
                    )?;
                }
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// The journal after `after`, in order, at most `limit` entries: what
    /// the mirror owes Postgres.
    pub fn machine_journal(&self, after: i64, limit: u32) -> Result<Vec<Entry>> {
        let tx = self.0.unchecked_transaction()?;
        installed(&tx)?;
        let mut stmt = tx
            .prepare("SELECT seq,id,image FROM machine_journal WHERE seq>? ORDER BY seq LIMIT ?")?;
        let rows = stmt.query_map(params![after, limit], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get::<_, Option<String>>(2)?))
        })?;
        rows.map(|row| {
            let (seq, id, image) = row?;
            Ok((
                seq,
                id,
                image.map(|j| serde_json::from_str(&j)).transpose()?,
            ))
        })
        .collect()
    }

    /// How far Postgres holds the journal, and the journal's last entry.
    pub fn mirror_position(&self) -> Result<(i64, i64)> {
        let tx = self.0.unchecked_transaction()?;
        installed(&tx)?;
        Ok(tx.query_row(
            "SELECT acked,(SELECT coalesce(max(seq),0) FROM machine_journal) FROM machine_mirror",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?)
    }

    /// Postgres applied the journal from `from` through `to`, in one
    /// transaction of its own. `from` must follow the checkpoint exactly:
    /// a batch that skips one is a gap, one that starts before it a
    /// duplicate, and neither moves the checkpoint.
    pub fn ack_mirror(&mut self, from: i64, to: i64) -> Result<()> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        installed(&tx)?;
        let (acked, last): (i64, i64) = tx.query_row(
            "SELECT acked,(SELECT coalesce(max(seq),0) FROM machine_journal) FROM machine_mirror",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        ensure!(
            from == acked + 1,
            "not the next batch: {from} after {acked}"
        );
        ensure!(from <= to && to <= last, "past the journal: {to} of {last}");
        tx.execute("UPDATE machine_mirror SET acked=?", [to])?;
        tx.commit()?;
        Ok(())
    }

    /// The way back's check, under the paused Rust owner: the mirror holds
    /// every write and no run is still in doubt. The registry's digest,
    /// which the Postgres copy read back must equal for `transfer`.
    pub fn machines_handback(&self, f: Fence) -> Result<[u8; 32]> {
        ensure!(
            f.family == FAMILY && f.executor == Executor::Rust,
            "not the Rust machines owner"
        );
        let tx = self.0.unchecked_transaction()?;
        require(&tx, f, true)?;
        installed(&tx)?;
        let (acked, last): (i64, i64) = tx.query_row(
            "SELECT acked,(SELECT coalesce(max(seq),0) FROM machine_journal) FROM machine_mirror",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        ensure!(acked == last, "the mirror is behind: {acked} of {last}");
        digest(&images(&tx)?)
    }
}
