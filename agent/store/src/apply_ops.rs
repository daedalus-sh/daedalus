//! The Rust Apply's operations (wave 6.5.4): one row per Apply the
//! controller asked the root helper for, written BEFORE the ask.
//!
//! An operation is `intent` once its plan is approved, `started` once the
//! helper's `apply` run exists, and settled when its outcome is known:
//! `applied` (the run reported done), `failed` (the run reported its failure
//! and put the files back), `not-applied` (no run, or a run that ended
//! before its commit), or `committed` (an interrupted run whose commit
//! landed, and whose rebuild nobody saw finish). At most one operation is
//! unsettled: a new Apply is refused until the last one is reconciled, from
//! the run's status or from the commit's `Daedalus-Operation:` trailer.
//!
//! Only the approved digest, the base, the actor and the outcome are kept:
//! never a file, a draft or a credential. The table is opt-in like the
//! draft's: nothing is installed until the first operation.
use super::*;
use rusqlite::{params, OptionalExtension};

const VERSION: i64 = 1;

/// Where an operation stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Intent,
    Started,
    Applied,
    Failed,
    NotApplied,
    Committed,
}

impl State {
    fn name(self) -> &'static str {
        match self {
            Self::Intent => "intent",
            Self::Started => "started",
            Self::Applied => "applied",
            Self::Failed => "failed",
            Self::NotApplied => "not-applied",
            Self::Committed => "committed",
        }
    }
    fn parse(s: &str) -> Result<Self> {
        Ok(match s {
            "intent" => Self::Intent,
            "started" => Self::Started,
            "applied" => Self::Applied,
            "failed" => Self::Failed,
            "not-applied" => Self::NotApplied,
            "committed" => Self::Committed,
            _ => anyhow::bail!("invalid operation state"),
        })
    }
    pub fn settled(self) -> bool {
        !matches!(self, Self::Intent | Self::Started)
    }
}

/// What every direct publication of the registry holds (the unique index
/// `active_target`): site/apps.json itself.
const REGISTRY: &str = "site/apps.json";

/// A direct registration nobody has settled yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Registration {
    pub row: i64,
    /// The root helper's run, and the status file's `id`.
    pub run: String,
    /// The bytes it writes to site/apps.json.
    pub sha256: [u8; 32],
}

/// One operation as recorded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Operation {
    pub id: String,
    pub digest: [u8; 32],
    pub base: String,
    pub actor: String,
    pub run: Option<String>,
    pub state: State,
    pub commit: Option<String>,
    /// For `committed`: a later Apply has carried its rebuild.
    pub resumed: bool,
}

fn schema(tx: &Connection) -> Result<()> {
    let v: Option<i64> = tx.query_row(
        "SELECT max(version) FROM migrations WHERE area='apply-ops'",
        [],
        |r| r.get(0),
    )?;
    match v {
        None => tx.execute_batch(
            "CREATE TABLE apply_operations(
       seq INTEGER PRIMARY KEY,
       operation TEXT NOT NULL UNIQUE CHECK(length(operation)=16),
       digest BLOB NOT NULL CHECK(length(digest)=32),
       base TEXT NOT NULL CHECK(length(base)<=512),
       actor TEXT NOT NULL CHECK(length(actor) BETWEEN 1 AND 200),
       run TEXT CHECK(run IS NULL OR length(run)=16),
       state TEXT NOT NULL CHECK(state IN('intent','started','applied','failed','not-applied','committed')),
       outcome_commit TEXT CHECK(outcome_commit IS NULL OR length(outcome_commit) BETWEEN 4 AND 64),
       resumed INTEGER NOT NULL DEFAULT 0 CHECK(resumed IN(0,1)),
       created_at INTEGER NOT NULL DEFAULT(unixepoch()),
       settled_at INTEGER
     ) STRICT;
     CREATE UNIQUE INDEX apply_operations_one_unsettled ON apply_operations((1))
       WHERE state IN('intent','started');
     INSERT INTO migrations(area,version) VALUES('apply-ops',1);",
        )?,
        Some(VERSION) => (),
        _ => anyhow::bail!("incompatible apply-ops schema"),
    }
    Ok(())
}

fn installed(db: &Connection) -> Result<bool> {
    let v: Option<i64> = db.query_row(
        "SELECT max(version) FROM migrations WHERE area='apply-ops'",
        [],
        |r| r.get(0),
    )?;
    match v {
        None => Ok(false),
        Some(VERSION) => Ok(true),
        _ => anyhow::bail!("incompatible apply-ops schema"),
    }
}

fn hex16(s: &str) -> bool {
    s.len() == 16
        && s.bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
}

const COLUMNS: &str = "operation,digest,base,actor,run,state,outcome_commit,resumed";

