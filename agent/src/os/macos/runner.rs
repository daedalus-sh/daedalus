//! GitHub's runner on macOS: one launchd job per run in the operator's
//! `gui/<uid>` domain, so a job has what the user's own terminal has — the
//! login keychain, the simulators, a window server.
//!
//! **Who.** The operator alone: the account `install` recorded
//! (`operator_uid`), and only while it holds the console. Another account
//! that fast-user-switches in never has a repository's code run as it.
//!
//! **Where.** Everything a run writes is the operator's, under
//! `~/.daedalus-runners/`: `<name>/` (the release unpacked afresh, removed
//! when the run ends), `_tool/` (the tool cache `setup-*` actions fill, kept
//! between runs) and `_logs/<name>.log` (the runner's own output, kept a
//! week). The service is root, so every file there is made BY the operator
//! (`as_user`): root never writes through a path that account controls. The
//! plist alone is the service's, in its data directory.
//!
//! **The config.** GitHub's just-in-time config is a credential for one
//! runner. It goes into a 0600 file the job's first line reads and removes,
//! and reaches the runner in its environment (`ACTIONS_RUNNER_INPUT_JITCONFIG`,
//! which the runner clears before it starts a job) — never an argument a
//! `ps` would show, never the plist.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::exec;
use crate::jobs::{self, JobState};
use crate::node::runners::Account;

pub const SUPPORTED: bool = true;

const LAUNCHCTL: Duration = Duration::from_secs(20);
/// Unpacking 130 MB of small files.
const UNPACK: Duration = Duration::from_secs(300);
const QUICK: Duration = Duration::from_secs(30);
/// How long a run's log is kept.
const LOG_DAYS: u64 = 7;

/// What a job's PATH is when the operator's login shell does not say.
const DEFAULT_PATH: &str =
    "/opt/homebrew/bin:/opt/homebrew/sbin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin";

/// The job's one line: the config read into the environment and its file
/// removed, then GitHub's own `run.sh` in its place.
const START_LINE: &str =
    r#"j=$(/bin/cat "$1") && /bin/rm -f "$1" && ACTIONS_RUNNER_INPUT_JITCONFIG="$j" exec ./run.sh"#;

/// The account runs execute as, or why none can start now.
pub fn account() -> Result<Account, String> {
    let uid = super::operator_uid().ok_or(
        "no operator is recorded: install the agent from the account that should run the jobs",
    )?;
    let a = lookup(uid).ok_or_else(|| format!("uid {uid}, the operator, has no account here"))?;
    if super::launchd::console_uid() != Some(uid) {
        return Err(format!(
            "{} is not logged in at this Mac: a runner runs in their session",
            a.name
        ));
    }
    Ok(a)
}

/// An account from its uid: its name, group and home directory.
fn lookup(uid: u32) -> Option<Account> {
    use std::ffi::CStr;
    use std::os::unix::ffi::OsStrExt;
    // SAFETY: an all-zero passwd is a valid value to be written over.
    let mut pw: libc::passwd = unsafe { std::mem::zeroed() };
    let mut buf = vec![0 as libc::c_char; 4096];
    let mut out: *mut libc::passwd = std::ptr::null_mut();
    // SAFETY: getpwuid_r writes into `pw` and `buf`, both ours and sized as
    // passed; `out` points at `pw` or is null.
    let rc = unsafe { libc::getpwuid_r(uid, &mut pw, buf.as_mut_ptr(), buf.len(), &mut out) };
    if rc != 0 || out.is_null() {
        return None;
    }
    // SAFETY: on success both strings point into `buf`, NUL-terminated.
    let (name, home) = unsafe { (CStr::from_ptr(pw.pw_name), CStr::from_ptr(pw.pw_dir)) };
    let home = PathBuf::from(std::ffi::OsStr::from_bytes(home.to_bytes()));
    home.is_absolute().then(|| Account {
        uid,
        gid: pw.pw_gid,
        name: name.to_string_lossy().into_owned(),
        home,
    })
}

fn base(a: &Account) -> PathBuf {
    a.home.join(".daedalus-runners")
}

fn run_dir(a: &Account, name: &str) -> PathBuf {
    base(a).join(name)
}

pub fn log_path(a: &Account, name: &str) -> PathBuf {
    base(a).join("_logs").join(format!("{name}.log"))
}

/// The newest log of the runner's worker, the process that runs the job's
/// steps: `<run>/_diag/Worker_<stamp>.log`, the stamp sorting by time.
pub fn worker_log(a: &Account, name: &str) -> Option<PathBuf> {
    let dir = run_dir(a, name).join("_diag");
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("Worker_") && n.ends_with(".log"))
        })
        .max()
}

