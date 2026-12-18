//! 6.7.3, dormant: the update queue, the update runs and the update lists
//! as the store holds them once Rust owns the family `updates` (spec 6,
//! "updates owns its queue").
//!
//! The family moves with the shared handoff (handoff.md, "Before writing
//! state"; this module's parent): the legacy owner pauses, `import_updates`
//! lands the app's queue under the paused fence, `updates_checkpoint` is
//! compared with a fresh read of the app's copy, `transfer` hands the
//! generation on and `resume` opens it. The way back is the mirror:
//! `updates_handback` under the paused Rust owner, the app writes the queue
//! back, the two digests are compared, `transfer` back.
//!
//! **Runs.** Every update (image, version, engine, Claude Code, the queue as
//! one image run) is one row of the shared `runs` table, its target the
//! kind (`updates:<kind>`), so one run per kind holds a target at a time.
//! This table adds what an update needs beside it: the request, the batch a
//! queue run claimed, the worker that took it and how it ended. What a run
//! is now reads from both:
//!
//! | state | evidence |
//! |---|---|
//! | `pending` | admitted, no worker has it: nothing touched the box |
//! | `running` | a worker took it in this controller's life and has not ended |
//! | `uncertain` | a worker took it, and the controller that handed it over is gone or the worker vanished without a result: the box may or may not be changed; `reconcile_update` after inspecting it, never a resend |
//! | `applied` / `cancelled` | observed: how it ended is recorded |
//!
//! **Late workers.** Every worker call names the generation it was started
//! under; a worker of an older generation is refused at progress and at
//! finish, also after the family was transferred back.
//!
//! **Fresh artifacts.** Nothing here holds a resolved artifact: a queued pin
//! names a tag, never a digest (an item with any field beyond the app's is
//! refused), a run's request may not carry one either, and a pending run
//! never survives a pause (the shared `pause` cancels it). So the digest an
//! update moves to is always resolved by its worker when it runs.
//!
//! **Lists.** `updates.pending`, `versions.pending` and `images.freshness`
//! as last computed, with when: a feed cache, so disposable. An import
//! drops them, and only the Rust owner writes them.
//!
//! The tables are opt-in like the machines registry: the first import
//! installs them.
use super::*;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

pub const FAMILY: &str = "updates";
const VERSION: i64 = 1;
/// More pins than the box has: a queue past this is not one an operator built.
pub const MAX_QUEUE: usize = 128;
/// The lists the store keeps, by the MCP tool that reads each.
pub const LISTS: [&str; 3] = ["updates.pending", "versions.pending", "images.freshness"];
const MAX_LIST: usize = 1024 * 1024;
const MAX_REQUEST: usize = 64 * 1024;

/// One queued pin, as lib/update-queue.ts `QueueItem` holds it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Item {
    pub container: String,
    /// `None`: re-pull the tag it is on.
    pub to_tag: Option<String>,
    pub tag: String,
    pub lockstep: Vec<String>,
    pub ceremony: Option<String>,
    /// The ceremony's typed confirmation, which the batch is run with.
    pub typed: String,
}

/// The update kinds, one target each.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    Image,
    Version,
    Engine,
    ClaudeCode,
}
impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Image => "image",
            Self::Version => "version",
            Self::Engine => "engine",
            Self::ClaudeCode => "claude-code",
        }
    }
    fn parse(s: &str) -> Result<Self> {
        Ok(match s {
            "image" => Self::Image,
            "version" => Self::Version,
            "engine" => Self::Engine,
            "claude-code" => Self::ClaudeCode,
            _ => anyhow::bail!("invalid update kind"),
        })
    }
    fn target(self) -> String {
        format!("updates:{}", self.name())
    }
}

/// What a run is now (the module header's table).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum State {
    Pending,
    Running,
    Uncertain,
    Applied,
    Cancelled,
}