fn read(r: &rusqlite::Row<'_>) -> rusqlite::Result<(Operation, String)> {
    let digest: Vec<u8> = r.get(1)?;
    let state: String = r.get(5)?;
    Ok((
        Operation {
            id: r.get(0)?,
            digest: digest.try_into().unwrap_or([0; 32]),
            base: r.get(2)?,
            actor: r.get(3)?,
            run: r.get(4)?,
            state: State::Intent,
            commit: r.get(6)?,
            resumed: r.get::<_, i64>(7)? == 1,
        },
        state,
    ))
}

fn one(db: &Connection, sql: &str, p: impl rusqlite::Params) -> Result<Option<Operation>> {
    let Some((mut op, state)) = db.query_row(sql, p, read).optional()? else {
        return Ok(None);
    };
    op.state = State::parse(&state)?;
    Ok(Some(op))
}

impl Store {
    /// The operation not yet settled, if any.
    pub fn apply_op_unsettled(&self) -> Result<Option<Operation>> {
        if !installed(&self.0)? {
            return Ok(None);
        }
        one(
            &self.0,
            &format!("SELECT {COLUMNS} FROM apply_operations WHERE state IN('intent','started')"),
            [],
        )
    }

    /// The newest operation, settled or not.
    pub fn apply_op_last(&self) -> Result<Option<Operation>> {
        if !installed(&self.0)? {
            return Ok(None);
        }
        one(
            &self.0,
            &format!("SELECT {COLUMNS} FROM apply_operations ORDER BY seq DESC LIMIT 1"),
            [],
        )
    }

    /// Record an approved plan before its run is asked for. Refused while
    /// another operation is unsettled: reconcile that one first. A
    /// `committed` operation still waiting for its rebuild is marked
    /// resumed: this Apply carries it.
    pub fn apply_op_intent(
        &mut self,
        id: &str,
        digest: &[u8; 32],
        base: &str,
        actor: &str,
    ) -> Result<()> {
        self.apply_op_intent_with_registry(id, digest, base, actor, None)
    }

