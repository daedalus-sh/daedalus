//! The agent's log: a daily-rotated file, plus the terminal in the
//! foreground, or the journal for the controller.

use std::io::{StderrLock, Write};
use std::path::Path;

use anyhow::{Context, Result};
use tracing::{Level, Metadata};
use tracing_appender::non_blocking::WorkerGuard;
use tracing_subscriber::fmt::MakeWriter;

use crate::core::config::Config;
use crate::core::paths::log_dir;

/// Where a line goes beside the file.
enum Beside {
    Nothing,
    Terminal,
    Journal,
}

/// Daily-rotated file log, plus the terminal when running in the foreground.
/// The one nix runs under systemd writes to its journal too: the box keeps,
/// searches and alerts on its logs from there, and its pages show them.
/// The guard flushes the file writer when dropped, so the caller keeps it
/// for the life of the process.
pub fn init_logging(cfg: &Config, foreground: bool) -> Result<WorkerGuard> {
    let beside = if foreground {
        Beside::Terminal
    } else if cfg.updates == crate::core::config::UpdateMode::Nix
        && std::env::var_os("JOURNAL_STREAM").is_some()
    {
        Beside::Journal
    } else {
        Beside::Nothing
    };
    init(cfg, &log_dir(), "agent.log", beside)
}

/// The same, into `dir/<name>.<date>`: the headless session logs as its
/// user, into `user_log_dir`, as `session.log`.
pub fn init_logging_to(
    cfg: &Config,
    dir: &Path,
    name: &str,
    foreground: bool,
) -> Result<WorkerGuard> {
    let beside = if foreground {
        Beside::Terminal
    } else {
        Beside::Nothing
    };
    init(cfg, dir, name, beside)
}

fn init(cfg: &Config, dir: &Path, name: &str, beside: Beside) -> Result<WorkerGuard> {
    use tracing_subscriber::layer::SubscriberExt;
    use tracing_subscriber::util::SubscriberInitExt;
    use tracing_subscriber::{fmt, EnvFilter};
    std::fs::create_dir_all(dir).context("creating the log directory")?;
    let file = tracing_appender::rolling::daily(dir, name);
    let (writer, guard) = tracing_appender::non_blocking(file);
    let filter = EnvFilter::try_new(cfg.log_level.as_str()).context("log_level")?;
    let to_file = fmt::layer()
        .with_writer(writer)
        .with_ansi(false)
        .with_target(false);
    let to_terminal = matches!(beside, Beside::Terminal)
        .then(|| fmt::layer().with_writer(std::io::stderr).with_target(false));
    // The journal stamps the time itself.
    let to_journal = matches!(beside, Beside::Journal).then(|| {
        fmt::layer()
            .with_writer(Journal)
            .with_ansi(false)
            .with_target(false)
            .without_time()
    });
    tracing_subscriber::registry()
        .with(filter)
        .with(to_file)
        .with(to_terminal)
        .with(to_journal)
        .with(crate::core::logring::RingLayer)
        .init();
    Ok(guard)
}

/// Standard error under systemd, each line opened with its priority
/// (sd-daemon(3)): without it the journal files every line as `info`. The
/// lock is held from the prefix to the end of the line.
struct Journal;

impl<'a> MakeWriter<'a> for Journal {
    type Writer = StderrLock<'static>;

    fn make_writer(&'a self) -> Self::Writer {
        std::io::stderr().lock()
    }

    fn make_writer_for(&'a self, meta: &Metadata<'_>) -> Self::Writer {
        let mut err = self.make_writer();
        let _ = err.write_all(priority(meta.level()));
        err
    }
}

fn priority(level: &Level) -> &'static [u8] {
    match *level {
        Level::ERROR => b"<3>",
        Level::WARN => b"<4>",
        Level::INFO => b"<6>",
        _ => b"<7>",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_journal_files_each_line_under_its_own_level() {
        for (level, prefix) in [
            (Level::ERROR, "<3>"),
            (Level::WARN, "<4>"),
            (Level::INFO, "<6>"),
            (Level::DEBUG, "<7>"),
            (Level::TRACE, "<7>"),
        ] {
            assert_eq!(priority(&level), prefix.as_bytes());
        }
    }
}
