//! Pipe-only protocol. Never pass rows to argv, logs, a shell or a file.
//! Dropping an unfinished session aborts the current transaction.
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
impl Postgres {
    pub(super) fn open(bin: &Path, dsn: &str, pass: &Path, epoch: &str) -> Result<Self> {
        ensure!(
            bin.is_absolute()
                && pass.is_absolute()
                && !epoch.is_empty()
                && epoch.len() <= 256
                && epoch
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-'),
            "invalid transfer settings"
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
            "missing or oversized transfer answer"
        );
        Ok(out)
    }
    fn ack(&mut self, sql: &str) -> Result<()> {
        ensure!(
            self.one(&format!("{sql} SELECT 'done';"))? == b"done",
            "missing transfer acknowledgment"
        );
        Ok(())
    }
    fn raw_state(&mut self) -> Result<String> {
        let bytes = self.one(&format!(
            "SELECT enrollment_handoff.state('{}');",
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
        let (_, id) = state.split_once(':').context("no active trial")?;
        ensure!(
            id.len() == 36 && id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-'),
            "invalid attempt"
        );
        Ok(id.into())
    }
    pub(super) fn pause(&mut self) -> Result<()> {
        self.ack(&format!(
            "DO $$ BEGIN PERFORM enrollment_handoff.pause('{}'); END $$;",
            self.epoch
        ))
    }
    pub(super) fn snapshot(&mut self, state: &str) -> Result<Snapshot> {
        ensure!(
            matches!(state, "paused" | "rust" | "returning"),
            "wrong transfer state"
        );
        Snapshot::parse(&self.one(&format!(
            "SELECT enrollment_handoff.snapshot('{}','{state}');",
            self.epoch
        ))?)
    }
    pub(super) fn reconcile(&mut self, plan: &ReturnPlan) -> Result<()> {
        let json = serde_json::to_string(plan)?;
        ensure!(
            !json.contains(['\'', '\\', '$', '\n', '\r']),
            "invalid return plan"
        );
        self.ack(&format!("BEGIN; DO $$ BEGIN PERFORM enrollment_handoff.reconcile('{}','{json}'::jsonb); END $$;",self.epoch))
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
            "DO $$ BEGIN PERFORM enrollment_handoff.activate('{}','{target}'); END $$;",
            self.epoch
        ))
    }
}
