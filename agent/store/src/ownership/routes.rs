//! 6.3.4, dormant: the one route writer's bookkeeping. Which machine serves
//! an alias is policy, in the registry; what the store adds is the binding
//! revision every route effect carries, the actual target last read from
//! the gateway, and one lease per provider.
//!
//! - A move names the revision it was decided against. Of two operators
//!   moving one alias, one wins; the other is refused, not merged.
//! - An observation for any revision but the current one is stale and
//!   changes nothing, so a late report or acknowledgement cannot resurrect
//!   a withdrawn target.
//! - A provider works on one route at a time. While an effect is in doubt
//!   its lease holds, so a slow or unreachable provider is never replayed
//!   and its work never spills to another machine.
//! - A restored configuration is compared, never applied: each binding is
//!   kept, superseded, unauthorized or new, and an Apply then moves only
//!   through `bind_route` against the live revision.
use super::machines::{installed, FAMILY};
use super::*;

pub(super) const VERSION: i64 = 2;

pub(super) fn schema(tx: &Connection) -> Result<()> {
    let v: Option<i64> = tx.query_row(
        "SELECT max(version) FROM migrations WHERE area='machines'",
        [],
        |r| r.get(0),
    )?;
    if v == Some(1) {
        tx.execute_batch(
            "CREATE TABLE routes(
       alias TEXT PRIMARY KEY,
       gateway TEXT NOT NULL,
       node TEXT,
       model TEXT,
       revision INTEGER NOT NULL CHECK(revision>0),
       CHECK((node IS NULL)=(model IS NULL))
     ) STRICT;
     CREATE TABLE route_observed(
       alias TEXT PRIMARY KEY REFERENCES routes(alias),
       revision INTEGER NOT NULL,
       node TEXT,
       model TEXT,
       binding INTEGER,
       at TEXT NOT NULL
     ) STRICT;
     CREATE TABLE route_leases(
       node TEXT PRIMARY KEY,
       alias TEXT NOT NULL,
       revision INTEGER NOT NULL,
       step TEXT NOT NULL,
       run INTEGER NOT NULL REFERENCES runs(id)
     ) STRICT;
     INSERT INTO migrations(area,version) VALUES('machines',2);",
        )?;
    }
    Ok(())
}

/// Which machine serves an alias, at which revision. `target` None is a
/// withdrawal, strictly newer than the routes it removes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Binding {
    pub alias: String,
    pub gateway: String,
    pub target: Option<(String, String)>,
    pub revision: i64,
}

/// The gateway's stable alias as last read: which machine and model it
/// pointed at, under which binding revision, when.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Observed {
    pub revision: i64,
    pub actual: Option<(String, String, i64)>,
    pub at: String,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Recorded {
    Current,
    /// For a revision the alias has moved past: nothing recorded.
    Stale {
        current: i64,
    },
}

/// One provider's lease: the effect it is working on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lease {
    pub alias: String,
    pub revision: i64,
    pub step: String,
    pub run: i64,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Verdict {
    /// The live binding is this one.
    Same,
    /// The live revision is newer (a later move or a withdrawal): the
    /// restored binding is not applied.
    Superseded,
    /// It names a machine the registry does not hold approved.
    Unauthorized,
    /// No live binding: Apply would create it.
    New,
    /// Live, and absent from the restored document: kept, since a missing
    /// document is never a withdrawal.
    Kept,
}

fn binding(r: &rusqlite::Row) -> rusqlite::Result<Binding> {
    let node: Option<String> = r.get(2)?;
    let model: Option<String> = r.get(3)?;
    Ok(Binding {
        alias: r.get(0)?,
        gateway: r.get(1)?,
        target: node.zip(model),
        revision: r.get(4)?,
    })
}

fn approved(db: &Connection, node: &str) -> Result<bool> {
    Ok(db
        .query_row(
            "SELECT json_extract(image,'$.state') FROM machines WHERE id=?",
            [node],
            |r| r.get::<_, Option<String>>(0),
        )
        .optional()?
        .flatten()
        .as_deref()
        == Some("approved"))
}

fn rust_owner(f: Fence) -> Result<()> {
    ensure!(
        f.family == FAMILY && f.executor == Executor::Rust,
        "only the Rust owner writes routes"
    );
    Ok(())
}

