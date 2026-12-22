//! The route writer's bookkeeping. Which machine serves an alias is decided
//! in site/nodes.json; the store holds the binding the writer follows, the
//! target last read from the gateway under it, and one lease per provider.
//!
//! - The file is adopted by revision: only a newer one moves an alias. A
//!   restored older file, one without the alias, or another target under
//!   the same revision changes nothing and is reported.
//! - An effect or an observation decided under any revision but the current
//!   one is refused, so a late one cannot resurrect a withdrawn target.
//! - A provider works on one route effect at a time, written ahead with its
//!   lease. The lease holds until a read shows whether the effect happened;
//!   the writer settles it (`Store::doubts` leaves these runs alone).
//!
//! `routes.node` and `route_leases.node` hold the provider, `machine/kind`.
use super::machines::{installed, FAMILY};
use super::*;
use daedalus_controller_core::render::nodes::Bindings;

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

/// The gateway the box runs (`routes.gateway`).
const GATEWAY: &str = "litellm";

/// Who serves an alias, `(machine/kind, model)`, at which revision. None is
/// a withdrawal, newer than the routes it removes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bound {
    pub target: Option<(String, String)>,
    pub revision: i64,
}

/// The gateway as last read under `revision`: the target that served the
/// alias, and the binding revision its row was written under.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Observed {
    pub revision: i64,
    pub actual: Option<(String, String, i64)>,
    pub at: String,
}

/// An effect without an answer yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lease {
    pub step: String,
    pub run: i64,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Begun {
    Run(i64),
    /// The alias moved past the revision the effect was decided under.
    Moved,
    /// The provider has an effect in doubt.
    Busy,
}

/// One route effect to begin.
#[derive(Clone, Copy)]
pub struct Effect<'a> {
    pub alias: &'a str,
    pub revision: i64,
    pub provider: &'a str,
    /// What it does, for the read that settles it.
    pub step: &'a str,
    pub key: &'a str,
}

fn bound(db: &Connection, alias: &str) -> Result<Option<Bound>> {
    Ok(db
        .query_row(
            "SELECT node,model,revision FROM routes WHERE alias=?",
            [alias],
            |r| {
                let node: Option<String> = r.get(0)?;
                Ok(Bound {
                    target: node.zip(r.get(1)?),
                    revision: r.get(2)?,
                })
            },
        )
        .optional()?)
}

const OPEN: &str = "SELECT l.step,l.run FROM route_leases l JOIN runs r ON r.id=l.run
     WHERE r.state IN ('pending','uncertain') AND";