/// What `pid` and everything under it use now: total processor time in
/// milliseconds and resident memory in bytes.
pub fn cost(pid: u32) -> Option<(u64, u64)> {
    let table = super::process_table();
    table.get(&pid)?;
    let mut children: std::collections::HashMap<u32, Vec<u32>> = std::collections::HashMap::new();
    for (p, parent) in &table {
        children.entry(*parent).or_default().push(*p);
    }
    let (mut cpu_ms, mut rss) = (0u64, 0u64);
    let mut seen = std::collections::HashSet::new();
    let mut todo = vec![pid];
    while let Some(p) = todo.pop() {
        if !seen.insert(p) {
            continue;
        }
        if let Some((c, r)) = super::process_cost(p) {
            cpu_ms = cpu_ms.saturating_add(c);
            rss = rss.saturating_add(r);
        }
        todo.extend(children.get(&p).into_iter().flatten().copied());
    }
    Some((cpu_ms, rss))
}

fn job_name(name: &str) -> String {
    format!("runner-{name}")
}

fn target(a: &Account, name: &str) -> String {
    format!("gui/{}/{}", a.uid, jobs::launchd_label(&job_name(name)))
}

fn plist_path(name: &str) -> PathBuf {
    crate::core::paths::data_dir()
        .join("runners")
        .join("jobs")
        .join(format!("{}.plist", jobs::launchd_label(&job_name(name))))
}

/// A command run as the account, with nothing of the service's environment.
fn as_user(a: &Account, program: &str) -> Command {
    use std::os::unix::process::CommandExt;
    let mut c = Command::new(program);
    c.uid(a.uid)
        .gid(a.gid)
        .env_clear()
        .env("HOME", &a.home)
        .env("USER", &a.name)
        .env("LOGNAME", &a.name)
        .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
        .current_dir("/");
    c
}

/// Run `cmd` to its end with `stdin` and no output kept; killed at the
/// deadline. `what` names it in the error.
fn run(
    mut cmd: Command,
    stdin: Stdio,
    input: Option<&[u8]>,
    deadline: Duration,
    what: &str,
) -> Result<(), String> {
    let mut child = cmd
        .stdin(stdin)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("{what}: not started: {e}"))?;
    if let (Some(bytes), Some(mut pipe)) = (input, child.stdin.take()) {
        // Dropped after the write: the reader sees the end.
        let _ = pipe.write_all(bytes);
    }
    let until = Instant::now() + deadline;
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(status)) => {
                return Err(format!(
                    "{what}: exit {}",
                    status
                        .code()
                        .map_or("by a signal".to_string(), |c| c.to_string())
                ))
            }
            Ok(None) if Instant::now() < until => std::thread::sleep(Duration::from_millis(50)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("{what}: not done in {} s", deadline.as_secs()));
            }
            Err(e) => return Err(format!("{what}: {e}")),
        }
    }
}

fn path_str(p: &Path) -> Result<&str, String> {
    p.to_str()
        .filter(|s| !s.chars().any(char::is_control))
        .ok_or_else(|| format!("{} is not a path a command line carries", p.display()))
}

