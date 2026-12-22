//! The MCP tokens. The store alone authenticates, issues, revokes and
//! stamps the tokens, and the witness beside it keeps revocations across a
//! restored store. The gateway principal is never in these rows.
use super::*;

pub const FAMILY: &str = "mcp_tokens";

/// One token's record. All times are Unix microseconds. Deliberately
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

/// Every call checks this. A store that never started the family, or holds
/// another version of it, authenticates nothing.
fn installed(db: &Connection) -> Result<()> {
    require(db, FAMILY)?;
    ensure!(
        version(db, FAMILY)? == Some(1),
        "incompatible MCP token schema"
    );
    Ok(())
}

/// What a presented token proved. Neither Debug nor Serialize.
pub struct Identity {
    pub id: String,
    pub label: String,
    pub scope: String,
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
    /// The live row behind `digest` (lowercase SHA-256 hex), or None for an
    /// unknown or revoked one. Reads only.
    pub fn mcp_identify(&self, digest: &str) -> Result<Option<Identity>> {
        let tx = self.0.unchecked_transaction()?;
        installed(&tx)?;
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

    /// Record a use. Only a live row is stamped.
    pub fn mcp_stamp(&mut self, id: &str, now: i64) -> Result<()> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        installed(&tx)?;
        tx.execute(
            "UPDATE mcp_tokens SET last_used_at=? WHERE id=? AND revoked_at IS NULL",
            params![now, id],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Every row, newest first, revoked ones included.
    pub fn mcp_list(&self) -> Result<Vec<Token>> {
        let tx = self.0.unchecked_transaction()?;
        installed(&tx)?;
        rows(&tx, "ORDER BY created_at DESC, id DESC")
    }

    /// Store a freshly minted token: its digest only.
    pub fn mcp_mint(&mut self, row: &Token) -> Result<()> {
        validate(row)?;
        ensure!(
            row.last_used_at.is_none() && row.revoked_at.is_none(),
            "a new token is unused and live"
        );
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        installed(&tx)?;
        tx.execute(
            "INSERT INTO mcp_tokens(id,label,scope,token_hash,created_at) VALUES(?,?,?,?,?)",
            params![row.id, row.label, row.scope, row.token_hash, row.created_at],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Revoke: true when the id named a row. A second call re-stamps the
    /// time; the token stays refused either way.
    pub fn mcp_revoke(&mut self, id: &str, now: i64) -> Result<bool> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        installed(&tx)?;
        let n = tx.execute(
            "UPDATE mcp_tokens SET revoked_at=? WHERE id=?",
            params![now, id],
        )?;
        tx.commit()?;
        Ok(n == 1)
    }

    /// The ids of every revoked row: what a fresh witness is sealed from.
    pub fn mcp_revoked(&self) -> Result<Vec<String>> {
        let tx = self.0.unchecked_transaction()?;
        installed(&tx)?;
        Ok(rows(&tx, "WHERE revoked_at IS NOT NULL")?
            .into_iter()
            .map(|r| r.id)
            .collect())
    }
}

/// The family with no token in it.
#[cfg(any(test, target_os = "linux"))]
pub(super) fn begin(tx: &Connection) -> Result<()> {
    ensure!(!started(tx, FAMILY)?, "the MCP tokens already exist");
    install_runs(tx)?;
    tx.execute_batch(
        "CREATE TABLE mcp_tokens(
                id TEXT PRIMARY KEY,
                label TEXT NOT NULL,
                scope TEXT NOT NULL CHECK(scope IN ('read','write')),
                token_hash TEXT NOT NULL UNIQUE CHECK(length(token_hash)=64 AND token_hash NOT GLOB '*[^0-9a-f]*'),
                created_at INTEGER NOT NULL,
                last_used_at INTEGER,
                revoked_at INTEGER
            ) STRICT;
            INSERT INTO migrations(area,version) VALUES('mcp_tokens',1);",
    )?;
    Ok(())
}

pub mod witness;

#[cfg(test)]
mod tests;
