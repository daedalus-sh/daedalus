//! What happened, kept by core: builds, webhook deliveries and the durable
//! keys of requests (D3). One SQLite connection, one writer; the queue's two
//! invariants are the schema's, so they hold however a caller races:
//!
//! - one `queued` row per (app, lane): a partial unique index;
//! - one way into `queued` (`insert_or_supersede_queued`) and one way out
//!   (`claim_dispatch`), each a single transaction or statement whose WHERE
//!   re-checks the state, so a row is never claimed twice.
//!
//! A delivery and the build it queues commit in one transaction, and a
//! repeated delivery id answers with the decision first recorded for it.
//! Nothing here calls GitHub, the root helper or the clock: callers pass the
//! time. Ported from app/src/lib/repo/{builds,github-deliveries}.ts; the
//! tables are `deploy_*`.
use crate::builds::{BuildChecks, BuildState, Lane, Publish, Requester, Strategy};
use crate::queue::{
    superseded_phase, BuildRow, EnqueueIntent, CANCELLED_BY_OPERATOR, ENGINE_VERDICTS, INTERRUPTED,
};
use rusqlite::{params, Connection, OptionalExtension, Row, TransactionBehavior};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub type Result<T> = std::result::Result<T, rusqlite::Error>;

mod build_now;
pub mod owned;
pub use owned::FAMILY;
mod reports;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS deploy_builds (
  id TEXT PRIMARY KEY,
  app_id TEXT NOT NULL,
  app TEXT NOT NULL,
  lane TEXT NOT NULL CHECK (lane IN ('main','pr')),
  pr_number INTEGER,
  sha TEXT NOT NULL,
  strategy TEXT NOT NULL CHECK (strategy IN ('auto','railpack','dockerfile')),
  resolved_strategy TEXT CHECK (resolved_strategy IN ('railpack','dockerfile')),
  publish TEXT NOT NULL CHECK (publish IN ('live','candidate')),
  requested_by TEXT NOT NULL CHECK (requested_by IN ('webhook','sweep','operator')),
  actor TEXT,
  delivery_id TEXT,
  state TEXT NOT NULL CHECK (state IN ('queued','cloning','detecting','checking','building',
    'publishing','succeeded','failed','cancelled','superseded')),
  phase TEXT NOT NULL DEFAULT '',
  error TEXT,
  detected TEXT,
  warnings TEXT,
  facts TEXT,
  checks TEXT,
  digest TEXT,
  image_ref TEXT,
  size_bytes REAL,
  timings TEXT NOT NULL DEFAULT '{}',
  check_run_id INTEGER,
  deployment_id INTEGER,
  reported INTEGER NOT NULL DEFAULT 0 CHECK (reported IN (0,1)),
  created_at INTEGER NOT NULL,
  started_at INTEGER,
  updated_at INTEGER NOT NULL
) STRICT;
CREATE UNIQUE INDEX IF NOT EXISTS deploy_builds_one_queued_per_lane
  ON deploy_builds (app_id, lane) WHERE state = 'queued';
CREATE INDEX IF NOT EXISTS deploy_builds_app_lane ON deploy_builds (app_id, lane, created_at);
CREATE TABLE IF NOT EXISTS deploy_deliveries (
  id TEXT PRIMARY KEY,
  event TEXT NOT NULL,
  action TEXT,
  outcome TEXT NOT NULL,
  received_at INTEGER NOT NULL,
  -- A push's move of its branch, kept to order a late delivery (older_than_live).
  repo_id INTEGER,
  git_ref TEXT,
  before_sha TEXT,
  after_sha TEXT
) STRICT;
CREATE TABLE IF NOT EXISTS deploy_delivery_receipts (
  id TEXT PRIMARY KEY,
  intent BLOB NOT NULL CHECK(length(intent)=32),
  answer TEXT NOT NULL
) STRICT;
CREATE INDEX IF NOT EXISTS deploy_deliveries_branch ON deploy_deliveries (repo_id, git_ref);
CREATE TABLE IF NOT EXISTS deploy_requests (
  principal TEXT NOT NULL,
  operation TEXT NOT NULL,
  target TEXT NOT NULL,
  key TEXT NOT NULL,
  intent TEXT NOT NULL,
  outcome TEXT,
  at INTEGER NOT NULL,
  PRIMARY KEY (principal, operation, target, key)
) STRICT;
-- An app's deploys, ingested from deploy.sh's journal (apps::deployments).
CREATE TABLE IF NOT EXISTS deploy_deployments (
  id TEXT PRIMARY KEY,
  app_id TEXT NOT NULL,
  digest TEXT NOT NULL,
  previous_digest TEXT,
  result TEXT NOT NULL,
  http_code TEXT,
  started_at INTEGER NOT NULL,
  finished_at INTEGER NOT NULL,
  duration_ms INTEGER NOT NULL,
  revision TEXT,
  source_url TEXT,
  image_created_at INTEGER
) STRICT;
CREATE INDEX IF NOT EXISTS deploy_deployments_app ON deploy_deployments (app_id, started_at);
-- Named locks: one holder at a time, taken over once its time is up.
CREATE TABLE IF NOT EXISTS deploy_locks (
  name TEXT PRIMARY KEY,
  holder TEXT NOT NULL,
  taken_at INTEGER NOT NULL
) STRICT;
CREATE TABLE IF NOT EXISTS deploy_dispatch (
  slot INTEGER PRIMARY KEY CHECK(slot=1),
  build_id TEXT NOT NULL REFERENCES deploy_builds(id),
  started INTEGER NOT NULL,
  run TEXT UNIQUE
) STRICT;

