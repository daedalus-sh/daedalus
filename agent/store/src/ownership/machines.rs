//! The machines registry as the store holds it, Rust owning the family
//! `machines`, and the ordered journal of its writes: what settles a run in
//! doubt. Nothing is fed from it any more.
//!
//! Store::open does not install these tables; the first import does. A row
//! is the image of one `nodes` row by Postgres column name. Every write
//! journals the whole image (or its deletion) in order. A machine's token
//! and tunnel are enrollment's (enrollment.sql).
use super::*;
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

#[cfg(target_os = "linux")]
pub mod join;
pub const FAMILY: &str = "machines";
/// One `nodes` row, by Postgres column name.
pub type Image = Map<String, Value>;
/// One journalled write: its sequence, the machine, its new image (None:
/// deleted).
pub type Entry = (i64, String, Option<Image>);

fn enrollment_witness(db: &Connection) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='enrollment_witness')",
        [],
        |r| r.get(0),
    )?)
}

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
        Some(1..=VERSION) => (),
        _ => anyhow::bail!("incompatible machines schema"),
    }
    routes::schema(tx)?;
    doubts_schema(tx)
}

/// The machines tables' version: 2 added the routes, 3 the doubts.
const VERSION: i64 = 3;

/// A run left `uncertain` names the one step that went without an answer,
/// when it was sent, and whether an earlier step of the run had landed.
fn doubts_schema(tx: &Connection) -> Result<()> {
    let v: Option<i64> = tx.query_row(
        "SELECT max(version) FROM migrations WHERE area='machines'",
        [],
        |r| r.get(0),
    )?;
    if v == Some(2) {
        tx.execute_batch(
            "CREATE TABLE machine_doubts(
       run INTEGER PRIMARY KEY REFERENCES runs(id),
       step TEXT CHECK(step IS NULL OR json_valid(step)),
       since TEXT NOT NULL,
       landed INTEGER NOT NULL CHECK(landed IN (0,1))
     ) STRICT;
     INSERT INTO migrations(area,version) VALUES('machines',3);",
        )?;
    }
    Ok(())
}

/// One run in doubt: the step whose answer was lost (`in_flight`'s body;
/// null when nothing was in flight), sent at `since` (RFC 3339), and
/// whether something of the run had landed before it.
#[derive(Clone, Debug, PartialEq)]
pub struct Doubt {
    pub run: i64,
    pub step: Value,
    pub since: String,
    pub landed: bool,
}

pub(super) fn installed(db: &Connection) -> Result<()> {
    ensure!(
        db.query_row(
            "SELECT max(version) FROM migrations WHERE area='machines'",
            [],
            |r| r.get::<_, Option<i64>>(0)
        )? == Some(VERSION),
        "the machines registry was never imported"
    );
    Ok(())
}

/// The family from an empty registry, the controller's at once.
pub(super) fn begin(tx: &Connection, epoch: &str) -> Result<()> {
    own(
        tx,
        Fence {
            family: FAMILY,
            epoch,
            executor: Executor::Rust,
            generation: 1,
        },
        &digest(&[])?,
    )?;
    schema(tx)
}