/// One run, as `updates.status` reads it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Run {
    pub id: i64,
    pub generation: i64,
    pub kind: Kind,
    pub operation: String,
    pub principal: String,
    pub state: State,
    pub phase: String,
    /// The worker it was handed to (the root run's id), once begun.
    pub unit: Option<String>,
    pub request: Value,
    /// The batch a queue run claimed.
    pub claim: Option<Vec<Item>>,
    pub outcome: Option<Value>,
    /// Driven by the controller step by step (6.7.4, `drive`): resumed by
    /// its driver, never settled from a status file.
    pub driven: bool,
}

/// How a queue write ended. Only `Written` changed anything.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueueWrite {
    Written {
        revision: i64,
    },
    /// Another write landed after the caller's read: read again.
    Conflict {
        revision: i64,
    },
}

/// The checkpoint both copies of the queue are compared by: the sha256 of
/// its canonical JSON (the items in order, each field in `Item`'s order).
pub fn digest(queue: &[Item]) -> [u8; 32] {
    let json = serde_json::to_vec(queue).expect("a queue serializes");
    Sha256::digest(json).into()
}

/// The queue the app holds, read from its JSON (the `updates.queue`
/// setting's value; absent is empty).
pub fn parse_queue(json: &[u8]) -> Result<Vec<Item>> {
    let queue: Vec<Item> =
        serde_json::from_slice(json).map_err(|e| anyhow::anyhow!("not an update queue: {e}"))?;
    checked_queue(&queue)?;
    Ok(queue)
}

fn text(s: &str, what: &str) -> Result<()> {
    ensure!(
        s.len() <= 256 && !s.chars().any(char::is_control),
        "{what} is not a short line"
    );
    Ok(())
}

/// A tag names what to resolve, never what was resolved.
fn unresolved_tag(tag: &str) -> Result<()> {
    text(tag, "a tag")?;
    ensure!(
        !tag.contains("@sha256:") && !tag.starts_with("sha256:"),
        "a queued pin names a tag, not a digest: the digest is resolved when it runs"
    );
    Ok(())
}

fn checked_queue(queue: &[Item]) -> Result<()> {
    ensure!(queue.len() <= MAX_QUEUE, "the queue is too long");
    let mut seen = std::collections::BTreeSet::new();
    for q in queue {
        ensure!(!q.container.is_empty(), "a queued pin without a name");
        text(&q.container, "a pin name")?;
        ensure!(
            seen.insert(q.container.as_str()),
            "{} is queued twice",
            q.container
        );
        unresolved_tag(&q.tag)?;
        if let Some(t) = &q.to_tag {
            unresolved_tag(t)?;
        }
        for m in &q.lockstep {
            text(m, "a lockstep member")?;
        }
        if let Some(c) = &q.ceremony {
            text(c, "a ceremony")?;
        }
        text(&q.typed, "a typed confirmation")?;
    }
    Ok(())
}

/// A run's request names what to move, never a resolved artifact.
fn unresolved_request(v: &Value) -> Result<()> {
    match v {
        Value::Object(m) => {
            for (k, v) in m {
                ensure!(
                    !k.eq_ignore_ascii_case("digest"),
                    "a request carries no digest: the worker resolves it when it runs"
                );
                unresolved_request(v)?;
            }
        }
        Value::Array(a) => a.iter().try_for_each(unresolved_request)?,
        Value::String(s) => ensure!(
            !s.contains("@sha256:"),
            "a request carries no digest: the worker resolves it when it runs"
        ),
        _ => (),
    }
    Ok(())
}

