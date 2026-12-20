//! MCP token ownership. While Node owns the family (`Executor::Legacy`) the
//! store only compares: the caller holds the legacy writer barrier across
//! both reads, comparison and resume (the Postgres gate of
//! `app/drizzle/0037_mcp_token_handoff.sql`, which also stops use stamps). A
//! SQLite pause alone cannot stop a Postgres writer. After the transfer
//! (wave 6.9.4, `controller/mcp_handoff.rs`) the store alone authenticates,
//! issues, revokes and stamps, and the witness beside it keeps revocations
//! across a restored store. The gateway principal is never in these rows.
use super::*;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

pub const FAMILY: &str = "mcp_tokens";
// host/mcp/http.ts uses the same scope at exactly these doors. Include this
// interpretation in the checkpoint, independent of future catalog additions.
const DOORS: &[u8] = b"mcp_tokens/v1\0/mcp\0/mcp/league\0/mcp/aoe\0";

/// A Postgres mcp_tokens record. All times are Unix microseconds. Deliberately
/// neither Debug nor Serialize. The only credential field is lowercase SHA-256 hex.
pub struct Token {
    pub id: String,
    pub label: String,
    pub scope: String,
    pub token_hash: String,
    pub created_at: i64,
    pub last_used_at: Option<i64>,
    pub revoked_at: Option<i64>,
}

pub struct Owner {
    pub executor: Executor,
    pub generation: i64,
    pub paused: bool,
    pub handed: bool,
}

fn hex(c: u8) -> bool {
    c.is_ascii_digit() || matches!(c, b'a'..=b'f')
}

fn validate(row: &Token) -> Result<()> {
    ensure!(
        row.id.len() == 36
            && row.id.bytes().enumerate().all(|(i, c)| {
                if matches!(i, 8 | 13 | 18 | 23) {
                    c == b'-'
                } else {
                    hex(c)
                }
            })
            && row.token_hash.len() == 64
            && row.token_hash.bytes().all(hex)
            && matches!(row.scope.as_str(), "read" | "write")
            && !row.label.is_empty()
            && row.label.encode_utf16().count() <= 64
            && !row.label.contains('\0'),
        "invalid MCP token record"
    );
    Ok(())
}

/// Row order is immaterial. Neither this comparison value nor individual
/// digests belong in operator output.
pub fn checkpoint(rows: &[Token]) -> Result<[u8; 32]> {
    let mut ordered = BTreeMap::new();
    let mut hashes = BTreeSet::new();
    for row in rows {
        validate(row)?;
        ensure!(
            ordered.insert(&row.id, row).is_none() && hashes.insert(&row.token_hash),
            "duplicate MCP token"
        );
    }
    let mut sum = Sha256::new();
    sum.update(DOORS);
    for row in ordered.values() {
        for field in [&row.id, &row.label, &row.scope, &row.token_hash] {
            sum.update((field.len() as u64).to_be_bytes());
            sum.update(field.as_bytes());
        }
        sum.update(row.created_at.to_be_bytes());
        for time in [row.last_used_at, row.revoked_at] {
            sum.update([u8::from(time.is_some())]);
            if let Some(time) = time {
                sum.update(time.to_be_bytes());
            }
        }
    }
    Ok(sum.finalize().into())
}

fn paused(db: &Connection, f: Fence) -> Result<Option<Vec<u8>>> {
    ensure!(
        f.family == FAMILY && f.executor == Executor::Legacy,
        "expected legacy MCP owner"
    );
    require(db, f, true)?;
    ensure!(
        !db.query_row(
            "SELECT EXISTS(SELECT 1 FROM runs WHERE family=? AND state IN ('pending','uncertain'))",
            [FAMILY],
            |r| r.get::<_, bool>(0)
        )?,
        "drain MCP token work first"
    );
    Ok(db.query_row(
        "SELECT checkpoint FROM owners WHERE family=?",
        [FAMILY],
        |r| r.get(0),
    )?)
}