impl Store {
    /// Start the family on a store that never held it. Refused on an enrolled
    /// store: its machines were there from its first start (`found.rs`), so
    /// their absence is a damaged or mixed store, not a new one.
    pub fn begin_machines(&mut self, epoch: &str) -> Result<()> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        ensure!(
            !enrollment_witness(&tx)?,
            "an enrolled store without its machines"
        );
        begin(&tx, epoch)?;
        tx.commit()?;
        Ok(())
    }

    /// Whether enrollment holds a tunnel for machine `id`: the record stays
    /// until the cleanup has removed the peer. None where the store does not
    /// hold enrollment, so nothing here can say.
    pub fn enrollment_tunnel(&self, id: &str) -> Result<Option<bool>> {
        ensure!(valid_id(id), "not a node id");
        let held: bool = self.0.query_row(
            "SELECT EXISTS(SELECT 1 FROM migrations WHERE area='enrollment')",
            [],
            |r| r.get(0),
        )?;
        if !held {
            return Ok(None);
        }
        Ok(Some(self.0.query_row(
            "SELECT EXISTS(SELECT 1 FROM enrollment_tunnels WHERE node_id=?)",
            [id],
            |r| r.get(0),
        )?))
    }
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
        ensure!(
            !enrollment_witness(&tx)?,
            "hand back enrollment before machine import"
        );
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
        self.write_checked(f, run, writes, false)
    }

    #[cfg(target_os = "linux")]
    pub fn write_enrolled_machines(
        &mut self,
        path: &Path,
        enrollment: Fence,
        f: Fence,
        run: i64,
        writes: &[(String, Option<Image>)],
    ) -> Result<()> {
        self.witnessed_enrollment(path, enrollment, |s| s.write_checked(f, run, writes, true))
    }

    fn write_checked(
        &mut self,
        f: Fence,
        run: i64,
        writes: &[(String, Option<Image>)],
        guarded: bool,
    ) -> Result<()> {
        ensure!(
            f.family == FAMILY && f.executor == Executor::Rust,
            "only the Rust owner writes the registry"
        );
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        require(&tx, f, false)?;
        ensure!(
            enrollment_witness(&tx)? == guarded,
            "machine writes require the current enrollment witness"
        );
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

    /// Written ahead of each effect of an `uncertain` run, and again once it
    /// is answered: the step in flight (None between steps), when it was
    /// sent, and whether anything of the run has landed. A crash or a lost
    /// answer leaves this naming exactly what `settle` must find evidence
    /// for.
    pub fn mark(
        &mut self,
        f: Fence,
        run: i64,
        step: Option<&Value>,
        since: &str,
        landed: bool,
    ) -> Result<()> {
        ensure!(f.family == FAMILY, "not the machines family");
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        require(&tx, f, false).or_else(|_| require(&tx, f, true))?;
        installed(&tx)?;
        ensure!(
            tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM runs WHERE id=? AND family=? AND generation=? AND state='uncertain')",
                params![run, f.family, f.generation],
                |r| r.get::<_, bool>(0)
            )?,
            "not a run in doubt"
        );
        tx.execute(
            "INSERT INTO machine_doubts(run,step,since,landed) VALUES(?1,?2,?3,?4)
             ON CONFLICT(run) DO UPDATE SET step=?2,since=?3,landed=(landed OR ?4)",
            params![run, step.map(Value::to_string), since, landed],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// The runs of this generation still uncertain, oldest first. `step` is
    /// the effect in flight, null when none was (a crash between steps, or
    /// before the first mark); `landed` also counts the run's registry
    /// writes, which the journal holds whatever happened after them. A
    /// route effect is not one: the route writer settles its own, from the
    /// gateway (routes.rs).
    pub fn doubts(&self, f: Fence) -> Result<Vec<Doubt>> {
        ensure!(f.family == FAMILY, "not the machines family");
        let tx = self.0.unchecked_transaction()?;
        require(&tx, f, false).or_else(|_| require(&tx, f, true))?;
        installed(&tx)?;
        let mut stmt = tx.prepare(
            "SELECT r.id,d.step,coalesce(d.since,''),
               coalesce(d.landed,0) OR EXISTS(SELECT 1 FROM machine_journal j WHERE j.run=r.id)
             FROM runs r LEFT JOIN machine_doubts d ON d.run=r.id
             WHERE r.family=? AND r.generation=? AND r.state='uncertain'
               AND NOT EXISTS(SELECT 1 FROM route_leases l WHERE l.run=r.id) ORDER BY r.id",
        )?;
        let rows = stmt.query_map(params![f.family, f.generation], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, Option<String>>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, bool>(3)?,
            ))
        })?;
        let mut out = vec![];
        for row in rows {
            let (run, step, since, landed) = row?;
            let step = match step {
                Some(s) => serde_json::from_str(&s)?,
                None => Value::Null,
            };
            out.push(Doubt {
                run,
                step,
                since,
                landed,
            });
        }
        Ok(out)
    }

    /// Settles a run in doubt: `Applied` when evidence shows something of
    /// it landed (the lost step, or one before it), `Cancelled` when it
    /// shows nothing did, `Unknown` when there is nothing to inspect (a
    /// forward the machine never acknowledged, a crash between steps): it
    /// may or may not have run, and keeps its doubt row for the operator
    /// (`unknown_runs`). Each releases the handoff; none is sent again.
    /// Allowed while paused: a handoff waits on exactly this.
    pub fn settle(&mut self, f: Fence, run: i64, outcome: Settled) -> Result<()> {
        ensure!(f.family == FAMILY, "not the machines family");
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        require(&tx, f, false).or_else(|_| require(&tx, f, true))?;
        installed(&tx)?;
        let state = match outcome {
            Settled::Applied => "applied",
            Settled::Cancelled => "cancelled",
            Settled::Unknown => "unknown",
        };
        ensure!(
            tx.execute(
                "UPDATE runs SET state=? WHERE id=? AND family=? AND generation=? AND state='uncertain'",
                params![state, run, f.family, f.generation]
            )? == 1,
            "not a run in doubt"
        );
        if outcome != Settled::Unknown {
            tx.execute("DELETE FROM machine_doubts WHERE run=?", [run])?;
        }
        tx.commit()?;
        Ok(())
    }

    /// The machines' runs that ended `unknown`, newest first, at most
    /// `limit`: what the operator is shown to re-issue if needed. Any
    /// generation's, read without a fence (a page reads it).
    /// Node's observed writes are left out: they carry no step and no date, and
    /// their writer is gone, so there is nothing to re-issue.
    pub fn unknown_runs(&self, limit: u32) -> Result<Vec<UnknownRun>> {
        let tx = self.0.unchecked_transaction()?;
        installed(&tx)?;
        let mut stmt = tx.prepare(
            "SELECT r.id,r.principal,r.operation,r.target,d.step,coalesce(d.since,'')
             FROM runs r LEFT JOIN machine_doubts d ON d.run=r.id
             WHERE r.family=? AND r.state='unknown'
               AND r.operation<>'machines.write.observed' ORDER BY r.id DESC LIMIT ?",
        )?;
        let rows = stmt.query_map(params![FAMILY, limit], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, Option<String>>(4)?,
                r.get::<_, String>(5)?,
            ))
        })?;
        let mut out = vec![];
        for row in rows {
            let (run, by, operation, target, step, since) = row?;
            out.push(UnknownRun {
                run,
                by,
                operation,
                target,
                step: match step {
                    Some(s) => serde_json::from_str(&s)?,
                    None => Value::Null,
                },
                since,
            });
        }
        Ok(out)
    }
}

/// How a run in doubt ends (`settle`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Settled {
    Applied,
    Cancelled,
    Unknown,
}

/// A run that ended `unknown`: who asked, for what, on which machine (or
/// `box`), the step in flight (null when none was) and when it was sent.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct UnknownRun {
    pub run: i64,
    pub by: String,
    pub operation: String,
    pub target: String,
    pub step: Value,
    pub since: String,
}
