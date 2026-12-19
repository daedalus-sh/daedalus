//! The passive copy of the deploy platform's history (wave 6.8.2). Node's
//! six deploy tables stay the authority in PostgreSQL; the capture nix
//! installs beside them (nix/stacks/daedalus/assets/deploy-capture.sql)
//! queues every committed change in commit order, and this thread follows
//! that queue into the controller's store (daedalus-deploy `mirror`), one
//! committed transaction at a time.
//!
//! It never writes to PostgreSQL, and nothing builds, deploys or answers
//! from the copy. After each seed or replacement, and every `VERIFY` when
//! idle, the whole copy is compared with one consistent read of the source,
//! by count and content. What the mirror did goes to a status file, never a
//! row: its position and counters, the last comparison, and after an equal
//! one each table's row count and order-free digest (`mirror::digest`).
//!
//!   DAEDALUS_DEPLOY_PSQL      the psql binary
//!   DAEDALUS_DEPLOY_DSN       libpq's connection string, without password
//!   DAEDALUS_DEPLOY_PASSFILE  the pgpass file
//!   DAEDALUS_DEPLOY_STATUS    the status file
//!   DAEDALUS_CONTROLLER_STORE the store the copy lives in
//!
//! Wave 6.8.5 stops it: `DAEDALUS_DEPLOY_PASSIVE=off`, under the Rust
//! writer only, starts no follower and keeps the door to the Rust ledger.

pub(super) mod handoff;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, RecvTimeoutError};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{bail, ensure, Context, Result};
use daedalus_deploy::mirror::{
    self, Batch, Checkpoint, Mirror, Next, Progress, Snapshot, Source, Table,
};
use daedalus_deploy::projection;

const POLL: Duration = Duration::from_secs(5);
const VERIFY: Duration = Duration::from_secs(3600);
const BACKOFF_MAX: Duration = Duration::from_secs(300);
const READ_TIMEOUT: Duration = Duration::from_secs(60);
const LINE_MAX: u64 = 8 * 1024 * 1024 + 64;
const BURST: usize = 256;

/// The following thread when nix configured one; dropping it stops the
/// thread and waits for it. Held by the controller's doors, never read.
#[allow(dead_code)]
pub(super) struct Held(Option<Follower>);

/// Follow the source into the store when the environment names both. The
/// store must have been opened (validated, or created) by
/// `daedalus_store::Store::open` first: the copy refuses any other file.
pub(super) fn start(store_ready: bool) -> Held {
    // 6.8.5: replication stopped. The Rust ledger alone serves the reads;
    // nothing follows PostgreSQL, which the gate keeps frozen for the way back.
    if let Some(store) = retired() {
        if !store_ready {
            tracing::warn!("deploy reads configured, but the controller store is unavailable");
            return Held(None);
        }
        let owner = ReadOwner::configured();
        if !matches!(owner, ReadOwner::Rust(..)) {
            tracing::error!("deploy replication stopped without the Rust writer: no deploy reads");
            return Held(None);
        }
        let _ = DOOR.set(Arc::new(Door::without_follower(owner, store)));
        tracing::info!("deploy replication stopped: reads come from the Rust ledger alone");
        return Held(None);
    }
    let Some(config) = Config::from_env() else {
        return Held(None);
    };
    if !store_ready {
        tracing::warn!("deploy mirror configured, but the controller store is unavailable");
        return Held(None);
    }
    Held(Some(Follower::start(config)))
}

/// The store, when nix stopped replication (`DAEDALUS_DEPLOY_PASSIVE=off`,
/// `fleet.daedalus.deployMirror.passive = false`). Any other value of the
/// variable keeps the follower, as before.
fn retired() -> Option<PathBuf> {
    let var = |name| std::env::var_os(name);
    retired_in(
        var("DAEDALUS_DEPLOY_PASSIVE"),
        var("DAEDALUS_CONTROLLER_STORE"),
    )
}

fn retired_in(
    passive: Option<std::ffi::OsString>,
    store: Option<std::ffi::OsString>,
) -> Option<PathBuf> {
    (passive?.to_str()? == "off")
        .then(|| store.filter(|s| !s.is_empty()).map(PathBuf::from))
        .flatten()
}