fn schema(db: &Connection, install: bool) -> Result<()> {
    let version: Option<i64> = db.query_row(
        "SELECT max(version) FROM migrations WHERE area=?",
        [FAMILY],
        |r| r.get(0),
    )?;
    match version {
        None if install => db.execute_batch(
            "CREATE TABLE mcp_tokens(
                id TEXT PRIMARY KEY,
                label TEXT NOT NULL,
                scope TEXT NOT NULL CHECK(scope IN ('read','write')),
                token_hash TEXT NOT NULL UNIQUE CHECK(length(token_hash)=64 AND token_hash NOT GLOB '*[^0-9a-f]*'),
                created_at INTEGER NOT NULL,
                last_used_at INTEGER,
                revoked_at INTEGER
            ) STRICT;
            INSERT INTO migrations(area,version) VALUES('mcp_tokens',1);"
        )?,
        Some(1) => (),
        _ => anyhow::bail!("missing or incompatible MCP token schema"),
    }
    Ok(())
}

fn readback(db: &Connection, expected: [u8; 32]) -> Result<[u8; 32]> {
    let mut stmt = db.prepare(
        "SELECT id,label,scope,token_hash,created_at,last_used_at,revoked_at FROM mcp_tokens",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok(Token {
                id: r.get(0)?,
                label: r.get(1)?,
                scope: r.get(2)?,
                token_hash: r.get(3)?,
                created_at: r.get(4)?,
                last_used_at: r.get(5)?,
                revoked_at: r.get(6)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let actual = checkpoint(&rows)?;
    ensure!(expected == actual, "MCP token checkpoint mismatch");
    Ok(actual)
}

impl Store {
    /// Supply the epoch independently of this store, including after a restart.
    pub fn mcp_owner(&self, epoch: &str) -> Result<Option<Owner>> {
        let tx = self.0.unchecked_transaction()?;
        let version: Option<i64> = tx.query_row(
            "SELECT max(version) FROM migrations WHERE area='ownership'",
            [],
            |r| r.get(0),
        )?;
        let installed = tx.table_exists(None, FAMILY)?;
        if installed {
            schema(&tx, false)?;
        }
        if version.is_none() {
            ensure!(
                !installed && !tx.table_exists(None, "owners")?,
                "missing ownership migration"
            );
            return Ok(None);
        }
        ensure!(version == Some(3), "incompatible ownership schema");
        let owner = tx
            .query_row(
                "SELECT generation,paused,checkpoint IS NOT NULL,executor FROM owners WHERE family=?",
                [FAMILY],
                |r| {
                    Ok(Owner {
                        executor: match r.get::<_, String>(3)?.as_str() {
                            "rust" => Executor::Rust,
                            _ => Executor::Legacy,
                        },
                        generation: r.get(0)?,
                        paused: r.get(1)?,
                        handed: r.get(2)?,
                    })
                },
            )
            .optional()?;
        ensure!(!installed || owner.is_some(), "missing MCP token owner");
        if let Some(o) = &owner {
            ensure!(installed || o.generation == 1, "missing MCP token replica");
            require(
                &tx,
                Fence {
                    family: FAMILY,
                    epoch,
                    executor: o.executor,
                    generation: o.generation,
                },
                o.paused,
            )?;
        }
        Ok(owner)
    }

    /// Import all rows, including revoked ones. Node can append rows and
    /// re-stamp usage or revocation. It cannot delete, rebind or un-revoke.
    /// Readback catches a missing source row and rolls the whole import back.
    pub fn import_mcp_tokens(&mut self, f: Fence, rows: &[Token]) -> Result<[u8; 32]> {
        let expected = checkpoint(rows)?;
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        ensure!(paused(&tx, f)?.is_none(), "MCP checkpoint already handed");
        schema(&tx, f.generation == 1)?;
        {
            let mut insert = tx.prepare(
                "INSERT INTO mcp_tokens(id,label,scope,token_hash,created_at,last_used_at,revoked_at)
                 VALUES(?,?,?,?,?,?,?) ON CONFLICT(id) DO UPDATE SET
                 last_used_at=excluded.last_used_at, revoked_at=excluded.revoked_at
                 WHERE label=excluded.label AND scope=excluded.scope AND token_hash=excluded.token_hash
                 AND created_at=excluded.created_at AND (revoked_at IS NULL OR excluded.revoked_at IS NOT NULL)"
            )?;
            for row in rows {
                ensure!(
                    insert.execute(params![
                        row.id,
                        row.label,
                        row.scope,
                        row.token_hash,
                        row.created_at,
                        row.last_used_at,
                        row.revoked_at
                    ])? == 1,
                    "MCP token identity or revocation conflict"
                );
            }
        }
        let actual = readback(&tx, expected)?;
        tx.commit()?;
        Ok(actual)
    }

    /// Compare a fresh legacy snapshot while paused. After transfer also
    /// require the durable checkpoint to agree before resuming Legacy.
    pub fn verify_mcp_tokens(&self, f: Fence, rows: &[Token]) -> Result<[u8; 32]> {
        let tx = self.0.unchecked_transaction()?;
        let handed = paused(&tx, f)?;
        schema(&tx, false)?;
        let sum = readback(&tx, checkpoint(rows)?)?;
        if let Some(value) = handed {
            ensure!(value == sum, "MCP handoff checkpoint mismatch");
        }
        Ok(sum)
    }
}

// ── active authority (wave 6.9.4) ───────────────────────────────────────────
// Once transferred, Rust alone authenticates, issues, revokes and stamps.
// Every call names the reviewed fence; a paused or stale owner refuses.
// The gateway's principal is never a row here either.

/// What a presented token proved. Neither Debug nor Serialize.
pub struct Identity {
    pub id: String,
    pub label: String,
    pub scope: String,
}

/// Who authenticates MCP tokens under one recovery epoch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Authority {
    /// Never enrolled, or enrolled and never moved: no table token is known
    /// (the app authenticated here until 6.9.5; `access mcp init` moves an
    /// empty family to Rust).
    Legacy,
    /// A handoff is under way: nobody authenticates.
    Paused,
    /// The store authenticates, at this generation.
    Rust(i64),
}

fn fenced(db: &Connection, f: Fence, paused: bool) -> Result<()> {
    ensure!(
        f.family == FAMILY && f.executor == Executor::Rust,
        "expected Rust MCP owner"
    );
    require(db, f, paused)?;
    schema(db, false)
}

fn rows(db: &Connection, order: &str) -> Result<Vec<Token>> {
    let mut stmt = db.prepare(&format!(
        "SELECT id,label,scope,token_hash,created_at,last_used_at,revoked_at FROM mcp_tokens {order}"
    ))?;
    let rows = stmt
        .query_map([], |r| {
            Ok(Token {
                id: r.get(0)?,
                label: r.get(1)?,
                scope: r.get(2)?,
                token_hash: r.get(3)?,
                created_at: r.get(4)?,
                last_used_at: r.get(5)?,
                revoked_at: r.get(6)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

impl Store {
    /// The owner under `epoch`, as the door decides by it. A different
    /// epoch, or a replica without its owner, is an error: fail closed.
    pub fn mcp_authority(&self, epoch: &str) -> Result<Authority> {
        Ok(match self.mcp_owner(epoch)? {
            None => Authority::Legacy,
            Some(o) if o.paused => Authority::Paused,
            Some(o) if o.executor == Executor::Rust => Authority::Rust(o.generation),
            Some(_) => Authority::Legacy,
        })
    }

    /// The live row behind `digest` (lowercase SHA-256 hex), or None for an
    /// unknown or revoked one. Reads only.
    pub fn mcp_identify(&self, f: Fence, digest: &str) -> Result<Option<Identity>> {
        let tx = self.0.unchecked_transaction()?;
        fenced(&tx, f, false)?;
        if digest.len() != 64 || !digest.bytes().all(hex) {
            return Ok(None);
        }
        Ok(tx
            .query_row(
                "SELECT id,label,scope FROM mcp_tokens WHERE token_hash=? AND revoked_at IS NULL",
                [digest],
                |r| {
                    Ok(Identity {
                        id: r.get(0)?,
                        label: r.get(1)?,
                        scope: r.get(2)?,
                    })
                },
            )
            .optional()?)
    }

    /// Record a use. Only a live row under the current owner is stamped.
    pub fn mcp_stamp(&mut self, f: Fence, id: &str, now: i64) -> Result<()> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        fenced(&tx, f, false)?;
        tx.execute(
            "UPDATE mcp_tokens SET last_used_at=? WHERE id=? AND revoked_at IS NULL",
            params![now, id],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Every row, newest first, revoked ones included.
    pub fn mcp_list(&self, f: Fence) -> Result<Vec<Token>> {
        let tx = self.0.unchecked_transaction()?;
        fenced(&tx, f, false)?;
        rows(&tx, "ORDER BY created_at DESC, id DESC")
    }

    /// Store a freshly minted token: its digest only.
    pub fn mcp_mint(&mut self, f: Fence, row: &Token) -> Result<()> {
        validate(row)?;
        ensure!(
            row.last_used_at.is_none() && row.revoked_at.is_none(),
            "a new token is unused and live"
        );
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        fenced(&tx, f, false)?;
        tx.execute(
            "INSERT INTO mcp_tokens(id,label,scope,token_hash,created_at) VALUES(?,?,?,?,?)",
            params![row.id, row.label, row.scope, row.token_hash, row.created_at],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Revoke: true when the id named a row. A second call re-stamps the
    /// time, as Node's does; the token stays refused either way.
    pub fn mcp_revoke(&mut self, f: Fence, id: &str, now: i64) -> Result<bool> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        fenced(&tx, f, false)?;
        let n = tx.execute(
            "UPDATE mcp_tokens SET revoked_at=? WHERE id=?",
            params![now, id],
        )?;
        tx.commit()?;
        Ok(n == 1)
    }

    /// The rows a paused Rust owner hands back, with their checkpoint.
    pub fn mcp_export(&self, f: Fence) -> Result<(Vec<Token>, [u8; 32])> {
        let tx = self.0.unchecked_transaction()?;
        fenced(&tx, f, true)?;
        ensure!(
            !tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM runs WHERE family=? AND state IN ('pending','uncertain'))",
                [FAMILY],
                |r| r.get::<_, bool>(0)
            )?,
            "drain MCP token work first"
        );
        let all = rows(&tx, "")?;
        let sum = checkpoint(&all)?;
        Ok((all, sum))
    }

    /// The checkpoint of the rows as they stand, for any owner.
    pub fn mcp_checkpoint(&self) -> Result<[u8; 32]> {
        let tx = self.0.unchecked_transaction()?;
        schema(&tx, false)?;
        checkpoint(&rows(&tx, "")?)
    }

    /// The ids of every revoked row: what a fresh witness is sealed from.
    pub fn mcp_revoked(&self) -> Result<Vec<String>> {
        let tx = self.0.unchecked_transaction()?;
        schema(&tx, false)?;
        Ok(rows(&tx, "WHERE revoked_at IS NOT NULL")?
            .into_iter()
            .map(|r| r.id)
            .collect())
    }
}

pub mod witness;

/// Exercise the handoff in memory only, without installing a live replica.
pub fn trial(first: &[Token], second: &[Token]) -> Result<()> {
    let mut store = Store(Connection::open_in_memory()?);
    store.0.execute_batch(
        "PRAGMA temp_store=MEMORY; PRAGMA foreign_keys=ON;
        CREATE TABLE migrations(area TEXT,version INTEGER,PRIMARY KEY(area,version))",
    )?;
    let f = Fence {
        family: FAMILY,
        epoch: "trial",
        executor: Executor::Legacy,
        generation: 1,
    };
    store.enroll_family(f)?;
    store.pause(f)?;
    let replica = store.import_mcp_tokens(f, first)?;
    let source = checkpoint(second)?;
    store.verify_mcp_tokens(f, second)?;
    let next = store.transfer(f, Executor::Legacy, &source, &replica)?;
    let verified = store.verify_mcp_tokens(next, second)?;
    store.resume(next, &verified)
}

#[cfg(test)]
mod tests;