";

/// The queue's ledger over one connection the controller owns.
pub struct Ledger {
    db: Connection,
}

// A sweep releases SQLite before asking GitHub for the branch head.
// Track only this lane. Unrelated writes in the shared store are frequent.
#[derive(PartialEq, Eq)]
pub(crate) struct LaneRevision(Vec<(String, String)>);

fn lane_revision(db: &Connection, app_id: &str, lane: Lane) -> Result<LaneRevision> {
    // Build ids identify immutable inputs. Include state to catch a claim,
    // cancellation or terminal result even if no new build was inserted.
    let mut stmt =
        db.prepare("SELECT id, state FROM deploy_builds WHERE app_id=? AND lane=? ORDER BY id")?;
    let rows = stmt.query_map(params![app_id, word(lane)], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(LaneRevision(rows.collect::<Result<_>>()?))
}

/// What `insert_or_supersede_queued` did.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Enqueued {
    pub row: BuildRow,
    pub superseded: Vec<BuildRow>,
    /// The lane's queued row already had this sha: `row` is it, untouched.
    pub already_queued: bool,
}

/// A queued build to write; `id` is minted by the caller.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewBuild {
    pub id: String,
    #[serde(flatten)]
    pub intent: EnqueueIntent,
}

/// A verified delivery's record: what it was, and what was decided.
/// A delivery as the Builder tab lists it. `received_at` in milliseconds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Delivery {
    pub id: String,
    pub event: String,
    pub action: Option<String>,
    pub outcome: String,
    pub received_at: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeliveryRecord {
    pub id: String,
    pub event: String,
    pub action: Option<String>,
    pub outcome: String,
    /// A push's move of its branch, whatever was decided for it.
    pub edge: Option<PushEdge>,
}

/// One push: the repository's branch moved from `before` to `after`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PushEdge {
    pub repo_id: i64,
    pub git_ref: String,
    pub before: String,
    pub after: String,
}

/// The most recorded moves one ordering question reads.
const CHAIN_LIMIT: i64 = 10_000;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[allow(clippy::large_enum_variant)]
pub enum Recorded {
    /// Seen before: the outcome first recorded for this id, and nothing done.
    Duplicate { outcome: String },
    /// New: recorded, and when it asked for one, the build it queued.
    Fresh {
        outcome: String,
        queued: Option<Enqueued>,
    },
}

/// A request a caller asked under a durable key.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequestKey {
    pub principal: String,
    pub operation: String,
    pub target: String,
    pub key: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Admission {
    /// First time: admitted, to be settled with its outcome.
    New,
    /// The same key and intent: the outcome it had (None while unsettled).
    Replay { outcome: Option<String> },
    /// The same key with a different intent.
    Conflict,
}

/// Whose word a status write is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Host,
    Engine,
}

/// The fields a fold or a verdict writes; absent fields are left alone.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StatusPatch {
    pub state: Option<BuildState>,
    pub phase: Option<String>,
    pub error: Option<Option<String>>,
    pub resolved_strategy: Option<Option<Strategy>>,
    pub detected: Option<Value>,
    pub warnings: Option<Option<Value>>,
    pub checks: Option<BuildChecks>,
    pub timings: Option<Map<String, Value>>,
    pub facts: Option<Value>,
    pub digest: Option<Option<String>>,
    pub image_ref: Option<Option<String>>,
    pub size_bytes: Option<Option<f64>>,
    pub started_at: Option<Option<i64>>,
    pub updated_at: Option<i64>,
}

fn word<T: Serialize>(v: T) -> String {
    serde_json::to_value(v)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .expect("a word")
}

fn json_col(v: &Value) -> Option<String> {
    (!v.is_null()).then(|| v.to_string())
}

fn parse<T: for<'de> Deserialize<'de>>(s: Option<String>) -> Option<T> {
    s.and_then(|s| serde_json::from_str(&s).ok())
}

fn read_row(r: &Row) -> Result<BuildRow> {
    let w = |i: usize| -> Result<String> { r.get(i) };
    let bad = |i: usize, s: &str| {
        rusqlite::Error::FromSqlConversionFailure(
            i,
            rusqlite::types::Type::Text,
            format!("unexpected word {s}").into(),
        )
    };
    Ok(BuildRow {
        id: w(0)?,
        app_id: w(1)?,
        app: w(2)?,
        lane: Lane::parse(&w(3)?).ok_or_else(|| bad(3, "lane"))?,
        pr_number: r.get(4)?,
        sha: w(5)?,
        strategy: Strategy::parse(&w(6)?).ok_or_else(|| bad(6, "strategy"))?,
        resolved_strategy: r
            .get::<_, Option<String>>(7)?
            .and_then(|s| Strategy::parse(&s)),
        publish: Publish::parse(&w(8)?).ok_or_else(|| bad(8, "publish"))?,
        requested_by: Requester::parse(&w(9)?).ok_or_else(|| bad(9, "requested_by"))?,
        actor: r.get(10)?,
        delivery_id: r.get(11)?,
        state: BuildState::parse(&w(12)?).ok_or_else(|| bad(12, "state"))?,
        phase: w(13)?,
        error: r.get(14)?,
        detected: parse(r.get(15)?).unwrap_or(Value::Null),
        warnings: parse(r.get(16)?),
        facts: parse(r.get(17)?),
        checks: parse(r.get(18)?),
        digest: r.get(19)?,
        image_ref: r.get(20)?,
        size_bytes: r.get(21)?,
        timings: parse(r.get(22)?).unwrap_or_default(),
        check_run_id: r.get(23)?,
        deployment_id: r.get(24)?,
        reported: r.get(25)?,
        created_at: r.get(26)?,
        started_at: r.get(27)?,
        updated_at: r.get(28)?,
    })
}