struct Config {
    psql: PathBuf,
    dsn: String,
    passfile: PathBuf,
    status: PathBuf,
    store: PathBuf,
}

impl Config {
    fn from_env() -> Option<Self> {
        let var = |name| std::env::var_os(name).filter(|v| !v.is_empty());
        Some(Self {
            psql: var("DAEDALUS_DEPLOY_PSQL")?.into(),
            dsn: var("DAEDALUS_DEPLOY_DSN")?.into_string().ok()?,
            passfile: var("DAEDALUS_DEPLOY_PASSFILE")?.into(),
            status: var("DAEDALUS_DEPLOY_STATUS")?.into(),
            store: var("DAEDALUS_CONTROLLER_STORE")?.into(),
        })
    }
}

struct Follower {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Follower {
    fn start(config: Config) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stop);
        let door = Arc::new(Door {
            owner: ReadOwner::configured(),
            store: config.store.clone(),
            state: Mutex::new((0, 0)),
            served: Condvar::new(),
            thread: Mutex::new(None),
        });
        let shared = Arc::clone(&door);
        let thread = std::thread::Builder::new()
            .name("deploy-mirror".into())
            .spawn(move || follow(&config, &flag, &shared))
            .map_err(|error| tracing::error!(%error, "deploy mirror thread"))
            .ok();
        if let Some(t) = &thread {
            if let Ok(mut slot) = door.thread.lock() {
                *slot = Some(t.thread().clone());
            }
        }
        let _ = DOOR.set(door);
        Self { stop, thread }
    }
}

impl Drop for Follower {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            thread.thread().unpark();
            let _ = thread.join();
        }
    }
}

#[derive(Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct Status {
    updated_at: u64,
    state: &'static str,
    epoch: Option<String>,
    position: Option<i64>,
    seeded: u64,
    advanced: u64,
    replaced: u64,
    errors: u64,
    last_error: Option<String>,
    verified_at: Option<u64>,
    verified_position: Option<i64>,
    /// `equal`, `different` or `inconclusive` (the source moved meanwhile).
    verified: Option<&'static str>,
    tables: Option<std::collections::BTreeMap<&'static str, TableSum>>,
}

#[derive(serde::Serialize)]
struct TableSum {
    rows: u64,
    digest: String,
}

fn summary(
    copy: &mut Mirror,
    at: Checkpoint,
) -> Result<Option<std::collections::BTreeMap<&'static str, TableSum>>> {
    let mut rows = Vec::new();
    let scanned = copy.scan(|table, image| rows.push((table, image.to_owned())))?;
    if scanned != Some(at) {
        return Ok(None);
    }
    Ok(Some(
        mirror::digest(rows)
            .into_iter()
            .map(|(table, rows, digest)| {
                (
                    table.name(),
                    TableSum {
                        rows,
                        digest: format!("{digest:016x}"),
                    },
                )
            })
            .collect(),
    ))
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn hex(epoch: &[u8; 16]) -> String {
    epoch.iter().map(|b| format!("{b:02x}")).collect()
}

impl Status {
    fn at(&mut self, at: Checkpoint) {
        self.epoch = Some(hex(&at.epoch));
        self.position = Some(at.position);
    }
    fn write(&mut self, path: &Path) {
        self.updated_at = now();
        let tmp = path.with_extension("json.new");
        let result = serde_json::to_vec_pretty(self)
            .map_err(anyhow::Error::from)
            .and_then(|body| Ok(std::fs::write(&tmp, body)?))
            .and_then(|()| Ok(std::fs::rename(&tmp, path)?));
        if let Err(error) = result {
            tracing::warn!(error = format!("{error:#}"), "deploy mirror status");
        }
    }
}

/// Sleep `wait`, or less: a stop, or (after a turn that worked) a handler's
/// ask for a pass, ends it. A failing source keeps its backoff.
fn pause(stop: &AtomicBool, door: &Door, wait: Duration, wake: bool) {
    let until = Instant::now() + wait;
    while !stop.load(Ordering::Relaxed) && (!wake || !door.pending()) {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        std::thread::park_timeout(left);
    }
}