fn schema(tx: &Connection) -> Result<()> {
    match tx.query_row(
        "SELECT max(version) FROM migrations WHERE area='updates'",
        [],
        |r| r.get::<_, Option<i64>>(0),
    )? {
        None => tx.execute_batch(
            "CREATE TABLE update_queue(
       one INTEGER PRIMARY KEY CHECK(one=1),
       revision INTEGER NOT NULL CHECK(revision>=0),
       queue TEXT NOT NULL CHECK(json_valid(queue) AND json_type(queue)='array'),
       actor TEXT
     ) STRICT;
     INSERT INTO update_queue(one,revision,queue) VALUES(1,0,'[]');
     CREATE TABLE update_runs(
       run INTEGER PRIMARY KEY REFERENCES runs(id),
       kind TEXT NOT NULL CHECK(kind IN('image','version','engine','claude-code')),
       request TEXT NOT NULL CHECK(json_valid(request)),
       claim TEXT CHECK(claim IS NULL OR json_valid(claim)),
       session TEXT,
       unit TEXT,
       lost INTEGER NOT NULL DEFAULT 0 CHECK(lost IN(0,1)),
       phase TEXT NOT NULL DEFAULT '',
       outcome TEXT CHECK(outcome IS NULL OR json_valid(outcome)),
       updated_at INTEGER NOT NULL DEFAULT(unixepoch())
     ) STRICT;
     CREATE TABLE update_lists(
       name TEXT PRIMARY KEY CHECK(name IN('updates.pending','versions.pending','images.freshness')),
       body TEXT NOT NULL CHECK(json_valid(body)),
       checked_at INTEGER NOT NULL
     ) STRICT;
     INSERT INTO migrations(area,version) VALUES('updates',1);",
        )?,
        Some(VERSION) => (),
        _ => anyhow::bail!("incompatible updates schema"),
    }
    Ok(())
}

fn installed(db: &Connection) -> Result<()> {
    ensure!(
        db.query_row(
            "SELECT max(version) FROM migrations WHERE area='updates'",
            [],
            |r| r.get::<_, Option<i64>>(0)
        )? == Some(VERSION),
        "the update queue was never imported"
    );
    Ok(())
}

