//! The runners' wire types: the two verbs' parameters and the `runners`
//! document, with the bounds the controller holds a document to.

use serde::{Deserialize, Serialize};

use crate::link::wire::ProviderPin;

/// Where a runner's archive comes from, and nowhere else.
pub const RUNNER_RELEASES: &str = "https://github.com/actions/runner/releases/download/";
/// The largest archive taken (the largest today is about 230 MB).
pub const MAX_ARCHIVE: u64 = 1 << 30;
/// The longest just-in-time config taken (one is about 4 KiB).
pub const MAX_JITCONFIG: usize = 64 * 1024;
/// The runs a document carries: those running and the last that ended.
pub const MAX_RUNS: usize = 8;
/// The lines of a run's own output a document carries, and each one's bytes.
pub const MAX_LOG_LINES: usize = 40;
pub const MAX_LOG_LINE: usize = 512;
/// A sentence.
pub const MAX_TEXT: usize = 256;
/// A runner's name.
pub const MAX_NAME: usize = 64;
/// A repository, `account/name`.
pub const MAX_REPO: usize = 140;

/// The repository a runner is registered on, as the box names it for the
/// menu and the page: `account/name`, or empty when the box did not say.
pub fn check_repo(repo: &str) -> Result<(), String> {
    let ok = repo.len() <= MAX_REPO
        && repo
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'/'));
    if ok {
        Ok(())
    } else {
        Err("a runner's repository is at most 140 letters, digits, `.`, `_`, `-` and `/`".into())
    }
}

/// A runner's name, as GitHub lists it and as the job, its directory and its
/// log are called here: a letter or digit, then letters, digits, `.`, `_`
/// and `-`.
pub fn check_name(name: &str) -> Result<(), String> {
    let ok = !name.is_empty()
        && name.len() <= MAX_NAME
        && name.as_bytes()[0].is_ascii_alphanumeric()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
        && !name.contains("..");
    if ok {
        Ok(())
    } else {
        Err("a runner's name is 1 to 64 letters, digits, `.`, `_` and `-`".into())
    }
}

/// The policy's pin, held to GitHub's runner releases: this release, one
/// plain `.tar.gz` or `.zip`, a size and a SHA-256.
pub fn check_pin(pin: &ProviderPin) -> Result<(), String> {
    let v = &pin.version;
    if v.is_empty()
        || v.len() > 64
        || !v
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'+'))
    {
        return Err("the runner's version is not a release tag".into());
    }
    let rest = pin
        .url
        .strip_prefix(RUNNER_RELEASES)
        .ok_or_else(|| format!("a runner comes from {RUNNER_RELEASES} alone"))?;
    let (tag, file) = rest
        .split_once('/')
        .ok_or("the runner's URL names no release asset")?;
    if tag != v {
        return Err(format!("the runner's URL is release {tag}'s, not {v}'s"));
    }
    if pin.url.len() > MAX_TEXT
        || !file.starts_with("actions-runner-")
        || !(file.ends_with(".tar.gz") || file.ends_with(".zip"))
        || !file
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
    {
        return Err("the runner's URL names no runner archive".into());
    }
    if pin.size == 0 || pin.size > MAX_ARCHIVE {
        return Err(format!("{} bytes is no runner archive", pin.size));
    }
    if pin.sha256.len() != 64 || !pin.sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("the runner's sha256 is not 64 hex characters".into());
    }
    Ok(())
}

/// The archive's file name, the URL's last segment (`check_pin` held it plain).
pub fn pin_file(pin: &ProviderPin) -> &str {
    pin.url.rsplit('/').next().unwrap_or_default()
}

/// The pin's SHA-256 as bytes.
pub fn pin_digest(pin: &ProviderPin) -> Option<[u8; 32]> {
    hex::decode(&pin.sha256).ok()?.try_into().ok()
}

/// `runner_start`'s parameters: the name the box registered with GitHub, the
/// repository it registered it on (shown, never acted on) and the
/// just-in-time config GitHub answered with. The config is a credential
/// for one runner: it is never logged, never kept past the start, and
/// `Debug` does not print it. Exact.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RunnerStartParams {
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub repo: String,
    pub jitconfig: String,
}

impl std::fmt::Debug for RunnerStartParams {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RunnerStartParams")
            .field("name", &self.name)
            .field("repo", &self.repo)
            .field(
                "jitconfig",
                &format_args!("<{} bytes>", self.jitconfig.len()),
            )
            .finish()
    }
}

impl RunnerStartParams {
    pub fn check(&self) -> Result<(), String> {
        check_name(&self.name)?;
        check_repo(&self.repo)?;
        let j = &self.jitconfig;
        if j.is_empty()
            || j.len() > MAX_JITCONFIG
            || !j
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'='))
        {
            return Err("the just-in-time config is not base64 within its bound".into());
        }
        Ok(())
    }
}