fn follow(config: &Config, stop: &AtomicBool, door: &Door) {
    let mut status = Status {
        state: "starting",
        ..Status::default()
    };
    let mut copy: Option<Mirror> = None;
    let mut source: Option<Psql> = None;
    let mut verify_due = true;
    let mut last_verify = Instant::now();
    let mut backoff = POLL;
    while !stop.load(Ordering::Relaxed) {
        let mut reset = false;
        let ticket = door.asked();
        let turn = (|| -> Result<bool> {
            let copy = match copy.as_mut() {
                Some(c) => c,
                None => {
                    let mut opened = Mirror::open(&config.store)?;
                    if let Some(at) = opened.checkpoint()? {
                        status.at(at);
                    }
                    copy.insert(opened)
                }
            };
            let psql = match source.as_mut() {
                Some(psql) => psql,
                None => source.insert(Psql::spawn(config)?),
            };
            for _ in 0..BURST {
                match copy.follow(psql)? {
                    Progress::Seeded(at) => {
                        status.seeded += 1;
                        status.at(at);
                        verify_due = true;
                        tracing::info!(position = at.position, "deploy mirror seeded");
                    }
                    Progress::Replaced(at) => {
                        status.replaced += 1;
                        status.at(at);
                        verify_due = true;
                        tracing::info!(
                            position = at.position,
                            "deploy mirror took a new snapshot (gap or new epoch)"
                        );
                    }
                    Progress::Advanced(at) => {
                        status.advanced += 1;
                        status.at(at);
                    }
                    Progress::Current(at) => {
                        status.at(at);
                        door.serve(ticket);
                        if verify_due || last_verify.elapsed() >= VERIFY {
                            last_verify = Instant::now();
                            let result = match copy.verify(psql) {
                                Ok(true) => "equal",
                                Ok(false) => "different",
                                Err(error) => {
                                    tracing::info!(
                                        error = %error,
                                        "deploy comparison inconclusive"
                                    );
                                    reset = true;
                                    "inconclusive"
                                }
                            };
                            verify_due = result == "inconclusive";
                            if result == "different" {
                                tracing::error!(
                                    position = at.position,
                                    "deploy mirror differs from its source"
                                );
                            }
                            status.verified = Some(result);
                            status.verified_at = Some(now());
                            status.verified_position = Some(at.position);
                            status.tables = None;
                            if result == "equal" {
                                status.tables = summary(copy, at)?;
                                tracing::info!(
                                    position = at.position,
                                    rows = status
                                        .tables
                                        .iter()
                                        .flatten()
                                        .map(|(_, t)| t.rows)
                                        .sum::<u64>(),
                                    "deploy mirror equal to its source"
                                );
                            }
                        }
                        return Ok(true);
                    }
                }
                if stop.load(Ordering::Relaxed) {
                    break;
                }
            }
            Ok(false)
        })();
        if reset {
            source = None;
        }
        let worked = turn.is_ok();
        let wait = match turn {
            Ok(idle) => {
                status.state = if idle { "current" } else { "following" };
                backoff = POLL;
                if idle {
                    POLL
                } else {
                    Duration::ZERO
                }
            }
            Err(error) => {
                // Unknown session or store state: never reuse either.
                source = None;
                copy = None;
                status.errors += 1;
                status.state = "error";
                let message = format!("{error:#}");
                tracing::warn!(error = %message, "deploy mirror");
                status.last_error = Some(message);
                let wait = backoff;
                backoff = (backoff * 2).min(BACKOFF_MAX);
                wait
            }
        };
        status.write(&config.status);
        pause(stop, door, wait, worked);
    }
}

/// One `psql` session: SQL in on stdin, one text value per line out.
struct Psql {
    child: Child,
    stdin: ChildStdin,
    lines: Receiver<std::io::Result<String>>,
}