/// A run of this owner that has not settled.
fn open_run(db: &Connection, f: Fence, run: i64) -> Result<()> {
    ensure!(
        db.query_row(
            "SELECT count(*) FROM runs WHERE id=? AND family=? AND generation=? AND state IN ('pending','uncertain')",
            params![run, f.family, f.generation],
            |r| r.get::<_, i64>(0)
        )? == 1,
        "not an open run of this owner"
    );
    Ok(())
}

impl Store {
    /// Every binding, by alias.
    pub fn routes(&self) -> Result<Vec<Binding>> {
        let tx = self.0.unchecked_transaction()?;
        installed(&tx)?;
        let mut stmt =
            tx.prepare("SELECT alias,gateway,node,model,revision FROM routes ORDER BY alias")?;
        let rows = stmt.query_map([], binding)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn route(&self, alias: &str) -> Result<Option<Binding>> {
        let tx = self.0.unchecked_transaction()?;
        installed(&tx)?;
        Ok(tx
            .query_row(
                "SELECT alias,gateway,node,model,revision FROM routes WHERE alias=?",
                [alias],
                binding,
            )
            .optional()?)
    }

    /// Move an alias (or withdraw it), decided against revision `expected`
    /// (0: the alias is new). Refused if another move landed first, or if
    /// the target is not an approved machine: never route to a machine the
    /// registry has not enrolled. Answers the new revision.
    pub fn bind_route(
        &mut self,
        f: Fence,
        run: i64,
        alias: &str,
        gateway: &str,
        target: Option<(&str, &str)>,
        expected: i64,
    ) -> Result<i64> {
        rust_owner(f)?;
        ensure!(
            !alias.is_empty() && !gateway.is_empty(),
            "no alias or gateway"
        );
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        require(&tx, f, false)?;
        installed(&tx)?;
        open_run(&tx, f, run)?;
        let live: i64 = tx
            .query_row("SELECT revision FROM routes WHERE alias=?", [alias], |r| {
                r.get(0)
            })
            .optional()?
            .unwrap_or(0);
        ensure!(
            live == expected,
            "{alias} moved at revision {live}, not {expected}: read it again"
        );
        match target {
            Some((node, model)) => {
                ensure!(!model.is_empty(), "no model");
                ensure!(approved(&tx, node)?, "{node} is not an approved machine");
            }
            None => ensure!(live > 0, "nothing to withdraw"),
        }
        let next = live + 1;
        tx.execute(
            "INSERT INTO routes(alias,gateway,node,model,revision) VALUES(?1,?2,?3,?4,?5)
             ON CONFLICT(alias) DO UPDATE SET gateway=?2,node=?3,model=?4,revision=?5",
            params![
                alias,
                gateway,
                target.map(|t| t.0),
                target.map(|t| t.1),
                next
            ],
        )?;
        tx.commit()?;
        Ok(next)
    }

    /// Record what a fresh gateway read showed for `alias` while it was at
    /// `revision`. A read taken before the latest move is stale.
    pub fn observe_route(
        &mut self,
        f: Fence,
        alias: &str,
        revision: i64,
        actual: Option<(&str, &str, i64)>,
        at: &str,
    ) -> Result<Recorded> {
        rust_owner(f)?;
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        require(&tx, f, false)?;
        installed(&tx)?;
        let live: i64 = tx
            .query_row("SELECT revision FROM routes WHERE alias=?", [alias], |r| {
                r.get(0)
            })
            .optional()?
            .context("no such alias")?;
        if live != revision {
            return Ok(Recorded::Stale { current: live });
        }
        tx.execute(
            "INSERT INTO route_observed(alias,revision,node,model,binding,at) VALUES(?1,?2,?3,?4,?5,?6)
             ON CONFLICT(alias) DO UPDATE SET revision=?2,node=?3,model=?4,binding=?5,at=?6",
            params![
                alias,
                revision,
                actual.map(|a| a.0),
                actual.map(|a| a.1),
                actual.map(|a| a.2),
                at
            ],
        )?;
        tx.commit()?;
        Ok(Recorded::Current)
    }

    pub fn route_observed(&self, alias: &str) -> Result<Option<Observed>> {
        let tx = self.0.unchecked_transaction()?;
        installed(&tx)?;
        Ok(tx
            .query_row(
                "SELECT revision,node,model,binding,at FROM route_observed WHERE alias=?",
                [alias],
                |r| {
                    let node: Option<String> = r.get(1)?;
                    let model: Option<String> = r.get(2)?;
                    let binding: Option<i64> = r.get(3)?;
                    Ok(Observed {
                        revision: r.get(0)?,
                        actual: node.zip(model).zip(binding).map(|((n, m), b)| (n, m, b)),
                        at: r.get(4)?,
                    })
                },
            )
            .optional()?)
    }

    /// The provider's lease, if an open run holds it. A lease whose run
    /// settled (applied or cancelled) is free.
    pub fn route_lease(&self, node: &str) -> Result<Option<Lease>> {
        let tx = self.0.unchecked_transaction()?;
        installed(&tx)?;
        Ok(tx
            .query_row(
                "SELECT l.alias,l.revision,l.step,l.run FROM route_leases l JOIN runs r ON r.id=l.run
                 WHERE l.node=? AND r.state IN ('pending','uncertain')",
                [node],
                |r| {
                    Ok(Lease {
                        alias: r.get(0)?,
                        revision: r.get(1)?,
                        step: r.get(2)?,
                        run: r.get(3)?,
                    })
                },
            )
            .optional()?)
    }

    /// Take the provider's lease for one effect of an open run. Refused
    /// while another open run holds it: one route at a time per provider.
    pub fn lease_route(
        &mut self,
        f: Fence,
        run: i64,
        node: &str,
        alias: &str,
        revision: i64,
        step: &str,
    ) -> Result<()> {
        rust_owner(f)?;
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        require(&tx, f, false)?;
        installed(&tx)?;
        open_run(&tx, f, run)?;
        let held: Option<i64> = tx
            .query_row(
                "SELECT l.run FROM route_leases l JOIN runs r ON r.id=l.run
                 WHERE l.node=? AND r.state IN ('pending','uncertain')",
                [node],
                |r| r.get(0),
            )
            .optional()?;
        ensure!(
            held.is_none_or(|h| h == run),
            "{node} is busy with run {}",
            held.unwrap_or(0)
        );
        tx.execute(
            "INSERT INTO route_leases(node,alias,revision,step,run) VALUES(?1,?2,?3,?4,?5)
             ON CONFLICT(node) DO UPDATE SET alias=?2,revision=?3,step=?4,run=?5",
            params![node, alias, revision, step, run],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Compare a restored set of bindings with the live ones. Changes
    /// nothing.
    pub fn route_drift(&self, restored: &[Binding]) -> Result<Vec<(String, Verdict)>> {
        let tx = self.0.unchecked_transaction()?;
        installed(&tx)?;
        let live = {
            let mut stmt =
                tx.prepare("SELECT alias,gateway,node,model,revision FROM routes ORDER BY alias")?;
            let rows = stmt.query_map([], binding)?;
            rows.collect::<rusqlite::Result<Vec<_>>>()?
        };
        let mut out = Vec::new();
        for b in restored {
            let now = live.iter().find(|l| l.alias == b.alias);
            let verdict = match now {
                Some(l) if l == b => Verdict::Same,
                Some(l) if l.revision >= b.revision => Verdict::Superseded,
                _ if b
                    .target
                    .as_ref()
                    .is_some_and(|(node, _)| !approved(&tx, node).unwrap_or(false)) =>
                {
                    Verdict::Unauthorized
                }
                _ => Verdict::New,
            };
            out.push((b.alias.clone(), verdict));
        }
        for l in &live {
            if !restored.iter().any(|b| b.alias == l.alias) {
                out.push((l.alias.clone(), Verdict::Kept));
            }
        }
        Ok(out)
    }
}

impl Store {
    /// Whether `f` is the live, unpaused owner: checked before any read
    /// that leads to an effect, so a fenced-off worker touches nothing.
    pub fn holds(&self, f: Fence) -> Result<()> {
        let tx = self.0.unchecked_transaction()?;
        require(&tx, f, false)
    }
}

impl Store {
    /// The open lease this alias holds on any provider.
    pub fn alias_lease(&self, alias: &str) -> Result<Option<Lease>> {
        let tx = self.0.unchecked_transaction()?;
        installed(&tx)?;
        Ok(tx
            .query_row(
                "SELECT l.alias,l.revision,l.step,l.run FROM route_leases l JOIN runs r ON r.id=l.run
                 WHERE l.alias=? AND r.state IN ('pending','uncertain')",
                [alias],
                |r| {
                    Ok(Lease {
                        alias: r.get(0)?,
                        revision: r.get(1)?,
                        step: r.get(2)?,
                        run: r.get(3)?,
                    })
                },
            )
            .optional()?)
    }
}
