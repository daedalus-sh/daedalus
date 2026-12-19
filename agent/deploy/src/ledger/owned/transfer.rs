//! Invoke with the exclusive site writer and service-stop guard held.
//! Stage leaves both generations paused. Resume is a separate command.
//! Each call consumes a new PostgreSQL session so a failure always rolls
//! back an uncommitted batch. No network calls under SQLite transactions.
use super::*;
use crate::{
    desired::PublicClientSettings,
    exporter::{Drain, Handoff, Registry},
    mirror::Mirror,
};
use daedalus_store::Store;
mod postgres;

/// A dedicated role connection. Never share a session with the follower.
/// send appends one newline, line returns unaligned tuples with no newline.
/// No arguments, rows, stderr or COPY input may be logged.
pub trait Session {
    fn send(&mut self, command: &str) -> Result<()>;
    fn line(&mut self) -> Result<String>;
}

#[derive(Clone, Copy)]
pub struct Stopped<'a> {
    pub head: &'a str,
    pub file: &'a [u8],
    pub policy: &'a PublicClientSettings,
    pub registry_writes_stopped: bool,
    pub scheduler_stopped: bool,
    pub webhook_stopped: bool,
    pub exporters_stopped: bool,
    pub build_running: Option<bool>,
    pub deploy_running: Option<bool>,
    pub register_running: Option<bool>,
    pub apply_running: Option<bool>,
}
impl<'a> Stopped<'a> {
    fn witness(
        self,
        ledger: &'a Ledger,
        at: Checkpoint,
        rows: &'a [crate::apps::App],
        digest: [u8; 32],
    ) -> Drain<'a> {
        Drain {
            ledger,
            history: digest,
            registry: Registry {
                head: self.head,
                file: self.file,
                policy: self.policy,
                at,
                rows,
            },
            queue_empty: true,
            registry_writes_stopped: self.registry_writes_stopped,
            scheduler_stopped: self.scheduler_stopped,
            webhook_stopped: self.webhook_stopped,
            exporters_stopped: self.exporters_stopped,
            build_running: self.build_running,
            deploy_running: self.deploy_running,
            register_running: self.register_running,
            apply_running: self.apply_running,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Stage,
    Resume,
}

fn other(f: Fence) -> Result<Fence> {
    Ok(Fence {
        executor: match f.executor {
            Executor::Legacy => Executor::Rust,
            Executor::Rust => Executor::Legacy,
        },
        generation: f
            .generation
            .checked_add(1)
            .context("generation exhausted")?,
        ..f
    })
}

/// Call after stopping admissions and external jobs. A failed commit
/// acknowledgement can be retried with exactly the same source fence.
pub fn pause(mut pg: impl Session, path: &Path, from: Fence, host: Stopped) -> Result<()> {
    ensure!(
        host.registry_writes_stopped
            && host.scheduler_stopped
            && host.webhook_stopped
            && host.exporters_stopped
            && [
                host.build_running,
                host.deploy_running,
                host.register_running,
                host.apply_running
            ]
            .into_iter()
            .all(|running| running == Some(false)),
        "unconfirmed job drain"
    );
    let local = state(&open(path)?, from)?.context("stale controller generation")?;
    // A failed local drain must leave the current generation restartable.
    // Retry of an already-paused source still verifies both original fences.
    if !local.0 {
        Store::open(path)?.check_pause(from)?;
        if from.executor == Executor::Rust {
            let apps = Ledger::open_owned(path, from)?.owned_apps()?;
            ensure!(
                crate::desired::export_with_policy(&apps, host.policy)
                    .map_err(anyhow::Error::msg)?
                    == host.file,
                "apply or discard pending registry edits before reverse transfer"
            );
        }
    }
    pg.send(&format!(
        "BEGIN ISOLATION LEVEL READ COMMITTED; SET LOCAL ROLE daedalus_deploy_transfer;
         SET LOCAL lock_timeout='5s'; SET LOCAL statement_timeout='30s';
         SELECT deploy_history.pause_writer('{}',{});",
        name(from.executor),
        from.generation
    ))?;
    ensure!(pg.line()?.is_empty(), "pause refused");
    postgres::commit(&mut pg)?;
    if !local.0 {
        Store::open(path)?.pause(from)?;
    }
    ensure!(
        state(&open(path)?, from)? == Some((true, None)),
        "stale pause"
    );
    Ok(())
}

/// Prepare the controller tables under a paused source fence. No handle
/// obtained here can write a deployment or process an incoming delivery.
pub fn prepare(path: &Path, from: Fence) -> Result<()> {
    let mut db = open(path)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    ensure!(
        state(&tx, from)? == Some((true, None)),
        "pause source before preparation"
    );
    tx.execute_batch(SCHEMA)?;
    tx.execute_batch(TABLES)?;
    tx.commit()?;
    Ok(())
}

/// A PostgreSQL crash can drop the UNLOGGED feed without changing the
/// frozen data. Require a separate review before rebinding that cursor.
/// No writer resumes, no ownership changes, and stage still verifies both
/// stores. Only the initial, completely empty feed is eligible.
pub fn review_reset(
    mut pg: impl Session,
    path: &Path,
    from: Fence,
    host: Stopped,
    approved: Option<&str>,
) -> Result<String> {
    use sha2::{Digest, Sha256};
    ensure!(
        from.executor == Executor::Rust,
        "only paused Rust can review the feed"
    );
    let (owner, paused, proof) = postgres::lock(&mut pg, from, other(from)?)?;
    ensure!(owner == from && paused, "wrong PostgreSQL owner or phase");
    let ledger = Ledger { db: open(path)? };
    ledger.db.execute_batch("BEGIN IMMEDIATE")?;
    ensure!(
        state(&ledger.db, from)? == Some((true, None)),
        "wrong controller owner or phase"
    );
    ledger.drained()?;
    let (at, rows) = postgres::read(&mut pg)?;
    let old = ledger.db.query_row(
        "SELECT epoch,position FROM deploy_origin WHERE singleton=1",
        [],
        |row| {
            Ok(Checkpoint {
                epoch: row.get(0)?,
                position: row.get(1)?,
            })
        },
    )?;
    ensure!(
        at.epoch != old.epoch && at.position == 0 && ledger.original(old, &rows)?,
        "expected a fresh feed with unchanged original rows"
    );
    let expected = postgres::canonical(&mut pg, &ledger.images()?)?;
    let apps = projection::registry(&expected[0], &expected[1], &expected[2])?;
    let current = host.witness(&ledger, at, &apps, history(&expected)?);
    let review = Handoff::review(from, &current)?;
    let bytes = serde_json::to_vec(&(
        "deploy-feed-reset-v1",
        from.epoch,
        from.generation,
        proof,
        old.epoch,
        old.position,
        history(&rows)?,
        review.checkpoint(),
    ))?;
    let digest = postgres::hex(Sha256::digest(bytes).into());
    if let Some(confirmation) = approved {
        ensure!(confirmation == digest, "feed review changed");
        ensure!(ledger.db.execute(
            "UPDATE deploy_origin SET epoch=?,position=0 WHERE singleton=1 AND epoch=? AND position=? AND digest=?",
            params![at.epoch,old.epoch,old.position,history(&rows)?])? == 1, "origin changed");
        ledger.db.execute_batch("COMMIT")?;
    }
    Ok(digest)
}

/// One activity row a writer left in PostgreSQL, for the operator to
/// review: `id|generation|kind|started_at` (UTC). Reads only.
pub fn activity(mut pg: impl Session, from: Fence) -> Result<Vec<String>> {
    owner_is(&mut pg, from)?;
    pg.send("SELECT id||'|'||generation||'|'||kind||'|'||started_at FROM public.deploy_activity ORDER BY started_at,id; SELECT 'end';")?;
    let mut rows = vec![];
    loop {
        let line = pg.line()?;
        if line == "end" {
            break;
        }
        ensure!(
            rows.len() < 1024 && line.len() <= 256,
            "invalid activity row"
        );
        rows.push(line);
    }
    pg.send("ROLLBACK; SELECT 'done';")?;
    ensure!(pg.line()? == "done", "rollback acknowledgement lost");
    Ok(rows)
}

/// Settle an activity row an interrupted writer left behind, only after the
/// operator has stopped every writer and verified the row's actual effect.
/// PostgreSQL's reconcile_node deletes it and keeps the evidence digest; a
/// retry with the same evidence after a lost acknowledgement is a no-op.
/// Nothing is ever deleted another way.
pub fn reconcile(
    mut pg: impl Session,
    from: Fence,
    kind: &str,
    token: &str,
    evidence: &str,
) -> Result<()> {
    let lower_hex = |s: &str| {
        s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    };
    ensure!(
        (1..=64).contains(&kind.len())
            && kind.starts_with(|c: char| c.is_ascii_lowercase())
            && kind
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'-'),
        "invalid activity kind"
    );
    ensure!(
        token.len() == 36
            && token.split('-').map(str::len).eq([8, 4, 4, 4, 12])
            && lower_hex(&token.replace('-', "")),
        "invalid activity token"
    );
    ensure!(
        evidence.len() == 64 && lower_hex(evidence),
        "evidence is a lowercase SHA-256 digest"
    );
    owner_is(&mut pg, from)?;
    pg.send(&format!(
        "SELECT deploy_history.reconcile_node({},'{kind}','{token}'::uuid,'{evidence}');",
        from.generation
    ))?;
    ensure!(pg.line()?.is_empty(), "reconcile refused");
    postgres::commit(&mut pg)
}

