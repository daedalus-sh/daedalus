//! The machines registry, and the ordered journal of its writes: what settles
//! a run in doubt.
//!
//! Store::open does not install these tables; the first start does. A row
//! is the image of one machine by field name. Every write journals the whole
//! image (or its deletion) in order. A machine's token and tunnel are
//! enrollment's (enrollment.sql).
use super::*;
use serde_json::{Map, Value};

pub mod join;
pub const FAMILY: &str = "machines";
/// One machine, by field name.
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

/// The machines tables' version.
const VERSION: i64 = 4;

/// The family from an empty registry. A run left `uncertain` names in
/// `machine_doubts` the one step that went without an answer, when it was
/// sent, and whether an earlier step of the run had landed.
pub(super) fn begin(tx: &Connection) -> Result<()> {
    ensure!(
        !started(tx, FAMILY)?,
        "the machines registry already exists"
    );
    install_runs(tx)?;
    tx.execute_batch(
        "CREATE TABLE machines(
       id TEXT PRIMARY KEY,
       image TEXT NOT NULL CHECK(json_valid(image))
     ) STRICT;
     CREATE TABLE machine_journal(
       seq INTEGER PRIMARY KEY AUTOINCREMENT,
       run INTEGER NOT NULL REFERENCES runs(id),
       id TEXT NOT NULL,
       image TEXT CHECK(image IS NULL OR json_valid(image))
     ) STRICT;
     CREATE TABLE machine_doubts(
       run INTEGER PRIMARY KEY REFERENCES runs(id),
       step TEXT CHECK(step IS NULL OR json_valid(step)),
       since TEXT NOT NULL,
       landed INTEGER NOT NULL CHECK(landed IN (0,1))
     ) STRICT;",
    )?;
    tx.execute_batch(routes::TABLES)?;
    tx.execute(
        "INSERT INTO migrations(area,version) VALUES(?,?)",
        params![FAMILY, VERSION],
    )?;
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
        version(db, FAMILY)? == Some(VERSION),
        "the machines registry was never started"
    );
    Ok(())
}

impl Store {
    /// Start the family on a store that never held it. Refused on an enrolled
    /// store: its machines were there from its first start (`found.rs`), so
    /// their absence is a damaged or mixed store, not a new one.
    pub fn begin_machines(&mut self) -> Result<()> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        ensure!(
            !enrollment_witness(&tx)?,
            "an enrolled store without its machines"
        );
        begin(&tx)?;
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

pub(super) fn checked(image: &Image) -> Result<&str> {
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

fn images(db: &Connection) -> Result<Vec<Image>> {
    let mut stmt = db.prepare("SELECT image FROM machines ORDER BY id")?;
    let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
    rows.map(|json| Ok(serde_json::from_str(&json?)?)).collect()
}

impl Store {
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

    /// One batch of a run's registry writes, in one
    /// transaction: each image replaces its row (None deletes it) and is
    /// journalled in order. The run must be the caller's, begun
    /// (`begin_effect`) and not yet settled: a settled run changes nothing.
    pub fn write_machines(&mut self, run: i64, writes: &[(String, Option<Image>)]) -> Result<()> {
        self.write_checked(run, writes, false)
    }

    pub fn write_enrolled_machines(
        &mut self,
        path: &Path,
        epoch: &str,
        run: i64,
        writes: &[(String, Option<Image>)],
    ) -> Result<()> {
        self.witnessed_enrollment(path, epoch, |s| s.write_checked(run, writes, true))
    }

    fn write_checked(
        &mut self,
        run: i64,
        writes: &[(String, Option<Image>)],
        guarded: bool,
    ) -> Result<()> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        require(&tx, FAMILY)?;
        ensure!(
            enrollment_witness(&tx)? == guarded,
            "machine writes require the current enrollment witness"
        );
        installed(&tx)?;
        ensure!(
            tx.query_row(
                "SELECT count(*) FROM runs WHERE id=? AND family=? AND state='uncertain'",
                params![run, FAMILY],
                |r| r.get::<_, i64>(0)
            )? == 1,
            "not a begun run"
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
                        "INSERT INTO machine_journal(run,id,image) VALUES(?,?,?)",
                        params![run, id, json],
                    )?;
                }
                None => {
                    tx.execute("DELETE FROM machines WHERE id=?", [id])?;
                    tx.execute(
                        "INSERT INTO machine_journal(run,id,image) VALUES(?,?,NULL)",
                        params![run, id],
                    )?;
                }
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Each machine's old switch `key` becomes its word on the integration
    /// `id`: one that said false still says so, one that said true says
    /// nothing. How many rows held it.
    pub fn move_switch(&mut self, key: &str, id: &str) -> Result<usize> {
        let at = format!("$.policy.{key}");
        let off = serde_json::json!({ id: false }).to_string();
        Ok(self.0.execute(
            "UPDATE machines SET image=json_remove(
                CASE WHEN json_type(image,?1)='false'
                THEN json_set(image,'$.policy.integrations',
                    json_patch(coalesce(image->'$.policy.integrations','{}'),?2))
                ELSE image END,?1)
             WHERE json_type(image,?1) IS NOT NULL",
            params![at, off],
        )?)
    }

