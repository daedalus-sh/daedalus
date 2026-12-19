//! Pipe-only protocol to `app/drizzle/0037_mcp_token_handoff.sql`'s
//! functions (enrollment/transfer/postgres.rs's shape). Rows never reach
//! argv, a log, a shell or a file; dropping an unfinished session aborts
//! its transaction.
use super::*;
use std::{
    io::{BufRead, BufReader, Read, Write},
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
};
pub(super) struct Postgres {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    epoch: String,
}
impl Drop for Postgres {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// `epoch` is spliced into SQL: letters, digits and `-` only.
pub(super) fn valid_epoch(epoch: &str) -> bool {
    !epoch.is_empty()
        && epoch.len() <= 256
        && epoch
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// One row of a snapshot, times in microseconds.
#[derive(serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Image {
    id: String,
    label: String,
    scope: String,
    token_hash: String,
    created_at: i64,
    last_used_at: Option<i64>,
    revoked_at: Option<i64>,
}
pub(super) fn parse(bytes: &[u8]) -> Result<Vec<Token>> {
    let rows: Vec<Image> = serde_json::from_slice(bytes).context("invalid MCP token snapshot")?;
    Ok(rows
        .into_iter()
        .map(|r| Token {
            id: r.id,
            label: r.label,
            scope: r.scope,
            token_hash: r.token_hash,
            created_at: r.created_at,
            last_used_at: r.last_used_at,
            revoked_at: r.revoked_at,
        })
        .collect())
}
/// The rows the way back writes, as one JSON literal safe to splice into a
/// dollar-free, quote-free statement.
pub(super) fn plan(rows: &[Token]) -> Result<String> {
    let images: Vec<Image> = rows
        .iter()
        .map(|r| Image {
            id: r.id.clone(),
            label: r.label.clone(),
            scope: r.scope.clone(),
            token_hash: r.token_hash.clone(),
            created_at: r.created_at,
            last_used_at: r.last_used_at,
            revoked_at: r.revoked_at,
        })
        .collect();
    let json = serde_json::to_string(&images)?;
    // A label is free text: base64 keeps every byte out of SQL's grammar.
    use base64::{engine::general_purpose::STANDARD, Engine};
    Ok(STANDARD.encode(json))
}

impl Postgres {
    pub(super) fn open(bin: &Path, dsn: &str, pass: &Path, epoch: &str) -> Result<Self> {
        ensure!(
            bin.is_absolute() && pass.is_absolute() && valid_epoch(epoch),
            "invalid handoff settings"
        );
        let mut child = Command::new(bin)
            .env_clear()
            .env("PGPASSFILE", pass)
            .args(["-X", "-qAt", "-w", "-v", "ON_ERROR_STOP=1", "-d", dsn])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let input = child.stdin.take().context("missing psql input")?;
        let output = BufReader::new(child.stdout.take().context("missing psql output")?);
        let mut db = Self {
            child,
            input,
            output,
            epoch: epoch.to_owned(),
        };
        db.ack("SET statement_timeout='15s'; SET lock_timeout='3s'; SET idle_in_transaction_session_timeout='30s'; SET search_path=pg_catalog,pg_temp; SET standard_conforming_strings=on;")?;
        Ok(db)
    }
    fn one(&mut self, query: &str) -> Result<Vec<u8>> {
        writeln!(self.input, "{query}")?;
        self.input.flush()?;
        let mut out = vec![];
        self.output
            .by_ref()
            .take(8 * 1024 * 1024 + 1)
            .read_until(b'\n', &mut out)?;
        ensure!(
            out.pop() == Some(b'\n'),
            "missing or oversized handoff answer"
        );
        Ok(out)
    }
    fn ack(&mut self, sql: &str) -> Result<()> {
        ensure!(
            self.one(&format!("{sql} SELECT 'done';"))? == b"done",
            "missing handoff acknowledgment"
        );
        Ok(())
    }
    fn raw_state(&mut self) -> Result<String> {
        let bytes = self.one(&format!(
            "SELECT mcp_token_handoff.state('{}');",
            self.epoch
        ))?;
        Ok(String::from_utf8(bytes)?)
    }
    pub(super) fn state(&mut self) -> Result<String> {
        Ok(self
            .raw_state()?
            .split(':')
            .next()
            .unwrap_or_default()
            .to_string())
    }
    pub(super) fn attempt(&mut self) -> Result<String> {
        let state = self.raw_state()?;
        let (_, id) = state.split_once(':').context("no active attempt")?;
        ensure!(
            id.len() == 36 && id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-'),
            "invalid attempt"
        );
        Ok(id.into())
    }
    pub(super) fn pause(&mut self) -> Result<()> {
        self.ack(&format!(
            "DO $$ BEGIN PERFORM mcp_token_handoff.pause('{}'); END $$;",
            self.epoch
        ))
    }
    pub(super) fn snapshot(&mut self, state: &str) -> Result<Vec<Token>> {
        ensure!(
            matches!(state, "paused" | "rust" | "returning"),
            "wrong handoff state"
        );
        let bytes = self.one(&format!(
            "SELECT mcp_token_handoff.snapshot('{}','{state}');",
            self.epoch
        ))?;
        parse(&bytes)
    }
    /// Opens the transaction `commit` ends: the caller compares a snapshot
    /// in between and commits only a match.
    pub(super) fn reconcile(&mut self, rows: &[Token]) -> Result<()> {
        let plan = plan(rows)?;
        ensure!(
            plan.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"+/=".contains(&b)),
            "invalid return plan"
        );
        self.ack(&format!(
            "BEGIN; DO $$ BEGIN PERFORM mcp_token_handoff.reconcile('{}','{plan}'); END $$;",
            self.epoch
        ))
    }
    pub(super) fn commit(&mut self) -> Result<()> {
        self.ack("COMMIT;")
    }
    pub(super) fn activate(&mut self, target: &str) -> Result<()> {
        ensure!(
            target == "legacy"
                || (target.starts_with("abort:") || target.starts_with("rust:"))
                    && target
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-:".contains(&b)),
            "invalid target"
        );
        self.ack(&format!(
            "DO $$ BEGIN PERFORM mcp_token_handoff.activate('{}','{target}'); END $$;",
            self.epoch
        ))
    }
}