impl Store {
    fn routes_tx(&mut self, f: Fence) -> Result<rusqlite::Transaction<'_>> {
        ensure!(
            f.family == FAMILY && f.executor == Executor::Rust,
            "only the Rust owner writes routes"
        );
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        require(&tx, f, false)?;
        installed(&tx)?;
        Ok(tx)
    }

    /// Whether `f` still holds the machines family.
    pub fn holds(&self, f: Fence) -> Result<()> {
        let tx = self.0.unchecked_transaction()?;
        require(&tx, f, false)
    }

    /// Follow the committed bindings. Answers the aliases left as they were
    /// because the file is not the one they follow, with the file's revision
    /// (0: absent) and the one in force.
    pub fn adopt_routes(&mut self, f: Fence, file: &Bindings) -> Result<Vec<(String, i64, i64)>> {
        let tx = self.routes_tx(f)?;
        let mut drift = vec![];
        for (alias, b) in file {
            let new = Bound {
                target: b
                    .machine
                    .as_ref()
                    .map(|m| (format!("{m}/{}", b.kind), b.model.clone())),
                revision: i64::try_from(b.revision)?,
            };
            match bound(&tx, alias)? {
                Some(live) if live == new => {}
                Some(live) if live.revision >= new.revision => {
                    drift.push((alias.clone(), new.revision, live.revision));
                }
                _ => {
                    let (node, model) = new.target.unzip();
                    tx.execute(
                        "INSERT INTO routes(alias,gateway,node,model,revision) VALUES(?1,?2,?3,?4,?5)
                         ON CONFLICT(alias) DO UPDATE SET node=?3,model=?4,revision=?5",
                        params![alias, GATEWAY, node, model, new.revision],
                    )?;
                }
            }
        }
        {
            let mut stmt = tx.prepare("SELECT alias,revision FROM routes ORDER BY alias")?;
            for row in stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get(1)?)))? {
                let (alias, live) = row?;
                if !file.contains_key(&alias) {
                    drift.push((alias, 0, live));
                }
            }
        }
        tx.commit()?;
        Ok(drift)
    }

    /// Every alias with a binding.
    pub fn routes(&self) -> Result<Vec<(String, Bound)>> {
        let tx = self.0.unchecked_transaction()?;
        installed(&tx)?;
        let mut stmt = tx.prepare("SELECT alias FROM routes ORDER BY alias")?;
        let names = stmt
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        names
            .into_iter()
            .filter_map(|a| bound(&tx, &a).transpose().map(|b| Ok((a, b?))))
            .collect()
    }

    pub fn route(&self, alias: &str) -> Result<Option<Bound>> {
        installed(&self.0)?;
        bound(&self.0, alias)
    }

    /// Record what a read under `revision` showed. False, and nothing
    /// recorded, once the alias has moved past it.
    pub fn observe_route(
        &mut self,
        f: Fence,
        alias: &str,
        revision: i64,
        actual: Option<(&str, &str, i64)>,
        at: &str,
    ) -> Result<bool> {
        let tx = self.routes_tx(f)?;
        if bound(&tx, alias)?.is_none_or(|b| b.revision != revision) {
            return Ok(false);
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
        Ok(true)
    }

    pub fn route_observed(&self, alias: &str) -> Result<Option<Observed>> {
        installed(&self.0)?;
        Ok(self
            .0
            .query_row(
                "SELECT revision,node,model,binding,at FROM route_observed WHERE alias=?",
                [alias],
                |r| {
                    let node: Option<String> = r.get(1)?;
                    let actual = node.zip(r.get(2)?).zip(r.get(3)?);
                    Ok(Observed {
                        revision: r.get(0)?,
                        actual: actual.map(|((n, m), b)| (n, m, b)),
                        at: r.get(4)?,
                    })
                },
            )
            .optional()?)
    }

    /// The effect of `alias` still without an answer.
    pub fn route_doubt(&self, alias: &str) -> Result<Option<Lease>> {
        installed(&self.0)?;
        Ok(self
            .0
            .query_row(&format!("{OPEN} l.alias=?"), [alias], |r| {
                Ok(Lease {
                    step: r.get(0)?,
                    run: r.get(1)?,
                })
            })
            .optional()?)
    }

    /// Write one effect ahead: its run, uncertain until observed, and the
    /// provider's lease, in one transaction with the check that the alias is
    /// still at the revision it was decided under.
    pub fn begin_route(&mut self, f: Fence, e: Effect) -> Result<Begun> {
        let tx = self.routes_tx(f)?;
        if bound(&tx, e.alias)?.is_none_or(|b| b.revision != e.revision) {
            return Ok(Begun::Moved);
        }
        let busy = |by: &str, v: &str| {
            tx.query_row(&format!("{OPEN} l.{by}=?"), [v], |_| Ok(()))
                .optional()
        };
        if busy("node", e.provider)?.is_some() || busy("alias", e.alias)?.is_some() {
            return Ok(Begun::Busy);
        }
        let request = Request {
            principal: "route-writer",
            operation: "gateway.route",
            target: &format!("route:{}", e.alias),
            key: e.key,
            intent: &[0; 32],
        };
        let Admission::New(run) = Self::reserve(&tx, f, request)? else {
            anyhow::bail!("a route effect was already sent under this key");
        };
        tx.execute("UPDATE runs SET state='uncertain' WHERE id=?", [run])?;
        tx.execute(
            "INSERT INTO route_leases(node,alias,revision,step,run) VALUES(?1,?2,?3,?4,?5)
             ON CONFLICT(node) DO UPDATE SET alias=?2,revision=?3,step=?4,run=?5",
            params![e.provider, e.alias, e.revision, e.step, run],
        )?;
        tx.commit()?;
        Ok(Begun::Run(run))
    }
}