/// `runner_stop`'s parameters. Exact.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RunnerStopParams {
    pub name: String,
}

impl RunnerStopParams {
    pub fn check(&self) -> Result<(), String> {
        check_name(&self.name)
    }
}

/// Where one run stands.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RunPhase {
    /// The release is being unpacked and the job started.
    #[default]
    Preparing,
    /// GitHub's runner is running: waiting for its job, or on it.
    Running,
    /// The runner ended by itself with status 0: it ran its job (whatever
    /// the job's own result, which is GitHub's to say) or was told by
    /// GitHub that there is none.
    Finished,
    /// It could not be started, or the runner ended with another status.
    Failed,
    /// The box ended it (`runner_stop`).
    Stopped,
    #[serde(other)]
    Unknown,
}

impl RunPhase {
    pub fn ended(self) -> bool {
        !matches!(self, RunPhase::Preparing | RunPhase::Running)
    }
}

/// One run of one runner.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RunnerRun {
    pub name: String,
    /// The repository it is registered on, `account/name`; empty when the
    /// box did not say.
    pub repo: String,
    /// The job it took, by the name the workflow gives it; None while it
    /// waits for one.
    pub job: Option<String>,
    /// The step the job is on.
    pub step: Option<String>,
    /// What the runner and everything it started use now: processor time
    /// as a percentage of one core, and resident memory.
    pub cpu_percent: Option<u32>,
    pub memory_bytes: Option<u64>,
    pub phase: RunPhase,
    /// What it is doing, or how it ended.
    pub message: String,
    /// The runner's exit status, once it ended by itself.
    pub exit: Option<i32>,
    /// The runner release it ran.
    pub version: String,
    pub started_at: String,
    pub ended_at: Option<String>,
    /// The last lines the runner itself printed (never a job's output,
    /// which goes to GitHub).
    pub log_tail: Vec<String>,
}

/// Where the release the policy pins stands on this machine.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReleasePhase {
    /// The policy pins none, or runners are off.
    #[default]
    None,
    Downloading,
    Ready,
    Failed,
    #[serde(other)]
    Unknown,
}

/// The `runners` document: what this machine may run and what it ran.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RunnersReport {
    /// The policy's switch.
    pub enabled: bool,
    /// How many may run at once (the policy's `parallel`).
    pub slots: u32,
    /// Why no runner can start here now, when none can: runners off, no
    /// release ready, nobody logged in. None when one can.
    pub blocked: Option<String>,
    /// The account the runs execute as.
    pub user: Option<String>,
    /// The release held, and where it stands.
    pub version: Option<String>,
    pub release: ReleasePhase,
    pub release_message: String,
    /// Newest last.
    pub runs: Vec<RunnerRun>,
}

fn text(what: &str, s: &str, max: usize) -> Result<(), String> {
    if s.len() > max || s.chars().any(char::is_control) {
        return Err(format!(
            "{what} is longer than {max} bytes or has control characters"
        ));
    }
    Ok(())
}

/// The bounds the controller holds a `runners` document to: what it keeps
/// in memory and what the app renders.
pub fn check(r: &RunnersReport) -> Result<(), String> {
    if r.runs.len() > MAX_RUNS {
        return Err(format!("more than {MAX_RUNS} runs"));
    }
    if let Some(b) = &r.blocked {
        text("blocked", b, MAX_TEXT)?;
    }
    if let Some(u) = &r.user {
        text("user", u, MAX_TEXT)?;
    }
    if let Some(v) = &r.version {
        text("version", v, 64)?;
    }
    text("release_message", &r.release_message, MAX_TEXT)?;
    for run in &r.runs {
        check_name(&run.name)?;
        check_repo(&run.repo)?;
        if let Some(j) = &run.job {
            text("a run's job", j, MAX_TEXT)?;
        }
        if let Some(s) = &run.step {
            text("a run's step", s, MAX_TEXT)?;
        }
        text("a run's message", &run.message, MAX_TEXT)?;
        text("a run's version", &run.version, 64)?;
        text("a run's clock", &run.started_at, 64)?;
        if let Some(e) = &run.ended_at {
            text("a run's clock", e, 64)?;
        }
        if run.log_tail.len() > MAX_LOG_LINES {
            return Err(format!("more than {MAX_LOG_LINES} log lines"));
        }
        for l in &run.log_tail {
            text("a log line", l, MAX_LOG_LINE)?;
        }
    }
    Ok(())
}

/// `s` cut to `max` bytes at a character boundary, control characters out.
pub fn clip(s: &str, max: usize) -> String {
    let mut out = String::with_capacity(s.len().min(max));
    for c in s.chars().filter(|c| !c.is_control()) {
        if out.len() + c.len_utf8() > max {
            break;
        }
        out.push(c);
    }
    out
}
