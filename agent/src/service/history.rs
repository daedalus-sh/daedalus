//! The passive mirror of area 6.3's history (wave 6.3.2). Since 6.3.6 it
//! follows the app's allowlisted `settings` rows alone (`Table::FOLLOWED`):
//! the game and runner tables are the store's own, and the registry is the
//! machines' only copy, their Postgres tables gone. The capture nix
//! installs beside `settings` (nix/stacks/daedalus/assets/history-capture.sql)
//! queues every committed change in commit order, and this thread follows
//! that queue into the controller's store, one committed transaction at a
//! time.
//!
//! It never writes to PostgreSQL. The store
//! (daedalus-store `history`) accepts only position N+1 of the epoch it
//! holds, so a duplicate or a skipped transaction is refused at the
//! checkpoint; only the source's positive answer (the batch is no longer
//! kept, or the epoch changed) takes a fresh snapshot. After each seed or
//! replacement, and every `VERIFY` when idle, the whole copy is compared
//! with one consistent read of the source, by count and content.
//!
//! The source is a `psql` child as the read-only `daedalus_history` role,
//! whose password only the child is pointed at (its pgpass file). What the
//! mirror did is written to a status file, never a row of game data: its
//! position and counters, the last comparison, and after an equal one each
//! table's row count and an order-free digest of its images (`digest`), so
//! a reader with the source alone can check the copy without opening the
//! store.
//!
//!   DAEDALUS_HISTORY_PSQL      the psql binary
//!   DAEDALUS_HISTORY_DSN       libpq's connection string, without password
//!   DAEDALUS_HISTORY_PASSFILE  the pgpass file
//!   DAEDALUS_HISTORY_STATUS    the status file

use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, RecvTimeoutError};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{bail, ensure, Context, Result};
use daedalus_store::history::follow::{Batch, Next, Progress, Snapshot, Source};
use daedalus_store::history::{Checkpoint, Table};
use daedalus_store::Store;

/// How often an idle mirror asks for the next transaction.
const POLL: Duration = Duration::from_secs(5);
/// How often an idle mirror is compared with the whole source.
const VERIFY: Duration = Duration::from_secs(3600);
/// The longest wait after failures, doubling from `POLL`.
const BACKOFF_MAX: Duration = Duration::from_secs(300);
/// The longest wait for one line from the source.
const READ_TIMEOUT: Duration = Duration::from_secs(60);
/// A row image is at most 8 MiB; its line adds a table name and a flag.
const LINE_MAX: u64 = 8 * 1024 * 1024 + 64;
/// Transactions applied in one go before the thread looks at `stop`.
const BURST: usize = 256;

/// The store, and the thread following the source into it when nix
/// configured one. Held by the controller's doors for as long as it runs,
/// never read: what it holds matters by being alive.
#[allow(dead_code)]
pub(super) enum Held {
    Idle(Option<Store>),
    Following(Mirror),
}

/// Follow the source into `store` when the environment names one.
pub(super) fn start(store: Option<Store>) -> Held {
    match (store, Config::from_env()) {
        (Some(store), Some(config)) => Held::Following(Mirror::start(store, config)),
        (store, _) => Held::Idle(store),
    }
}

impl Held {
    #[cfg(test)]
    fn following(&self) -> bool {
        matches!(self, Self::Following(_))
    }
}

struct Config {
    psql: PathBuf,
    dsn: String,
    passfile: PathBuf,
    status: PathBuf,
}

impl Config {
    fn from_env() -> Option<Self> {
        let var = |name| std::env::var_os(name).filter(|v| !v.is_empty());
        Some(Self {
            psql: var("DAEDALUS_HISTORY_PSQL")?.into(),
            dsn: var("DAEDALUS_HISTORY_DSN")?.into_string().ok()?,
            passfile: var("DAEDALUS_HISTORY_PASSFILE")?.into(),
            status: var("DAEDALUS_HISTORY_STATUS")?.into(),
        })
    }
}