/// The PATH the operator's login shell has — where their Homebrew, Xcode
/// tools and toolchains are — or the default when it does not answer.
fn login_path(a: &Account) -> String {
    let shell = super::super::unix::login_shell(a.uid)
        .filter(|s| jobs::runs_commands(s) && s.is_file())
        .unwrap_or_else(|| PathBuf::from("/bin/zsh"));
    let mut cmd = as_user(a, &shell.display().to_string());
    cmd.args(["-l", "-c", r#"printf %s "$PATH""#]);
    exec::stdout_or(cmd, Duration::from_secs(15), exec::Text::Lossy)
        .ok()
        .map(|p| p.trim().to_string())
        .filter(|p| p.starts_with('/') && p.len() <= 4096 && !p.chars().any(char::is_control))
        .unwrap_or_else(|| DEFAULT_PATH.to_string())
}

/// The job's environment: the operator's, as a terminal of theirs has it.
fn job_env(a: &Account, path: String) -> Vec<(String, String)> {
    let tool = base(a).join("_tool").display().to_string();
    vec![
        ("HOME".into(), a.home.display().to_string()),
        ("USER".into(), a.name.clone()),
        ("LOGNAME".into(), a.name.clone()),
        ("PATH".into(), path),
        ("LANG".into(), "en_US.UTF-8".into()),
        ("AGENT_TOOLSDIRECTORY".into(), tool.clone()),
        ("RUNNER_TOOL_CACHE".into(), tool),
    ]
}

fn launchctl(args: &[&str]) -> Result<(i32, String), String> {
    let mut cmd = Command::new("/bin/launchctl");
    cmd.args(args);
    exec::stdout_with_status(cmd, LAUNCHCTL, exec::Text::Lossy)
        .map(|(code, out, err)| (code, format!("{out}\n{err}")))
        .map_err(|e| format!("launchctl: {e}"))
}

/// Unpack `archive` into the run's own directory, hand it `jitconfig`, and
/// start GitHub's runner as a job of the account's session. Whatever an
/// earlier run of the same name left goes first.
pub fn launch(a: &Account, name: &str, archive: &Path, jitconfig: &str) -> Result<(), String> {
    clean(a, name);
    let base = base(a);
    let dir = run_dir(a, name);
    let (base_s, dir_s) = (path_str(&base)?.to_string(), path_str(&dir)?.to_string());

    let mut mk = as_user(a, "/bin/sh");
    mk.args([
        "-c",
        r#"umask 077 && /bin/mkdir -p "$1/_tool" "$1/_logs" && /bin/mkdir "$2""#,
        "sh",
        &base_s,
        &dir_s,
    ]);
    run(mk, Stdio::null(), None, QUICK, "making the run's directory")?;

    let file =
        std::fs::File::open(archive).map_err(|e| format!("opening {}: {e}", archive.display()))?;
    let mut tar = as_user(a, "/usr/bin/tar");
    tar.args(["-xzf", "-", "-C", &dir_s]);
    run(tar, Stdio::from(file), None, UNPACK, "unpacking the runner")?;

    let jit = dir.join(".jitconfig");
    let mut put = as_user(a, "/bin/sh");
    put.args([
        "-c",
        r#"umask 077 && /bin/cat > "$1""#,
        "sh",
        path_str(&jit)?,
    ]);
    run(
        put,
        Stdio::piped(),
        Some(jitconfig.as_bytes()),
        QUICK,
        "handing the runner its config",
    )?;

    let program: Vec<String> = ["/bin/sh", "-c", START_LINE, "sh", ".jitconfig"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let label = jobs::launchd_label(&job_name(name));
    let text = jobs::launchd_plist(
        &label,
        &program,
        &dir,
        &log_path(a, name),
        &job_env(a, login_path(a)),
    );
    let plist = plist_path(name);
    let jobs_dir = plist.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(jobs_dir).map_err(|e| format!("{}: {e}", jobs_dir.display()))?;
    crate::util::write_atomic(&plist, text.as_bytes(), crate::util::Access::Mode(0o644))
        .map_err(|e| format!("{}: {e}", plist.display()))?;
    let domain = format!("gui/{}", a.uid);
    match launchctl(&["bootstrap", &domain, path_str(&plist)?])? {
        (0, _) => Ok(()),
        (code, out) => Err(format!(
            "launchctl bootstrap {domain} exited {code}: {}",
            out.trim()
        )),
    }
}

/// The run's job, as launchd has it.
pub fn show(a: &Account, name: &str) -> Result<JobState, String> {
    let (code, text) = launchctl(&["print", &target(a, name)])?;
    if code != 0 {
        if jobs::launchctl_says_gone(code, &text) {
            return Ok(JobState::Gone);
        }
        return Err(format!(
            "launchctl print {} exited {code}: {}",
            target(a, name),
            text.trim()
        ));
    }
    jobs::parse_launchctl_print(&text).ok_or_else(|| {
        format!(
            "launchctl print {} answered in a form this agent does not read",
            target(a, name)
        )
    })
}

/// `bootout`: SIGTERM to the runner and its process group, the job
/// unloaded. A job that is not loaded is not an error.
pub fn stop(a: &Account, name: &str) -> Result<(), String> {
    match launchctl(&["bootout", &target(a, name)])? {
        (0, _) => {}
        (code, out) if jobs::launchctl_says_gone(code, &out) => {}
        (code, out) => return Err(format!("launchctl bootout exited {code}: {}", out.trim())),
    }
    let until = Instant::now() + Duration::from_secs(15);
    while Instant::now() < until {
        if matches!(show(a, name), Ok(JobState::Gone)) {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    Err(format!(
        "{} is still loaded fifteen seconds after its bootout",
        target(a, name)
    ))
}

/// What a run leaves: its job, its plist, its directory — and the logs past
/// their week. Its own log stays.
pub fn clean(a: &Account, name: &str) {
    let _ = stop(a, name);
    let _ = std::fs::remove_file(plist_path(name));
    let (Ok(dir), Ok(logs)) = (
        path_str(&run_dir(a, name)).map(str::to_string),
        path_str(&base(a).join("_logs")).map(str::to_string),
    ) else {
        return;
    };
    let mut rm = as_user(a, "/bin/sh");
    rm.args([
        "-c",
        r#"/bin/rm -rf "$1"; [ -d "$2" ] && /usr/bin/find "$2" -name '*.log' -mtime "+$3" -delete"#,
        "sh",
        &dir,
        &logs,
        &LOG_DAYS.to_string(),
    ]);
    if let Err(e) = run(
        rm,
        Stdio::null(),
        None,
        UNPACK,
        "removing the run's directory",
    ) {
        tracing::warn!(runner = name, error = %e, "a run's directory was not removed");
    }
}
