//! A `local` manual pin's notes: the configuration checkout's own history of
//! the file that holds the pin, read here with git — no project publishes
//! them. The same rule is Node's (`app/src/lib/dashboard/local-pins.ts`, from
//! the facts `host/repo-snapshot.sh` reads with the same two commands), so
//! the two answers compare at `both`.
//!
//! The rule, for a pin whose file is `path`, whose version is `v` and whose
//! declared sources (the code the image is built from) are `sources`:
//!
//! 1. `since`: the newest commit, following renames, that changed how many
//!    times `version = "v";` occurs in `path` — the commit that set the
//!    version line to `v` — and the file's name in that commit.
//! 2. The commits after it, up to HEAD, newest 101, that touch any of one
//!    pathspec: `path`, its name at `since` when a rename moved it since,
//!    and `sources`. (One pathspec, so no `--follow`: a source renamed
//!    after `since` counts from the rename on.)
//!
//! Both are reads of what is committed at HEAD, as the operator, with no
//! system or global configuration and no optional locks. The path and the
//! sources are the export's (`pinnedIn`, the file the module system says
//! defined the pin, and the pin's own `sources`), never a caller's value,
//! and must be plain relative paths; the version a plain token. Each git run
//! has a deadline and an output budget.
use daedalus_queries::release::wire::{Commit, CommitGap};
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// One git run's deadline; a slower checkout is "could not be read".
const DEADLINE: Duration = Duration::from_secs(5);
/// One git run's output; more is "could not be read".
const MAX_OUTPUT: u64 = 1024 * 1024;
/// Commits listed; one more is asked for, to know there are more.
pub(super) const SHOWN: usize = 100;

pub(super) const UNREAD: &str = "the configuration checkout could not be read";
pub(super) const UNASKABLE: &str = "the pin's file or version is not one git can be asked about";

/// What git said: the commit that set the version, and the commits to the
/// file after it, newest first. `None` from [`read`] is a git that did not
/// answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Facts {
    /// The path or the version is not one this asks git about.
    Unaskable,
    /// No commit in the file's history sets the version line.
    NoSince,
    Since {
        rev: String,
        committed_at: String,
        /// `(rev, committed_at, subject)`, newest first, at most SHOWN + 1.
        commits: Vec<(String, String, String)>,
    },
}

/// A plain relative path: segments of `[A-Za-z0-9._-]`, none `.` or `..`,
/// none starting with `-`.
pub(super) fn plain_path(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= 256
        && path.split('/').all(|s| {
            !s.is_empty()
                && s != "."
                && s != ".."
                && !s.starts_with('-')
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
        })
}

/// Declared sources at most; more is not a pin this asks git about.
pub(super) const MAX_SOURCES: usize = 16;

/// A plain version token: `[A-Za-z0-9._+-]`, 1 to 64 of them.
pub(super) fn plain_version(version: &str) -> bool {
    !version.is_empty()
        && version.len() <= 64
        && version
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'+' | b'-'))
}

/// The notes from the facts: the rule both sides share.
pub(super) fn gap(facts: Option<&Facts>, path: &str, version: &str) -> CommitGap {
    let empty = |note: String| CommitGap {
        running: None,
        built_on: None,
        behind: vec![],
        note: Some(note),
    };
    match facts {
        None => empty(UNREAD.to_owned()),
        Some(Facts::Unaskable) => empty(UNASKABLE.to_owned()),
        Some(Facts::NoSince) => empty(format!(
            "no commit to {path} sets its version line to \"{version}\""
        )),
        Some(Facts::Since {
            rev,
            committed_at,
            commits,
        }) => CommitGap {
            running: Some(short(rev, 7)),
            built_on: Some(short(committed_at, 10)),
            behind: commits
                .iter()
                .take(SHOWN)
                .rev()
                .map(|(rev, at, subject)| Commit {
                    sha: short(rev, 7),
                    date: short(at, 10),
                    subject: subject.clone(),
                    url: String::new(),
                })
                .collect(),
            note: (commits.len() > SHOWN)
                .then(|| format!("more than {SHOWN} commits since; the newest {SHOWN} are shown")),
        },
    }
}