    /// The journal after `after`, in order, at most `limit` entries.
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

    /// Written ahead of each effect of an `uncertain` run, and again once it
    /// is answered: the step in flight (None between steps), when it was
    /// sent, and whether anything of the run has landed. A crash or a lost
    /// answer leaves this naming exactly what `settle` must find evidence
    /// for.
    pub fn mark(
        &mut self,
        run: i64,
        step: Option<&Value>,
        since: &str,
        landed: bool,
    ) -> Result<()> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        require(&tx, FAMILY)?;
        installed(&tx)?;
        ensure!(
            tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM runs WHERE id=? AND family=? AND state='uncertain')",
                params![run, FAMILY],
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

    /// The runs still uncertain, oldest first. `step` is
    /// the effect in flight, null when none was (a crash between steps, or
    /// before the first mark); `landed` also counts the run's registry
    /// writes, which the journal holds whatever happened after them. A
    /// route effect is not one: the route writer settles its own, from the
    /// gateway (routes.rs).
    pub fn doubts(&self) -> Result<Vec<Doubt>> {
        let tx = self.0.unchecked_transaction()?;
        require(&tx, FAMILY)?;
        installed(&tx)?;
        let mut stmt = tx.prepare(
            "SELECT r.id,d.step,coalesce(d.since,''),
               coalesce(d.landed,0) OR EXISTS(SELECT 1 FROM machine_journal j WHERE j.run=r.id)
             FROM runs r LEFT JOIN machine_doubts d ON d.run=r.id
             WHERE r.family=? AND r.state='uncertain'
               AND NOT EXISTS(SELECT 1 FROM route_leases l WHERE l.run=r.id) ORDER BY r.id",
        )?;
        let rows = stmt.query_map([FAMILY], |r| {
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
    /// (`unknown_runs`). None is sent again.
    pub fn settle(&mut self, run: i64, outcome: Settled) -> Result<()> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        require(&tx, FAMILY)?;
        installed(&tx)?;
        let state = match outcome {
            Settled::Applied => "applied",
            Settled::Cancelled => "cancelled",
            Settled::Unknown => "unknown",
        };
        ensure!(
            tx.execute(
                "UPDATE runs SET state=? WHERE id=? AND family=? AND state='uncertain'",
                params![state, run, FAMILY]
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
    /// `limit`: what the operator is shown to re-issue if needed.
    pub fn unknown_runs(&self, limit: u32) -> Result<Vec<UnknownRun>> {
        let tx = self.0.unchecked_transaction()?;
        installed(&tx)?;
        let mut stmt = tx.prepare(
            "SELECT r.id,r.principal,r.operation,r.target,d.step,coalesce(d.since,'')
             FROM runs r LEFT JOIN machine_doubts d ON d.run=r.id
             WHERE r.family=? AND r.state='unknown' ORDER BY r.id DESC LIMIT ?",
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