const COLUMNS: &str = "id, app_id, app, lane, pr_number, sha, strategy, resolved_strategy, publish,
  requested_by, actor, delivery_id, state, phase, error, detected, warnings, facts, checks, digest,
  image_ref, size_bytes, timings, check_run_id, deployment_id, reported, created_at, started_at,
  updated_at";

const TERMINAL: &str = "('succeeded','failed','cancelled','superseded')";
const ACTIVE: &str = "('cloning','detecting','checking','building','publishing')";

fn select(tx: &Connection, filter: &str, args: impl rusqlite::Params) -> Result<Vec<BuildRow>> {
    let mut stmt = tx.prepare(&format!("SELECT {COLUMNS} FROM deploy_builds {filter}"))?;
    let rows = stmt.query_map(args, read_row)?;
    rows.collect()
}

fn one(tx: &Connection, filter: &str, args: impl rusqlite::Params) -> Result<Option<BuildRow>> {
    Ok(select(tx, filter, args)?.into_iter().next())
}

/// Supersede the lane's queued row and insert the new one, or answer the
/// queued row when it already has this sha. Runs inside the caller's
/// transaction.
fn supersede_then_insert(tx: &Connection, new: &NewBuild, now: i64) -> Result<Enqueued> {
    let i = &new.intent;
    let lane = word(i.lane);
    if let Some(waiting) = one(
        tx,
        "WHERE app_id = ?1 AND lane = ?2 AND state = 'queued'",
        params![i.app_id, lane],
    )? {
        if waiting.sha == i.sha {
            return Ok(Enqueued {
                row: waiting,
                superseded: Vec::new(),
                already_queued: true,
            });
        }
    }
    let superseded = select(
        tx,
        "WHERE app_id = ?1 AND lane = ?2 AND state = 'queued'",
        params![i.app_id, lane],
    )?;
    tx.execute(
        "UPDATE deploy_builds SET state = 'superseded', phase = ?3, updated_at = ?4
         WHERE app_id = ?1 AND lane = ?2 AND state = 'queued'",
        params![i.app_id, lane, superseded_phase(&i.sha), now],
    )?;
    tx.execute(
        "INSERT INTO deploy_builds (id, app_id, app, lane, pr_number, sha, strategy, publish,
           requested_by, actor, delivery_id, state, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, 'queued', ?12, ?12)",
        params![
            new.id,
            i.app_id,
            i.app,
            lane,
            i.pr_number,
            i.sha,
            word(i.strategy),
            word(i.publish),
            word(i.requested_by),
            i.actor,
            i.delivery_id,
            now
        ],
    )?;
    let superseded = superseded
        .into_iter()
        .map(|r| BuildRow {
            state: BuildState::Superseded,
            phase: superseded_phase(&i.sha),
            updated_at: now,
            ..r
        })
        .collect();
    let row = one(tx, "WHERE id = ?1", params![new.id])?.expect("the row just inserted");
    Ok(Enqueued {
        row,
        superseded,
        already_queued: false,
    })
}

impl Ledger {
    /// Take a connection and make sure the area's tables exist (idempotent).
    pub fn open(db: Connection) -> Result<Self> {
        // The controller must always use open_owned and a live fence.
        if db.query_row("PRAGMA application_id", [], |r| r.get::<_, i64>(0))? != 0 {
            return Err(rusqlite::Error::InvalidQuery);
        }
        db.pragma_update(None, "foreign_keys", true)?;
        db.execute_batch(SCHEMA)?;
        Ok(Self { db })
    }

    pub fn in_memory() -> Result<Self> {
        Self::open(Connection::open_in_memory()?)
    }

    pub(crate) fn lane_revision(&self, app_id: &str, lane: Lane) -> Result<LaneRevision> {
        lane_revision(&self.db, app_id, lane)
    }

    /// A stale response cannot displace a newer delivery. Check the lane
    /// after the network read and the skip checks, in the insertion transaction.
    pub(crate) fn insert_swept(
        &mut self,
        new: &NewBuild,
        now: i64,
        before: LaneRevision,
    ) -> Result<bool> {
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        if lane_revision(&tx, &new.intent.app_id, new.intent.lane)? != before {
            return Ok(false);
        }
        let out = supersede_then_insert(&tx, new, now)?;
        tx.commit()?;
        Ok(!out.already_queued)
    }

    /// Queue a build, superseding the lane's queued one, in one transaction.
    pub fn insert_or_supersede_queued(&mut self, new: &NewBuild, now: i64) -> Result<Enqueued> {
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let out = supersede_then_insert(&tx, new, now)?;
        tx.commit()?;
        Ok(out)
    }