/// Like the follower, verify the hostname using direct TLS. Only the
/// operator's handoff process receives the separate transfer passfile.
fn transfer_session(
    psql: &Path,
    host: &str,
    ca: &Path,
    passfile: &Path,
) -> Result<impl daedalus_deploy::ledger::owned::transfer::Session> {
    ensure!(
        psql.is_absolute() && passfile.is_absolute(),
        "absolute paths required"
    );
    Psql::connect(psql, &transfer_dsn(host, ca)?, passfile, true)
}

fn transfer_dsn(host: &str, ca: &Path) -> Result<String> {
    ensure!(
        host.starts_with("postgres.")
            && host.len() <= 253
            && host.split('.').all(|label| !label.is_empty()
                && label.len() <= 63
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')),
        "invalid transfer host"
    );
    let root = ca.to_str().context("invalid trust path")?;
    ensure!(
        ca.is_absolute()
            && root
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_/-.".contains(&b)),
        "invalid transfer trust path"
    );
    Ok(format!("host={host} port=5432 dbname=daedalus user=daedalus_deploy_operator sslmode=verify-full sslnegotiation=direct sslrootcert={root} connect_timeout=10 tcp_user_timeout=30000 application_name=daedalus-deploy-handoff"))
}

impl daedalus_deploy::ledger::owned::transfer::Session for Psql {
    fn send(&mut self, command: &str) -> Result<()> {
        Psql::send(self, command)
    }
    fn line(&mut self) -> Result<String> {
        Psql::line(self)
    }
}

impl Psql {
    fn spawn(config: &Config) -> Result<Self> {
        Self::connect(&config.psql, &config.dsn, &config.passfile, false)
    }
    fn connect(psql: &Path, dsn: &str, passfile: &Path, transfer: bool) -> Result<Self> {
        let mut child = Command::new(psql)
            .args([
                "--no-psqlrc",
                "--no-password",
                "--quiet",
                "--no-align",
                "--tuples-only",
                "--set=ON_ERROR_STOP=1",
                if transfer {
                    "--set=FETCH_COUNT=0"
                } else {
                    "--set=FETCH_COUNT=1000"
                },
                "--dbname",
                dsn,
            ])
            .env_clear()
            .env("PGPASSFILE", passfile)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(if transfer {
                Stdio::null()
            } else {
                Stdio::inherit()
            })
            .spawn()
            .context("starting psql")?;
        let stdin = child.stdin.take().context("psql stdin")?;
        let stdout = child.stdout.take().context("psql stdout")?;
        let (tx, lines) = sync_channel(4);
        std::thread::Builder::new()
            .name("deploy-psql".into())
            .spawn(move || {
                let mut reader = BufReader::new(stdout);
                loop {
                    let mut line = String::new();
                    let read = reader
                        .by_ref()
                        .take(LINE_MAX + 1)
                        .read_line(&mut line)
                        .and_then(|_| {
                            if line.ends_with('\n') {
                                line.pop();
                                Ok(line)
                            } else {
                                Err(std::io::Error::other("source closed or line too long"))
                            }
                        });
                    let end = read.is_err();
                    if tx.send(read).is_err() || end {
                        break;
                    }
                }
            })?;
        let mut psql = Self {
            child,
            stdin,
            lines,
        };
        // The capture renders images in UTC with the shortest exact floats;
        // a snapshot must render them the same way.
        psql.send(
            "SET client_encoding = 'UTF8'; SET TIME ZONE 'UTC'; SET extra_float_digits = 1;
             SET statement_timeout = '30s'; SELECT 'ready';",
        )?;
        ensure!(psql.line()? == "ready", "unexpected psql greeting");
        Ok(psql)
    }

    fn send(&mut self, sql: &str) -> Result<()> {
        self.stdin.write_all(sql.as_bytes())?;
        self.stdin.write_all(b"\n")?;
        self.stdin.flush()?;
        Ok(())
    }

    fn line(&mut self) -> Result<String> {
        match self.lines.recv_timeout(READ_TIMEOUT) {
            Ok(line) => Ok(line?),
            Err(RecvTimeoutError::Timeout) => bail!("source timed out"),
            Err(RecvTimeoutError::Disconnected) => bail!("source closed"),
        }
    }

    fn begin(&mut self) -> Result<Checkpoint> {
        self.send(
            "BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY; SELECT deploy_history.current();",
        )?;
        let head = self.line()?;
        ensure!(head != "none", "the source has no deploy history head yet");
        parse_head(&head)
    }

    fn end(&mut self) -> Result<()> {
        self.send("COMMIT; SELECT 'done';")?;
        ensure!(self.line()? == "done", "unexpected rows from the source");
        Ok(())
    }
}

impl Drop for Psql {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn parse_head(head: &str) -> Result<Checkpoint> {
    let (epoch, position) = head.split_once(':').context("malformed history head")?;
    ensure!(
        epoch.len() == 32 && epoch.bytes().all(|b| b.is_ascii_hexdigit()),
        "malformed history epoch"
    );
    Ok(Checkpoint {
        epoch: u128::from_str_radix(epoch, 16)?.to_be_bytes(),
        position: position.parse().context("malformed history position")?,
    })
}

fn parse_meta(meta: &str) -> Result<(usize, usize)> {
    let (count, bytes) = meta.split_once('|').context("malformed history totals")?;
    Ok((count.parse()?, bytes.parse()?))
}

fn uuid(epoch: &[u8; 16]) -> String {
    let h = hex(epoch);
    format!(
        "{}-{}-{}-{}-{}",
        &h[0..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..32]
    )
}

/// Every captured table in one scan: a `name` and an `image` per row.
fn scan() -> String {
    Table::ALL
        .iter()
        .map(|t| match t {
            // The deploy rows alone, through the function: the role holds no
            // grant on `settings` itself.
            Table::Settings => {
                "SELECT 'settings' AS name, image FROM deploy_history.settings_images() image"
                    .to_owned()
            }
            _ => {
                let n = t.name();
                format!("SELECT '{n}' AS name, to_jsonb(t)::text AS image FROM public.{n} t")
            }
        })
        .collect::<Vec<_>>()
        .join(" UNION ALL ")
}

fn table(name: &str) -> Result<Table> {
    Table::from_name(name).context("unknown deploy history table")
}

impl Source for Psql {
    fn snapshot(&mut self, sink: &mut Snapshot<'_>) -> mirror::Result<()> {
        self.read_snapshot(sink).map_err(wrap)
    }
    fn next(&mut self, after: Checkpoint) -> mirror::Result<Next> {
        self.read_next(after).map_err(wrap)
    }
}

/// A transport or parse failure, as the copy's error.
fn wrap(error: anyhow::Error) -> mirror::Error {
    mirror::Error::source(format!("source: {error:#}"))
}

impl Psql {
    fn read_snapshot(&mut self, sink: &mut Snapshot<'_>) -> Result<()> {
        let at = self.begin()?;
        let scan = scan();
        self.send(&format!(
            "SELECT count(*) || '|' || coalesce(sum(octet_length(image)), 0) FROM ({scan}) s;"
        ))?;
        let (count, bytes) = parse_meta(&self.line()?)?;
        sink.begin(at, count, bytes)?;
        self.send(&format!("SELECT name || E'\\t' || image FROM ({scan}) s;"))?;
        for index in 0..count {
            let line = self.line()?;
            let (name, image) = line.split_once('\t').context("malformed history row")?;
            sink.push(index, table(name)?, image)?;
        }
        self.end()
    }

    fn read_next(&mut self, after: Checkpoint) -> Result<Next> {
        let head = self.begin()?;
        if head == after {
            self.end()?;
            return Ok(Next::Current(head));
        }
        if head.epoch != after.epoch {
            self.end()?;
            return Ok(Next::Gap(head));
        }
        ensure!(
            head.position > after.position,
            "the source is behind the mirror in the same epoch"
        );
        let at = Checkpoint {
            position: after.position + 1,
            ..head
        };
        self.send(&format!("SELECT deploy_history.meta({});", at.position))?;
        let meta = self.line()?;
        if meta == "gap" {
            self.end()?;
            return Ok(Next::Gap(head));
        }
        let (count, bytes) = parse_meta(&meta)?;
        let mut batch = Batch::new(at, count, bytes)?;
        self.send(&format!(
            "SELECT deploy_history.next('{}', {});",
            uuid(&after.epoch),
            after.position
        ))?;
        for index in 0..count {
            let line = self.line()?;
            let mut parts = line.splitn(3, '\t');
            let (Some(name), Some(flag), Some(image)) = (parts.next(), parts.next(), parts.next())
            else {
                bail!("malformed history change");
            };
            let delete = match flag {
                "0" => false,
                "1" => true,
                _ => bail!("malformed history change"),
            };
            batch.push(index, table(name)?, delete, image.to_owned())?;
        }
        self.end()?;
        Ok(Next::Transaction(batch))
    }
}

/// Keep following the passive database until replication is retired, but
/// never serve it once this process is configured for the Rust generation.
#[derive(Debug, PartialEq)]
enum ReadOwner {
    Legacy,
    Unavailable,
    Rust(String, i64),
}

impl ReadOwner {
    fn configured() -> Self {
        let read = |key| std::env::var_os(key).map(|v| v.into_string().unwrap_or_default());
        Self::parse(
            read("DAEDALUS_DEPLOY_GENERATION").as_deref(),
            read("DAEDALUS_DEPLOY_EPOCH"),
            read("DAEDALUS_DEPLOY_WRITER_GENERATION").as_deref(),
        )
    }

    fn parse(mode: Option<&str>, epoch: Option<String>, writer: Option<&str>) -> Self {
        let positive = |s: &str| {
            s.parse::<i64>()
                .ok()
                .filter(|v| *v > 0 && v.to_string() == s)
        };
        match (mode, epoch, writer) {
            (None, None, None) => Self::Legacy,
            (Some(s), None, None) if positive(s).is_some() => Self::Legacy,
            (Some("rust"), Some(e), Some(g))
                if !e.is_empty() && e.len() <= 256 && !e.chars().any(char::is_control) =>
            {
                positive(g).map_or(Self::Unavailable, |generation| Self::Rust(e, generation))
            }
            _ => Self::Unavailable,
        }
    }
}

/// The web front's door to the copy (web/deploy.rs): where it lives, and a
/// bounded catch-up with the follower, so that a `both` comparison answers
/// from a copy at least as new as the read Node just made.
pub(super) struct Door {
    owner: ReadOwner,
    store: PathBuf,
    /// Passes asked for, and the newest ask a pass that reached the source's
    /// head has served.
    state: Mutex<(u64, u64)>,
    served: Condvar,
    thread: Mutex<Option<std::thread::Thread>>,
}

static DOOR: OnceLock<Arc<Door>> = OnceLock::new();

#[cfg(test)]
pub(super) fn fixture_door(store: PathBuf) {
    let door = Arc::new(Door {
        owner: ReadOwner::configured(),
        store,
        state: Mutex::new((0, 0)),
        served: Condvar::new(),
        thread: Mutex::new(None),
    });
    assert!(DOOR.set(door).is_ok());
}

/// The door, when nix configured the copy and its follower runs.
pub(super) fn door() -> Option<Arc<Door>> {
    DOOR.get().cloned()
}

impl Door {
    /// The door once replication stopped: only a Rust owner, never a copy.
    fn without_follower(owner: ReadOwner, store: PathBuf) -> Self {
        debug_assert!(matches!(owner, ReadOwner::Rust(..)));
        Self {
            owner,
            store,
            state: Mutex::new((0, 0)),
            served: Condvar::new(),
            thread: Mutex::new(None),
        }
    }

    /// Ask the follower for a pass that reaches the source's head, and wait
    /// for it at most `within`. False when none did in time.
    pub(super) fn catch_up(&self, within: Duration) -> bool {
        match &self.owner {
            ReadOwner::Rust(..) => return true,
            ReadOwner::Unavailable => return false,
            ReadOwner::Legacy => {}
        }
        let deadline = Instant::now() + within;
        let Ok(mut state) = self.state.lock() else {
            return false;
        };
        state.0 += 1;
        let ticket = state.0;
        if let Some(thread) = self.thread.lock().ok().and_then(|t| t.clone()) {
            thread.unpark();
        }
        while state.1 < ticket {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            state = match self.served.wait_timeout(state, left) {
                Ok((state, _)) => state,
                Err(_) => return false,
            };
        }
        true
    }

    /// The copy as the crate's records, at its checkpoint; None before the
    /// first snapshot.
    pub(super) fn copy(&self) -> Result<Option<projection::Copy>> {
        match &self.owner {
            ReadOwner::Unavailable => bail!("deploy reads paused"),
            ReadOwner::Rust(epoch, generation) => {
                use daedalus_store::ownership::{Executor, Fence};
                let fence = Fence {
                    family: daedalus_deploy::exporter::FAMILY,
                    epoch,
                    generation: *generation,
                    executor: Executor::Rust,
                };
                return daedalus_deploy::ledger::Ledger::owned_snapshot(&self.store, fence)
                    .map(Some);
            }
            ReadOwner::Legacy => {}
        }
        let mut mirror = Mirror::open(&self.store)?;
        Ok(projection::read(&mut mirror)?)
    }

    fn asked(&self) -> u64 {
        self.state.lock().map_or(0, |s| s.0)
    }

    fn pending(&self) -> bool {
        self.state.lock().is_ok_and(|s| s.0 > s.1)
    }

    /// A pass that began once `ticket` asks were in reached the head.
    fn serve(&self, ticket: u64) {
        if let Ok(mut state) = self.state.lock() {
            state.1 = state.1.max(ticket);
            self.served.notify_all();
        }
    }
}

/// `daedalus-agent deploy-copy-check STORE`: one pass of the follower, by
/// hand. It follows the source into STORE until it reaches the head, compares
/// the whole copy with one consistent read of the source by count and
/// content, prints what it did as JSON, and fails unless the two are equal.
/// The source is the same three variables the controller reads
/// (DAEDALUS_DEPLOY_PSQL, _DSN, _PASSFILE). STORE is a copy of its own (a
/// fresh file seeds from a snapshot; one kept from an earlier run follows the
/// batches since), never the controller's store while it runs. Read-only
/// toward PostgreSQL, like the follower.
pub fn check(args: &[String]) -> Result<()> {
    let [store] = args else {
        bail!("usage: deploy-copy-check STORE");
    };
    let var = |name: &str| {
        std::env::var_os(name)
            .filter(|v| !v.is_empty())
            .with_context(|| format!("{name} is not set"))
    };
    let config = Config {
        psql: var("DAEDALUS_DEPLOY_PSQL")?.into(),
        dsn: var("DAEDALUS_DEPLOY_DSN")?
            .into_string()
            .map_err(|_| anyhow::anyhow!("DAEDALUS_DEPLOY_DSN is not UTF-8"))?,
        passfile: var("DAEDALUS_DEPLOY_PASSFILE")?.into(),
        status: PathBuf::new(),
        store: PathBuf::from(store),
    };
    // A missing STORE is made whole as the controller makes its own.
    drop(daedalus_store::Store::open(&config.store)?);
    let mut copy = Mirror::open(&config.store)?;
    let mut psql = Psql::spawn(&config)?;
    let mut status = Status {
        state: "following",
        ..Status::default()
    };
    // A source written to without pause never reaches its head: give up
    // rather than follow it forever.
    let mut turns = 0usize;
    let at = loop {
        turns += 1;
        ensure!(turns <= 1_000_000, "the source never reached its head");
        match copy.follow(&mut psql)? {
            Progress::Seeded(_) => status.seeded += 1,
            Progress::Replaced(_) => status.replaced += 1,
            Progress::Advanced(_) => status.advanced += 1,
            Progress::Current(at) => break at,
        }
    };
    status.at(at);
    let equal = copy.verify(&mut psql)?;
    status.verified = Some(if equal { "equal" } else { "different" });
    status.verified_position = Some(at.position);
    status.verified_at = Some(now());
    status.updated_at = now();
    status.state = "current";
    if equal {
        status.tables = summary(&mut copy, at)?;
    }
    println!("{}", serde_json::to_string_pretty(&status)?);
    ensure!(equal, "the copy differs from its source");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heads_and_totals_parse_strictly() {
        let at = parse_head("0123456789abcdef0123456789abcdef:42").unwrap();
        assert_eq!(at.position, 42);
        assert_eq!(uuid(&at.epoch), "01234567-89ab-cdef-0123-456789abcdef");
        for bad in ["none", "abc:1", "0123456789abcdef0123456789abcdef:x", "1"] {
            assert!(parse_head(bad).is_err());
        }
        assert_eq!(parse_meta("3|120").unwrap(), (3, 120));
        assert!(parse_meta("3").is_err());
    }

    #[test]
    fn the_scan_names_every_table_once() {
        let scan = scan();
        for t in Table::ALL {
            let from = match t {
                Table::Settings => "FROM deploy_history.settings_images()".to_owned(),
                _ => format!("FROM public.{} t", t.name()),
            };
            assert_eq!(scan.matches(&from).count(), 1, "{}", t.name());
        }
        // `settings` is never read whole: its other keys hold secrets.
        assert!(!scan.contains("FROM public.settings"));
        assert_eq!(Table::from_name("nodes"), None);
    }

    #[test]
    fn transfer_parameters_cannot_override_tls_or_the_role() {
        let ca = Path::new("/etc/ssl/certs/ca-bundle.crt");
        let dsn = transfer_dsn("postgres.example.test", ca).unwrap();
        assert!(dsn.contains("sslmode=verify-full sslnegotiation=direct"));
        assert!(dsn.contains("user=daedalus_deploy_operator"));
        for host in [
            "postgres.",
            "postgres.a user=postgres",
            "postgres.a,other",
            r"postgres.a\b",
        ] {
            assert!(transfer_dsn(host, ca).is_err());
        }
        assert!(transfer_dsn("postgres.example.test", Path::new("/a sslmode=disable")).is_err());
    }

    #[test]
    fn partial_owner_configuration_never_serves_the_replica() {
        use ReadOwner::*;
        assert_eq!(ReadOwner::parse(None, None, None), Legacy);
        assert_eq!(ReadOwner::parse(Some("3"), None, None), Legacy);
        assert_eq!(ReadOwner::parse(Some("paused"), None, None), Unavailable);
        assert_eq!(
            ReadOwner::parse(None, Some("test".into()), Some("2")),
            Unavailable
        );
        for g in [None, Some("0"), Some("+2"), Some("02"), Some("x")] {
            assert_eq!(
                ReadOwner::parse(Some("rust"), Some("test".into()), g),
                Unavailable
            );
        }
        assert_eq!(
            ReadOwner::parse(Some("rust"), Some("test".into()), Some("2")),
            Rust("test".into(), 2)
        );
    }

    #[test]
    fn only_an_explicit_off_stops_the_follower() {
        let os = |s: &str| Some(std::ffi::OsString::from(s));
        assert_eq!(
            retired_in(os("off"), os("/s/core.sqlite")),
            Some(PathBuf::from("/s/core.sqlite"))
        );
        for passive in [None, os(""), os("on"), os("0"), os("OFF"), os("false")] {
            assert_eq!(retired_in(passive, os("/s/core.sqlite")), None);
        }
        assert_eq!(retired_in(os("off"), None), None);
        assert_eq!(retired_in(os("off"), os("")), None);
    }

    #[test]
    fn a_retired_door_serves_only_the_rust_ledger() {
        let door = Door::without_follower(ReadOwner::Rust("e".into(), 2), PathBuf::from("/none"));
        // Nothing to catch up with: the ledger is the source.
        assert!(door.catch_up(Duration::ZERO));
        // The ledger's fence is checked on open; a missing store fails,
        // it never falls back to the passive copy.
        assert!(door.copy().is_err());
    }

    #[test]
    fn no_configuration_leaves_nothing_running() {
        // Under `cargo test` nix sets none of the variables.
        if std::env::var_os("DAEDALUS_DEPLOY_DSN").is_none() {
            assert!(start(true).0.is_none());
        }
    }
}