/// Open the transfer transaction and hold the owner row named by `from`.
fn owner_is(pg: &mut impl Session, from: Fence) -> Result<()> {
    pg.send(
        "BEGIN ISOLATION LEVEL READ COMMITTED; SET LOCAL ROLE daedalus_deploy_transfer;
 SET LOCAL lock_timeout='5s'; SET LOCAL statement_timeout='30s';
 SELECT executor||':'||generation FROM public.deploy_owner WHERE singleton FOR UPDATE;",
    )?;
    ensure!(
        pg.line()? == format!("{}:{}", name(from.executor), from.generation),
        "stale PostgreSQL generation"
    );
    Ok(())
}

/// Caller must pause the input generation on both sides first. A retry
/// always refers to the same *old* fence, even after a lost acknowledgement.
pub fn run<'a>(
    mut pg: impl Session,
    path: &Path,
    from: Fence<'a>,
    host: Stopped,
    step: Step,
) -> Result<Fence<'a>> {
    let next = other(from)?;
    let mut ledger = Ledger { db: open(path)? };
    let mut store = Store::open(path)?;
    let (remote, paused, proof) = postgres::lock(&mut pg, from, next)?;
    let old = state(&ledger.db, from)?;
    let new = state(&ledger.db, next)?;
    ensure!(
        old == Some((true, None)) || matches!(new, Some((_, Some(_)))),
        "unpaused or stale controller"
    );
    ensure!(
        remote == next || (paused && step == Step::Stage),
        "pause the source first"
    );
    ensure!(
        remote == from || new.is_some(),
        "missing controller transfer"
    );
    if remote == from {
        ensure!(
            new.as_ref().is_none_or(|v| v.0),
            "controller already active"
        );
    }
    if !paused {
        ensure!(
            step == Step::Resume && remote == next,
            "writer already resumed"
        );
    }
    if old.is_some() && from.executor == Executor::Legacy {
        prepare(path, from)?;
    }
    ledger.drained()?;
    let (mut at, mut rows) = postgres::read(&mut pg)?;
    if from.executor == Executor::Legacy {
        let (mark, tables) = Mirror::open(path)?
            .tables(&Table::ALL)?
            .context("mirror missing")?;
        let copied: Rows = tables
            .try_into()
            .map_err(|_| anyhow::anyhow!("mirror incomplete"))?;
        ensure!(
            mark == at && history(&copied)? == history(&rows)?,
            "mirror differs"
        );
        if old.is_some() {
            ledger.load(from, at, &copied)?;
        }
        ensure!(
            ledger.original(at, &rows)? && history(&ledger.images()?)? == history(&rows)?,
            "forward image mismatch"
        );
    } else {
        let expected = postgres::canonical(&mut pg, &ledger.images()?)?;
        if remote == from {
            ensure!(
                ledger.original(at, &rows)?,
                "PostgreSQL changed while Rust owned deploy"
            );
            if history(&rows)? != history(&expected)? {
                postgres::replace(&mut pg)?;
                (at, rows) = postgres::read(&mut pg)?;
            }
        }
        ensure!(
            history(&rows)? == history(&expected)?,
            "reverse image mismatch"
        );
    }
    ledger.drained()?;
    let apps = projection::registry(&rows[0], &rows[1], &rows[2])?;
    let current = host.witness(&ledger, at, &apps, history(&rows)?);
    let handoff = Handoff::review(from, &current)?;
    let checkpoint = handoff.checkpoint();
    if let Some((_, Some(local))) = &new {
        ensure!(local == &checkpoint, "controller changed since preparation");
    }
    if remote == next {
        ensure!(
            proof == postgres::hex(checkpoint),
            "PostgreSQL checkpoint changed"
        );
    }
    match step {
        Step::Stage => {
            if old.is_some() {
                handoff.transfer(&mut store, from, &current, &current)?;
            }
            if remote == from {
                postgres::advance(&mut pg, next, checkpoint)?;
            }
            postgres::commit(&mut pg)?;
        }
        Step::Resume => {
            let (local_paused, _) = new.context("not staged")?;
            // Resume the inactive side first. If we lose an acknowledgement,
            // it still cannot start work. The active side opens last.
            if next.executor == Executor::Legacy && local_paused {
                handoff.resume(&mut store, next, &current)?;
            }
            postgres::resume(&mut pg, next, checkpoint)?;
            postgres::commit(&mut pg)?;
            if next.executor == Executor::Rust && local_paused {
                handoff.resume(&mut store, next, &current)?;
            }
        }
    }
    Ok(next)
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod reconcile_tests {
    use super::*;
    use std::collections::VecDeque;

    /// Answers scripted lines and keeps every command it was sent.
    struct Script(Vec<String>, VecDeque<&'static str>);
    impl Session for &mut Script {
        fn send(&mut self, command: &str) -> Result<()> {
            self.0.push(command.into());
            Ok(())
        }
        fn line(&mut self) -> Result<String> {
            self.1.pop_front().map(Into::into).context("psql closed")
        }
    }
    const FROM: Fence = Fence {
        family: "deploy",
        epoch: "deploy-6.8.4-20261219",
        executor: Executor::Legacy,
        generation: 1,
    };
    const TOKEN: &str = "338e7775-6920-4863-b90d-187ccbfae2ed";
    fn evidence() -> String {
        "ab".repeat(32)
    }

    #[test]
    fn settles_only_the_named_row_through_reconcile_node_and_commits() {
        let mut pg = Script(vec![], ["legacy:1", "", "done"].into());
        reconcile(&mut pg, FROM, "effect.apply", TOKEN, &evidence()).unwrap();
        assert!(pg.0[0].contains("SET LOCAL ROLE daedalus_deploy_transfer"));
        assert!(pg.0[0].contains("FOR UPDATE"));
        assert_eq!(
            pg.0[1],
            format!(
                "SELECT deploy_history.reconcile_node(1,'effect.apply','{TOKEN}'::uuid,'{}');",
                evidence()
            )
        );
        assert!(pg.0[2].starts_with("COMMIT;"));
        assert!(pg.0.iter().all(|c| !c.contains("DELETE")));
    }

    #[test]
    fn a_stale_owner_or_refusal_never_commits() {
        let mut pg = Script(vec![], ["rust:2"].into());
        assert!(reconcile(&mut pg, FROM, "effect.apply", TOKEN, &evidence()).is_err());
        assert_eq!(pg.0.len(), 1);
        // reconcile_node raised: psql stops, the transaction is lost.
        let mut pg = Script(vec![], ["legacy:1"].into());
        assert!(reconcile(&mut pg, FROM, "effect.apply", TOKEN, &evidence()).is_err());
        assert!(pg.0.iter().all(|c| !c.starts_with("COMMIT")));
    }

    #[test]
    fn only_well_formed_arguments_reach_sql() {
        let e = evidence();
        let (upper_token, upper_e) = (TOKEN.to_uppercase(), e.to_uppercase());
        for (kind, token, evidence) in [
            ("effect.apply'); DROP", TOKEN, e.as_str()),
            ("Effect.apply", TOKEN, e.as_str()),
            ("", TOKEN, e.as_str()),
            (
                "effect.apply",
                "338e7775692048634b90d187ccbfae2ed000",
                e.as_str(),
            ),
            ("effect.apply", upper_token.as_str(), e.as_str()),
            ("effect.apply", TOKEN, &e[..63]),
            ("effect.apply", TOKEN, upper_e.as_str()),
        ] {
            let mut pg = Script(vec![], ["legacy:1", "", "done"].into());
            assert!(reconcile(&mut pg, FROM, kind, token, evidence).is_err());
            assert!(pg.0.is_empty());
        }
    }

    #[test]
    fn the_review_lists_rows_and_changes_nothing() {
        let row =
            "338e7775-6920-4863-b90d-187ccbfae2ed|1|effect.apply|2026-12-19 17:16:39.805786+00";
        let mut pg = Script(vec![], ["legacy:1", row, "end", "done"].into());
        assert_eq!(activity(&mut pg, FROM).unwrap(), [row]);
        assert!(pg.0.last().unwrap().starts_with("ROLLBACK;"));
        assert!(pg
            .0
            .iter()
            .all(|c| !c.contains("reconcile_node") && !c.starts_with("COMMIT")));
    }
}