    /// Record a verified delivery and, when it asks for one, queue its build:
    /// both or neither. A repeated id changes nothing and answers with the
    /// outcome first recorded for it (Node answered only "duplicate").
    pub fn record_delivery(
        &mut self,
        delivery: &DeliveryRecord,
        build: Option<&NewBuild>,
        now: i64,
    ) -> Result<Recorded> {
        self.record_delivery_then(delivery, build, now, |_, record| Ok(record))
    }

    pub(crate) fn delivery_db(&self) -> &Connection {
        &self.db
    }

    /// The receipt and enqueue share this commit. The callback is strictly
    /// local, with no network access or other writer under the transaction.
    pub(crate) fn record_delivery_then<T>(
        &mut self,
        delivery: &DeliveryRecord,
        build: Option<&NewBuild>,
        now: i64,
        finish: impl FnOnce(&Connection, Recorded) -> Result<T>,
    ) -> Result<T> {
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let before: Option<String> = tx
            .query_row(
                "SELECT outcome FROM deploy_deliveries WHERE id = ?1",
                params![delivery.id],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(outcome) = before {
            return finish(&tx, Recorded::Duplicate { outcome });
        }
        tx.execute(
            "INSERT INTO deploy_deliveries
               (id, event, action, outcome, received_at, repo_id, git_ref, before_sha, after_sha)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                delivery.id,
                delivery.event,
                delivery.action,
                delivery.outcome,
                now,
                delivery.edge.as_ref().map(|e| e.repo_id),
                delivery.edge.as_ref().map(|e| &e.git_ref),
                delivery.edge.as_ref().map(|e| &e.before),
                delivery.edge.as_ref().map(|e| &e.after),
            ],
        )?;
        let mut outcome = delivery.outcome.clone();
        let queued = match build {
            None => None,
            Some(b) => {
                let q = supersede_then_insert(&tx, b, now)?;
                outcome = format!(
                    "{}:{}",
                    if q.already_queued {
                        "already-queued"
                    } else {
                        "queued"
                    },
                    q.row.id
                );
                tx.execute(
                    "UPDATE deploy_deliveries SET outcome = ?2 WHERE id = ?1",
                    params![delivery.id, outcome],
                )?;
                Some(q)
            }
        };
        let answer = finish(&tx, Recorded::Fresh { outcome, queued })?;
        tx.commit()?;
        Ok(answer)
    }

    pub fn delivery_outcome(&self, id: &str) -> Result<Option<String>> {
        self.db
            .query_row(
                "SELECT outcome FROM deploy_deliveries WHERE id = ?1",
                params![id],
                |r| r.get(0),
            )
            .optional()
    }

    /// Deliveries received before `older_than` go; returns how many.
    pub fn prune_deliveries(&mut self, older_than: i64) -> Result<usize> {
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute(
            "DELETE FROM deploy_delivery_receipts WHERE id IN
                    (SELECT id FROM deploy_deliveries WHERE received_at < ?1)",
            [older_than],
        )?;
        let removed = tx.execute(
            "DELETE FROM deploy_deliveries WHERE received_at < ?1",
            params![older_than],
        )?;
        tx.commit()?;
        Ok(removed)
    }

    /// Admit a request under its durable key. The same key and intent
    /// replays; a changed intent conflicts; different keys still contend for
    /// the same lane through the queue's own index.
    pub fn admit(&mut self, key: &RequestKey, intent: &Value, now: i64) -> Result<Admission> {
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let seen: Option<(String, Option<String>)> = tx
            .query_row(
                "SELECT intent, outcome FROM deploy_requests
                 WHERE principal = ?1 AND operation = ?2 AND target = ?3 AND key = ?4",
                params![key.principal, key.operation, key.target, key.key],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let answer = match seen {
            Some((stored, outcome)) if stored == *intent.to_string() => {
                Admission::Replay { outcome }
            }
            Some(_) => Admission::Conflict,
            None => {
                tx.execute(
                    "INSERT INTO deploy_requests (principal, operation, target, key, intent, at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![
                        key.principal,
                        key.operation,
                        key.target,
                        key.key,
                        intent.to_string(),
                        now
                    ],
                )?;
                Admission::New
            }
        };
        tx.commit()?;
        Ok(answer)
    }

    pub fn settle(&mut self, key: &RequestKey, outcome: &str) -> Result<()> {
        self.db.execute(
            "UPDATE deploy_requests SET outcome = ?5
             WHERE principal = ?1 AND operation = ?2 AND target = ?3 AND key = ?4",
            params![key.principal, key.operation, key.target, key.key, outcome],
        )?;
        Ok(())
    }

    /// Take the lock `name` for `holder` when it is free, or when its holder
    /// has had it for `limit_ms` or longer (the holder then finds it gone at
    /// its next `holds_lock`). None: taken. Some: the current hold's start.
    /// One IMMEDIATE transaction, so two connections cannot both take it.
    pub fn take_lock(
        &mut self,
        name: &str,
        holder: &str,
        now: i64,
        limit_ms: i64,
    ) -> Result<Option<i64>> {
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let held: Option<i64> = tx
            .query_row(
                "SELECT taken_at FROM deploy_locks WHERE name = ?1",
                params![name],
                |r| r.get(0),
            )
            .optional()?;
        let answer = match held {
            Some(taken_at) if now - taken_at < limit_ms => Some(taken_at),
            _ => {
                tx.execute(
                    "INSERT INTO deploy_locks (name, holder, taken_at) VALUES (?1, ?2, ?3)
                     ON CONFLICT (name) DO UPDATE SET holder = ?2, taken_at = ?3",
                    params![name, holder, now],
                )?;
                None
            }
        };
        tx.commit()?;
        Ok(answer)
    }