    /// Pin the deploy owner and the Apply operation in one write transaction.
    /// Deployment pause and app edits take the same SQLite write lock.
    pub fn apply_op_intent_with_registry(
        &mut self,
        id: &str,
        digest: &[u8; 32],
        base: &str,
        actor: &str,
        registry: Option<crate::ownership::Fence>,
    ) -> Result<()> {
        ensure!(hex16(id), "an operation id is sixteen lowercase hex");
        ensure!(
            !actor.is_empty() && actor.len() <= 200 && !actor.chars().any(char::is_control),
            "invalid actor"
        );
        ensure!(base.len() <= 512, "invalid base");
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        schema(&tx)?;
        if let Some(f) = registry {
            ensure!(
                f.family == "deploy" && f.executor == crate::ownership::Executor::Rust,
                "wrong registry owner"
            );
            crate::ownership::require(&tx, f, false)?;
            ensure!(!tx.query_row("SELECT EXISTS(SELECT 1 FROM runs WHERE state IN ('pending','uncertain') AND (family='site.apply' OR target='site/apps.json'))",[],|r|r.get::<_,bool>(0))?,"registry publication in progress");
        }
        ensure!(
            !tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM apply_operations WHERE state IN('intent','started'))",
                [],
                |r| r.get::<_, bool>(0)
            )?,
            "another Apply is not settled"
        );
        tx.execute(
            "UPDATE apply_operations SET resumed=1 WHERE state='committed' AND resumed=0",
            [],
        )?;
        tx.execute(
            "INSERT INTO apply_operations(operation,digest,base,actor,state) VALUES(?,?,?,?,'intent')",
            params![id, digest.as_slice(), base, actor],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Record a direct registration as begun, before its run is asked for:
    /// refused in the same write transaction while an Apply or another
    /// registration is unsettled. `apply_op_intent_with_registry` refuses
    /// the other way round.
    pub fn registration_begin(
        &mut self,
        f: crate::ownership::Fence,
        run: &str,
        sha256: &[u8; 32],
    ) -> Result<i64> {
        ensure!(hex16(run), "a run id is sixteen lowercase hex");
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        if installed(&tx)? {
            ensure!(
                !tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM apply_operations WHERE state IN('intent','started'))",
                    [],
                    |r| r.get::<_, bool>(0)
                )?,
                "an Apply is not settled"
            );
        }
        let request = crate::ownership::Request {
            principal: "controller",
            operation: "register",
            target: REGISTRY,
            key: run,
            intent: sha256,
        };
        let crate::ownership::Admission::New(row) = Self::reserve(&tx, f, request)? else {
            anyhow::bail!("a run registers once");
        };
        tx.execute("UPDATE runs SET state='uncertain' WHERE id=?", [row])?;
        tx.commit()?;
        Ok(row)
    }

    /// The direct registration not yet settled, if any (`observe` settles it).
    pub fn registration_unsettled(
        &self,
        f: crate::ownership::Fence,
    ) -> Result<Option<Registration>> {
        crate::ownership::require(&self.0, f, false)?;
        Ok(self
            .0
            .query_row(
                "SELECT id,request_key,intent FROM runs
                 WHERE family=? AND generation=? AND target=? AND state='uncertain'",
                params![f.family, f.generation, REGISTRY],
                |r| {
                    Ok(Registration {
                        row: r.get(0)?,
                        run: r.get(1)?,
                        sha256: r.get(2)?,
                    })
                },
            )
            .optional()?)
    }

    /// The helper started the operation's run.
    pub fn apply_op_started(&mut self, id: &str, run: &str) -> Result<()> {
        ensure!(hex16(run), "a run id is sixteen lowercase hex");
        let n = self.0.execute(
            "UPDATE apply_operations SET run=?,state='started' WHERE operation=? AND state='intent'",
            params![run, id],
        )?;
        ensure!(n == 1, "not an operation waiting for its run");
        Ok(())
    }

    /// Settle an unsettled operation with what is known of it.
    pub fn apply_op_settle(&mut self, id: &str, state: State, commit: Option<&str>) -> Result<()> {
        ensure!(state.settled(), "not an outcome");
        ensure!(
            commit.is_none_or(
                |c| (4..=64).contains(&c.len()) && c.bytes().all(|b| b.is_ascii_hexdigit())
            ),
            "invalid commit"
        );
        let n = self.0.execute(
            "UPDATE apply_operations SET state=?,outcome_commit=?,settled_at=unixepoch()
             WHERE operation=? AND state IN('intent','started')",
            params![state.name(), commit, id],
        )?;
        ensure!(n == 1, "not an unsettled operation");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store(name: &str) -> (std::path::PathBuf, Store) {
        let dir = std::env::temp_dir().join(format!("apply-ops-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir(&dir).unwrap();
        let s = Store::open(&dir.canonicalize().unwrap().join("core.sqlite")).unwrap();
        (dir, s)
    }
    const A: &str = "0123456789abcdef";
    const B: &str = "fedcba9876543210";
    const RUN: &str = "00000000000000aa";

    #[test]
    fn nothing_is_installed_until_the_first_operation() {
        let (dir, s) = store("fresh");
        assert_eq!(s.apply_op_unsettled().unwrap(), None);
        assert_eq!(s.apply_op_last().unwrap(), None);
        assert!(!installed(&s.0).unwrap());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn one_unsettled_operation_at_a_time() {
        let (dir, mut s) = store("one");
        s.apply_op_intent(A, &[1; 32], "base", "op").unwrap();
        assert!(s.apply_op_intent(B, &[2; 32], "base", "op").is_err());
        assert!(s.apply_op_started(A, "not-a-run").is_err());
        s.apply_op_started(A, RUN).unwrap();
        assert!(s.apply_op_started(A, RUN).is_err());
        let open = s.apply_op_unsettled().unwrap().unwrap();
        assert_eq!(
            (
                open.id.as_str(),
                open.state,
                open.run.as_deref(),
                open.digest
            ),
            (A, State::Started, Some(RUN), [1; 32])
        );
        assert!(s.apply_op_settle(A, State::Started, None).is_err());
        assert!(s
            .apply_op_settle(A, State::Applied, Some("not hex"))
            .is_err());
        s.apply_op_settle(A, State::Applied, Some("abc1234"))
            .unwrap();
        assert!(s.apply_op_settle(A, State::Failed, None).is_err());
        assert_eq!(s.apply_op_unsettled().unwrap(), None);
        s.apply_op_intent(B, &[2; 32], "base", "op").unwrap();
        assert_eq!(s.apply_op_last().unwrap().unwrap().id, B);
        // The same id twice is refused.
        s.apply_op_settle(B, State::NotApplied, None).unwrap();
        assert!(s.apply_op_intent(B, &[2; 32], "base", "op").is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_later_apply_carries_an_unbuilt_commit() {
        let (dir, mut s) = store("resume");
        s.apply_op_intent(A, &[1; 32], "base", "op").unwrap();
        s.apply_op_settle(A, State::Committed, Some("abc1234"))
            .unwrap();
        assert!(!s.apply_op_last().unwrap().unwrap().resumed);
        s.apply_op_intent(B, &[2; 32], "base", "op").unwrap();
        let a = one(
            &s.0,
            &format!("SELECT {COLUMNS} FROM apply_operations WHERE operation=?"),
            [A],
        )
        .unwrap()
        .unwrap();
        assert!(a.resumed && a.state == State::Committed);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn bad_ids_and_actors_are_refused() {
        let (dir, mut s) = store("bad");
        for (id, actor) in [
            ("short", "op"),
            ("0123456789ABCDEF", "op"),
            (A, ""),
            (A, "a\nb"),
        ] {
            assert!(s.apply_op_intent(id, &[0; 32], "base", actor).is_err());
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn registry_and_apply_intent_are_fenced_together() {
        use crate::ownership::{Executor, Fence};
        let (dir, mut s) = store("registry");
        let f = Fence {
            family: "deploy",
            epoch: "e",
            executor: Executor::Legacy,
            generation: 1,
        };
        s.enroll_family(f).unwrap();
        s.pause(f).unwrap();
        let f = s.transfer(f, Executor::Rust, &[5; 32], &[5; 32]).unwrap();
        s.resume(f, &[5; 32]).unwrap();
        for wrong in [
            Fence { generation: 1, ..f },
            Fence {
                epoch: "stale",
                ..f
            },
            Fence {
                executor: Executor::Legacy,
                ..f
            },
        ] {
            assert!(s
                .apply_op_intent_with_registry(A, &[1; 32], "base", "op", Some(wrong))
                .is_err());
        }
        s.apply_op_intent_with_registry(A, &[1; 32], "base", "op", Some(f))
            .unwrap();
        s.apply_op_settle(A, State::NotApplied, None).unwrap();
        // Transfer installs the deploy ledger before resuming Rust. This
        // store-only fixture has no deploy crate. Model the columns its
        // drain check reads and verify a pending dispatch prevents pause.
        assert!(s.pause(f).is_err());
        s.0.execute_batch(
            "CREATE TABLE deploy_dispatch(id TEXT);
             CREATE TABLE deploy_builds(state TEXT);
             CREATE TABLE deploy_locks(name TEXT);
             CREATE TABLE deploy_requests(outcome TEXT);
             INSERT INTO deploy_dispatch VALUES ('pending');",
        )
        .unwrap();
        assert!(s.pause(f).is_err());
        s.0.execute("DELETE FROM deploy_dispatch", []).unwrap();
        s.pause(f).unwrap();
        assert!(s
            .apply_op_intent_with_registry(B, &[1; 32], "base", "op", Some(f))
            .is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Two doors at once, each on its own connection: exactly one gets in,
    /// whichever pair it is, and the next only once that one settles.
    #[test]
    fn one_publication_at_a_time_whoever_asks_first() {
        use crate::ownership::{Executor, Fence, Observation};
        let f = Fence {
            family: "deploy",
            epoch: "e",
            executor: Executor::Rust,
            generation: 1,
        };
        let apply = |s: &mut Store, id: &str| {
            s.apply_op_intent_with_registry(id, &[1; 32], "base", "op", Some(f))
                .is_ok()
        };
        let register = |s: &mut Store, id: &str| s.registration_begin(f, id, &[2; 32]).is_ok();
        type Door<'a> = &'a (dyn Fn(&mut Store, &str) -> bool + Sync);
        let pairs: [(&str, Door, Door); 3] = [
            ("two Applies", &apply, &apply),
            ("an Apply and a registration", &apply, &register),
            ("two registrations", &register, &register),
        ];
        for (what, one, two) in pairs {
            let (dir, mut s) = store("race");
            s.enroll_owned(f, &[5; 32], |_| Ok(())).unwrap();
            // Neither had ever run here: the first Apply installs its table.
            for round in 0..20 {
                let file = dir.canonicalize().unwrap().join("core.sqlite");
                let line = std::sync::Barrier::new(2);
                let ask = |door: Door, id: String| {
                    let mut s = Store::open(&file).unwrap();
                    line.wait();
                    door(&mut s, &id)
                };
                let (a, b) = (format!("{round:015x}a"), format!("{round:015x}b"));
                let (a, b) = std::thread::scope(|t| {
                    let a = t.spawn(|| ask(one, a));
                    let b = t.spawn(|| ask(two, b));
                    (a.join().unwrap(), b.join().unwrap())
                });
                assert!(a != b, "{what}: {a} and {b}");
                // While it is unsettled, one that comes later is refused too.
                assert!(!apply(&mut s, A) && !register(&mut s, B), "{what}");
                let op = s.apply_op_unsettled().unwrap();
                let direct = s.registration_unsettled(f).unwrap();
                assert!(op.is_some() != direct.is_some(), "{what}");
                if let Some(op) = op {
                    s.apply_op_settle(&op.id, State::Failed, None).unwrap();
                }
                if let Some(r) = direct {
                    s.observe(f, r.row, Observation::NotApplied).unwrap();
                }
            }
            std::fs::remove_dir_all(dir).unwrap();
        }
    }
}