fn queue_row(db: &Connection) -> Result<(i64, Vec<Item>)> {
    let (revision, json): (i64, String) = db.query_row(
        "SELECT revision,queue FROM update_queue WHERE one=1",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    Ok((revision, serde_json::from_str(&json)?))
}

fn save_queue(tx: &Connection, revision: i64, queue: &[Item], actor: &str) -> Result<i64> {
    let next = revision.checked_add(1).context("queue revision")?;
    tx.execute(
        "UPDATE update_queue SET revision=?,queue=?,actor=? WHERE one=1",
        params![next, serde_json::to_string(queue)?, actor],
    )?;
    Ok(next)
}

fn outstanding(tx: &Connection) -> Result<i64> {
    Ok(tx.query_row(
        "SELECT count(*) FROM runs WHERE family=? AND state IN('pending','uncertain')",
        [FAMILY],
        |r| r.get(0),
    )?)
}

fn valid_actor(actor: &str) -> Result<()> {
    ensure!(valid(actor), "invalid actor");
    Ok(())
}

/// The intent a run is admitted with: its kind, operation, request and
/// whether it claims the queue. Same key, same intent: the same run.
fn intent(kind: Kind, operation: &str, request: &[u8], claims: bool) -> [u8; 32] {
    let mut h = Sha256::new();
    for part in [kind.name().as_bytes(), operation.as_bytes(), request] {
        h.update((part.len() as u64).to_be_bytes());
        h.update(part);
    }
    h.update([u8::from(claims)]);
    h.finalize().into()
}

/// The worker's half of a run, under the fence it was started with, paused
/// or not (a paused family drains its running work).
fn worker(tx: &Connection, f: Fence, id: i64, unit: &str) -> Result<()> {
    ensure!(f.family == FAMILY, "not the updates fence");
    require(tx, f, false).or_else(|_| require(tx, f, true))?;
    ensure!(
        tx.query_row(
            "SELECT count(*) FROM runs JOIN update_runs ON run=id
             WHERE id=? AND family=? AND generation=? AND state='uncertain' AND unit=?",
            params![id, f.family, f.generation, unit],
            |r| r.get::<_, i64>(0)
        )? == 1,
        "not a run this worker holds"
    );
    Ok(())
}

/// Record how a run ended, and release what its batch moved.
fn settle(
    tx: &Connection,
    id: i64,
    observed: Observation,
    outcome: &Value,
    landed: bool,
    actor: &str,
) -> Result<()> {
    ensure!(
        serde_json::to_vec(outcome)?.len() <= MAX_REQUEST,
        "the outcome is too large"
    );
    ensure!(
        !landed || matches!(observed, Observation::Applied),
        "only an applied run lands"
    );
    let state = match observed {
        Observation::Applied => "applied",
        Observation::NotApplied => "cancelled",
    };
    ensure!(
        tx.execute(
            "UPDATE runs SET state=? WHERE id=? AND family=? AND state='uncertain'",
            params![state, id, FAMILY]
        )? == 1,
        "not an active attempt"
    );
    tx.execute(
        "UPDATE update_runs SET outcome=?,updated_at=unixepoch() WHERE run=?",
        params![serde_json::to_string(outcome)?, id],
    )?;
    let claim: Option<String> =
        tx.query_row("SELECT claim FROM update_runs WHERE run=?", [id], |r| {
            r.get(0)
        })?;
    // A batch leaves the queue only when it landed; a failed or reverted one
    // stays as the operator chose it. Items queued or changed while it ran
    // stay either way (queue.rs `finish`).
    if let (Some(claim), true) = (claim, landed) {
        let claim: Vec<Item> = serde_json::from_str(&claim)?;
        let (revision, queue) = queue_row(tx)?;
        let left: Vec<Item> = queue.into_iter().filter(|q| !claim.contains(q)).collect();
        save_queue(tx, revision, &left, actor)?;
    }
    Ok(())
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
    pub fn updates_owner(&self) -> Result<Option<Owner>> {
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

    /// Whether the queue's tables exist: the family was imported once.
    pub fn updates_installed(&self) -> Result<bool> {
        Ok(self
            .0
            .query_row(
                "SELECT max(version) FROM migrations WHERE area='updates'",
                [],
                |r| r.get::<_, Option<i64>>(0),
            )?
            .is_some())
    }

    /// One run's generation and kind, for its worker's fence.
    pub fn update_run_of(&self, id: i64) -> Result<Option<(i64, Kind)>> {
        if !self.updates_installed()? {
            return Ok(None);
        }
        let row: Option<(i64, String)> = self
            .0
            .query_row(
                "SELECT generation,kind FROM runs JOIN update_runs ON run=id WHERE id=? AND family=?",
                params![id, FAMILY],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        row.map(|(g, k)| Ok((g, Kind::parse(&k)?))).transpose()
    }

    /// The handoff's first half, under the paused legacy owner: the queue
    /// becomes this copy of the app's, the lists are dropped, and the
    /// queue's digest is what the transfer compares. Refused while any
    /// update run is outstanding.
    pub fn import_updates(&mut self, f: Fence, queue: &[Item], actor: &str) -> Result<[u8; 32]> {
        ensure!(f.family == FAMILY, "not the updates fence");
        valid_actor(actor)?;
        checked_queue(queue)?;
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        require(&tx, f, true)?;
        schema(&tx)?;
        ensure!(outstanding(&tx)? == 0, "drain outstanding work first");
        let (revision, _) = queue_row(&tx)?;
        save_queue(&tx, revision, queue, actor)?;
        tx.execute("DELETE FROM update_lists", [])?;
        tx.commit()?;
        Ok(digest(queue))
    }

    /// The store's checkpoint under a paused owner, for `transfer`: the
    /// queue's digest once no run is outstanding. The way back reads the
    /// queue with it (`updates_handback`).
    pub fn updates_checkpoint(&self, f: Fence) -> Result<[u8; 32]> {
        Ok(digest(&self.updates_handback(f)?))
    }

    /// The way back, under the paused owner: the queue the app must hold
    /// before `transfer` hands the family back. Refused while any update
    /// run is outstanding: reconcile it first.
    pub fn updates_handback(&self, f: Fence) -> Result<Vec<Item>> {
        ensure!(f.family == FAMILY, "not the updates fence");
        let tx = self.0.unchecked_transaction()?;
        require(&tx, f, true)?;
        installed(&tx)?;
        ensure!(outstanding(&tx)? == 0, "drain outstanding work first");
        Ok(queue_row(&tx)?.1)
    }

    /// The queue and its revision.
    pub fn update_queue(&self) -> Result<(i64, Vec<Item>)> {
        let tx = self.0.unchecked_transaction()?;
        installed(&tx)?;
        queue_row(&tx)
    }

    /// Replace the queue (add, remove, clear: the caller's function of the
    /// queue it read) if it is still the revision read, under the Rust
    /// owner.
    pub fn write_update_queue(
        &mut self,
        f: Fence,
        expected: i64,
        queue: &[Item],
        actor: &str,
    ) -> Result<QueueWrite> {
        ensure!(
            f.family == FAMILY && f.executor == Executor::Rust,
            "only the Rust owner writes the queue"
        );
        valid_actor(actor)?;
        checked_queue(queue)?;
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        require(&tx, f, false)?;
        installed(&tx)?;
        let (revision, _) = queue_row(&tx)?;
        if revision != expected {
            return Ok(QueueWrite::Conflict { revision });
        }
        let revision = save_queue(&tx, revision, queue, actor)?;
        tx.commit()?;
        Ok(QueueWrite::Written { revision })
    }

    /// Admit one update run (`pending`). `claims`: the run is the queue,
    /// and claims the batch the store holds now, which no other outstanding
    /// run may hold: a batch is never claimed twice. Same principal, key and
    /// request: the run already admitted, with the batch it claimed.
    #[allow(clippy::too_many_arguments)]
    pub fn admit_update(
        &mut self,
        f: Fence,
        principal: &str,
        key: &str,
        operation: &str,
        kind: Kind,
        request: &Value,
        claims: bool,
        permitted: bool,
    ) -> Result<(Admission, Option<Vec<Item>>)> {
        ensure!(
            f.family == FAMILY && f.executor == Executor::Rust,
            "only the Rust owner starts updates"
        );
        ensure!(permitted, "not authorized");
        ensure!(
            !claims || kind == Kind::Image,
            "the queue runs as one image update"
        );
        unresolved_request(request)?;
        let body = serde_json::to_vec(request)?;
        ensure!(body.len() <= MAX_REQUEST, "the request is too large");
        let target = kind.target();
        let intent = intent(kind, operation, &body, claims);
        let r = Request {
            principal,
            operation,
            target: &target,
            key,
            intent: &intent,
        };
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        installed(&tx)?;
        // Who holds the kind's target, before this request does.
        let holder: Option<i64> = tx
            .query_row(
                "SELECT id FROM runs WHERE target=? AND state IN('pending','uncertain')",
                [&target],
                |r| r.get(0),
            )
            .optional()?;
        let claimed_by: Option<i64> = tx
            .query_row(
                "SELECT id FROM runs JOIN update_runs ON run=id
                 WHERE family=? AND state IN('pending','uncertain') AND claim IS NOT NULL",
                [FAMILY],
                |r| r.get(0),
            )
            .optional()?;
        let admission = Self::reserve(&tx, f, r)?;
        let id = match admission {
            Admission::Existing(id) => {
                let claim: Option<String> =
                    tx.query_row("SELECT claim FROM update_runs WHERE run=?", [id], |r| {
                        r.get(0)
                    })?;
                let claim = claim.map(|c| serde_json::from_str(&c)).transpose()?;
                return Ok((admission, claim));
            }
            Admission::New(id) => id,
        };
        if let Some(other) = holder {
            anyhow::bail!("{} is already running (run {other})", kind.name());
        }
        let claim = if claims {
            if let Some(other) = claimed_by {
                anyhow::bail!("the queue is already claimed by run {other}");
            }
            let (_, queue) = queue_row(&tx)?;
            ensure!(!queue.is_empty(), "The queue is empty.");
            Some(queue)
        } else {
            None
        };
        tx.execute(
            "INSERT INTO update_runs(run,kind,request,claim) VALUES(?,?,?,?)",
            params![
                id,
                kind.name(),
                String::from_utf8(body)?,
                claim.as_ref().map(serde_json::to_string).transpose()?
            ],
        )?;
        tx.commit()?;
        Ok((admission, claim))
    }

    /// The effect boundary: `unit` (the worker's instance) takes the run,
    /// in controller life `session`. Exactly one caller does; from here the
    /// run is `running` until it ends, or `uncertain` if this controller or
    /// the worker goes away first.
    pub fn begin_update(
        &mut self,
        f: Fence,
        id: i64,
        session: &str,
        unit: &str,
        permitted: bool,
    ) -> Result<()> {
        ensure!(
            f.family == FAMILY && f.executor == Executor::Rust,
            "only the Rust owner starts updates"
        );
        ensure!(permitted, "not authorized");
        ensure!(valid(session) && valid(unit), "invalid worker");
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        require(&tx, f, false)?;
        installed(&tx)?;
        ensure!(
            tx.execute(
                "UPDATE runs SET state='uncertain' WHERE id=? AND family=? AND generation=? AND state='pending'",
                params![id, f.family, f.generation]
            )? == 1,
            "attempt refused"
        );
        ensure!(
            tx.execute(
                "UPDATE update_runs SET session=?,unit=?,updated_at=unixepoch() WHERE run=?",
                params![session, unit, id]
            )? == 1,
            "not an update run"
        );
        tx.commit()?;
        Ok(())
    }

    /// The phase the worker reached, for the status and a busy sentence.
    pub fn progress_update(&mut self, f: Fence, id: i64, unit: &str, phase: &str) -> Result<()> {
        text(phase, "a phase")?;
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        worker(&tx, f, id, unit)?;
        tx.execute(
            "UPDATE update_runs SET phase=?,updated_at=unixepoch() WHERE run=?",
            params![phase, id],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// The worker reports how its run ended. `landed`: the batch it moved
    /// is on the box (done or nothing to do); a claimed batch then leaves
    /// the queue.
    #[allow(clippy::too_many_arguments)]
    pub fn finish_update(
        &mut self,
        f: Fence,
        id: i64,
        unit: &str,
        observed: Observation,
        outcome: &Value,
        landed: bool,
        actor: &str,
    ) -> Result<()> {
        valid_actor(actor)?;
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        worker(&tx, f, id, unit)?;
        settle(&tx, id, observed, outcome, landed, actor)?;
        tx.commit()?;
        Ok(())
    }

    /// The worker is gone without a result (its unit ended, no status): the
    /// run is `uncertain` from here, whichever controller reads it.
    pub fn lose_update(&mut self, f: Fence, id: i64) -> Result<()> {
        ensure!(f.family == FAMILY, "not the updates fence");
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        require(&tx, f, false).or_else(|_| require(&tx, f, true))?;
        ensure!(
            tx.execute(
                "UPDATE update_runs SET lost=1,updated_at=unixepoch() WHERE run=(SELECT id FROM runs WHERE id=? AND family=? AND generation=? AND state='uncertain')",
                params![id, f.family, f.generation]
            )? == 1,
            "not an active attempt"
        );
        tx.commit()?;
        Ok(())
    }

    /// An uncertain run, settled from what the box shows (the pin in the
    /// checkout, the running image, the status file), never by running it
    /// again. Allowed while the family is paused: this is the drain.
    #[allow(clippy::too_many_arguments)]
    pub fn reconcile_update(
        &mut self,
        f: Fence,
        id: i64,
        observed: Observation,
        outcome: &Value,
        landed: bool,
        actor: &str,
    ) -> Result<()> {
        ensure!(f.family == FAMILY, "not the updates fence");
        valid_actor(actor)?;
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        require(&tx, f, false).or_else(|_| require(&tx, f, true))?;
        ensure!(
            tx.query_row(
                "SELECT count(*) FROM runs WHERE id=? AND family=? AND generation=? AND state='uncertain'",
                params![id, f.family, f.generation],
                |r| r.get::<_, i64>(0)
            )? == 1,
            "not an active attempt"
        );
        settle(&tx, id, observed, outcome, landed, actor)?;
        tx.commit()?;
        Ok(())
    }

    /// The runs after `after`, oldest first, at most `limit`, as the
    /// controller life `session` sees them.
    pub fn update_runs(&self, session: &str, after: i64, limit: u32) -> Result<Vec<Run>> {
        let tx = self.0.unchecked_transaction()?;
        installed(&tx)?;
        let driven = if drive::drives_installed(&tx)? {
            "EXISTS(SELECT 1 FROM update_drives d WHERE d.run=id)"
        } else {
            "0"
        };
        let mut stmt = tx.prepare(&format!(
            "SELECT id,generation,kind,operation,principal,state,session,lost,phase,request,claim,outcome,unit,{driven}
             FROM runs JOIN update_runs ON run=id WHERE family=? AND id>? ORDER BY id LIMIT ?"
        ))?;
        let rows = stmt.query_map(params![FAMILY, after, limit], |r| {
            Ok((
                (
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                ),
                (
                    r.get::<_, Option<String>>(6)?,
                    r.get::<_, bool>(7)?,
                    r.get::<_, String>(8)?,
                    r.get::<_, String>(9)?,
                    r.get::<_, Option<String>>(10)?,
                    r.get::<_, Option<String>>(11)?,
                ),
                (r.get::<_, Option<String>>(12)?, r.get::<_, bool>(13)?),
            ))
        })?;
        rows.map(|row| {
            let (
                (id, generation, kind, operation, principal, state),
                (owner, lost, phase, request, claim, outcome),
                (unit, driven),
            ) = row?;
            let state = match state.as_str() {
                "pending" => State::Pending,
                "uncertain" if !lost && owner.as_deref() == Some(session) => State::Running,
                "uncertain" => State::Uncertain,
                "applied" => State::Applied,
                "cancelled" | "restored" => State::Cancelled,
                _ => anyhow::bail!("invalid run state"),
            };
            Ok(Run {
                id,
                generation,
                kind: Kind::parse(&kind)?,
                operation,
                principal,
                state,
                phase,
                unit,
                request: serde_json::from_str(&request)?,
                claim: claim.map(|c| serde_json::from_str(&c)).transpose()?,
                outcome: outcome.map(|o| serde_json::from_str(&o)).transpose()?,
                driven,
            })
        })
        .collect()
    }

    /// Keep a list as last computed, under the Rust owner.
    pub fn write_update_list(
        &mut self,
        f: Fence,
        name: &str,
        body: &Value,
        checked_at: i64,
    ) -> Result<()> {
        ensure!(
            f.family == FAMILY && f.executor == Executor::Rust,
            "only the Rust owner keeps the lists"
        );
        ensure!(LISTS.contains(&name), "not an update list");
        let json = serde_json::to_string(body)?;
        ensure!(json.len() <= MAX_LIST, "the list is too large");
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        require(&tx, f, false)?;
        installed(&tx)?;
        tx.execute(
            "INSERT INTO update_lists(name,body,checked_at) VALUES(?1,?2,?3)
             ON CONFLICT(name) DO UPDATE SET body=?2,checked_at=?3",
            params![name, json, checked_at],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// A list as last kept, and when it was computed; none before the
    /// first computation after the import.
    pub fn update_list(&self, name: &str) -> Result<Option<(Value, i64)>> {
        ensure!(LISTS.contains(&name), "not an update list");
        let tx = self.0.unchecked_transaction()?;
        installed(&tx)?;
        let row: Option<(String, i64)> = tx
            .query_row(
                "SELECT body,checked_at FROM update_lists WHERE name=?",
                [name],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        row.map(|(b, t)| Ok((serde_json::from_str(&b)?, t)))
            .transpose()
    }
}

mod drive;
pub use drive::Driven;

#[cfg(test)]
mod tests;