    pub fn holds_lock(&self, name: &str, holder: &str) -> Result<bool> {
        Ok(self
            .db
            .query_row(
                "SELECT 1 FROM deploy_locks WHERE name = ?1 AND holder = ?2",
                params![name, holder],
                |_| Ok(()),
            )
            .optional()?
            .is_some())
    }

    /// Release `name` if `holder` still has it; a taken-over hold is left.
    pub fn release_lock(&mut self, name: &str, holder: &str) -> Result<()> {
        self.db.execute(
            "DELETE FROM deploy_locks WHERE name = ?1 AND holder = ?2",
            params![name, holder],
        )?;
        Ok(())
    }

    /// Write a whole row as it stands, for the history import (6.8.2) and for
    /// tests that start from a given queue. The one-queued-per-lane index
    /// still holds.
    pub fn import_row(&mut self, r: &BuildRow) -> Result<()> {
        let tx = self.db.transaction()?;
        Self::import_into(&tx, r)?;
        tx.commit()
    }

    fn import_into(tx: &Connection, r: &BuildRow) -> Result<()> {
        tx.execute(
            "INSERT INTO deploy_builds (id, app_id, app, lane, pr_number, sha, strategy, publish,
               requested_by, actor, delivery_id, state, check_run_id, deployment_id, created_at,
               updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?15)",
            params![
                r.id,
                r.app_id,
                r.app,
                word(r.lane),
                r.pr_number,
                r.sha,
                word(r.strategy),
                word(r.publish),
                word(r.requested_by),
                r.actor,
                r.delivery_id,
                word(r.state),
                r.check_run_id,
                r.deployment_id,
                r.created_at
            ],
        )?;
        write_row(tx, r)?;
        Ok(())
    }

    /// Whether `push` is behind a build of its lane that is queued or
    /// running, by the branch moves recorded from earlier deliveries (an
    /// explained difference from Node, which lets any later delivery
    /// supersede: see `older_than`). False whenever the record cannot prove
    /// it, so a gap in the deliveries behaves as Node does.
    pub fn older_than_live(&self, app_id: &str, lane: Lane, push: &PushEdge) -> Result<bool> {
        let live: Vec<String> = select(
            &self.db,
            &format!("WHERE app_id = ?1 AND lane = ?2 AND (state = 'queued' OR state IN {ACTIVE})"),
            params![app_id, word(lane)],
        )?
        .into_iter()
        .map(|b| b.sha)
        .collect();
        if live.is_empty() {
            return Ok(false);
        }
        let mut stmt = self.db.prepare(
            "SELECT before_sha, after_sha FROM deploy_deliveries
             WHERE repo_id = ?1 AND git_ref = ?2 AND before_sha IS NOT NULL
             ORDER BY received_at DESC LIMIT ?3",
        )?;
        let edges = stmt
            .query_map(params![push.repo_id, push.git_ref, CHAIN_LIMIT], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })?
            .collect::<Result<Vec<_>>>()?;
        Ok(live.iter().any(|sha| older_than(push, sha, &edges)))
    }

    pub fn get_build(&self, id: &str) -> Result<Option<BuildRow>> {
        one(&self.db, "WHERE id = ?1", params![id])
    }

    pub fn active_builds(&self) -> Result<Vec<BuildRow>> {
        select(
            &self.db,
            &format!("WHERE state IN {ACTIVE} ORDER BY created_at, id"),
            [],
        )
    }

    pub fn queued_builds(&self) -> Result<Vec<BuildRow>> {
        select(
            &self.db,
            "WHERE state = 'queued' ORDER BY created_at, id",
            [],
        )
    }

    /// Every queued and running build, oldest asked first: the Builder's
    /// Now board (`builderNow`).
    pub fn live_builds(&self) -> Result<Vec<BuildRow>> {
        select(
            &self.db,
            &format!("WHERE state = 'queued' OR state IN {ACTIVE} ORDER BY created_at, id"),
            [],
        )
    }

    /// The lane's newest succeeded build in either publish mode
    /// (`latestSucceeded(appId)`, the app overview's build).
    pub fn latest_succeeded_any(&self, app_id: &str, lane: Lane) -> Result<Option<BuildRow>> {
        one(
            &self.db,
            "WHERE app_id = ?1 AND lane = ?2 AND state = 'succeeded'
             ORDER BY created_at DESC LIMIT 1",
            params![app_id, word(lane)],
        )
    }

    /// Builds asked for at or after `since`, newest first (`buildsSince`).
    pub fn builds_since(&self, since: i64, limit: i64) -> Result<Vec<BuildRow>> {
        select(
            &self.db,
            "WHERE created_at >= ?1 ORDER BY created_at DESC, id DESC LIMIT ?2",
            params![since, limit],
        )
    }

    /// Builds asked for before `before` (milliseconds), newest first.
    pub fn builds_before(&self, before: i64, limit: i64) -> Result<Vec<BuildRow>> {
        select(
            &self.db,
            "WHERE created_at < ?1 ORDER BY created_at DESC, id DESC LIMIT ?2",
            params![before, limit],
        )
    }

    /// The newest builds that posted to GitHub (`recentReported`).
    pub fn reported_builds(&self, limit: i64) -> Result<Vec<BuildRow>> {
        select(
            &self.db,
            "WHERE check_run_id IS NOT NULL OR deployment_id IS NOT NULL
             ORDER BY created_at DESC, id DESC LIMIT ?1",
            params![limit],
        )
    }

    /// The `digest@startedAt` keys of an app's deploys from `since` on
    /// (`deploymentKeysSince`).
    pub fn deployment_keys_since(
        &self,
        app_id: &str,
        since: i64,
    ) -> Result<std::collections::HashSet<String>> {
        let mut stmt = self.db.prepare(
            "SELECT digest, started_at FROM deploy_deployments WHERE app_id = ?1 AND started_at >= ?2",
        )?;
        let rows = stmt.query_map(params![app_id, since], |r| {
            Ok(crate::deployments::deployment_key(
                &r.get::<_, String>(0)?,
                r.get(1)?,
            ))
        })?;
        rows.collect()
    }

    /// Insert deploys; an id already held is left as it is.
    pub fn insert_deployments(&mut self, rows: &[crate::deployments::Deployment]) -> Result<()> {
        let tx = self.db.transaction()?;
        Self::deploy_into(&tx, rows)?;
        tx.commit()
    }

    fn deploy_into(tx: &Connection, rows: &[crate::deployments::Deployment]) -> Result<()> {
        for d in rows {
            tx.execute(
                "INSERT OR IGNORE INTO deploy_deployments
                   (id, app_id, digest, previous_digest, result, http_code, started_at,
                    finished_at, duration_ms, revision, source_url, image_created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
                params![
                    d.id,
                    d.app_id,
                    d.digest,
                    d.previous_digest,
                    d.result,
                    d.http_code,
                    d.started_at,
                    d.finished_at,
                    d.duration_ms,
                    d.revision,
                    d.source_url,
                    d.image_created_at
                ],
            )?;
        }
        Ok(())
    }

    /// An app's newest deploys (`listDeployments`).
    pub fn list_deployments(
        &self,
        app_id: &str,
        limit: i64,
    ) -> Result<Vec<crate::deployments::Deployment>> {
        self.deployments(
            "WHERE app_id = ?1 ORDER BY started_at DESC, id DESC LIMIT ?2",
            params![app_id, limit],
        )
    }

    /// Every app's deploys begun before `before` (milliseconds), newest first.
    pub fn deployments_before(
        &self,
        before: i64,
        limit: i64,
    ) -> Result<Vec<crate::deployments::Deployment>> {
        self.deployments(
            "WHERE started_at < ?1 ORDER BY started_at DESC, id DESC LIMIT ?2",
            params![before, limit],
        )
    }

    /// The newest build that made this digest.
    pub fn build_of_digest(&self, app_id: &str, digest: &str) -> Result<Option<BuildRow>> {
        one(
            &self.db,
            "WHERE app_id = ?1 AND replace(digest, 'sha256:', '') = replace(?2, 'sha256:', '')
             ORDER BY created_at DESC, id DESC LIMIT 1",
            params![app_id, digest],
        )
    }

    fn deployments(
        &self,
        filter: &str,
        args: impl rusqlite::Params,
    ) -> Result<Vec<crate::deployments::Deployment>> {
        let mut stmt = self.db.prepare(&format!(
            "SELECT id, app_id, digest, previous_digest, result, http_code, started_at,
                    finished_at, duration_ms, revision, source_url, image_created_at
             FROM deploy_deployments {filter}"
        ))?;
        let rows = stmt.query_map(args, |r| {
            Ok(crate::deployments::Deployment {
                id: r.get(0)?,
                app_id: r.get(1)?,
                digest: r.get(2)?,
                previous_digest: r.get(3)?,
                result: r.get(4)?,
                http_code: r.get(5)?,
                started_at: r.get(6)?,
                finished_at: r.get(7)?,
                duration_ms: r.get(8)?,
                revision: r.get(9)?,
                source_url: r.get(10)?,
                image_created_at: r.get(11)?,
            })
        })?;
        rows.collect()
    }

    /// The newest deploy of a digest (`deploymentOfDigest`): result, start
    /// and HTTP code. The digest is matched as `sha256Digest` writes it. A
    /// tie on the start is broken by id, where PostgreSQL leaves it open.
    pub fn deployment_of_digest(
        &self,
        app_id: &str,
        digest: &str,
    ) -> Result<Option<crate::views::Deployment>> {
        self.db
            .query_row(
                "SELECT result, started_at, http_code FROM deploy_deployments
                 WHERE app_id = ?1 AND digest = ?2
                 ORDER BY started_at DESC, id DESC LIMIT 1",
                params![app_id, crate::deployments::sha256_digest(digest)],
                |r| {
                    Ok(crate::views::Deployment {
                        result: r.get(0)?,
                        started_at: crate::builds::iso(r.get(1)?),
                        http_code: r.get(2)?,
                    })
                },
            )
            .optional()
    }

    /// Delete deploys started before `older_than` (`pruneDeployments`).
    pub fn prune_deployments(&mut self, older_than: i64) -> Result<usize> {
        self.db.execute(
            "DELETE FROM deploy_deployments WHERE started_at < ?1",
            params![older_than],
        )
    }

    /// The newest deliveries (`latestDeliveries`).
    pub fn latest_deliveries(&self, limit: i64) -> Result<Vec<Delivery>> {
        let mut stmt = self.db.prepare(
            "SELECT id, event, action, outcome, received_at FROM deploy_deliveries
             ORDER BY received_at DESC, id DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit], |r| {
            Ok(Delivery {
                id: r.get(0)?,
                event: r.get(1)?,
                action: r.get(2)?,
                outcome: r.get(3)?,
                received_at: r.get(4)?,
            })
        })?;
        rows.collect()
    }

    /// An app's newest builds (`listBuilds(appId, limit)`).
    pub fn recent_builds(&self, app_id: &str, limit: i64) -> Result<Vec<BuildRow>> {
        select(
            &self.db,
            "WHERE app_id = ?1 ORDER BY created_at DESC, id DESC LIMIT ?2",
            params![app_id, limit],
        )
    }

    pub fn latest_succeeded(
        &self,
        app_id: &str,
        lane: Lane,
        publish: Publish,
    ) -> Result<Option<BuildRow>> {
        one(
            &self.db,
            "WHERE app_id = ?1 AND lane = ?2 AND publish = ?3 AND state = 'succeeded'
             ORDER BY created_at DESC LIMIT 1",
            params![app_id, word(lane), word(publish)],
        )
    }

    pub fn builds_of_sha(
        &self,
        app_id: &str,
        lane: Lane,
        publish: Publish,
        sha: &str,
    ) -> Result<Vec<BuildRow>> {
        select(
            &self.db,
            "WHERE app_id = ?1 AND lane = ?2 AND publish = ?3 AND sha = ?4
             ORDER BY created_at DESC",
            params![app_id, word(lane), word(publish), sha],
        )
    }

    /// Claim the sole host slot and the queued build together. If the
    /// process dies before the host replies, its id still bars redispatch.
    pub fn claim_dispatch(&mut self, id: &str, now: i64) -> Result<Option<BuildRow>> {
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        if tx.execute(
            &format!(
                "UPDATE deploy_builds SET state='cloning',phase='requested',
            started_at=?2,updated_at=?2 WHERE id=?1 AND state='queued'
            AND NOT EXISTS(SELECT 1 FROM deploy_dispatch)
            AND NOT EXISTS(SELECT 1 FROM deploy_builds WHERE state IN {ACTIVE})"
            ),
            params![id, now],
        )? != 1
        {
            return Ok(None);
        }
        tx.execute(
            "INSERT INTO deploy_dispatch(slot,build_id,started) VALUES(1,?,?)",
            params![id, now],
        )?;
        let row = one(&tx, "WHERE id=?", [id])?;
        tx.commit()?;
        Ok(row)
    }

    pub fn pending_dispatch(&self) -> Result<Option<(String, i64, Option<String>)>> {
        self.db
            .query_row(
                "SELECT build_id,started,run FROM deploy_dispatch WHERE slot=1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
    }

    pub(crate) fn record_start(&mut self, id: &str, run: &str) -> Result<()> {
        if run.is_empty()
            || self.db.execute(
                "UPDATE deploy_dispatch SET run=? WHERE build_id=? AND run IS NULL",
                params![run, id],
            )? != 1
        {
            return Err(rusqlite::Error::QueryReturnedNoRows);
        }
        Ok(())
    }

    /// Only a confirmed refusal or terminal observation frees the slot.
    pub(crate) fn finish_dispatch(&mut self, id: &str) -> Result<()> {
        self.db
            .execute("DELETE FROM deploy_dispatch WHERE build_id=?", [id])?;
        Ok(())
    }

    /// Fold a status or a verdict into the row: a finished row is final,
    /// except an engine verdict a different terminal word from the host
    /// replaces, which drops `reported`. None when nothing was written.
    pub fn update_from_status(
        &mut self,
        id: &str,
        patch: &StatusPatch,
        source: Source,
        now: i64,
    ) -> Result<Option<BuildRow>> {
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let Some(row) = one(&tx, "WHERE id = ?1", params![id])? else {
            return Ok(None);
        };
        let host_final = (source == Source::Host)
            .then_some(patch.state)
            .flatten()
            .filter(|s| s.is_terminal());
        let open = !row.state.is_terminal();
        let overrides = host_final.is_some_and(|s| {
            let says_else = match &patch.error {
                None => row.state != s,
                Some(e) => row.state != s || row.error != *e,
            };
            row.state == BuildState::Failed
                && row
                    .error
                    .as_deref()
                    .is_some_and(|e| ENGINE_VERDICTS.contains(&e))
                && says_else
        });
        if !(open || overrides) {
            return Ok(None);
        }
        let mut r = row;
        if let Some(s) = patch.state {
            r.state = s;
        }
        if let Some(p) = &patch.phase {
            r.phase = p.clone();
        }
        if let Some(e) = &patch.error {
            r.error = e.clone();
        }
        if let Some(s) = patch.resolved_strategy {
            r.resolved_strategy = s;
        }
        if let Some(d) = &patch.detected {
            r.detected = d.clone();
        }
        if let Some(w) = &patch.warnings {
            r.warnings = w.clone();
        }
        if let Some(c) = &patch.checks {
            r.checks = Some(c.clone());
        }
        if let Some(t) = &patch.timings {
            r.timings = t.clone();
        }
        if let Some(f) = &patch.facts {
            r.facts = Some(f.clone());
        }
        if let Some(d) = &patch.digest {
            r.digest = d.clone();
        }
        if let Some(d) = &patch.image_ref {
            r.image_ref = d.clone();
        }
        if let Some(d) = patch.size_bytes {
            r.size_bytes = d;
        }
        if let Some(d) = patch.started_at {
            r.started_at = d;
        }
        r.updated_at = patch.updated_at.unwrap_or(now);
        if host_final.is_some() && overrides {
            r.reported = false;
        }
        write_row(&tx, &r)?;
        tx.commit()?;
        Ok(Some(r))
    }

    /// The operator's cancel, once the host stopped the build: taken by an
    /// open row or one the host already called `failed: interrupted`.
    pub fn mark_cancelled(&mut self, id: &str, now: i64) -> Result<Option<BuildRow>> {
        let n = self.db.execute(
            &format!(
                "UPDATE deploy_builds SET state = 'cancelled', phase = 'cancelled', error = ?2,
                   reported = 0, updated_at = ?3
                 WHERE id = ?1 AND (state NOT IN {TERMINAL}
                   OR (state = 'failed' AND error = ?4))"
            ),
            params![id, CANCELLED_BY_OPERATOR, now, INTERRUPTED],
        )?;
        if n == 0 {
            return Ok(None);
        }
        self.get_build(id)
    }

    /// Record what was posted to GitHub; never touches updated_at.
    pub fn mark_reported(
        &mut self,
        id: &str,
        check_run_id: Option<i64>,
        deployment_id: Option<i64>,
        reported: Option<bool>,
    ) -> Result<()> {
        self.db.execute(
            "UPDATE deploy_builds SET
               check_run_id = coalesce(?2, check_run_id),
               deployment_id = coalesce(?3, deployment_id),
               reported = coalesce(?4, reported)
             WHERE id = ?1",
            params![id, check_run_id, deployment_id, reported],
        )?;
        Ok(())
    }

    /// Retention: finished builds older than `older_than` keep their row and
    /// lose the heavy detail.
    pub fn slim_finished_builds(&mut self, older_than: i64) -> Result<usize> {
        self.db.execute(
            &format!(
                "UPDATE deploy_builds SET detected = NULL, checks = NULL, timings = '{{}}',
                   warnings = NULL, facts = NULL
                 WHERE state IN {TERMINAL} AND updated_at < ?1 AND id NOT IN (SELECT build_id FROM deploy_dispatch)
                   AND (detected IS NOT NULL OR checks IS NOT NULL OR timings != '{{}}'
                     OR warnings IS NOT NULL OR facts IS NOT NULL)"
            ),
            params![older_than],
        )
    }
}