fn short(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

/// The two git reads, in `repo` (the configuration checkout's root).
/// Blocking: run it on the blocking pool.
pub(super) fn read(
    git: &Path,
    repo: &Path,
    path: &str,
    sources: &[String],
    version: &str,
) -> Option<Facts> {
    if !plain_path(path)
        || !plain_version(version)
        || sources.len() > MAX_SOURCES
        || !sources.iter().all(|s| plain_path(s))
    {
        return Some(Facts::Unaskable);
    }
    let needle = format!("version = \"{version}\";");
    let since = run(
        git,
        repo,
        &[
            "log",
            "-1",
            "--follow",
            "--name-only",
            "--format=%H%x1f%cI",
            "-S",
            &needle,
            "HEAD",
            "--",
            path,
        ],
    )?;
    let mut lines = since.split('\n');
    let Some(line) = lines.next().filter(|l| !l.is_empty()) else {
        return Some(Facts::NoSince);
    };
    // The header, a blank line, then the file's name in that commit.
    let then = lines.find(|l| !l.is_empty()).filter(|l| *l != path);
    if then.is_some_and(|l| !plain_path(l)) {
        return None;
    }
    let (rev, committed_at) = line.split_once('\x1f')?;
    if rev.len() != 40 || !rev.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let range = format!("{rev}..HEAD");
    let limit = format!("-n{}", SHOWN + 1);
    let mut args = vec![
        "log",
        &limit,
        "--format=%H%x1f%cI%x1f%s",
        &range,
        "--",
        path,
    ];
    args.extend(then);
    args.extend(sources.iter().map(String::as_str));
    let log = run(git, repo, &args)?;
    let commits = log
        .split('\n')
        .filter(|l| !l.is_empty())
        .map(|l| {
            let mut f = l.splitn(3, '\x1f');
            Some((
                f.next()?.to_owned(),
                f.next()?.to_owned(),
                f.next()?.to_owned(),
            ))
        })
        .collect::<Option<Vec<_>>>()?;
    Some(Facts::Since {
        rev: rev.to_owned(),
        committed_at: committed_at.to_owned(),
        commits,
    })
}

/// One git run: its stdout, or `None` for a failure, a timeout or too much.
fn run(git: &Path, repo: &Path, args: &[&str]) -> Option<String> {
    let mut child = Command::new(git)
        .args([
            "--no-optional-locks",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "log.showSignature=false",
            "-c",
            "core.quotePath=false",
        ])
        .args(args)
        .current_dir(repo)
        .env_clear()
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let stdout = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        stdout.take(MAX_OUTPUT + 1).read_to_end(&mut bytes).ok()?;
        Some(bytes)
    });
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if started.elapsed() < DEADLINE => {
                std::thread::sleep(Duration::from_millis(10));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    let bytes = reader.join().ok()??;
    if !status?.success() || bytes.len() as u64 > MAX_OUTPUT {
        return None;
    }
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn since(n: usize) -> Facts {
        Facts::Since {
            rev: "a".repeat(40),
            committed_at: "2026-11-04T14:29:50-03:00".into(),
            commits: (0..n)
                .map(|i| {
                    (
                        format!("{i:040}"),
                        format!("2026-12-{:02}T10:00:00-03:00", 1 + i % 28),
                        format!("change {i}"),
                    )
                })
                .collect(),
        }
    }

    #[test]
    fn paths_and_versions_are_plain() {
        assert!(plain_path("modules/matrix/matrix.nix"));
        for bad in [
            "",
            "/etc/passwd",
            "a/../b",
            "./a",
            "a//b",
            "-p",
            "a/-b",
            "a b",
            "a:b",
        ] {
            assert!(!plain_path(bad), "{bad}");
        }
        assert!(plain_version("2"));
        assert!(plain_version("1.2.3+local"));
        for bad in ["", "a\"b", "a b", &"1".repeat(65)] {
            assert!(!plain_version(bad), "{bad}");
        }
    }

    #[test]
    fn the_gap_is_oldest_first_with_short_ids() {
        let g = gap(Some(&since(2)), "m.nix", "2");
        assert_eq!(g.running.as_deref(), Some("aaaaaaa"));
        assert_eq!(g.built_on.as_deref(), Some("2026-11-04"));
        assert_eq!(g.behind.len(), 2);
        assert_eq!(g.behind[0].subject, "change 1");
        assert_eq!(g.behind[0].sha, "0000000");
        assert_eq!(g.behind[1].date, "2026-12-01");
        assert!(g.behind.iter().all(|c| c.url.is_empty()));
        assert_eq!(g.note, None);
    }

    #[test]
    fn more_than_shown_keeps_the_newest() {
        let g = gap(Some(&since(SHOWN + 1)), "m.nix", "2");
        assert_eq!(g.behind.len(), SHOWN);
        assert_eq!(g.behind.last().unwrap().subject, "change 0");
        assert_eq!(
            g.note.as_deref(),
            Some("more than 100 commits since; the newest 100 are shown")
        );
    }

    #[test]
    fn the_notes_without_commits() {
        assert_eq!(gap(None, "m.nix", "2").note.as_deref(), Some(UNREAD));
        assert_eq!(
            gap(Some(&Facts::Unaskable), "m.nix", "2").note.as_deref(),
            Some(UNASKABLE)
        );
        assert_eq!(
            gap(Some(&Facts::NoSince), "m.nix", "2").note.as_deref(),
            Some("no commit to m.nix sets its version line to \"2\"")
        );
        assert_eq!(
            read(Path::new("/nonexistent"), Path::new("/"), "../x", &[], "2"),
            Some(Facts::Unaskable)
        );
        for sources in [
            vec!["a/../b".to_owned()],
            vec!["s".to_owned(); MAX_SOURCES + 1],
        ] {
            assert_eq!(
                read(
                    Path::new("/nonexistent"),
                    Path::new("/"),
                    "m.nix",
                    &sources,
                    "2"
                ),
                Some(Facts::Unaskable)
            );
        }
    }

    /// Against a real repository: a version change, a source edit before a
    /// rename (not counted: one pathspec), the rename, later edits.
    #[test]
    fn reads_a_checkout() {
        let Some(git) = std::env::var_os("PATH").and_then(|p| {
            std::env::split_paths(&p)
                .map(|d| d.join("git"))
                .find(|g| g.is_file())
        }) else {
            return;
        };
        let dir = std::env::temp_dir().join(format!("local-pins-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("stacks/m/src")).unwrap();
        let sh = |args: &[&str]| {
            let ok = Command::new(&git)
                .args([
                    "-c",
                    "user.name=t",
                    "-c",
                    "user.email=t@t",
                    "-c",
                    "commit.gpgsign=false",
                ])
                .args(args)
                .current_dir(&dir)
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .unwrap()
                .success();
            assert!(ok, "{args:?}");
        };
        let write = |path: &str, text: &str| std::fs::write(dir.join(path), text).unwrap();
        let body = "{\n  a = 1;\n  b = 2;\n  c = 3;\n  d = 4;\n  e = 5;\n}\n";
        sh(&["init", "-q", "-b", "main"]);
        write("stacks/m/m.nix", &format!("{body}  version = \"1\";\n"));
        write("stacks/m/src/a", "a");
        sh(&["add", "-A"]);
        sh(&["commit", "-q", "-m", "first"]);
        write("stacks/m/m.nix", &format!("{body}  version = \"2\";\n"));
        sh(&["commit", "-q", "-am", "bump to 2"]);
        write("stacks/m/src/a", "b");
        sh(&["commit", "-q", "-am", "source before the move"]);
        std::fs::create_dir_all(dir.join("modules")).unwrap();
        sh(&["mv", "stacks/m", "modules/m"]);
        sh(&["commit", "-q", "-m", "move"]);
        write(
            "modules/m/m.nix",
            &format!("{body}  version = \"2\";\n  f = 6;\n"),
        );
        sh(&["commit", "-q", "-am", "an edit"]);
        write("modules/m/src/a", "c");
        sh(&["commit", "-q", "-am", "source edit"]);
        write("other.txt", "x");
        sh(&["add", "-A"]);
        sh(&["commit", "-q", "-m", "elsewhere"]);

        let subjects = |sources: &[String]| {
            let facts = read(&git, &dir, "modules/m/m.nix", sources, "2").unwrap();
            let g = gap(Some(&facts), "modules/m/m.nix", "2");
            assert_eq!(g.note, None);
            g.behind.into_iter().map(|c| c.subject).collect::<Vec<_>>()
        };
        assert_eq!(subjects(&[]), ["move", "an edit"]);
        assert_eq!(
            subjects(&["modules/m/src".to_owned()]),
            ["move", "an edit", "source edit"]
        );
        assert_eq!(
            read(&git, &dir, "modules/m/m.nix", &[], "3"),
            Some(Facts::NoSince)
        );
        assert_eq!(
            read(&git, &dir.join("nowhere"), "modules/m/m.nix", &[], "2"),
            None
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