/// The following thread; dropping it stops the thread and waits for it.
pub(super) struct Mirror {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Mirror {
    fn start(store: Store, config: Config) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stop);
        let thread = std::thread::Builder::new()
            .name("history-mirror".into())
            .spawn(move || follow(store, &config, &flag))
            .map_err(|error| tracing::error!(%error, "history mirror thread"))
            .ok();
        Self { stop, thread }
    }
}

impl Drop for Mirror {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            thread.thread().unpark();
            let _ = thread.join();
        }
    }
}

/// What the mirror did, written to the status file after every turn.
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
    /// After an equal comparison, each table of the copy at
    /// `verified_position`.
    tables: Option<std::collections::BTreeMap<&'static str, TableSum>>,
}

#[derive(Default, serde::Serialize)]
struct TableSum {
    rows: u64,
    /// The sum, modulo 2^64, of the first eight bytes of each image's
    /// SHA-256 read as a big-endian integer, in hex: equal for the same
    /// rows in any order. check-history-mirror.sh computes the same in SQL.
    digest: String,
}

/// Each table's rows and digest, if the copy still stands at `at`.
fn summary(
    store: &mut Store,
    at: Checkpoint,
) -> Result<Option<std::collections::BTreeMap<&'static str, TableSum>>> {
    use sha2::{Digest, Sha256};
    let mut sums: std::collections::BTreeMap<&'static str, (u64, u64)> =
        Table::ALL.iter().map(|t| (t.name(), (0, 0))).collect();
    let mut unknown = false;
    let scanned = store.history_scan(|source, image| {
        let Some(sum) = Table::from_name(source).and_then(|t| sums.get_mut(t.name())) else {
            unknown = true;
            return;
        };
        let hash = Sha256::digest(image.as_bytes());
        let mut first = [0; 8];
        first.copy_from_slice(&hash[..8]);
        sum.0 += 1;
        sum.1 = sum.1.wrapping_add(u64::from_be_bytes(first));
    })?;
    ensure!(!unknown, "unknown table in the history copy");
    if scanned != Some(at) {
        return Ok(None);
    }
    Ok(Some(
        sums.into_iter()
            .map(|(name, (rows, digest))| {
                (
                    name,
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
            tracing::warn!(error = format!("{error:#}"), "history mirror status");
        }
    }
}

/// Sleep `wait`, or less when asked to stop.
fn pause(stop: &AtomicBool, wait: Duration) {
    let until = Instant::now() + wait;
    while !stop.load(Ordering::Relaxed) {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        std::thread::park_timeout(left);
    }
}

fn follow(mut store: Store, config: &Config, stop: &AtomicBool) {
    // 6.3.6: Postgres's `nodes` is gone, and the registry is the machines'
    // only copy; what the copy held of it goes (`retire_history`).
    match store.retire_history(Table::Nodes) {
        Ok(0) => {}
        Ok(gone) => tracing::info!(gone, "history mirror forgot the old nodes copy"),
        Err(error) => {
            tracing::warn!(error = %format!("{error:#}"), "history mirror kept the old nodes copy")
        }
    }
    let mut status = Status {
        state: "starting",
        ..Status::default()
    };
    if let Ok(Some(at)) = store.history_checkpoint() {
        status.at(at);
    }
    status.write(&config.status);
    let mut source: Option<Psql> = None;
    let mut verify_due = true;
    let mut last_verify = Instant::now();
    let mut backoff = POLL;
    while !stop.load(Ordering::Relaxed) {
        let mut reset = false;
        let turn = (|| -> Result<bool> {
            let psql = match source.as_mut() {
                Some(psql) => psql,
                None => source.insert(Psql::spawn(config)?),
            };
            for _ in 0..BURST {
                match store.follow_history(psql)? {
                    Progress::Seeded(at) => {
                        status.seeded += 1;
                        status.at(at);
                        verify_due = true;
                        tracing::info!(position = at.position, "history mirror seeded");
                    }
                    Progress::Replaced(at) => {
                        status.replaced += 1;
                        status.at(at);
                        verify_due = true;
                        tracing::info!(
                            position = at.position,
                            "history mirror took a new snapshot (gap or new epoch)"
                        );
                    }
                    Progress::Advanced(at) => {
                        status.advanced += 1;
                        status.at(at);
                    }
                    Progress::Current(at) => {
                        status.at(at);
                        if verify_due || last_verify.elapsed() >= VERIFY {
                            last_verify = Instant::now();
                            let result = match store.verify_history(psql) {
                                Ok(true) => "equal",
                                Ok(false) => "different",
                                Err(error) => {
                                    tracing::info!(
                                        error = format!("{error:#}"),
                                        "history comparison inconclusive"
                                    );
                                    // The session may be mid-read: start a new one.
                                    reset = true;
                                    "inconclusive"
                                }
                            };
                            verify_due = result == "inconclusive";
                            if result == "different" {
                                tracing::error!(
                                    position = at.position,
                                    "history mirror differs from its source"
                                );
                            }
                            status.verified = Some(result);
                            status.verified_at = Some(now());
                            status.verified_position = Some(at.position);
                            status.tables = None;
                            if result == "equal" {
                                status.tables = summary(&mut store, at)?;
                                tracing::info!(
                                    position = at.position,
                                    rows = status
                                        .tables
                                        .iter()
                                        .flatten()
                                        .map(|(_, t)| t.rows)
                                        .sum::<u64>(),
                                    "history mirror equal to its source"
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
                // Unknown session state: never reuse it.
                source = None;
                status.errors += 1;
                status.state = "error";
                let message = format!("{error:#}");
                tracing::warn!(error = %message, "history mirror");
                status.last_error = Some(message);
                let wait = backoff;
                backoff = (backoff * 2).min(BACKOFF_MAX);
                wait
            }
        };
        status.write(&config.status);
        pause(stop, wait);
    }
}

/// One `psql` session: SQL in on stdin, one text value per line out.
struct Psql {
    child: Child,
    stdin: ChildStdin,
    lines: Receiver<std::io::Result<String>>,
}

impl Psql {
    fn spawn(config: &Config) -> Result<Self> {
        let mut child = Command::new(&config.psql)
            .args([
                "--no-psqlrc",
                // Never a password prompt: the pgpass file or a refusal.
                "--no-password",
                "--quiet",
                "--no-align",
                "--tuples-only",
                "--set=ON_ERROR_STOP=1",
                "--set=FETCH_COUNT=1000",
                "--dbname",
                &config.dsn,
            ])
            .env_clear()
            .env("PGPASSFILE", &config.passfile)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .context("starting psql")?;
        let stdin = child.stdin.take().context("psql stdin")?;
        let stdout = child.stdout.take().context("psql stdout")?;
        let (tx, lines) = sync_channel(4);
        std::thread::Builder::new()
            .name("history-psql".into())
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

    /// Open one read-only snapshot and read its head. An error while the
    /// source has no valid head (after a crash, before the first write or
    /// the capture unit's bootstrap): the cursor stays where it is.
    fn begin(&mut self) -> Result<Checkpoint> {
        self.send("BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY; SELECT history.current();")?;
        let head = self.line()?;
        ensure!(head != "none", "the source has no history head yet");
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

/// `count|bytes`, as the source reports a batch or a snapshot.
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

/// Every captured table in one scan: a `name` and an `image` per row,
/// `settings` through the view of its captured keys.
fn scan() -> String {
    Table::FOLLOWED
        .iter()
        .map(|t| {
            let (n, r) = (t.name(), t.relation());
            format!("SELECT '{n}' AS name, to_jsonb(t)::text AS image FROM {r} t")
        })
        .collect::<Vec<_>>()
        .join(" UNION ALL ")
}

fn table(name: &str) -> Result<Table> {
    Table::from_name(name).context("unknown history table")
}

impl Source for Psql {
    fn snapshot(&mut self, sink: &mut Snapshot<'_>) -> Result<()> {
        let at = self.begin()?;
        let scan = scan();
        // The totals and the rows come from the same snapshot; the store
        // checks one against the other.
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

    fn next(&mut self, after: Checkpoint) -> Result<Next> {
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
        self.send(&format!("SELECT history.meta({});", at.position))?;
        let meta = self.line()?;
        if meta == "gap" {
            self.end()?;
            return Ok(Next::Gap(head));
        }
        let (count, bytes) = parse_meta(&meta)?;
        let mut batch = Batch::new(at, count, bytes)?;
        self.send(&format!(
            "SELECT history.next('{}', {});",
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heads_and_totals_parse_strictly() {
        let at = parse_head("0123456789abcdef0123456789abcdef:42").unwrap();
        assert_eq!(at.position, 42);
        assert_eq!(hex(&at.epoch), "0123456789abcdef0123456789abcdef");
        assert_eq!(uuid(&at.epoch), "01234567-89ab-cdef-0123-456789abcdef");
        for bad in [
            "none",
            "0123:1",
            "0123456789abcdef0123456789abcdeg:1",
            "0123456789abcdef0123456789abcdef:x",
            "0123456789abcdef0123456789abcdef",
        ] {
            assert!(parse_head(bad).is_err(), "{bad}");
        }
        assert_eq!(parse_meta("3|120").unwrap(), (3, 120));
        assert!(parse_meta("gap").is_err());
        assert!(parse_meta("3|-1").is_err());
    }

    #[test]
    fn the_scan_names_every_followed_table_once() {
        let scan = scan();
        for t in Table::ALL {
            let followed = usize::from(Table::FOLLOWED.contains(&t));
            assert_eq!(
                scan.matches(&format!("FROM {} t", t.relation())).count(),
                followed
            );
            assert_eq!(Table::from_name(t.name()), Some(t));
        }
        assert_eq!(Table::from_name("node_tokens"), None);
    }

    #[test]
    fn no_configuration_leaves_the_store_idle() {
        assert!(!start(None).following());
    }

    /// A source that asks for the wrong position: a duplicate (behind) or a
    /// skipped transaction (ahead) as a faulty transport would deliver it.
    struct Shifted<'a>(&'a mut Psql, i64);
    impl Source for Shifted<'_> {
        fn snapshot(&mut self, _: &mut Snapshot<'_>) -> Result<()> {
            bail!("a shifted source never reseeds")
        }
        fn next(&mut self, after: Checkpoint) -> Result<Next> {
            self.0.next(Checkpoint {
                position: after.position + self.1,
                ..after
            })
        }
    }

    /// One table's rows and digest as `rows|digest`, the way `summary()`
    /// computes them; `{r}` is the relation. check-history-mirror.sh carries
    /// the same expression.
    const SUMMARY_SQL: &str = "n || '|' || lpad(to_hex((CASE WHEN s >= 9223372036854775808 \
        THEN s - 18446744073709551616 ELSE s END)::bigint), 16, '0') FROM (SELECT count(*) AS n, \
        mod(mod(coalesce(sum(('x' || left(encode(sha256(convert_to(to_jsonb(t)::text, 'UTF8')), \
        'hex'), 16))::bit(64)::bigint::numeric), 0), 18446744073709551616) + 18446744073709551616, \
        18446744073709551616) AS s FROM {r} t) z";

    fn exec(db: &mut Psql, sql: &str) -> Result<()> {
        db.send(&format!("{sql};\nSELECT 'ok';"))?;
        ensure!(db.line()? == "ok", "unexpected rows");
        Ok(())
    }
    fn value(db: &mut Psql, sql: &str) -> Result<String> {
        db.send(&format!("{sql};"))?;
        db.line()
    }
    fn head(db: &mut Psql) -> Result<Checkpoint> {
        parse_head(&value(db, "SELECT history.current();")?)
    }
    fn hook(step: &str) -> Result<()> {
        let hook = std::env::var("HISTORY_LIVE_HOOK")?;
        ensure!(Command::new(hook).arg(step).status()?.success(), "{step}");
        Ok(())
    }

    /// The real capture (history-capture.sh and .sql), the real source and
    /// store, against the disposable cluster of the VM test
    /// nix/tests/history-capture-vm (`.#vmtest-history-capture`).
    #[test]
    #[ignore = "needs the VM test vmtest-history-capture"]
    fn live_postgres() -> Result<()> {
        let var = |k: &str| std::env::var(k).map_err(|_| anyhow::anyhow!("{k}"));
        let dir = std::env::temp_dir().join(format!("history-live-{}", std::process::id()));
        std::fs::create_dir(&dir)?;
        let path = dir.join("core.sqlite");
        let config = |dsn: String| Config {
            psql: var("HISTORY_LIVE_PSQL").unwrap().into(),
            dsn,
            passfile: "/dev/null".into(),
            status: dir.join("history-mirror.json"),
        };
        let reader = config(var("HISTORY_LIVE_READER_DSN")?);
        let admin_dsn = var("HISTORY_LIVE_ADMIN_DSN")?;
        let mut admin = Psql::spawn(&config(admin_dsn.clone()))?;
        let mut src = Psql::spawn(&reader)?;
        let mut store = Store::open(&path)?;
        let pos = |p, at: Checkpoint| Checkpoint { position: p, ..at };

        eprintln!("stage seed");
        // Existing history, imported once.
        exec(
            &mut admin,
            "INSERT INTO league_games(game_id, summary) VALUES (9007199254740993, '{\"k\": 1.5}');
             INSERT INTO league_frames(game_id, n, at, kind, key, game_time, \"full\", body)
               VALUES (9007199254740993, 1, '2026-12-17 10:00:00.123456+00', 'live', 'k', 0.1, true, '{\"x\": \"tab\\there\"}');
             -- A body stored compressed, whose size is not its text's, and none.
             INSERT INTO league_frames(game_id, n, at, kind, key, game_time, \"full\", body)
               VALUES (9007199254740993, 5, now(), 'live', 'k', 1, true, jsonb_build_object('pad', repeat('x', 100000))),
                      (9007199254740993, 6, now(), 'live', 'k', 2, false, NULL);
             INSERT INTO aoe_games(key) VALUES ('g1');
             INSERT INTO aoe_ops(key, first, count, ops) VALUES ('g1', 0, 1, '[1]');",
        )?;
        let at = head(&mut admin)?;
        assert_eq!(at.position, 5);
        assert_eq!(store.follow_history(&mut src)?, Progress::Seeded(at));
        assert!(store.verify_history(&mut src)?);
        assert_eq!(store.follow_history(&mut src)?, Progress::Current(at));

        eprintln!("stage writes");
        // Every write shape is one position, in commit order.
        let writes = [
            "BEGIN; INSERT INTO league_latest(node_id, kind, key, seq, at, body) VALUES ('n', 'k', 'a', 1, now(), '{}');
             INSERT INTO aoe_clients(node_id, at) VALUES ('n', now()); COMMIT;",
            "UPDATE league_latest SET seq = 2, body = '{\"v\": 3.14159}'",
            "INSERT INTO aoe_names(kind, id, name) VALUES ('unit', 1, 'a'), ('unit', 2, 'b')",
            "UPDATE aoe_names SET id = 3 WHERE id = 2",
            "UPDATE league_frames SET n = 2 WHERE n = 1",
            "DELETE FROM league_games",
            "BEGIN; SAVEPOINT s; INSERT INTO aoe_names(kind, id, name) VALUES ('x', 1, 'gone');
             ROLLBACK TO s; UPDATE aoe_ops SET count = 2; COMMIT;",
            "DELETE FROM aoe_games",
        ];
        let mut at = at;
        for sql in writes {
            exec(&mut admin, sql)?;
            at = pos(at.position + 1, at);
            assert_eq!(
                store.follow_history(&mut src)?,
                Progress::Advanced(at),
                "{sql}"
            );
        }
        exec(
            &mut admin,
            "BEGIN; INSERT INTO aoe_games(key) VALUES ('r'); ROLLBACK;",
        )?;
        exec(&mut admin, "UPDATE aoe_names SET name = name WHERE false")?;
        assert_eq!(store.follow_history(&mut src)?, Progress::Current(at));
        assert_eq!(head(&mut admin)?, at);
        assert!(store.verify_history(&mut src)?);

        eprintln!("stage settings");
        // Only the allowlisted settings rows: a write to another key takes
        // no position, and the reader sees no row but these.
        exec(
            &mut admin,
            "INSERT INTO settings(key, value) VALUES ('providers.box', '{\"subgen\": {\"offer\": true}}'),
               ('elsewhere', '\"kept out\"')",
        )?;
        at = pos(at.position + 1, at);
        assert_eq!(store.follow_history(&mut src)?, Progress::Advanced(at));
        exec(
            &mut admin,
            "UPDATE settings SET value = '1' WHERE key = 'elsewhere'",
        )?;
        exec(&mut admin, "DELETE FROM settings WHERE key = 'elsewhere'")?;
        assert_eq!(store.follow_history(&mut src)?, Progress::Current(at));
        assert_eq!(
            value(&mut src, "SELECT count(*) FROM history.settings")?,
            "1"
        );
        assert!(store.verify_history(&mut src)?);
        let mut probe = Psql::spawn(&reader)?;
        assert!(value(&mut probe, "SELECT count(*) FROM public.settings").is_err());

        eprintln!("stage checkpoint");
        // A duplicate and a skipped transaction are refused at the
        // checkpoint, which stays where it was.
        exec(&mut admin, "UPDATE aoe_names SET name = 'c'")?;
        exec(&mut admin, "UPDATE aoe_names SET name = 'd'")?;
        assert!(store.follow_history(&mut Shifted(&mut src, -1)).is_err());
        assert!(store.follow_history(&mut Shifted(&mut src, 1)).is_err());
        assert_eq!(store.history_checkpoint()?, Some(at));
        for _ in 0..2 {
            at = pos(at.position + 1, at);
            assert_eq!(store.follow_history(&mut src)?, Progress::Advanced(at));
        }

        eprintln!("stage retention");
        // Retention: 256 transactions behind still replays; 257 is a gap.
        for lag in [256, 257] {
            for i in 0..lag {
                exec(&mut admin, &format!("UPDATE aoe_names SET name = 'r{i}'"))?;
            }
            ensure!(value(&mut admin, "SELECT count(*) FROM history.batch")? == "256");
            let target = pos(at.position + lag, at);
            if lag == 256 {
                for _ in 0..lag {
                    at = pos(at.position + 1, at);
                    assert_eq!(store.follow_history(&mut src)?, Progress::Advanced(at));
                }
            } else {
                assert_eq!(store.follow_history(&mut src)?, Progress::Replaced(target));
                at = target;
            }
            assert!(store.verify_history(&mut src)?);
        }

        eprintln!("stage epochs");
        // A TRUNCATE, and a rotation by hand, are each a new epoch.
        for sql in [
            "TRUNCATE aoe_clients",
            "DO $$ BEGIN PERFORM history.rotate(); END $$;",
        ] {
            exec(&mut admin, sql)?;
            let new = head(&mut admin)?;
            assert!(new.epoch != at.epoch && new.position == 0, "{sql}");
            assert_eq!(store.follow_history(&mut src)?, Progress::Replaced(new));
            assert!(store.verify_history(&mut src)?);
            at = new;
        }

        eprintln!("stage crash");
        // A crash empties the unlogged queue: no head, so the mirror
        // waits where it is, until the bootstrap gives a new epoch.
        drop((admin, src));
        hook("crash")?;
        let mut admin = Psql::spawn(&config(admin_dsn.clone()))?;
        let mut src = Psql::spawn(&reader)?;
        ensure!(value(&mut admin, "SELECT history.current();")? == "none");
        assert!(store.follow_history(&mut src).is_err());
        assert_eq!(store.history_checkpoint()?, Some(at));
        let mut src = Psql::spawn(&reader)?;
        hook("bootstrap")?;
        let new = head(&mut admin)?;
        assert!(new.epoch != at.epoch && new.position == 0);
        assert_eq!(store.follow_history(&mut src)?, Progress::Replaced(new));
        at = new;

        eprintln!("stage restore");
        // A logical restore brings back an old head in a new table: refused
        // until the next write rotates it.
        exec(
            &mut admin,
            "INSERT INTO aoe_games(key) VALUES ('before-dump')",
        )?;
        at = pos(1, at);
        assert_eq!(store.follow_history(&mut src)?, Progress::Advanced(at));
        drop((admin, src));
        hook("restore")?;
        let mut admin = Psql::spawn(&config(admin_dsn))?;
        let mut src = Psql::spawn(&reader)?;
        ensure!(value(&mut admin, "SELECT history.current();")? == "none");
        assert!(store.follow_history(&mut src).is_err());
        let mut src = Psql::spawn(&reader)?;
        exec(
            &mut admin,
            "INSERT INTO aoe_games(key) VALUES ('after-restore')",
        )?;
        let new = head(&mut admin)?;
        assert!(new.epoch != at.epoch && new.position == 1);
        assert_eq!(store.follow_history(&mut src)?, Progress::Replaced(new));
        assert!(store.verify_history(&mut src)?);
        drop(src);

        eprintln!("stage thread");
        // The thread: follows and verifies by itself, and says so.
        let mirror = Mirror::start(store, reader);
        exec(
            &mut admin,
            "INSERT INTO aoe_names(kind, id, name) VALUES ('t', 1, 'thread')",
        )?;
        let want = pos(2, new);
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            let status: serde_json::Value = std::fs::read(dir.join("history-mirror.json"))
                .ok()
                .and_then(|b| serde_json::from_slice(&b).ok())
                .unwrap_or_default();
            if status["state"] == "current"
                && status["position"] == want.position
                && status["epoch"] == hex(&want.epoch).as_str()
                && status["verified"] == "equal"
                && status["verifiedPosition"] == want.position
            {
                break;
            }
            ensure!(Instant::now() < deadline, "mirror thread: {status}");
            std::thread::sleep(Duration::from_millis(200));
        }
        // The status's per-table summary equals the one SQL computes from
        // the source: the formula check-history-mirror.sh reads after a
        // deploy, proved against the Rust one here.
        let status: serde_json::Value =
            serde_json::from_slice(&std::fs::read(dir.join("history-mirror.json"))?)?;
        for table in Table::ALL {
            let name = table.name();
            let source = value(
                &mut admin,
                &format!("SELECT {}", SUMMARY_SQL.replace("{r}", &table.relation())),
            )?;
            let copy = format!(
                "{}|{}",
                status["tables"][name]["rows"],
                status["tables"][name]["digest"]
                    .as_str()
                    .unwrap_or_default()
            );
            ensure!(source == copy, "{name}: source {source}, mirror {copy}");
        }
        drop(mirror);
        std::fs::remove_dir_all(dir)?;
        eprintln!(
            "PASS live capture, ordered stream, checkpoint refusals, retention, epochs, crash, restore, thread"
        );
        Ok(())
    }
}