/// Every commit the branch stood at before it stood at `head`, by the
/// recorded moves (before → after) followed backwards.
fn behind(head: &str, edges: &[(String, String)]) -> std::collections::HashSet<String> {
    let mut seen = std::collections::HashSet::new();
    let mut todo = vec![head.to_owned()];
    while let Some(sha) = todo.pop() {
        for (before, after) in edges {
            if *after == sha && seen.insert(before.clone()) {
                todo.push(before.clone());
            }
        }
    }
    seen
}

/// Whether the push (before → after) moved its branch to a commit the branch
/// had already left by the time it reached `live`: the late delivery of an
/// older push.
///
/// The order is the branch's own: each push names the head it replaced
/// (`before`), so the recorded moves form the branch's history. GitHub gives
/// deliveries no sequence number, and a committer's timestamp is written by
/// the committer (a skewed clock, a rebase, a deliberate force push back to
/// an older commit all break it), so neither is used. The push is older when
/// its `after` lies behind `live`, and `live` neither is nor lies behind the
/// push's `before`: a branch that came round to the same commits again (a
/// force push back, then forward) is not proof of order. Anything the record
/// does not prove is not older, and is decided as Node decides it.
pub fn older_than(push: &PushEdge, live: &str, edges: &[(String, String)]) -> bool {
    if push.after == live || push.before == live {
        return false;
    }
    behind(live, edges).contains(&push.after) && !behind(&push.before, edges).contains(live)
}

fn write_row(tx: &Connection, r: &BuildRow) -> Result<()> {
    tx.execute(
        "UPDATE deploy_builds SET state = ?2, phase = ?3, error = ?4, resolved_strategy = ?5,
           detected = ?6, warnings = ?7, checks = ?8, timings = ?9, facts = ?10, digest = ?11,
           image_ref = ?12, size_bytes = ?13, started_at = ?14, updated_at = ?15, reported = ?16
         WHERE id = ?1",
        params![
            r.id,
            word(r.state),
            r.phase,
            r.error,
            r.resolved_strategy.map(word),
            json_col(&r.detected),
            r.warnings.as_ref().map(Value::to_string),
            r.checks
                .as_ref()
                .map(|c| serde_json::to_string(c).expect("checks")),
            Value::Object(r.timings.clone()).to_string(),
            r.facts.as_ref().map(Value::to_string),
            r.digest,
            r.image_ref,
            r.size_bytes,
            r.started_at,
            r.updated_at,
            r.reported
        ],
    )?;
    Ok(())
}
